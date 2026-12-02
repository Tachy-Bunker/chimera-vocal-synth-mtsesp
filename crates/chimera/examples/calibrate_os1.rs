//! Fits the 1× airway at a simulation rate to the 2× reference: a grid search over the tubes' length
//! scale (`AirwayTuning::length`), minimising the mean absolute difference of the first 20 harmonics,
//! in dB, over the sustained part of a phrase. `cargo run --release -p chimera --example calibrate_os1 -- 48000`
use chimera::anatomy::human::BODY_MALE;
use chimera::control::score::Gesture;
use chimera::voice::human_airway::AirwayTuning;
use chimera::voice::human_voice::{HumanVoice, SourcePatch};
use std::f64::consts::PI;

const SECS: f64 = 2.5;
const F0: f64 = 110.0;

fn phrase() -> Vec<Gesture> {
    let root = env!("CARGO_MANIFEST_DIR");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{root}/tests/golden/voice.json")).unwrap()).unwrap();
    let s = v.as_array().unwrap().iter().find(|s| s["name"] == "speech-male").unwrap();
    serde_json::from_value(s["ops"][0]["gestures"].clone()).unwrap()
}

fn render(mut voice: HumanVoice, fs: f64) -> Vec<f32> {
    voice.set_source(&SourcePatch::f0(F0));
    let mut g = phrase();
    for x in g.iter_mut() {
        x.t0 += 0.03;
        x.t1 += 0.03;
    }
    voice.schedule(&g);
    voice.set_gate(1.0);
    let n = (fs * SECS) as usize;
    let mut out = vec![0.0f32; n];
    for block in out.chunks_mut(128) {
        voice.render(block);
    }
    out
}

fn harmonic(x: &[f32], fs: f64, hz: f64) -> f64 {
    let w = 2.0 * PI * hz / fs;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        let a = w * i as f64;
        re += v as f64 * a.cos();
        im -= v as f64 * a.sin();
    }
    2.0 * (re * re + im * im).sqrt() / x.len() as f64
}

/// Harmonic levels (dB) of the last second, for harmonics 1..=20.
fn levels(x: &[f32], fs: f64) -> Vec<f64> {
    let tail = &x[x.len() - fs as usize..];
    (1..=20).map(|k| 20.0 * harmonic(tail, fs, F0 * k as f64).max(1e-9).log10()).collect()
}

fn main() {
    let fs: f64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(48000.0);
    let reference = levels(&render(HumanVoice::new(fs, BODY_MALE, 2), fs), fs);
    let error = |cand: &[f64]| cand.iter().zip(&reference).map(|(c, r)| (c - r).abs()).sum::<f64>() / cand.len() as f64;
    println!("uncalibrated os=1 against os=2 at {fs} Hz, {SECS} s, f0 {F0} Hz (dB per harmonic, first 20)");
    let cand = levels(&render(HumanVoice::new(fs, BODY_MALE, 1), fs), fs);
    let diff: Vec<f64> = cand.iter().zip(&reference).map(|(c, r)| c - r).collect();
    let raw = error(&cand);
    let mean = diff.iter().sum::<f64>() / diff.len() as f64;
    // a level offset and a tilt (dB per octave of harmonic number) fitted by least squares
    let n = diff.len() as f64;
    let xs: Vec<f64> = (1..=20).map(|k| (k as f64).log2()).collect();
    let mx = xs.iter().sum::<f64>() / n;
    let slope = xs.iter().zip(&diff).map(|(x, d)| (x - mx) * (d - mean)).sum::<f64>() / xs.iter().map(|x| (x - mx).powi(2)).sum::<f64>();
    let after_gain: f64 = diff.iter().map(|d| (d - mean).abs()).sum::<f64>() / n;
    let after_tilt: f64 = diff.iter().zip(&xs).map(|(d, x)| (d - mean - slope * (x - mx)).abs()).sum::<f64>() / n;
    for (k, d) in diff.iter().enumerate() {
        println!("  {:>4} Hz  {:+7.2}", F0 * (k + 1) as f64, d);
    }
    println!("mean |dB| error: raw {raw:.2}");
    println!("mean offset {mean:+.2} dB; after the offset {after_gain:.2}; after offset and tilt ({slope:+.2} dB/octave) {after_tilt:.2}");
}
