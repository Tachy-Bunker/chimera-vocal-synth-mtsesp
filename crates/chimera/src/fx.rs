//! The vocal tract as a filter, for the FX plugin (crates/chimera-fx). No source: the input is the
//! excitation. The tract's resonances come from the airway's linear model (the same one the web
//! page draws), and each is a two-pole resonator. Design happens off the audio thread; `process`
//! doesn't allocate.

use crate::airway::frequency::{find_peaks, transfer_function};
use crate::anatomy::human::{HumanArtic, HumanBody};
use crate::math::{PI, cos, exp, log2, pow, sin, sqrt};
use crate::voice::human_airway::HumanAirway;

/// Most resonances a tract filter keeps (the first ones: the lowest formants matter most).
pub const MAX_FORMANTS: usize = 6;

/// One resonance: centre (Hz), −3 dB bandwidth (Hz), level (dB, relative to the strongest).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Formant {
    pub freq: f64,
    pub bw: f64,
    pub db: f64,
}

/// The tract's resonances at a posture, from the linear model: a volume-velocity source at the
/// pharynx, the glottis cut (an ideal flow source decouples the subglottal system), radiation at the
/// lips. Returns up to [`MAX_FORMANTS`] of them, lowest first, with levels relative to the strongest.
pub fn tract_formants(body: HumanBody, artic: &HumanArtic) -> Vec<Formant> {
    // 96 kHz: the simulation rate the model is exact at (above 60 kHz, as the airway needs)
    let mut air = HumanAirway::new(96000.0, body);
    air.apply(artic, 0.0);
    let el = air.net.linear_elements();
    let freqs: Vec<f64> = (0..720).map(|i| 60.0 * pow(8000.0 / 60.0, i as f64 / 719.0)).collect();
    let h = transfer_function(&el, air.pharynx.first_node(), &freqs, &[air.glottis_port]);
    let peaks = find_peaks(&freqs, &h.mag, 150.0);
    let top = peaks.iter().map(|p| p.db).fold(f64::NEG_INFINITY, f64::max);
    peaks.iter().take(MAX_FORMANTS).map(|p| Formant { freq: p.freq, bw: p.bw, db: p.db - top }).collect()
}

/// A two-pole resonator: `y = a·x + b·y₁ + c·y₂`, with `a` set so its gain at the centre is 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Resonator {
    b: f64,
    c: f64,
    a: f64,
    y1: f64,
    y2: f64,
}

impl Resonator {
    /// A resonator at `freq` (Hz) with −3 dB bandwidth `bw` (Hz), at sample rate `fs`.
    pub fn new(fs: f64, freq: f64, bw: f64) -> Resonator {
        let mut r = Resonator::default();
        r.set(fs, freq, bw);
        r
    }

    /// Move the centre and bandwidth. The state carries over, so a glide is continuous.
    pub fn set(&mut self, fs: f64, freq: f64, bw: f64) {
        let radius = exp(-PI * bw / fs);
        let theta = 2.0 * PI * freq / fs;
        self.b = 2.0 * radius * cos(theta);
        self.c = -radius * radius;
        // |1 − b·e^{−jθ} − c·e^{−2jθ}| at the centre: the gain of `a` that makes it unity there
        let re = 1.0 - self.b * cos(theta) - self.c * cos(2.0 * theta);
        let im = self.b * sin(theta) + self.c * sin(2.0 * theta);
        self.a = sqrt(re * re + im * im);
    }

    /// |H| at `theta` (radians per sample): the resonator's gain there.
    pub fn response(&self, theta: f64) -> f64 {
        let re = 1.0 - self.b * cos(theta) - self.c * cos(2.0 * theta);
        let im = self.b * sin(theta) + self.c * sin(2.0 * theta);
        self.a / sqrt(re * re + im * im).max(1e-300)
    }

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let y = self.a * x + self.b * self.y1 + self.c * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// The resonance a note sets: one resonator at the note's pitch (retuned upstream), added to the
/// sound (`x + level·r`), so its centre gets a boost. The centre glides between notes and fades in and
/// out with the note. Nothing here allocates.
#[derive(Clone, Debug)]
pub struct NoteResonance {
    fs: f64,
    res: Resonator,
    /// the centre (Hz), gliding toward `target` in log frequency
    hz: f64,
    target: f64,
    /// the note's share of the sound, 0 (none) to 1
    level: f64,
    /// 1 while a note is held
    gate: f64,
    q: f64,
    glide: f64,
    fade: f64,
    started: bool,
}

impl NoteResonance {
    /// The render step (samples): the centre and level move once per step.
    pub const STEP: usize = 64;

    pub fn new(fs: f64) -> NoteResonance {
        let mut n = NoteResonance { fs, res: Resonator::default(), hz: 440.0, target: 440.0, level: 0.0, gate: 0.0, q: 10.0, glide: 0.0, fade: 0.0, started: false };
        n.set_glide(0.05);
        n.set_fade(0.01);
        n
    }

    /// centre ÷ bandwidth (higher is narrower)
    pub fn set_q(&mut self, q: f64) {
        self.q = q.max(0.5);
    }

    /// seconds for a glide between notes
    pub fn set_glide(&mut self, seconds: f64) {
        self.glide = 1.0 - exp(-(Self::STEP as f64) / (self.fs * seconds.max(1e-4)));
    }

    /// seconds for the resonance to come in and out
    pub fn set_fade(&mut self, seconds: f64) {
        self.fade = 1.0 - exp(-(Self::STEP as f64) / (self.fs * seconds.max(1e-4)));
    }

    /// A note sounds at `hz` (retuned already). The first jumps to its pitch; later ones glide.
    pub fn set_target(&mut self, hz: f64) {
        self.target = hz.clamp(20.0, self.fs * 0.45);
        if !self.started {
            self.hz = self.target;
            self.started = true;
        }
    }

    /// Whether a note is sounding (the resonance is in) or not (it fades out).
    pub fn set_gate(&mut self, on: bool) {
        self.gate = if on { 1.0 } else { 0.0 };
    }

    /// Add the resonance to `samples` in place, a step at a time.
    pub fn process(&mut self, samples: &mut [f32]) {
        for block in samples.chunks_mut(Self::STEP) {
            let (lh, lt) = (log2(self.hz), log2(self.target));
            self.hz = pow(2.0, lh + (lt - lh) * self.glide);
            self.level += (self.gate - self.level) * self.fade;
            self.res.set(self.fs, self.hz, self.hz / self.q);
            for x in block.iter_mut() {
                let r = self.res.tick(*x as f64);
                *x = (*x as f64 + self.level * r) as f32;
            }
        }
    }
}

/// The tract as a cascade of resonators, plus one resonator that a note moves (the resonance centre).
#[derive(Clone, Debug)]
pub struct TractFilter {
    fs: f64,
    formants: [Resonator; MAX_FORMANTS],
    /// the cascade's gain: its loudest point is unity. Each section is unity at its own centre only,
    /// so a cascade without this attenuates a sound by many orders of magnitude.
    scale: f64,
    count: usize,
}

impl TractFilter {
    pub fn new(fs: f64) -> TractFilter {
        TractFilter { fs, formants: [Resonator::default(); MAX_FORMANTS], scale: 1.0, count: 0 }
    }

    /// Install the tract's resonances (from [`tract_formants`], designed off the audio thread). The
    /// cascade's response is measured over the speech band and scaled so its loudest point is unity.
    pub fn set_formants(&mut self, formants: &[Formant]) {
        self.count = formants.len().min(MAX_FORMANTS);
        for (i, f) in formants.iter().take(self.count).enumerate() {
            self.formants[i] = Resonator::new(self.fs, f.freq, f.bw);
        }
        let mut peak: f64 = 0.0;
        for i in 0..256 {
            let hz = 60.0 * pow(8000.0 / 60.0, i as f64 / 255.0);
            let theta = 2.0 * PI * hz / self.fs;
            let g: f64 = self.formants[..self.count].iter().map(|r| r.response(theta)).product();
            peak = peak.max(g);
        }
        self.scale = if peak.is_finite() && peak > 0.0 { 1.0 / peak } else { 1.0 };
    }

    /// One sample through the tract's resonances.
    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let mut y = x;
        for i in 0..self.count {
            y = self.formants[i].tick(y);
        }
        y * self.scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anatomy::human::{BODY_MALE, NEUTRAL};

    /// |H| of a resonator at `hz`, by driving it with a steady sine and measuring the output amplitude.
    fn gain_at(r: &mut Resonator, fs: f64, hz: f64) -> f64 {
        let n = (fs * 0.2) as usize;
        let (mut peak, mut tail) = (0.0f64, 0.0f64);
        for i in 0..n {
            let y = r.tick(sin(2.0 * PI * hz * i as f64 / fs));
            if i > n / 2 {
                tail = tail.max(y.abs());
            }
            peak = peak.max(y.abs());
        }
        tail
    }

    #[test]
    fn a_resonator_has_unity_gain_at_its_centre_and_falls_away() {
        let fs = 48000.0;
        let mut r = Resonator::new(fs, 1000.0, 80.0);
        let at = gain_at(&mut r, fs, 1000.0);
        assert!((at - 1.0).abs() < 0.02, "gain at the centre {at}");
        let mut r = Resonator::new(fs, 1000.0, 80.0);
        assert!(gain_at(&mut r, fs, 2000.0) < 0.1, "an octave up is well down");
    }

    #[test]
    fn a_tract_cascade_passes_sound_at_its_loudest_point() {
        let mut t = TractFilter::new(48000.0);
        t.set_formants(&tract_formants(BODY_MALE, &NEUTRAL));
        // a sawtooth through the tract is audible, not 1e-10 of itself
        let n = 48000usize;
        let mut peak = 0.0f64;
        let mut energy = 0.0f64;
        for i in 0..n {
            let x = 2.0 * ((i as f64 * 110.0 / 48000.0) % 1.0) - 1.0;
            let y = t.tick(x);
            if i > n / 2 {
                peak = peak.max(y.abs());
                energy += y * y;
            }
        }
        assert!(peak > 0.05, "the tract's output peaks at {peak:.2e}");
        assert!(energy.is_finite());
    }

    #[test]
    fn the_tract_of_a_male_has_its_formants_in_the_speech_range() {
        let f = tract_formants(BODY_MALE, &NEUTRAL);
        assert!(f.len() >= 3, "{} formants", f.len());
        assert!(f[0].freq > 200.0 && f[0].freq < 1000.0, "F1 {:.0} Hz", f[0].freq);
        assert!(f[1].freq > f[0].freq && f[1].freq < 2600.0, "F2 {:.0} Hz", f[1].freq);
        assert!(f.iter().all(|x| x.db <= 0.0), "levels are relative to the strongest");
    }
}
