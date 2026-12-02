//! CHIMERA FX: the input sung through the vocal tract's filters, and a note sets one resonance
//! (its pitch, retuned by MTS-ESP). Monophonic: one resonance, last note first, stereo for the
//! two channels. There is no oscillator; the tract filters only. See docs/fx.md.

pub mod dsp;

use std::num::NonZeroU32;
use std::sync::Arc;

use chimera::anatomy::human::{BODY_CHILD, BODY_FEMALE, BODY_MALE, HumanBody, NEUTRAL};
use chimera::fx::{Formant, MAX_FORMANTS, tract_formants};
use chimera::math::midi_to_hz;
use mts_esp::MtsClient;
use nih_plug::prelude::*;

use dsp::FxCore;

/// The bodies the tract can be: their formants are computed once, when the plugin starts.
const BODIES: [HumanBody; 3] = [BODY_MALE, BODY_FEMALE, BODY_CHILD];
/// Notes held at once (the last one sounds; the others wait underneath it).
const HELD: usize = 8;

#[derive(Enum, Debug, PartialEq, Clone, Copy)]
pub enum Body {
    #[name = "Male"]
    Male,
    #[name = "Female"]
    Female,
    #[name = "Child"]
    Child,
}

#[derive(Params)]
pub struct FxParams {
    /// whose tract the filter is
    #[id = "body"]
    pub body: EnumParam<Body>,
    /// the note's resonance: centre ÷ bandwidth
    #[id = "q"]
    pub q: FloatParam,
    /// how long a note takes to glide to the next, ms
    #[id = "glide"]
    pub glide: FloatParam,
    /// output level, dB
    #[id = "gain"]
    pub gain: FloatParam,
}

impl Default for FxParams {
    fn default() -> Self {
        Self {
            body: EnumParam::new("Body", Body::Male),
            q: FloatParam::new("Resonance Q", 10.0, FloatRange::Skewed { min: 1.0, max: 60.0, factor: FloatRange::skew_factor(-1.0) }).with_step_size(0.1),
            glide: FloatParam::new("Glide", 50.0, FloatRange::Linear { min: 0.0, max: 500.0 }).with_unit(" ms").with_step_size(1.0),
            gain: FloatParam::new("Gain", 0.0, FloatRange::Linear { min: -24.0, max: 12.0 }).with_unit(" dB").with_step_size(0.1),
        }
    }
}

/// A note the resonance may return to: its key, channel and pitch (after retuning).
#[derive(Clone, Copy, Default)]
struct Held {
    midi: u8,
    channel: u8,
    hz: f64,
}

pub struct ChimeraFx {
    params: Arc<FxParams>,
    cores: [FxCore; 2],
    /// each body's tract resonances, and how many of them there are
    formants: [[Formant; MAX_FORMANTS]; 3],
    counts: [usize; 3],
    computed: bool,
    /// the body in use (an index into `formants`); usize::MAX until the first block sets it
    body: usize,
    held: [Held; HELD],
    count: usize,
    /// the MTS-ESP client, if it registered
    mts: Option<MtsClient>,
}

impl Default for ChimeraFx {
    fn default() -> Self {
        Self {
            params: Arc::new(FxParams::default()),
            cores: [FxCore::new(44100.0), FxCore::new(44100.0)],
            formants: [[Formant { freq: 0.0, bw: 0.0, db: 0.0 }; MAX_FORMANTS]; 3],
            counts: [0; 3],
            computed: false,
            body: usize::MAX,
            held: [Held::default(); HELD],
            count: 0,
            mts: MtsClient::register(),
        }
    }
}

impl ChimeraFx {
    fn body_index(&self) -> usize {
        match self.params.body.value() {
            Body::Male => 0,
            Body::Female => 1,
            Body::Child => 2,
        }
    }

    /// Set the tract in use (copies the precomputed resonances; no allocation).
    fn use_body(&mut self, index: usize) {
        if index == self.body {
            return;
        }
        self.body = index;
        for c in self.cores.iter_mut() {
            c.set_formants(&self.formants[index][..self.counts[index]]);
        }
    }

    /// The note sounding now: the last one held, or none.
    fn sounding(&self) -> Option<Held> {
        (self.count > 0).then(|| self.held[self.count - 1])
    }

    fn note_on(&mut self, midi: u8, channel: u8) {
        if let Some(m) = &self.mts {
            if m.should_filter_note(midi, Some(channel)) {
                return;
            }
        }
        let ratio = self.mts.as_ref().map_or(1.0, |m| m.retuning_as_ratio(midi, Some(channel)));
        let hz = midi_to_hz(midi as f64) * ratio;
        // a key already held moves to the top; the stack keeps the last HELD notes
        self.remove(midi);
        if self.count == HELD {
            self.held.copy_within(1.., 0);
            self.count -= 1;
        }
        self.held[self.count] = Held { midi, channel, hz };
        self.count += 1;
        for c in self.cores.iter_mut() {
            c.note_on(hz);
        }
    }

    fn remove(&mut self, midi: u8) {
        if let Some(i) = self.held[..self.count].iter().position(|h| h.midi == midi) {
            self.held.copy_within(i + 1..self.count, i);
            self.count -= 1;
        }
    }

    fn note_off(&mut self, midi: u8) {
        self.remove(midi);
        match self.sounding() {
            // the note underneath takes over from where the resonance is
            Some(h) => {
                for c in self.cores.iter_mut() {
                    c.note_on(h.hz);
                }
            }
            None => {
                for c in self.cores.iter_mut() {
                    c.note_off();
                }
            }
        }
    }

    fn all_off(&mut self) {
        self.count = 0;
        for c in self.cores.iter_mut() {
            c.note_off();
        }
    }

    fn render(&mut self, channels: &mut [&mut [f32]], from: usize, to: usize) {
        for (core, data) in self.cores.iter_mut().zip(channels.iter_mut()) {
            core.process(&mut data[from..to]);
        }
    }
}

impl Plugin for ChimeraFx {
    const NAME: &'static str = "CHIMERA FX";
    const VENDOR: &'static str = "CHIMERA";
    const URL: &'static str = "https://github.com/jamesondh/chimera-vocal-synth";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];
    const MIDI_INPUT: MidiConfig = MidiConfig::Basic;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn initialize(&mut self, _layout: &AudioIOLayout, config: &BufferConfig, _context: &mut impl InitContext<Self>) -> bool {
        let fs = config.sample_rate as f64;
        self.cores = [FxCore::new(fs), FxCore::new(fs)];
        if !self.computed {
            // the tract's resonances don't depend on the host's rate (the model runs at 96 kHz)
            for (i, body) in BODIES.iter().enumerate() {
                let f = tract_formants(*body, &NEUTRAL);
                self.counts[i] = f.len().min(MAX_FORMANTS);
                for (j, x) in f.iter().take(MAX_FORMANTS).enumerate() {
                    self.formants[i][j] = *x;
                }
            }
            self.computed = true;
        }
        // the cores are new: they take the body in use again
        let index = self.body_index();
        self.body = usize::MAX;
        self.use_body(index);
        true
    }

    fn reset(&mut self) {
        self.all_off();
    }

    fn process(&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>) -> ProcessStatus {
        let n = buffer.samples();
        let index = self.body_index();
        self.use_body(index);
        let (q, glide_s) = (self.params.q.value() as f64, self.params.glide.value() as f64 / 1000.0);
        for c in self.cores.iter_mut() {
            c.set_q(q);
            c.set_glide(glide_s);
        }
        let channels = buffer.as_slice();
        let mut at = 0;
        while let Some(ev) = context.next_event() {
            let t = (ev.timing() as usize).min(n);
            if t > at {
                self.render(channels, at, t);
                at = t;
            }
            match ev {
                NoteEvent::NoteOn { note, channel, .. } => self.note_on(note, channel),
                NoteEvent::NoteOff { note, .. } => self.note_off(note),
                NoteEvent::Choke { .. } | NoteEvent::MidiCC { cc: 120 | 123, .. } => self.all_off(),
                _ => {}
            }
        }
        if at < n {
            self.render(channels, at, n);
        }
        // MTS-ESP: the sounding note follows its master, a block at a time
        if let (Some(m), Some(h)) = (&self.mts, self.sounding()) {
            let hz = midi_to_hz(h.midi as f64) * m.retuning_as_ratio(h.midi, Some(h.channel));
            if (hz - h.hz).abs() > 1e-9 {
                if let Some(top) = self.held[..self.count].last_mut() {
                    top.hz = hz;
                }
                for c in self.cores.iter_mut() {
                    c.set_pitch(hz);
                }
            }
        }
        let gain = util::db_to_gain_fast(self.params.gain.value());
        for ch in channels.iter_mut() {
            for x in ch.iter_mut() {
                *x *= gain;
            }
        }
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for ChimeraFx {
    const CLAP_ID: &'static str = "com.github.jamesondh.chimera-fx";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("The vocal tract as a monophonic filter, with a note's resonance");
    const CLAP_MANUAL_URL: Option<&'static str> = Some(Self::URL);
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::Filter, ClapFeature::Stereo];
}

nih_export_clap!(ChimeraFx);
// VST3 from the same DLL, through clap-wrapper (no VST2: the SDK isn't used)
clap_wrapper::export_vst3!();
