//! Measures the FX with a saw as the input (the test source, not a plugin control): the tract's
//! formants for each body, the resonance a note adds at its pitch, and the cost per second of audio.
//! `cargo run --release -p chimera-fx --example measure`
use std::time::Instant;

use chimera::anatomy::human::{BODY_CHILD, BODY_FEMALE, BODY_MALE, NEUTRAL};
use chimera::fx::tract_formants;
use chimera_fx::dsp::FxCore;

fn saw(hz: f64, fs: f64, n: usize) -> Vec<f32> {
    (0..n).map(|i| (2.0 * ((i as f64 * hz / fs) % 1.0) - 1.0) as f32 * 0.5).collect()
}

fn level(x: &[f32], fs: f64, hz: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * hz / fs;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        re += v as f64 * (w * i as f64).cos();
        im -= v as f64 * (w * i as f64).sin();
    }
    2.0 * (re * re + im * im).sqrt() / x.len() as f64
}

fn main() {
    let fs = 48000.0;
    for (name, body) in [("male", BODY_MALE), ("female", BODY_FEMALE), ("child", BODY_CHILD)] {
        let f = tract_formants(body, &NEUTRAL);
        let s: Vec<String> = f.iter().map(|x| format!("{:.0} Hz ({:+.1} dB, bw {:.0})", x.freq, x.db, x.bw)).collect();
        println!("{name} tract formants: {}", s.join(", "));
    }
    let input = saw(110.0, fs, fs as usize * 2);
    let mut plain = FxCore::new(fs);
    let mut out = input.clone();
    plain.process(&mut out);
    println!("\nsaw at 110 Hz through the tract (no note), level at its harmonics:");
    for hz in [110.0, 440.0, 990.0, 1100.0, 1760.0] {
        println!("  {hz:>6.0} Hz  {:.4}", level(&out[out.len() / 2..], fs, hz));
    }
    for note in [440.0, 880.0] {
        let mut f = FxCore::new(fs);
        f.note_on(note);
        let mut out = input.clone();
        f.process(&mut out);
        let with = level(&out[out.len() / 2..], fs, note);
        let mut p = FxCore::new(fs);
        let mut out2 = input.clone();
        p.process(&mut out2);
        let without = level(&out2[out2.len() / 2..], fs, note);
        println!("note at {note:.0} Hz: its harmonic {with:.4} with the note, {without:.4} without ({:+.1} dB)", 20.0 * (with / without.max(1e-9)).log10());
    }
    // cost: one second of the filter
    let mut f = FxCore::new(fs);
    f.note_on(440.0);
    let mut x = saw(110.0, fs, fs as usize);
    let t = Instant::now();
    f.process(&mut x);
    println!("\nfilter cost: {:.2}% of one core in real time", 100.0 * t.elapsed().as_secs_f64());
}
