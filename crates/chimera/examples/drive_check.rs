//! The FX's driven airway: a saw at 110 Hz drives the male airway through the glottis (the oscillator
//! off), over a grid of input gains and open glottal areas. Reports whether the output stays finite,
//! and its level. `cargo run --release -p chimera --example drive_check`
use chimera::anatomy::human::BODY_MALE;
use chimera::voice::human_voice::HumanVoice;

fn main() {
    let fs = 48000.0;
    let n = (fs * 1.0) as usize;
    let input: Vec<f32> = (0..n).map(|i| (2.0 * ((i as f64 * 110.0 / fs) % 1.0) - 1.0) as f32).collect();
    println!("input: a saw at 110 Hz, amplitude 1, 1 s, male airway at 2x");
    for &gain in &[1e2, 1e3, 1e4] {
        for &area in &[0.05, 0.1, 0.2] {
            let mut v = HumanVoice::new(fs, BODY_MALE, 2);
            v.ext_gain = gain;
            v.fx_area = area;
            let mut out = vec![0.0f32; n];
            for (i, block) in out.chunks_mut(128).enumerate() {
                let s = i * 128;
                v.render_driven(&input[s..s + block.len()], block);
            }
            let finite = out.iter().all(|x| x.is_finite());
            let tail = &out[n / 2..];
            let rms = (tail.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / tail.len() as f64).sqrt();
            let peak = tail.iter().fold(0.0f32, |p, x| if x.is_finite() { p.max(x.abs()) } else { p });
            println!("gain {gain:>7.0}  area {area:.2}  finite {finite:<5}  rms {rms:.5}  peak {peak:.4}");
        }
    }
}
