//! Ultra-lightweight in-RAM PCM WAV sound synthesizer for Layo.
//! Zero external `.wav` files, zero disk I/O, ~12 KB total memory, non-blocking playback
//! via `winmm.dll!PlaySoundW(SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_NOWAIT)`.

use core::ffi::c_void;
use layo_core::engine::FeedbackKind;
use std::f32::consts::TAU;
use std::sync::OnceLock;

const SND_ASYNC: u32 = 0x0001;
const SND_NODEFAULT: u32 = 0x0002;
const SND_MEMORY: u32 = 0x0004;
const SND_NOWAIT: u32 = 0x2000;

#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(psz_sound: *const u16, hmod: *mut c_void, fdw_sound: u32) -> i32;
}

static WAV_SWITCH: OnceLock<Vec<u8>> = OnceLock::new();
static WAV_UNDO: OnceLock<Vec<u8>> = OnceLock::new();
static WAV_FIX: OnceLock<Vec<u8>> = OnceLock::new();

/// Play a short, pleasant, non-blocking sound matching `kind`.
pub fn play_feedback(kind: FeedbackKind) {
    let wav: &[u8] = match kind {
        FeedbackKind::LayoutSwitch => WAV_SWITCH.get_or_init(synth_switch_wav),
        FeedbackKind::Undo => WAV_UNDO.get_or_init(synth_undo_wav),
        FeedbackKind::Fix => WAV_FIX.get_or_init(synth_fix_wav),
    };
    unsafe {
        PlaySoundW(
            wav.as_ptr() as *const u16,
            core::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_NOWAIT,
        );
    }
}

/// Preview the layout-switch chime (invoked from Settings UI "Test Sound" button).
pub fn play_test_sound() {
    play_feedback(FeedbackKind::LayoutSwitch);
}

/// Soft, crisp 46 ms rising harmonic drop (E5 -> B5) for layout switch.
fn synth_switch_wav() -> Vec<u8> {
    build_two_tone_wav(659.25, 987.77, 46, 0.25, 13.0)
}

/// Soft 46 ms descending tone (G5 -> C5) for Undo (`Ctrl+Z`).
fn synth_undo_wav() -> Vec<u8> {
    build_two_tone_wav(783.99, 523.25, 46, 0.23, 14.0)
}

/// Subtle 30 ms glassy micro-tick (A5) for snippets / auto-cap / typos / CapsLock.
fn synth_fix_wav() -> Vec<u8> {
    build_two_tone_wav(880.0, 1046.5, 30, 0.17, 9.0)
}

fn build_two_tone_wav(
    f_start: f32,
    f_end: f32,
    duration_ms: u32,
    gain: f32,
    decay_ms: f32,
) -> Vec<u8> {
    const SAMPLE_RATE: u32 = 44_100;
    let total_samples = ((SAMPLE_RATE * duration_ms) / 1000) as usize;
    let data_bytes = (total_samples * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    // Standard 44-byte RIFF PCM WAV header (16-bit mono, 44.1 kHz)
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // 1 channel (mono)
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    let attack_s = 0.0028f32; // 2.8 ms silky attack (zero click!)
    let release_s = 0.006f32; // 6 ms clean tail-off
    let total_s = duration_ms as f32 / 1000.0;
    let decay_s = decay_ms / 1000.0;
    let mut phase1 = 0.0f32;
    let mut phase2 = 0.0f32;

    for i in 0..total_samples {
        let t = i as f32 / SAMPLE_RATE as f32;
        let progress = (t / total_s).clamp(0.0, 1.0);
        // Smooth S-curve pitch glide
        let glide = progress * progress * (3.0 - 2.0 * progress);
        let freq = f_start + (f_end - f_start) * glide;

        phase1 += TAU * freq / SAMPLE_RATE as f32;
        phase2 += TAU * (freq * 2.0) / SAMPLE_RATE as f32;

        let attack = if t < attack_s {
            0.5 - 0.5 * (core::f32::consts::PI * (t / attack_s)).cos()
        } else {
            1.0
        };
        let tail = if t > total_s - release_s {
            let rem = ((total_s - t) / release_s).clamp(0.0, 1.0);
            rem * rem
        } else {
            1.0
        };
        let env = attack * tail * (-t / decay_s).exp();

        let sample_f = (phase1.sin() * 0.84 + phase2.sin() * 0.16) * env * gain;
        let sample_i16 = (sample_f.clamp(-1.0, 1.0) * 32_767.0) as i16;
        wav.extend_from_slice(&sample_i16.to_le_bytes());
    }

    wav
}
