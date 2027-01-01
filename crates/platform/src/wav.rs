//! Shared zero-dependency 44.1 kHz 16-bit PCM micro-chime synthesizer (~4 KB per chime).
//! - Windows uses raw PCM (`synth_pcm`) directly with persistent low-latency `waveOutOpen` (< 5 ms!)
//! - macOS (`AudioToolbox`) & Linux (`pw-play`/`paplay`/`aplay`) use standard WAV (`synth_wav`).

use layo_core::engine::FeedbackKind;
use std::f32::consts::TAU;

pub const SAMPLE_RATE: u32 = 44_100;

/// Synthesize raw 44.1 kHz 16-bit mono signed PCM bytes (no header) for `kind`.
pub fn synth_pcm(kind: FeedbackKind) -> Vec<u8> {
    match kind {
        // Crisp 44 ms rising soft water-drop harmonic (E5 -> B5) for layout switch
        FeedbackKind::LayoutSwitch => build_two_tone_pcm(659.25, 987.77, 44, 0.28, 12.0),
        // Soft 44 ms descending tone (G5 -> C5) for Undo (`Ctrl+Z` / `Cmd+Z`)
        FeedbackKind::Undo => build_two_tone_pcm(783.99, 523.25, 44, 0.25, 13.0),
        // Subtle 28 ms crisp wooden/glass micro-tick (A5 -> C6) for snippets / auto-cap / auto-ё / typos
        FeedbackKind::Fix => build_two_tone_pcm(880.0, 1046.5, 28, 0.20, 8.5),
    }
}

/// Synthesize a complete 44-byte RIFF PCM WAV buffer for `kind`.
pub fn synth_wav(kind: FeedbackKind) -> Vec<u8> {
    let pcm = synth_pcm(kind);
    let data_bytes = pcm.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    wav.extend_from_slice(&pcm);
    wav
}

fn build_two_tone_pcm(
    f_start: f32,
    f_end: f32,
    duration_ms: u32,
    gain: f32,
    decay_ms: f32,
) -> Vec<u8> {
    let total_samples = ((SAMPLE_RATE * duration_ms) / 1000) as usize;
    let mut pcm = Vec::with_capacity(total_samples * 2);

    let attack_s = 0.0022f32; // 2.2 ms instant click-free attack
    let release_s = 0.005f32;
    let total_s = duration_ms as f32 / 1000.0;
    let decay_s = decay_ms / 1000.0;
    let mut phase1 = 0.0f32;
    let mut phase2 = 0.0f32;

    for i in 0..total_samples {
        let t = i as f32 / SAMPLE_RATE as f32;
        let progress = (t / total_s).clamp(0.0, 1.0);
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
        pcm.extend_from_slice(&sample_i16.to_le_bytes());
    }

    pcm
}
