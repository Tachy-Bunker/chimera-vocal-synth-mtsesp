//! The FX's DSP, with no plugin types: the input through the vocal tract's resonances, and one
//! resonance that a note sets (its centre is the note's frequency, retuned by MTS-ESP upstream).
//! Monophonic. Nothing here allocates.

use chimera::fx::{Formant, Resonator, TractFilter};
use chimera::math::{exp, log2, pow};

/// The render step (samples): the note's centre and level move once per step.
pub const STEP: usize = 64;

pub struct FxCore {
    fs: f64,
    tract: TractFilter,
    note: Resonator,
    /// the note's centre (Hz), gliding toward `target` in log frequency
    hz: f64,
    target: f64,
    /// the note's share of the sound, 0 (none) to 1 (all of it through the note's resonance)
    level: f64,
    /// 1 while a note is held
    gate: f64,
    /// centre ÷ bandwidth
    q: f64,
    glide: f64,
    fade: f64,
    started: bool,
}

impl FxCore {
    pub fn new(fs: f64) -> FxCore {
        let mut c = FxCore {
            fs,
            tract: TractFilter::new(fs),
            note: Resonator::default(),
            hz: 440.0,
            target: 440.0,
            level: 0.0,
            gate: 0.0,
            q: 10.0,
            glide: 0.0,
            fade: 0.0,
            started: false,
        };
        c.set_glide(0.05);
        c.set_fade(0.01);
        c
    }

    /// The tract's resonances (from `chimera::fx::tract_formants`).
    pub fn set_formants(&mut self, formants: &[Formant]) {
        self.tract.set_formants(formants);
    }

    /// The note's resonance: centre ÷ bandwidth (higher is narrower).
    pub fn set_q(&mut self, q: f64) {
        self.q = q.max(0.5);
    }

    /// How long a glide to a new pitch takes (seconds).
    pub fn set_glide(&mut self, seconds: f64) {
        self.glide = 1.0 - exp(-(STEP as f64) / (self.fs * seconds.max(1e-4)));
    }

    /// How long the note's resonance takes to come in and out (seconds).
    pub fn set_fade(&mut self, seconds: f64) {
        self.fade = 1.0 - exp(-(STEP as f64) / (self.fs * seconds.max(1e-4)));
    }

    /// A note at `hz` (after retuning). The first note jumps to its pitch; later ones glide.
    pub fn note_on(&mut self, hz: f64) {
        self.target = hz.max(20.0);
        if !self.started {
            self.hz = self.target;
            self.started = true;
        }
        self.gate = 1.0;
    }

    /// The sounding note's pitch changed (a retune): glides, the gate stays as it is.
    pub fn set_pitch(&mut self, hz: f64) {
        self.target = hz.max(20.0);
    }

    /// The last note let go: the resonance fades, and the next note starts from where it stopped.
    pub fn note_off(&mut self) {
        self.gate = 0.0;
    }

    /// Filter `samples` in place, a step at a time.
    pub fn process(&mut self, samples: &mut [f32]) {
        for block in samples.chunks_mut(STEP) {
            // the centre glides in log frequency; the level fades toward the gate
            let (lh, lt) = (log2(self.hz), log2(self.target));
            self.hz = pow(2.0, lh + (lt - lh) * self.glide);
            self.level += (self.gate - self.level) * self.fade;
            self.note.set(self.fs, self.hz, self.hz / self.q);
            for x in block.iter_mut() {
                let t = self.tract.tick(*x as f64);
                let r = self.note.tick(t);
                // the tract, plus the note's resonance at its centre (unity gain there: a +6 dB peak)
                *x = (t + self.level * r) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sawtooth at `hz`: many harmonics, the test source.
    fn saw(hz: f64, fs: f64, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * ((i as f64 * hz / fs) % 1.0) - 1.0) as f32 * 0.5).collect()
    }

    /// Amplitude of a steady component at `hz` in `x`, by Goertzel over the whole signal.
    fn at(x: &[f32], fs: f64, hz: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * hz / fs;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            re += v as f64 * (w * i as f64).cos();
            im -= v as f64 * (w * i as f64).sin();
        }
        2.0 * (re * re + im * im).sqrt() / x.len() as f64
    }

    #[test]
    fn a_note_adds_a_resonance_at_its_pitch() {
        let fs = 48000.0;
        let n = fs as usize;
        // 990 Hz is the saw's ninth harmonic (110 Hz × 9): there is something there to lift
        let input = saw(110.0, fs, n);
        let mut plain = FxCore::new(fs);
        let mut out = input.clone();
        plain.process(&mut out);
        let before = at(&out[n / 2..], fs, 990.0);

        let mut noted = FxCore::new(fs);
        noted.note_on(990.0);
        let mut out = input.clone();
        noted.process(&mut out);
        let after = at(&out[n / 2..], fs, 990.0);
        // a pure tone at the centre gets +6 dB; a saw's neighbouring harmonics take some of it (+3.6 dB here)
        assert!(after > 1.3 * before, "a note at 990 Hz should lift 990 Hz: {before:.4} → {after:.4}");
    }

    #[test]
    fn without_a_note_the_tract_passes_a_steady_sound_through() {
        let fs = 48000.0;
        let mut f = FxCore::new(fs);
        let mut x: Vec<f32> = (0..fs as usize).map(|i| (2.0 * std::f64::consts::PI * 300.0 * i as f64 / fs).sin() as f32).collect();
        f.process(&mut x);
        assert!(x.iter().all(|v| v.is_finite()));
        assert!(at(&x[x.len() / 2..], fs, 300.0) > 0.5, "a 300 Hz tone is passed");
    }
}
