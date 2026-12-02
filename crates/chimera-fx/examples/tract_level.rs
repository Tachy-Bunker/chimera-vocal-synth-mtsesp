//! The level of the FX with the tract's formants set (what the plugin does), for a saw input.
//! `cargo run --release -p chimera-fx --example tract_level`
use chimera::anatomy::human::{BODY_MALE, NEUTRAL};
use chimera::fx::tract_formants;
use chimera_fx::dsp::FxCore;

fn main() {
    let fs = 48000.0;
    let n = fs as usize;
    let input: Vec<f32> = (0..n).map(|i| (2.0 * ((i as f64 * 110.0 / fs) % 1.0) - 1.0) as f32 * 0.5).collect();
    let rms = |x: &[f32]| (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
    println!("input rms {:.4}", rms(&input));
    let mut plain = FxCore::new(fs);
    let mut x = input.clone();
    plain.process(&mut x);
    println!("no formants set: rms {:.6}", rms(&x));
    let mut tract = FxCore::new(fs);
    tract.set_formants(&tract_formants(BODY_MALE, &NEUTRAL));
    let mut x = input.clone();
    tract.process(&mut x);
    println!("male formants set: rms {:.6}, peak {:.6}", rms(&x), x.iter().fold(0.0f32, |p, v| p.max(v.abs())));
}
