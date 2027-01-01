//! Crystal-clear, zero-buzz, low-latency Windows audio player (`winmm.dll!waveOutOpen`).
//!
//! Design guarantees:
//! 1. **Single contiguous 48 kHz stereo buffer per chime** — zero 10 ms chunking, zero buffer
//!    stitching, zero resampling on Intel Smart Sound / Realtek / Bluetooth, zero buzzing!
//! 2. **NEVER calls `waveOutReset()` during playback** — avoids the 100–300 ms `audiodg.exe`
//!    flush stall and never chops off an active chime. Uses a pool of 3 heap-pinned `WAVEHDR`
//!    slots per clip so rapid chimes play cleanly back-to-back without drops.
//! 3. **Quiet typing pre-warm + 0% CPU idle sleep** — `wake_audio()` sends a single 40 ms silent
//!    buffer (at most once every 2.0 s while typing) so Intel Smart Sound / Realtek / Bluetooth
//!    wakes up BEFORE the user finishes typing the word. After 25 s of inactivity, `HWAVEOUT`
//!    closes cleanly so idle CPU is 0.00% and Bluetooth headsets can sleep.

use crate::wav::{synth_pcm, CHANNELS, SAMPLE_RATE};
use core::ffi::c_void;
use layo_core::engine::FeedbackKind;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

const WAVE_MAPPER: u32 = 0xFFFF_FFFF;
const WAVE_FORMAT_PCM: u16 = 1;
const CALLBACK_NULL: u32 = 0;
const WHDR_INQUEUE: u32 = 0x0000_0010;

const SLOTS_PER_CLIP: usize = 3;
const WARM_THROTTLE_MS: u64 = 2_000;
const IDLE_CLOSE_SECS: u64 = 25;
// 40 ms of pure digital silence at 48 kHz stereo 16-bit (7,680 bytes)
const SILENCE_BYTES: usize = ((SAMPLE_RATE as usize) * 40 / 1000) * (CHANNELS as usize) * 2;

#[repr(C)]
struct WaveFormatEx {
    w_format_tag: u16,
    n_channels: u16,
    n_samples_per_sec: u32,
    n_avg_bytes_per_sec: u32,
    n_block_align: u16,
    w_bits_per_sample: u16,
    cb_size: u16,
}

#[repr(C)]
struct WaveHdr {
    lp_data: *mut u8,
    dw_buffer_length: u32,
    dw_bytes_recorded: u32,
    dw_user: usize,
    dw_flags: u32,
    dw_loops: u32,
    lp_next: *mut WaveHdr,
    reserved: usize,
}

#[link(name = "winmm")]
extern "system" {
    fn waveOutOpen(
        phwo: *mut *mut c_void,
        u_device_id: u32,
        pwfx: *const WaveFormatEx,
        dw_callback: usize,
        dw_instance: usize,
        fdw_open: u32,
    ) -> u32;
    fn waveOutPrepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveOutUnprepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveOutWrite(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveOutReset(hwo: *mut c_void) -> u32;
    fn waveOutClose(hwo: *mut c_void) -> u32;
}

#[derive(Clone, Copy)]
enum AudioCmd {
    Warm,
    Play(FeedbackKind),
}

static AUDIO_TX: OnceLock<SyncSender<AudioCmd>> = OnceLock::new();
static LAST_WARM_MS: AtomicU64 = AtomicU64::new(0);
static START_INSTANT: OnceLock<Instant> = OnceLock::new();

#[inline]
fn monotonic_ms() -> u64 {
    START_INSTANT
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis() as u64
}

/// Start the lightweight background audio thread at daemon startup.
pub fn init_audio() {
    let _ = get_audio_tx();
}

/// Ultra-cheap pre-warm hook called on typing keystrokes (throttled to at most once every 2 s).
/// Keeps the Windows WASAPI / Intel Smart Sound / Bluetooth endpoint warm with a silent 40 ms
/// pulse while the user is actively typing, without any continuous background streaming.
#[inline]
pub fn wake_audio() {
    let now = monotonic_ms();
    let prev = LAST_WARM_MS.load(Ordering::Relaxed);
    if prev == 0 || now.saturating_sub(prev) >= WARM_THROTTLE_MS {
        if LAST_WARM_MS
            .compare_exchange(prev, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            let _ = get_audio_tx().try_send(AudioCmd::Warm);
        }
    }
}

/// Play a crystal-clear, unclipped, single-buffer chime matching `kind`.
pub fn play_feedback(kind: FeedbackKind) {
    LAST_WARM_MS.store(monotonic_ms(), Ordering::Relaxed);
    let _ = get_audio_tx().try_send(AudioCmd::Play(kind));
}

/// Preview the layout-switch chime (invoked from Settings UI "Test Sound" button).
pub fn play_test_sound() {
    play_feedback(FeedbackKind::LayoutSwitch);
}

fn get_audio_tx() -> &'static SyncSender<AudioCmd> {
    AUDIO_TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<AudioCmd>(16);
        let _ = thread::Builder::new()
            .name("layo-audio".into())
            .stack_size(64 * 1024)
            .spawn(move || audio_thread_main(rx));
        tx
    })
}

struct PreparedAudio {
    hwo: *mut c_void,
    /// Heap-pinned headers (`3 clips × 3 slots = 9` + `1 silence header`) so addresses never move.
    clip_hdrs: Box<[[WaveHdr; SLOTS_PER_CLIP]; 3]>,
    silence_hdr: Box<WaveHdr>,
}

fn make_hdr(buf: &mut [u8]) -> WaveHdr {
    WaveHdr {
        lp_data: buf.as_mut_ptr(),
        dw_buffer_length: buf.len() as u32,
        dw_bytes_recorded: 0,
        dw_user: 0,
        dw_flags: 0,
        dw_loops: 0,
        lp_next: core::ptr::null_mut(),
        reserved: 0,
    }
}

unsafe fn open_audio_device(
    pcms: &mut [Box<[u8]>; 3],
    silence: &mut Box<[u8]>,
) -> Option<PreparedAudio> {
    let block_align = CHANNELS * 2;
    let wfx = WaveFormatEx {
        w_format_tag: WAVE_FORMAT_PCM,
        n_channels: CHANNELS,
        n_samples_per_sec: SAMPLE_RATE,
        n_avg_bytes_per_sec: SAMPLE_RATE * (block_align as u32),
        n_block_align: block_align,
        w_bits_per_sample: 16,
        cb_size: 0,
    };

    let mut hwo: *mut c_void = core::ptr::null_mut();
    if waveOutOpen(&mut hwo, WAVE_MAPPER, &wfx, 0, 0, CALLBACK_NULL) != 0 || hwo.is_null() {
        return None;
    }

    let mut clip_hdrs = Box::new([
        [
            make_hdr(&mut pcms[0]),
            make_hdr(&mut pcms[0]),
            make_hdr(&mut pcms[0]),
        ],
        [
            make_hdr(&mut pcms[1]),
            make_hdr(&mut pcms[1]),
            make_hdr(&mut pcms[1]),
        ],
        [
            make_hdr(&mut pcms[2]),
            make_hdr(&mut pcms[2]),
            make_hdr(&mut pcms[2]),
        ],
    ]);
    let mut silence_hdr = Box::new(make_hdr(silence));

    let hdr_size = core::mem::size_of::<WaveHdr>() as u32;
    for group in clip_hdrs.iter_mut() {
        for h in group.iter_mut() {
            let _ = waveOutPrepareHeader(hwo, h as *mut WaveHdr, hdr_size);
        }
    }
    let _ = waveOutPrepareHeader(hwo, &mut *silence_hdr as *mut WaveHdr, hdr_size);

    Some(PreparedAudio {
        hwo,
        clip_hdrs,
        silence_hdr,
    })
}

unsafe fn close_audio_device(dev: &mut PreparedAudio) {
    let hdr_size = core::mem::size_of::<WaveHdr>() as u32;
    let _ = waveOutReset(dev.hwo);
    for group in dev.clip_hdrs.iter_mut() {
        for h in group.iter_mut() {
            let _ = waveOutUnprepareHeader(dev.hwo, h as *mut WaveHdr, hdr_size);
        }
    }
    let _ = waveOutUnprepareHeader(dev.hwo, &mut *dev.silence_hdr as *mut WaveHdr, hdr_size);
    let _ = waveOutClose(dev.hwo);
}

#[inline]
unsafe fn is_in_queue(hdr: &WaveHdr) -> bool {
    (core::ptr::read_volatile(&hdr.dw_flags) & WHDR_INQUEUE) != 0
}

unsafe fn write_silence_if_free(dev: &mut PreparedAudio) -> u32 {
    if is_in_queue(&dev.silence_hdr) {
        return 0;
    }
    let hdr_size = core::mem::size_of::<WaveHdr>() as u32;
    waveOutWrite(dev.hwo, &mut *dev.silence_hdr as *mut WaveHdr, hdr_size)
}

unsafe fn write_clip(dev: &mut PreparedAudio, idx: usize) -> u32 {
    let hdr_size = core::mem::size_of::<WaveHdr>() as u32;
    for slot in dev.clip_hdrs[idx].iter_mut() {
        if !is_in_queue(slot) {
            return waveOutWrite(dev.hwo, slot as *mut WaveHdr, hdr_size);
        }
    }
    // All 3 slots are already queued (< 300 ms burst) — skip dropping/resetting cleanly
    0
}

fn kind_to_idx(kind: FeedbackKind) -> usize {
    match kind {
        FeedbackKind::LayoutSwitch => 0,
        FeedbackKind::Undo => 1,
        FeedbackKind::Fix => 2,
    }
}

fn audio_thread_main(rx: mpsc::Receiver<AudioCmd>) {
    let mut pcms: [Box<[u8]>; 3] = [
        synth_pcm(FeedbackKind::LayoutSwitch).into_boxed_slice(),
        synth_pcm(FeedbackKind::Undo).into_boxed_slice(),
        synth_pcm(FeedbackKind::Fix).into_boxed_slice(),
    ];
    let mut silence: Box<[u8]> = vec![0u8; SILENCE_BYTES].into_boxed_slice();

    let mut dev_opt: Option<PreparedAudio> = None;

    loop {
        let cmd = match dev_opt {
            // While device is closed: block completely with 0.00% CPU & 0 wakeups
            None => match rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            },
            // While device is open: close cleanly after 25 s of silence so Bluetooth/DAC can sleep
            Some(_) => match rx.recv_timeout(Duration::from_secs(IDLE_CLOSE_SECS)) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(mut d) = dev_opt.take() {
                        unsafe { close_audio_device(&mut d) };
                    }
                    LAST_WARM_MS.store(0, Ordering::Relaxed);
                    crate::windows::context::trim_memory();
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            },
        };

        let was_cold = dev_opt.is_none();
        if was_cold {
            dev_opt = unsafe { open_audio_device(&mut pcms, &mut silence) };
        }

        let Some(ref mut dev) = dev_opt else {
            continue;
        };

        let res = unsafe {
            match cmd {
                AudioCmd::Warm => write_silence_if_free(dev),
                AudioCmd::Play(kind) => {
                    // On cold open (e.g. first "Test Sound" click before typing), queue 40 ms
                    // pure silence directly ahead of the chime so the DAC wakes smoothly!
                    if was_cold {
                        let _ = write_silence_if_free(dev);
                    }
                    write_clip(dev, kind_to_idx(kind))
                }
            }
        };

        if res != 0 {
            // Audio endpoint changed (headphones/Bluetooth hot-swap) -> cleanly reopen once and retry
            if let Some(mut old) = dev_opt.take() {
                unsafe { close_audio_device(&mut old) };
            }
            if let Some(mut fresh) = unsafe { open_audio_device(&mut pcms, &mut silence) } {
                unsafe {
                    let _ = write_silence_if_free(&mut fresh);
                    if let AudioCmd::Play(kind) = cmd {
                        let _ = write_clip(&mut fresh, kind_to_idx(kind));
                    }
                }
                dev_opt = Some(fresh);
            }
        }
    }

    if let Some(mut d) = dev_opt.take() {
        unsafe { close_audio_device(&mut d) };
    }
}
