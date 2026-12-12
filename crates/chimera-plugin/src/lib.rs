//! CHIMERA as an audio plugin: MIDI notes sing, speak or beatbox. nih-plug makes it a
//! CLAP plugin and `clap-wrapper` adds VST3 and AUv2 to the same binary. The editor is the system's
//! webview showing the React UI: WKWebView on macOS, WebView2 on Windows, and on Linux the user's web
//! browser. See docs/plugin.md.

use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Instant;

use chimera::phonetics::english::EnglishG2P;
use chimera::voice::human_voice::DEFAULT_SOURCE;
use nih_plug::prelude::*;

pub mod bridge;
#[cfg(target_os = "linux")]
mod browser;
pub mod close_mic;
pub mod choir;
pub mod core;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod editor;
pub mod http;
pub mod mts;
pub mod retune;
pub mod speech;

use self::choir::{Canon, Choir};
use self::core::{BREATH_MAX, Core, Event, MAX_VOICES, MIN_SAMPLE_RATE, Prepared, Settings, Shared, Transport, VoiceParams};
use self::mts::{MtsClient, MtsSysEx};
use self::retune::{RetuneSettings, Retuner};

/// The pronouncing dictionary, parsed once (off the audio thread).
pub fn g2p() -> &'static EnglishG2P {
    static G2P: OnceLock<EnglishG2P> = OnceLock::new();
    G2P.get_or_init(|| {
        static GZ: &[u8] = include_bytes!("../../../public/data/cmudict.txt.gz");
        let mut text = String::new();
        let mut g = EnglishG2P::new();
        if flate2::read::GzDecoder::new(GZ).read_to_string(&mut text).is_ok() {
            g.load_dict(&text);
        }
        g
    })
}

/// Build the instrument from the project, as the host activates or restores it. `None` below
/// [`MIN_SAMPLE_RATE`].
///
/// The transaction comes before reading the settings: a command from the page then either finished
/// first, and is in them, or waits and finds a new revision, and is dropped. Read outside it, an edit
/// landing in between would be saved and shown but never reach the audio thread.
pub fn rebuild(params: &ChimeraParams, shared: &Shared, voice: VoiceParams, fs: f64) -> Option<Choir> {
    let _together = shared.transaction();
    let settings = params.settings.read().unwrap_or_else(|e| e.into_inner()).clone();
    let prepared = Prepared::of(&settings, shared);
    shared.restart(fs);
    // below this the airway goes unstable: stay silent rather than refusing to activate, which
    // some hosts' plugin scans treat as an error
    let choir = (fs >= MIN_SAMPLE_RATE).then(|| {
        let cores = (0..MAX_VOICES)
            .map(|_| {
                let mut c = Core::new(fs, &settings, &prepared, voice, shared);
                c.set_fx(cfg!(feature = "fx"));
                c
            })
            .collect();
        Choir::new(cores, fs)
    });
    shared.adopt(prepared);
    choir
}

/// What the host has set for the voices, read at the start of each block.
fn canon(params: &ChimeraParams) -> Canon {
    // the FX is monophonic: one voice
    Canon { voices: if cfg!(feature = "fx") { 1 } else { params.voices.value() as usize }, positions: [params.lyric_pos_1.value(), params.lyric_pos_2.value(), params.lyric_pos_3.value(), params.lyric_pos_4.value(), params.lyric_pos_5.value(), params.lyric_pos_6.value(), params.lyric_pos_7.value(), params.lyric_pos_8.value(), params.lyric_pos_9.value(), params.lyric_pos_10.value(), params.lyric_pos_11.value(), params.lyric_pos_12.value(), params.lyric_pos_13.value(), params.lyric_pos_14.value(), params.lyric_pos_15.value(), params.lyric_pos_16.value()], restart: params.restart.value() }
}

/// The host parameters. Their IDs are permanent once released: saved projects refer to them.
#[derive(Params)]
pub struct ChimeraParams {
    #[id = "gain"]
    pub gain: FloatParam,
    /// vibrato depth on held vowels (cents)
    #[id = "vibrato"]
    pub vibrato: FloatParam,
    #[id = "vibrato_rate"]
    pub vibrato_rate: FloatParam,
    /// lung pressure (cmH2O)
    #[id = "breath"]
    pub breath: FloatParam,
    #[id = "pressed"]
    pub pressed: FloatParam,
    #[id = "bright"]
    pub bright: FloatParam,
    #[id = "breathy"]
    pub breathy: FloatParam,
    #[id = "rough"]
    pub rough: FloatParam,
    #[id = "fry"]
    pub fry: FloatParam,
    #[id = "glide"]
    pub glide: FloatParam,
    /// the singer's ring: the tube narrowed just above the folds
    #[id = "ring"]
    pub ring: FloatParam,
    /// transport start or a loop puts the lyrics back at the start syllable
    #[id = "restart"]
    pub restart: BoolParam,
    /// MIDI channels 1–15 are MPE note channels (lower zone)
    #[id = "mpe"]
    pub mpe: BoolParam,
    /// MTS-ESP: follow a master's tuning (off: 12-TET)
    #[id = "mts"]
    pub mts: BoolParam,
    /// MTS-ESP: retune while a note sounds (off: only when it starts)
    #[id = "mts_continuous"]
    pub mts_continuous: BoolParam,
    /// the voices that sing at once (1: one voice, as before; with more, a chord sings one syllable)
    #[id = "voices"]
    pub voices: IntParam,
    /// MIDI channel 1's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_1"]
    pub lyric_pos_1: FloatParam,
    /// MIDI channel 2's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_2"]
    pub lyric_pos_2: FloatParam,
    /// MIDI channel 3's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_3"]
    pub lyric_pos_3: FloatParam,
    /// MIDI channel 4's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_4"]
    pub lyric_pos_4: FloatParam,
    /// MIDI channel 5's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_5"]
    pub lyric_pos_5: FloatParam,
    /// MIDI channel 6's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_6"]
    pub lyric_pos_6: FloatParam,
    /// MIDI channel 7's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_7"]
    pub lyric_pos_7: FloatParam,
    /// MIDI channel 8's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_8"]
    pub lyric_pos_8: FloatParam,
    /// MIDI channel 9's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_9"]
    pub lyric_pos_9: FloatParam,
    /// MIDI channel 10's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_10"]
    pub lyric_pos_10: FloatParam,
    /// MIDI channel 11's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_11"]
    pub lyric_pos_11: FloatParam,
    /// MIDI channel 12's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_12"]
    pub lyric_pos_12: FloatParam,
    /// MIDI channel 13's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_13"]
    pub lyric_pos_13: FloatParam,
    /// MIDI channel 14's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_14"]
    pub lyric_pos_14: FloatParam,
    /// MIDI channel 15's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_15"]
    pub lyric_pos_15: FloatParam,
    /// MIDI channel 16's place in the lyrics, as a fraction: with Voices above 1 its notes start
    /// there (each syllable is 1/N). Moved during a note, it waits for the next one.
    #[id = "lyric_pos_16"]
    pub lyric_pos_16: FloatParam,
    #[persist = "settings"]
    pub settings: RwLock<Settings>,
    /// the editor window's size (points)
    #[persist = "window"]
    pub window: RwLock<(u32, u32)>,
}

fn percent(name: &str, default: f64) -> FloatParam {
    FloatParam::new(name, default as f32, FloatRange::Linear { min: 0.0, max: 1.0 }).with_unit(" %").with_value_to_string(formatters::v2s_f32_percentage(0)).with_string_to_value(formatters::s2v_f32_percentage())
}

impl Default for ChimeraParams {
    fn default() -> Self {
        let s = DEFAULT_SOURCE;
        Self {
            gain: FloatParam::new("Gain", 0.0, FloatRange::Linear { min: -30.0, max: 12.0 }).with_smoother(SmoothingStyle::Linear(20.0)).with_step_size(0.1).with_unit(" dB"),
            vibrato: FloatParam::new("Vibrato", 35.0, FloatRange::Linear { min: 0.0, max: 120.0 }).with_step_size(1.0).with_unit(" ct"),
            vibrato_rate: FloatParam::new("Vibrato Rate", s.vibrato_rate as f32, FloatRange::Linear { min: 3.5, max: 7.5 }).with_step_size(0.1).with_unit(" Hz"),
            breath: FloatParam::new("Breath", s.pressure as f32, FloatRange::Linear { min: 2.0, max: BREATH_MAX }).with_step_size(0.1).with_unit(" cmH2O"),
            pressed: percent("Pressed", s.tension),
            bright: percent("Bright", s.brightness),
            breathy: percent("Breathy", s.breathiness),
            rough: percent("Rough", s.roughness),
            fry: percent("Fry", s.fry),
            glide: FloatParam::new("Glide", s.glide as f32, FloatRange::Skewed { min: 0.005, max: 0.6, factor: FloatRange::skew_factor(-2.0) }).with_unit(" ms").with_value_to_string(Arc::new(|v| format!("{:.0}", v * 1000.0))).with_string_to_value(Arc::new(|t| t.trim().trim_end_matches("ms").trim().parse::<f32>().ok().map(|v| v / 1000.0))),
            ring: percent("Ring", 0.0),
            restart: BoolParam::new("Restart Lyrics On Play", true),
            mpe: BoolParam::new("MPE", true),
            mts: BoolParam::new("MTS-ESP", true),
            mts_continuous: BoolParam::new("MTS-ESP Continuous", true),
            voices: IntParam::new("Voices", 1, IntRange::Linear { min: 1, max: MAX_VOICES as i32 }),
            lyric_pos_1: percent("Ch 1 Lyric Position", 0.0),
            lyric_pos_2: percent("Ch 2 Lyric Position", 0.0),
            lyric_pos_3: percent("Ch 3 Lyric Position", 0.0),
            lyric_pos_4: percent("Ch 4 Lyric Position", 0.0),
            lyric_pos_5: percent("Ch 5 Lyric Position", 0.0),
            lyric_pos_6: percent("Ch 6 Lyric Position", 0.0),
            lyric_pos_7: percent("Ch 7 Lyric Position", 0.0),
            lyric_pos_8: percent("Ch 8 Lyric Position", 0.0),
            lyric_pos_9: percent("Ch 9 Lyric Position", 0.0),
            lyric_pos_10: percent("Ch 10 Lyric Position", 0.0),
            lyric_pos_11: percent("Ch 11 Lyric Position", 0.0),
            lyric_pos_12: percent("Ch 12 Lyric Position", 0.0),
            lyric_pos_13: percent("Ch 13 Lyric Position", 0.0),
            lyric_pos_14: percent("Ch 14 Lyric Position", 0.0),
            lyric_pos_15: percent("Ch 15 Lyric Position", 0.0),
            lyric_pos_16: percent("Ch 16 Lyric Position", 0.0),
            settings: RwLock::new(Settings::default()),
            window: RwLock::new(bridge::WINDOW_DEFAULT),
        }
    }
}

impl ChimeraParams {
    pub fn voice(&self) -> VoiceParams {
        VoiceParams {
            vibrato: self.vibrato.value(),
            vibrato_rate: self.vibrato_rate.value(),
            breath: self.breath.value(),
            pressed: self.pressed.value(),
            bright: self.bright.value(),
            breathy: self.breathy.value(),
            rough: self.rough.value(),
            fry: self.fry.value(),
            glide: self.glide.value(),
            ring: self.ring.value(),
            restart: self.restart.value(),
            mpe: self.mpe.value(),
        }
    }
}

pub struct Chimera {
    params: Arc<ChimeraParams>,
    /// the MTS-ESP client and what it has filtered or retuned; registered for the instance's life
    retune: Retuner<Option<MtsClient>>,
    shared: Arc<Shared>,
    /// None until active, and below [`MIN_SAMPLE_RATE`]
    choir: Option<Choir>,
    mono: Vec<f32>,
    /// the FX's input, mixed to mono, for the tract to sing
    input: Vec<f32>,
}

impl Default for Chimera {
    fn default() -> Self {
        Self { params: Arc::new(ChimeraParams::default()), retune: Retuner::new(MtsClient::register()), shared: Arc::new(Shared::default()), choir: None, mono: Vec::new(), input: Vec::new() }
    }
}

/// A host note event as the core sees it.
fn core_event(ev: &NoteEvent<MtsSysEx>) -> Option<Event> {
    Some(match *ev {
        NoteEvent::NoteOn { note, velocity, channel, .. } => Event::NoteOn { midi: note, velocity: (velocity * 127.0) as f64, channel },
        NoteEvent::NoteOff { note, .. } => Event::NoteOff { midi: note },
        NoteEvent::Choke { .. } | NoteEvent::MidiCC { cc: 120 | 123, .. } => Event::AllOff,
        NoteEvent::MidiPitchBend { channel, value, .. } => Event::Bend { channel, value },
        NoteEvent::MidiChannelPressure { channel, pressure, .. } => Event::Pressure { channel, value: pressure },
        NoteEvent::PolyPressure { note, pressure, .. } => Event::KeyPressure { midi: note, value: pressure },
        NoteEvent::MidiCC { channel, cc: 74, value, .. } => Event::Slide { channel, value },
        _ => return None,
    })
}

impl Plugin for Chimera {
    #[cfg(not(feature = "fx"))]
    const NAME: &'static str = "CHIMERA";
    #[cfg(feature = "fx")]
    const NAME: &'static str = "CHIMERA FX";
    const VENDOR: &'static str = "CHIMERA";
    const URL: &'static str = "https://github.com/jamesondh/chimera-vocal-synth";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    #[cfg(not(feature = "fx"))]
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout { main_input_channels: None, main_output_channels: NonZeroU32::new(2), ..AudioIOLayout::const_default() },
        AudioIOLayout { main_input_channels: None, main_output_channels: NonZeroU32::new(1), ..AudioIOLayout::const_default() },
    ];
    // the FX takes the host's audio: stereo in, stereo out
    #[cfg(feature = "fx")]
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout { main_input_channels: NonZeroU32::new(2), main_output_channels: NonZeroU32::new(2), ..AudioIOLayout::const_default() }];
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = MtsSysEx;
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        Some(Box::new(editor::WebEditor::new(self.params.clone(), self.shared.clone())))
    }

    #[cfg(target_os = "linux")]
    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        Some(Box::new(browser::BrowserEditor::new(self.params.clone(), self.shared.clone())))
    }

    // Runs where the host activates or restores, with `process` held off by nih-plug's plugin lock.
    fn initialize(&mut self, _layout: &AudioIOLayout, config: &BufferConfig, context: &mut impl InitContext<Self>) -> bool {
        let fs = config.sample_rate as f64;
        self.choir = rebuild(&self.params, &self.shared, self.params.voice(), fs);
        match &self.choir {
            Some(choir) => context.set_latency_samples(choir.latency_samples()),
            None => nih_error!("CHIMERA needs a sample rate of at least {MIN_SAMPLE_RATE} Hz; it stays silent"),
        }
        self.mono = vec![0.0; config.max_buffer_size as usize];
        self.input = vec![0.0; config.max_buffer_size as usize];
        true
    }

    fn reset(&mut self) {
        self.retune.reset();
        if let Some(choir) = self.choir.as_mut() {
            choir.reset();
        }
    }

    fn process(&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>) -> ProcessStatus {
        let started = Instant::now();
        let n = buffer.samples();
        let out = buffer.as_slice();
        let (shared, params) = (self.shared.clone(), self.params.clone());
        let (Some(choir), false, true) = (self.choir.as_mut(), shared.faulted.load(Ordering::Relaxed), n <= self.mono.len()) else {
            for ch in out.iter_mut() {
                ch.fill(0.0);
            }
            return ProcessStatus::KeepAlive;
        };
        let mono = &mut self.mono[..n];
        #[cfg(feature = "fx")]
        {
            // the input, mixed to mono: it drives the tract (the oscillator is off)
            for (i, x) in self.input[..n].iter_mut().enumerate() {
                *x = out.iter().map(|c| c[i]).sum::<f32>() / out.len() as f32;
            }
        }
        #[cfg(feature = "fx")]
        let input = &self.input[..n];
        let retune = &mut self.retune;
        let s = RetuneSettings { enabled: params.mts.value(), mpe: params.mpe.value(), continuous: params.mts_continuous.value() };

        let ok = catch_unwind(AssertUnwindSafe(|| {
            let t = context.transport();
            let beats = t.pos_beats();
            let transport = Transport { playing: t.playing, position: beats.or_else(|| t.pos_samples().map(|s| s as f64)), beats, tempo: t.tempo, samples: n };
            choir.begin_block(&params.voice(), transport, &shared, canon(&params));
            // Beatbox has latency and the other modes don't: nih-plug tells the host if this changed
            context.set_latency_samples(choir.latency_samples());
            // split the block at each event, so notes start on their sample
            let mut at = 0;
            while let Some(ev) = context.next_event() {
                let t = (ev.timing() as usize).min(n);
                if t > at {
                    #[cfg(feature = "fx")]
                    choir.render_driven(&input[at..t], &mut mono[at..t], retune, s);
                    #[cfg(not(feature = "fx"))]
                    choir.render(&mut mono[at..t], retune, s);
                    at = t;
                }
                match ev {
                    NoteEvent::MidiSysEx { message, .. } => retune.sysex(message.bytes()),
                    NoteEvent::NoteOn { note, velocity, channel, .. } => {
                        let velocity = (velocity * 127.0) as f64;
                        if retune.accept(&Event::NoteOn { midi: note, velocity, channel }, s) {
                            choir.note_on(note, velocity, channel);
                        }
                    }
                    NoteEvent::NoteOff { note, channel, .. } => {
                        if retune.accept(&Event::NoteOff { midi: note }, s) {
                            choir.note_off(note, channel);
                        }
                    }
                    _ => {
                        if let Some(e) = core_event(&ev)
                            && retune.accept(&e, s)
                        {
                            choir.event(e);
                        }
                    }
                }
            }
            if at < n {
                #[cfg(feature = "fx")]
                choir.render_driven(&input[at..n], &mut mono[at..n], retune, s);
                #[cfg(not(feature = "fx"))]
                choir.render(&mut mono[at..n], retune, s);
            }
            choir.end_block(n, &shared);
        }));
        // a panic, or a non-finite sample (an unstable airway): silence, for good, rather than
        // sending NaN into the host's mix bus
        if ok.is_err() || !mono.iter().all(|x| x.is_finite()) {
            shared.faulted.store(true, Ordering::Relaxed);
            for ch in out.iter_mut() {
                ch.fill(0.0);
            }
            return ProcessStatus::KeepAlive;
        }

        shared.feed_scope(mono);
        for x in mono.iter_mut() {
            *x *= util::db_to_gain_fast(params.gain.smoothed.next());
        }
        for ch in out.iter_mut() {
            ch.copy_from_slice(mono);
        }
        shared.note_load(started.elapsed().as_nanos() as u64, n);
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Chimera {
    #[cfg(not(feature = "fx"))]
    const CLAP_ID: &'static str = "com.github.jamesondh.chimera";
    #[cfg(feature = "fx")]
    // not the static filter's ID (chimera-fx, removed): hosts cache descriptors by ID
    const CLAP_ID: &'static str = "com.github.jamesondh.chimera-tract";
    #[cfg(not(feature = "fx"))]
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Physical-modelling singing voice");
    #[cfg(feature = "fx")]
    const CLAP_DESCRIPTION: Option<&'static str> = Some("CHIMERA's vocal tract as a filter: the input sung through it, the lyrics shaping it");
    const CLAP_MANUAL_URL: Option<&'static str> = Some(Self::URL);
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    #[cfg(not(feature = "fx"))]
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Synthesizer, ClapFeature::Mono, ClapFeature::Stereo];
    // an effect, not an instrument: hosts list it with the effects, and VST3 files it under Fx (Filter)
    #[cfg(feature = "fx")]
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::Filter, ClapFeature::Mono, ClapFeature::Stereo];
}

nih_export_clap!(Chimera);
clap_wrapper::export_vst3!();
clap_wrapper::export_auv2!();
