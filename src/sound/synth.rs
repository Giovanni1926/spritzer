//! Sintesi dei suoni morbidi: WAV PCM 16 bit mono 44,1 kHz generati in memoria.

use std::f32::consts::TAU;

pub const RATE: u32 = 44_100;
const PEAK: f32 = 0.45; // volume moderato, lontano dal clipping
const FADE_IN: f32 = 0.006;
const FADE_OUT: f32 = 0.040;

/// Sinusoide con decadimento esponenziale (`tau` s) a partire da `start`.
fn partial(t: f32, start: f32, freq: f32, amp: f32, tau: f32) -> f32 {
    let x = t - start;
    if x < 0.0 {
        return 0.0;
    }
    // attacco di 3 ms per non avere click sulle note ritardate
    let atk = (x / 0.003).min(1.0);
    amp * atk * (-x / tau).exp() * (TAU * freq * x).sin()
}

/// Seno con glissando esponenziale da `f0` a `f1` (costante di tempo `k`), fase integrata.
fn glide(t: f32, f0: f32, f1: f32, k: f32, amp: f32, tau: f32) -> f32 {
    let phase = f1 * t - (f1 - f0) * k * (1.0 - (-t / k).exp());
    amp * (-t / tau).exp() * (TAU * phase).sin()
}

pub fn drop() -> Vec<u8> {
    wav(0.5, |t| glide(t, 520.0, 1250.0, 0.045, 1.0, 0.07) + glide(t, 1040.0, 2500.0, 0.045, 0.12, 0.04))
}

pub fn bell() -> Vec<u8> {
    wav(2.0, |t| {
        const P: [(f32, f32, f32); 4] = [(1.0, 1.0, 0.6), (2.76, 0.35, 0.35), (5.4, 0.15, 0.18), (8.93, 0.06, 0.1)];
        P.iter().map(|&(r, a, tau)| partial(t, 0.0, 988.0 * r, a, tau)).sum()
    })
}

pub fn bowl() -> Vec<u8> {
    wav(2.4, |t| {
        // coppie leggermente scordate: battimenti lenti (~1,5 e ~2,5 Hz)
        let f = 261.6;
        partial(t, 0.0, f, 0.7, 0.8)
            + partial(t, 0.0, f + 1.5, 0.7, 0.8)
            + partial(t, 0.0, f * 2.71, 0.3, 0.5)
            + partial(t, 0.0, f * 2.71 + 2.5, 0.3, 0.5)
            + partial(t, 0.0, f * 5.15, 0.08, 0.25)
    })
}

pub fn bubble() -> Vec<u8> {
    wav(0.45, |t| {
        glide(t, 330.0, 900.0, 0.05, 1.0, 0.09) + if t >= 0.11 { 0.5 * glide(t - 0.11, 500.0, 1300.0, 0.03, 1.0, 0.05) } else { 0.0 }
    })
}

pub fn marimba() -> Vec<u8> {
    wav(1.3, |t| {
        let note = |s: f32, f: f32| partial(t, s, f, 1.0, 0.28) + partial(t, s, f * 3.99, 0.25, 0.07) + partial(t, s, f * 9.2, 0.05, 0.03);
        note(0.0, 659.3) + 0.9 * note(0.2, 880.0)
    })
}

pub fn chime() -> Vec<u8> {
    wav(1.8, |t| {
        let note = |s: f32, f: f32| partial(t, s, f, 1.0, 0.45) + partial(t, s, f * 2.0, 0.15, 0.25) + partial(t, s, f * 3.0, 0.05, 0.15);
        note(0.0, 784.0) + 0.85 * note(0.28, 1046.5)
    })
}

/// Campiona `f` per `secs` secondi, normalizza al picco, applica fade e impacchetta in un WAV.
fn wav(secs: f32, f: impl Fn(f32) -> f32) -> Vec<u8> {
    let n = (secs * RATE as f32) as usize;
    let mut s: Vec<f32> = (0..n).map(|i| f(i as f32 / RATE as f32)).collect();
    let max = s.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
    let g = PEAK / max;
    let (fi, fo) = ((FADE_IN * RATE as f32) as usize, (FADE_OUT * RATE as f32) as usize);
    for (i, v) in s.iter_mut().enumerate() {
        let mut e = 1.0;
        if i < fi {
            e = i as f32 / fi as f32;
        }
        if i + fo > n {
            e *= (n - i) as f32 / fo as f32;
        }
        *v *= g * e;
    }
    let data_len = (n * 2) as u32;
    let mut out = Vec::with_capacity(44 + n * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for v in s {
        out.extend_from_slice(&((v * 32767.0).round().clamp(-32767.0, 32767.0) as i16).to_le_bytes());
    }
    out
}
