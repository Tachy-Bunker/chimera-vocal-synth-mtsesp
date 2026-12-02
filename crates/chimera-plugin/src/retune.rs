//! MTS-ESP in the plugin's event path: which host notes sound, and how far the pitch that's sounding
//! is retuned. The client API itself is in [`crate::mts`]; the pitch goes through the core's bend
//! ([`Core::set_retune`]). See docs/mts-esp.md.

use crate::core::{Core, Event, MAX_VOICES};
use crate::mts::MtsClient;

/// How the plugin uses MTS-ESP, from its parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RetuneSettings {
    /// follow the master's tuning (off: no queries, no filter, 12-TET)
    pub enabled: bool,
    /// MPE is on: the channel says nothing about the key, so the client gets none (its step 6)
    pub mpe: bool,
    /// retune while the note sounds, not only when it starts
    pub continuous: bool,
}

/// What the retuner asks of the client. A trait so the logic can be tested without a master.
pub trait Tuning {
    /// Whether a note-on for this key should sound nothing (the master leaves it unmapped).
    fn should_filter(&self, midi: u8, channel: Option<u8>) -> bool;
    /// The key's tuning as a frequency ratio to 12-TET (1.0: no change).
    fn retuning_as_ratio(&self, midi: u8, channel: Option<u8>) -> f64;
    /// A MIDI SysEx message, for the local tuning.
    fn parse_sysex(&self, bytes: &[u8]);
}

impl Tuning for MtsClient {
    fn should_filter(&self, midi: u8, channel: Option<u8>) -> bool {
        self.should_filter_note(midi, channel)
    }
    fn retuning_as_ratio(&self, midi: u8, channel: Option<u8>) -> f64 {
        MtsClient::retuning_as_ratio(self, midi, channel)
    }
    fn parse_sysex(&self, bytes: &[u8]) {
        self.parse_midi_data(bytes)
    }
}

/// With no client (it couldn't be registered), nothing is filtered and nothing is retuned.
impl Tuning for Option<MtsClient> {
    fn should_filter(&self, midi: u8, channel: Option<u8>) -> bool {
        self.as_ref().is_some_and(|c| c.should_filter(midi, channel))
    }
    fn retuning_as_ratio(&self, midi: u8, channel: Option<u8>) -> f64 {
        self.as_ref().map_or(1.0, |c| c.retuning_as_ratio(midi, channel))
    }
    fn parse_sysex(&self, bytes: &[u8]) {
        if let Some(c) = self.as_ref() {
            c.parse_sysex(bytes)
        }
    }
}

/// The plugin's MTS-ESP state. Lives on the audio thread: nothing here allocates.
pub struct Retuner<T: Tuning> {
    tuning: T,
    /// note-ons the master filtered, by key: their note-offs are dropped too
    filtered: [bool; 128],
    /// per voice: the key, its channel and the press that the last ratio was asked for
    last: [Option<(u8, Option<u8>, u32)>; MAX_VOICES],
}

impl<T: Tuning> Retuner<T> {
    pub fn new(tuning: T) -> Self {
        Self { tuning, filtered: [false; 128], last: [None; MAX_VOICES] }
    }

    /// Whether a host event reaches the core. A note-on the master filters sounds nothing, and
    /// so does its note-off.
    pub fn accept(&mut self, ev: &Event, s: RetuneSettings) -> bool {
        match *ev {
            Event::NoteOn { midi, channel, .. } => {
                let filtered = s.enabled && self.tuning.should_filter(midi, (!s.mpe).then_some(channel));
                self.filtered[midi as usize & 127] = filtered;
                !filtered
            }
            Event::NoteOff { midi } => !std::mem::take(&mut self.filtered[midi as usize & 127]),
            Event::AllOff => {
                self.filtered = [false; 128];
                true
            }
            _ => true,
        }
    }

    /// Before the core renders: retune the pitch that's sounding on `voice`. Continuous mode asks the
    /// client every time; otherwise only when the key or its press changes. With nothing sounding, the
    /// last retune stays, so a release keeps its pitch.
    pub fn update(&mut self, core: &mut Core, voice: usize, s: RetuneSettings) {
        if !s.enabled {
            self.last[voice] = None;
            core.set_retune(1.0);
            return;
        }
        let Some((midi, channel)) = core.pitch_key() else { return };
        let channel = if s.mpe { None } else { channel };
        let key = (midi, channel, core.presses());
        if !s.continuous && self.last[voice] == Some(key) {
            return;
        }
        self.last[voice] = Some(key);
        core.set_retune(self.tuning.retuning_as_ratio(midi, channel));
    }

    /// A host SysEx message (client step 8).
    pub fn sysex(&self, bytes: &[u8]) {
        self.tuning.parse_sysex(bytes)
    }

    /// Back to nothing held and nothing asked: after a reset.
    pub fn reset(&mut self) {
        self.filtered = [false; 128];
        self.last = [None; MAX_VOICES];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A master that filters keys in `unmapped` and retunes by a fixed ratio per key.
    struct Fake {
        unmapped: Vec<u8>,
        ratio: f64,
        asks: RefCell<usize>,
    }

    impl Tuning for Fake {
        fn should_filter(&self, midi: u8, _channel: Option<u8>) -> bool {
            self.unmapped.contains(&midi)
        }
        fn retuning_as_ratio(&self, _midi: u8, _channel: Option<u8>) -> f64 {
            *self.asks.borrow_mut() += 1;
            self.ratio
        }
        fn parse_sysex(&self, _bytes: &[u8]) {}
    }

    fn fake(unmapped: &[u8]) -> Retuner<Fake> {
        Retuner::new(Fake { unmapped: unmapped.to_vec(), ratio: 1.5, asks: RefCell::new(0) })
    }

    const ON: RetuneSettings = RetuneSettings { enabled: true, mpe: false, continuous: true };

    fn note_on(midi: u8) -> Event {
        Event::NoteOn { midi, velocity: 100.0, channel: 2 }
    }

    #[test]
    fn an_unmapped_key_sounds_nothing_and_neither_does_its_note_off() {
        let mut r = fake(&[61]);
        assert!(!r.accept(&note_on(61), ON));
        assert!(!r.accept(&Event::NoteOff { midi: 61 }, ON));
        // a mapped key is untouched, and so is a later note-off for it
        assert!(r.accept(&note_on(62), ON));
        assert!(r.accept(&Event::NoteOff { midi: 62 }, ON));
    }

    #[test]
    fn a_disabled_retuner_filters_nothing() {
        let mut r = fake(&[61]);
        let off = RetuneSettings { enabled: false, ..ON };
        assert!(r.accept(&note_on(61), off));
        assert!(r.accept(&Event::NoteOff { midi: 61 }, off));
    }

    #[test]
    fn all_off_forgets_the_filtered_notes() {
        let mut r = fake(&[61]);
        assert!(!r.accept(&note_on(61), ON));
        assert!(r.accept(&Event::AllOff, ON));
        // the note-off after a stop is the host's, and it passes as it always did
        assert!(r.accept(&Event::NoteOff { midi: 61 }, ON));
    }

    #[test]
    fn with_no_client_nothing_is_filtered_or_retuned() {
        let none: Option<MtsClient> = None;
        assert!(!none.should_filter(60, Some(0)));
        assert_eq!(none.retuning_as_ratio(60, Some(0)), 1.0);
    }
}
