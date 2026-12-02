//! The voices: one [`Core`] each, every one taking the instrument's lyrics, body and settings through
//! its own [`Shared`] slot. This module hands notes to voices. In Sing mode with more than one voice,
//! a chord (notes on one channel within [`CHORD_WINDOW`]) sings one syllable, and each MIDI channel
//! has its own position in the lyrics, so channels can sing at their own pace (a canon). See
//! docs/polyphony.md.
//!
//! Real time: nothing here allocates or frees. The voices and their buffers are made in
//! `initialize`.

use crate::core::{Core, Event, MAX_VOICES, Mode, Shared, Transport, VoiceParams};
use crate::retune::{RetuneSettings, Retuner, Tuning};

pub use crate::core::CHANNELS;
/// Note-ons on one channel this close (s) to the channel's chord's first note sing its syllable.
pub const CHORD_WINDOW: f64 = 0.030;
/// A voice with no note held, silent for this long (s), is asleep: it isn't rendered until a note
/// starts on it. Its state is kept, and it's silent, so nothing is heard; the wait is long enough
/// that its scheduled gestures (a coda, a breath-out) have finished.
pub const SLEEP_AFTER: f64 = 0.5;
/// Below this peak (a sample of full scale is 1), a step is silent.
const SILENT: f32 = 1e-5;
/// Audio is rendered and retuned in steps this long, so a retune reaches a voice within one of them.
/// The sound doesn't depend on the step: see `output_does_not_depend_on_the_hosts_block_size`.
const STEP: usize = 64;

/// What the host has set for the voices, read at the start of each block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canon {
    /// voices in use, 1 to [`MAX_VOICES`]
    pub voices: usize,
    /// each channel's position: the fraction of the lyrics, 0 to 1
    pub positions: [f32; CHANNELS],
    /// lyrics restart on play: the positions go back to their parameters
    pub restart: bool,
}

/// The syllable a position points at: `floor(value × N)`, clamped to the lyrics, so each syllable
/// is an increment of 1/N.
pub fn syllable_at(value: f32, syllables: usize) -> usize {
    let n = syllables.max(1);
    ((value.clamp(0.0, 1.0) as f64 * n as f64).floor() as usize).min(n - 1)
}

/// A note a voice is holding.
#[derive(Clone, Copy, Debug)]
struct Held {
    channel: u8,
    midi: u8,
    /// the clock when it started: the oldest is the one stolen
    since: u64,
}

pub struct Choir {
    cores: Vec<Core>,
    /// voices in use, 1 to [`MAX_VOICES`]
    voices: usize,
    /// notes are spread over the voices this block: Sing mode with more than one voice in use
    poly: bool,
    held: [Option<Held>; MAX_VOICES],
    /// samples rendered since the instrument started
    clock: u64,
    fs: f64,
    /// each channel's position value, as the host last set it
    values: [f32; CHANNELS],
    /// each channel's position, a syllable: where its next note sings (poly)
    positions: [usize; CHANNELS],
    /// each channel's current chord: when it started (clock), and its syllable
    chord: [Option<(u64, usize)>; CHANNELS],
    /// the channels that have played or been moved: they show in the editor
    used: [bool; CHANNELS],
    /// each voice's samples of silence in a row, and whether it is asleep
    quiet: [usize; MAX_VOICES],
    asleep: [bool; MAX_VOICES],
    /// the syllable count the positions were last computed for
    lyrics: usize,
    was_playing: bool,
    /// one render buffer per voice, a step long
    scratch: Vec<Vec<f32>>,
}

impl Choir {
    /// `cores` holds [`MAX_VOICES`] cores, made from the same settings. Each takes its own slot here.
    pub fn new(mut cores: Vec<Core>, fs: f64) -> Choir {
        assert_eq!(cores.len(), MAX_VOICES, "a choir has one core per voice");
        for (i, c) in cores.iter_mut().enumerate() {
            c.set_slot(i);
        }
        Choir {
            cores,
            voices: 1,
            poly: false,
            held: [None; MAX_VOICES],
            clock: 0,
            fs,
            values: [0.0; CHANNELS],
            positions: [0; CHANNELS],
            chord: [None; CHANNELS],
            used: [false; CHANNELS],
            quiet: [0; MAX_VOICES],
            asleep: [false; MAX_VOICES],
            lyrics: 0,
            was_playing: false,
            scratch: (0..MAX_VOICES).map(|_| vec![0.0; STEP]).collect(),
        }
    }

    /// Voice `i`, for the editor and the tests.
    pub fn voice(&self, i: usize) -> &Core {
        &self.cores[i]
    }

    /// Whether voice `i` is asleep (not rendered until a note starts on it).
    pub fn asleep(&self, i: usize) -> bool {
        self.asleep[i]
    }

    /// Start of a block: every voice takes what the editor sent and the host's settings; then the
    /// voices in use, and the positions, follow the host.
    pub fn begin_block(&mut self, params: &VoiceParams, transport: Transport, shared: &Shared, canon: Canon) {
        for c in self.cores.iter_mut() {
            c.begin_block(params, transport, shared);
        }
        let voices = canon.voices.clamp(1, MAX_VOICES);
        let poly = voices > 1 && self.cores[0].mode() == Mode::Sing;
        let switched = poly != self.poly;
        if switched {
            // the notes change hands, so nothing sounding carries over
            for c in self.cores.iter_mut() {
                c.event(Event::AllOff);
            }
            self.held = [None; MAX_VOICES];
            self.poly = poly;
        }
        if voices != self.voices {
            // voices that drop out of the count go quiet
            for i in voices..MAX_VOICES {
                self.cores[i].event(Event::AllOff);
                self.held[i] = None;
            }
            self.voices = voices;
        }

        let n = self.cores[0].lyric_count();
        let relen = n != self.lyrics;
        self.lyrics = n;
        let mut moved = [false; CHANNELS];
        for ch in 0..CHANNELS {
            if canon.positions[ch] != self.values[ch] {
                self.values[ch] = canon.positions[ch];
                moved[ch] = true;
            }
        }
        let restart = canon.restart && transport.playing && !self.was_playing;
        self.was_playing = transport.playing;
        if poly {
            // a move sets where the channel's next note starts; a note already sounding keeps its syllable
            for ch in 0..CHANNELS {
                if moved[ch] {
                    self.used[ch] = true;
                }
                if moved[ch] || relen || restart || switched {
                    self.positions[ch] = syllable_at(self.values[ch], n);
                }
            }
        } else {
            // one position for the whole instrument: the last channel moved sets it. A restart is the
            // core's own business.
            for ch in 0..CHANNELS {
                if moved[ch] {
                    self.cores[0].set_position(syllable_at(self.values[ch], n));
                }
            }
        }
    }

    /// The syllable a channel's note sings: its chord's, if this note is within the window of the
    /// chord's first note; otherwise the channel's position, which then advances.
    fn chord_syllable(&mut self, ch: usize, lyrics: usize) -> usize {
        let window = (CHORD_WINDOW * self.fs) as u64;
        if let Some((t0, i)) = self.chord[ch] {
            if self.clock.saturating_sub(t0) <= window {
                return i.min(lyrics - 1);
            }
        }
        let i = self.positions[ch] % lyrics;
        self.chord[ch] = Some((self.clock, i));
        self.positions[ch] = (i + 1) % lyrics;
        i
    }

    /// The voice holding this key on this channel.
    fn holder(&self, channel: u8, midi: u8) -> Option<usize> {
        (0..MAX_VOICES).find(|&i| matches!(self.held[i], Some(h) if h.channel == channel && h.midi == midi))
    }

    /// Let a voice's note go.
    fn release(&mut self, voice: usize) {
        if let Some(h) = self.held[voice].take() {
            self.cores[voice].event(Event::NoteOff { midi: h.midi });
        }
    }

    /// A host note-on that the retuner let through. `velocity` in MIDI units (0–127), `channel` 0–15.
    pub fn note_on(&mut self, midi: u8, velocity: f64, channel: u8) {
        if !self.poly {
            self.cores[0].event(Event::NoteOn { midi, velocity, channel });
            return;
        }
        let ch = channel & 15;
        self.used[ch as usize] = true;
        // the same key on the same channel lets go before it sounds again
        if let Some(v) = self.holder(ch, midi) {
            self.release(v);
        }
        let voice = match (0..self.voices).find(|&i| self.held[i].is_none()) {
            Some(i) => i,
            None => {
                // every voice is busy: the one held longest lets go
                let oldest = (0..self.voices).min_by_key(|&i| self.held[i].map_or(u64::MAX, |h| h.since)).unwrap_or(0);
                self.release(oldest);
                oldest
            }
        };
        let lyrics = self.cores[0].lyric_count();
        let syllable = self.chord_syllable(ch as usize, lyrics);
        self.cores[voice].set_position(syllable);
        self.cores[voice].event(Event::NoteOn { midi, velocity, channel });
        self.held[voice] = Some(Held { channel: ch, midi, since: self.clock });
        self.asleep[voice] = false;
        self.quiet[voice] = 0;
    }

    /// A host note-off that the retuner let through.
    pub fn note_off(&mut self, midi: u8, channel: u8) {
        if !self.poly {
            self.cores[0].event(Event::NoteOff { midi });
            return;
        }
        if let Some(v) = self.holder(channel & 15, midi) {
            self.held[v] = None;
            self.cores[v].event(Event::NoteOff { midi });
        }
    }

    /// Any other host event. Controllers go to every voice, so a voice that starts later already
    /// has the bend, pressure and slide; all-off stops every voice.
    pub fn event(&mut self, ev: Event) {
        if ev == Event::AllOff {
            self.held = [None; MAX_VOICES];
        }
        for c in self.cores.iter_mut() {
            c.event(ev);
        }
    }

    /// The audio: one voice straight through, or the voices in use summed. Each voice is retuned
    /// before each step.
    pub fn render<T: Tuning>(&mut self, out: &mut [f32], retune: &mut Retuner<T>, s: RetuneSettings) {
        if !self.poly {
            for part in out.chunks_mut(STEP) {
                retune.update(&mut self.cores[0], 0, s);
                self.cores[0].render(part);
                self.clock += part.len() as u64;
            }
            return;
        }
        let sleep_after = (SLEEP_AFTER * self.fs) as usize;
        for part in out.chunks_mut(STEP) {
            let len = part.len();
            part.fill(0.0);
            for v in 0..self.voices {
                if self.asleep[v] {
                    continue;
                }
                retune.update(&mut self.cores[v], v, s);
                let buf = &mut self.scratch[v][..len];
                self.cores[v].render(buf);
                let peak = buf.iter().fold(0.0f32, |p, x| p.max(x.abs()));
                if self.held[v].is_none() && peak < SILENT {
                    self.quiet[v] += len;
                    if self.quiet[v] >= sleep_after {
                        self.asleep[v] = true;
                    }
                } else {
                    self.quiet[v] = 0;
                }
                for (o, x) in part.iter_mut().zip(buf.iter()) {
                    *o += *x;
                }
            }
            self.clock += len as u64;
        }
    }

    /// End of a block: the channels' positions for the editor, and the first voice reports for the
    /// instrument.
    pub fn end_block(&mut self, samples: usize, shared: &Shared) {
        for ch in 0..CHANNELS {
            let shown = if self.poly && self.used[ch] { self.positions[ch] as i32 + 1 } else { 0 };
            shared.channel_positions[ch].store(shown, std::sync::atomic::Ordering::Relaxed);
        }
        self.cores[0].end_block(samples, shared);
    }

    /// The FX: the first voice alone, driven by `input` (one sample per output sample), with the
    /// retune as in [`Choir::render`]. The FX is monophonic, so the voices in use stay at one.
    pub fn render_driven<T: Tuning>(&mut self, input: &[f32], out: &mut [f32], retune: &mut Retuner<T>, s: RetuneSettings) {
        let mut off = 0;
        for part in out.chunks_mut(STEP) {
            let len = part.len();
            retune.update(&mut self.cores[0], 0, s);
            self.cores[0].render_driven(&input[off..off + len], part);
            off += len;
            self.clock += len as u64;
        }
    }

    /// The first voice alone, for code that drives one [`Core`] directly (the tests).
    pub fn into_primary(self) -> Core {
        self.cores.into_iter().next().expect("a choir has cores")
    }

    /// The latency the host should compensate: the first voice's.
    pub fn latency_samples(&self) -> u32 {
        self.cores[0].latency_samples()
    }

    /// Back to the start of the lyrics, with nothing sounding.
    pub fn reset(&mut self) {
        for c in self.cores.iter_mut() {
            c.reset();
        }
        self.held = [None; MAX_VOICES];
        self.chord = [None; CHANNELS];
        self.was_playing = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_is_an_increment_of_one_over_the_syllables() {
        assert_eq!(syllable_at(0.0, 4), 0);
        assert_eq!(syllable_at(0.24, 4), 0);
        assert_eq!(syllable_at(0.25, 4), 1);
        assert_eq!(syllable_at(0.5, 4), 2);
        assert_eq!(syllable_at(0.99, 4), 3);
        assert_eq!(syllable_at(1.0, 4), 3, "the last syllable, not one past it");
        assert_eq!(syllable_at(0.7, 1), 0, "one syllable: always the first");
        assert_eq!(syllable_at(-0.5, 4), 0);
        assert_eq!(syllable_at(2.0, 4), 3);
    }
}
