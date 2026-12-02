//! The vocal tract as a filter, for the FX plugin (crates/chimera-fx). No source: the input is the
//! excitation. The tract's resonances come from the airway's linear model (the same one the web
//! page draws), and each is a two-pole resonator. Design happens off the audio thread; `process`
//! doesn't allocate.

use crate::airway::frequency::{find_peaks, transfer_function};
use crate::anatomy::human::{HumanArtic, HumanBody};
use crate::math::{PI, cos, exp, pow, sin, sqrt};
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

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let y = self.a * x + self.b * self.y1 + self.c * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// The tract as a cascade of resonators, plus one resonator that a note moves (the resonance centre).
#[derive(Clone, Debug)]
pub struct TractFilter {
    fs: f64,
    formants: [Resonator; MAX_FORMANTS],
    /// each formant's level, linear, relative to the strongest
    gains: [f64; MAX_FORMANTS],
    count: usize,
}

impl TractFilter {
    pub fn new(fs: f64) -> TractFilter {
        TractFilter { fs, formants: [Resonator::default(); MAX_FORMANTS], gains: [1.0; MAX_FORMANTS], count: 0 }
    }

    /// Install the tract's resonances (from [`tract_formants`], designed off the audio thread).
    pub fn set_formants(&mut self, formants: &[Formant]) {
        self.count = formants.len().min(MAX_FORMANTS);
        for (i, f) in formants.iter().take(self.count).enumerate() {
            self.formants[i] = Resonator::new(self.fs, f.freq, f.bw);
            self.gains[i] = pow(10.0, f.db / 20.0);
        }
    }

    /// One sample through the tract's resonances.
    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let mut y = x;
        for i in 0..self.count {
            y = self.formants[i].tick(y) * self.gains[i];
        }
        y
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
    fn the_tract_of_a_male_has_its_formants_in_the_speech_range() {
        let f = tract_formants(BODY_MALE, &NEUTRAL);
        assert!(f.len() >= 3, "{} formants", f.len());
        assert!(f[0].freq > 200.0 && f[0].freq < 1000.0, "F1 {:.0} Hz", f[0].freq);
        assert!(f[1].freq > f[0].freq && f[1].freq < 2600.0, "F2 {:.0} Hz", f[1].freq);
        assert!(f.iter().all(|x| x.db <= 0.0), "levels are relative to the strongest");
    }
}
