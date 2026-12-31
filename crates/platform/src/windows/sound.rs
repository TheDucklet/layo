//! Ultra-lightweight in-RAM PCM WAV playback on Windows via `winmm.dll!PlaySoundW`.
//! Zero external `.wav` files, zero disk I/O, ~12 KB total memory, non-blocking playback.

use crate::wav::synth_wav;
use core::ffi::c_void;
use layo_core::engine::FeedbackKind;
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

/// Play a short, pleasant, non-blocking chime matching `kind`.
pub fn play_feedback(kind: FeedbackKind) {
    let wav: &[u8] = match kind {
        FeedbackKind::LayoutSwitch => WAV_SWITCH.get_or_init(|| synth_wav(FeedbackKind::LayoutSwitch)),
        FeedbackKind::Undo => WAV_UNDO.get_or_init(|| synth_wav(FeedbackKind::Undo)),
        FeedbackKind::Fix => WAV_FIX.get_or_init(|| synth_wav(FeedbackKind::Fix)),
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
