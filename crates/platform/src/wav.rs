//! Shared zero-dependency 48 kHz 16-bit stereo PCM micro-chime synthesizer.
//! - Native 48 kHz stereo matches Windows WASAPI, macOS CoreAudio, and Linux PipeWire directly
//!   (zero OS sample-rate conversion or mono upmix artifacts).
//! - Soft, warm two-note marimba/glass chimes with raised-cosine click-free envelopes and a
//!   35 ms pure-silence tail so audio endpoints drain smoothly without pops or cutoffs.

use layo_core::engine::FeedbackKind;
use std::f32::consts::{PI, TAU};

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;

/// Synthesize raw 48 kHz 16-bit stereo signed PCM bytes (no WAV header) for `kind`.
pub fn synth_pcm(kind: FeedbackKind) -> Vec<u8> {
    let mono = match kind {
        // Warm, crisp rising two-note chime (D5 -> A5, 105 ms + 35 ms clean silence tail)
        FeedbackKind::LayoutSwitch => build_two_note_mono(587.33, 880.00, 105, 35, 0.18),
        // Gentle descending two-note chime (A5 -> D5, 105 ms + 35 ms clean silence tail)
        FeedbackKind::Undo => build_two_note_mono(880.00, 587.33, 105, 35, 0.16),
        // Subtle single soft tactile tap (G5, 65 ms + 35 ms clean silence tail)
        FeedbackKind::Fix => build_single_tap_mono(783.99, 65, 35, 0.14),
    };

    // Interleave centered stereo (L, R) 16-bit little-endian PCM
    let mut pcm = Vec::with_capacity(mono.len() * 4);
    for s in mono {
        let b = s.to_le_bytes();
        pcm.extend_from_slice(&b);
        pcm.extend_from_slice(&b);
    }
    pcm
}

/// Synthesize a complete 44-byte RIFF PCM WAV buffer (48 kHz stereo 16-bit) for `kind`.
pub fn synth_wav(kind: FeedbackKind) -> Vec<u8> {
    let pcm = synth_pcm(kind);
    let data_bytes = pcm.len() as u32;
    let byte_rate = SAMPLE_RATE * (CHANNELS as u32) * 2;
    let block_align = CHANNELS * 2;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&CHANNELS.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    wav.extend_from_slice(&pcm);
    wav
}

fn note_env(t: f32, dur_s: f32, attack_s: f32, decay_s: f32, release_s: f32) -> f32 {
    if t < 0.0 || t >= dur_s {
        return 0.0;
    }
    let attack = if t < attack_s {
        0.5 - 0.5 * (PI * (t / attack_s)).cos()
    } else {
        1.0
    };
    let release = if t > dur_s - release_s {
        let u = ((t - (dur_s - release_s)) / release_s).clamp(0.0, 1.0);
        0.5 + 0.5 * (PI * u).cos()
    } else {
        1.0
    };
    attack * release * (-t / decay_s).exp()
}

fn build_two_note_mono(
    f1: f32,
    f2: f32,
    active_ms: u32,
    tail_silence_ms: u32,
    gain: f32,
) -> Vec<i16> {
    let active_samples = ((SAMPLE_RATE * active_ms) / 1000) as usize;
    let tail_samples = ((SAMPLE_RATE * tail_silence_ms) / 1000) as usize;
    let mut out = Vec::with_capacity(active_samples + tail_samples);

    let n1_dur = 0.048f32;
    let n2_start = 0.028f32;
    let n2_dur = (active_ms as f32 / 1000.0) - n2_start;

    for i in 0..active_samples {
        let t = i as f32 / SAMPLE_RATE as f32;

        // Note 1: soft warm fundamental + subtle 2nd harmonic
        let e1 = note_env(t, n1_dur, 0.004, 0.020, 0.012);
        let s1 = ((TAU * f1 * t).sin() * 0.88 + (TAU * f1 * 2.0 * t).sin() * 0.12) * e1 * 0.72;

        // Note 2: crisp warm reply note overlapping smoothly at 28 ms
        let t2 = t - n2_start;
        let e2 = note_env(t2, n2_dur, 0.004, 0.028, 0.016);
        let s2 = ((TAU * f2 * t2).sin() * 0.90 + (TAU * f2 * 2.0 * t2).sin() * 0.10) * e2;

        let sample = ((s1 + s2) * gain).clamp(-0.98, 0.98);
        out.push((sample * 32_767.0) as i16);
    }

    out.resize(active_samples + tail_samples, 0);
    out
}

fn build_single_tap_mono(freq: f32, active_ms: u32, tail_silence_ms: u32, gain: f32) -> Vec<i16> {
    let active_samples = ((SAMPLE_RATE * active_ms) / 1000) as usize;
    let tail_samples = ((SAMPLE_RATE * tail_silence_ms) / 1000) as usize;
    let mut out = Vec::with_capacity(active_samples + tail_samples);
    let dur_s = active_ms as f32 / 1000.0;

    for i in 0..active_samples {
        let t = i as f32 / SAMPLE_RATE as f32;
        let env = note_env(t, dur_s, 0.0035, 0.017, 0.014);
        let sig = (TAU * freq * t).sin() * 0.90 + (TAU * freq * 2.0 * t).sin() * 0.10;
        let sample = (sig * env * gain).clamp(-0.98, 0.98);
        out.push((sample * 32_767.0) as i16);
    }

    out.resize(active_samples + tail_samples, 0);
    out
}
