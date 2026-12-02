//! Does the airway run at 1x oversampling at 48 kHz? Renders the same sung phrase with the voice at
//! oversampling 2 and 1, reports whether the output stays finite, and compares the harmonic spectrum
//! of the two: `cargo run --release -p chimera --example os_compare`.
use chimera::anatomy::human::BODY_MALE;
use chimera::control::score::Gesture;
use chimera::voice::human_voice::{HumanVoice, SourcePatch};
use std::f64::consts::PI;

fn phrase() -> Vec<Gesture> {
    let root = env!("CARGO_MANIFEST_DIR");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{root}/tests/golden/voice.json")).unwrap()).unwrap();
    let s = v.as_array().unwrap().iter().find(|s| s["name"] == "speech-male").unwrap();
    serde_json::from_value(s["ops"][0]["gestures"].clone()).unwrap()
}

fn render(fs: f64, os: usize, secs: f64, f0: f64) -> Vec<f32> {
    let mut voice = HumanVoice::new(fs, BODY_MALE, os);
    voice.set_source(&SourcePatch::f0(f0));
    let mut g = phrase();
    for x in g.iter_mut() {
        x.t0 += 0.03;
        x.t1 += 0.03;
    }
    voice.schedule(&g);
    voice.set_gate(1.0);
    let n = (fs * secs) as usize;
    let mut out = vec![0.0f32; n];
    for block in out.chunks_mut(128) {
        voice.render(block);
    }
    out
}

/// Amplitude of the harmonic at `hz`, by a Goertzel filter over the last `tail` samples.
fn harmonic(x: &[f32], fs: f64, hz: f64) -> f64 {
    let w = 2.0 * PI * hz / fs;
    let (c, s) = (w.cos(), w.sin());
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        let a = w * i as f64;
        re += v as f64 * a.cos();
        im -= v as f64 * a.sin();
    }
    let _ = (c, s);
    2.0 * (re * re + im * im).sqrt() / x.len() as f64
}

fn main() {
    let (fs, secs, f0) = (48000.0, 2.5, 110.0);
    let a = render(fs, 2, secs, f0);
    let b = render(fs, 1, secs, f0);
    let finite = |x: &[f32]| x.iter().all(|v| v.is_finite());
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |p, v| p.max(v.abs()));
    let rms = |x: &[f32]| (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
    println!("48 kHz, {secs} s, f0 {f0} Hz");
    println!("  os=2: finite {}, peak {:.3}, rms {:.4}", finite(&a), peak(&a), rms(&a));
    println!("  os=1: finite {}, peak {:.3}, rms {:.4}", finite(&b), peak(&b), rms(&b));
    // the last 1 s, where the vowel sustains: harmonics of f0, in dB relative to the fundamental
    let (ta, tb) = (&a[a.len() - 48000..], &b[b.len() - 48000..]);
    println!("  harmonic   os=2 dB   os=1 dB   diff dB");
    let mut worst: f64 = 0.0;
    for k in 1..=20 {
        let hz = f0 * k as f64;
        let (ha, hb) = (harmonic(ta, fs, hz).max(1e-9), harmonic(tb, fs, hz).max(1e-9));
        let (da, db) = (20.0 * ha.log10(), 20.0 * hb.log10());
        worst = worst.max((da - db).abs());
        println!("  {:>4} Hz  {:8.1}  {:8.1}  {:+8.1}", hz, da, db, db - da);
    }
    println!("  worst harmonic difference {worst:.1} dB");
}
