//! The voices (docs/polyphony.md): chords sing one syllable, channels sing at their own pace, a
//! position moved during a note waits for the next one, voices are stolen oldest first, and the
//! other modes use the first voice alone.
use chimera_plugin::choir::{CHANNELS, Canon, Choir};
use chimera_plugin::core::{Core, Event, MAX_VOICES, Mode, Prepared, Settings, Shared, Transport, VoiceParams};
use chimera_plugin::mts::MtsClient;
use chimera_plugin::retune::{RetuneSettings, Retuner};

const FS: f64 = 44100.0;

fn params() -> VoiceParams {
    VoiceParams { vibrato: 35.0, vibrato_rate: 6.0, breath: 8.0, pressed: 0.5, bright: 0.25, breathy: 0.15, rough: 0.1, fry: 0.0, glide: 0.06, ring: 0.0, restart: true, mpe: true }
}

fn ms(t: f64) -> usize {
    (t * FS / 1000.0) as usize
}

/// A choir of [`MAX_VOICES`] voices on `shared`, singing the default lyrics.
fn choir(shared: &Shared) -> Choir {
    let settings = Settings::default();
    let prepared = Prepared::of(&settings, shared);
    shared.restart(FS);
    let cores = (0..MAX_VOICES).map(|_| Core::new(FS, &settings, &prepared, params(), shared)).collect();
    let c = Choir::new(cores, FS);
    shared.adopt(prepared);
    c
}

fn canon(voices: usize, positions: &[(usize, f32)]) -> Canon {
    let mut p = [0.0; CHANNELS];
    for &(ch, v) in positions {
        p[ch] = v;
    }
    Canon { voices, positions: p, restart: false }
}

/// The position that points at syllable `k` of `n`: the middle of its 1/n step.
fn at(k: usize, n: usize) -> f32 {
    (k as f32 + 0.5) / n as f32
}

#[derive(Clone, Copy)]
enum Ev {
    On(u8, u8),
    Off(u8, u8),
}

/// Run `samples` as the plugin does: the block's canon, each event on its sample, and the rendering
/// in steps, with the MTS-ESP retuner off.
fn run(c: &mut Choir, shared: &Shared, canon: Canon, events: &[(usize, Ev)], samples: usize) -> Vec<f32> {
    let p = params();
    let mut retune = Retuner::new(None::<MtsClient>);
    let s = RetuneSettings { enabled: false, mpe: false, continuous: true };
    let mut out = vec![0.0f32; samples];
    let mut next = 0;
    for start in (0..samples).step_by(256) {
        let end = (start + 256).min(samples);
        c.begin_block(&p, Transport::default(), shared, canon);
        let mut at_ = start;
        while next < events.len() && events[next].0 < end {
            let (t, ev) = events[next];
            next += 1;
            let t = t.max(at_);
            c.render(&mut out[at_..t], &mut retune, s);
            at_ = t;
            match ev {
                Ev::On(m, ch) => c.note_on(m, 96.0, ch),
                Ev::Off(m, ch) => c.note_off(m, ch),
            }
        }
        c.render(&mut out[at_..end], &mut retune, s);
        c.end_block(end - start, shared);
    }
    out
}

/// The same events through one plain [`Core`], block by block, as before the voices existed.
fn run_plain(c: &mut Core, shared: &Shared, events: &[(usize, Ev)], samples: usize) -> Vec<f32> {
    let p = params();
    let mut out = vec![0.0f32; samples];
    let mut next = 0;
    for start in (0..samples).step_by(256) {
        let end = (start + 256).min(samples);
        c.begin_block(&p, Transport::default(), shared);
        let mut at_ = start;
        while next < events.len() && events[next].0 < end {
            let (t, ev) = events[next];
            next += 1;
            let t = t.max(at_);
            c.render(&mut out[at_..t]);
            at_ = t;
            c.event(match ev {
                Ev::On(m, ch) => Event::NoteOn { midi: m, velocity: 96.0, channel: ch },
                Ev::Off(m, _) => Event::NoteOff { midi: m },
            });
        }
        c.render(&mut out[at_..end]);
        c.end_block(end - start, shared);
    }
    out
}

fn lyric_count(c: &Choir) -> usize {
    c.voice(0).lyric_count()
}

#[test]
fn one_voice_is_exactly_the_plain_core() {
    let events = [(0, Ev::On(57, 0)), (ms(500.0), Ev::Off(57, 0)), (ms(577.0), Ev::On(60, 0)), (ms(1000.0), Ev::On(64, 0)), (ms(1500.0), Ev::Off(60, 0)), (ms(1600.0), Ev::Off(64, 0))];
    let samples = FS as usize * 2;

    let shared_plain = Shared::default();
    let settings = Settings::default();
    let prepared = Prepared::of(&settings, &shared_plain);
    shared_plain.restart(FS);
    let mut plain = Core::new(FS, &settings, &prepared, params(), &shared_plain);
    shared_plain.adopt(prepared);
    let expected = run_plain(&mut plain, &shared_plain, &events, samples);

    let shared = Shared::default();
    let mut c = choir(&shared);
    let got = run(&mut c, &shared, canon(1, &[]), &events, samples);
    assert!(got == expected, "one voice must sound exactly as the plain core does");
}

#[test]
fn a_chord_sings_one_syllable_and_the_next_chord_the_next() {
    let shared = Shared::default();
    let mut c = choir(&shared);
    let samples = ms(800.0) as usize;
    let events = [(0, Ev::On(60, 0)), (0, Ev::On(64, 0)), (ms(10.0), Ev::On(67, 0)), (ms(500.0), Ev::On(72, 0))];
    run(&mut c, &shared, canon(4, &[]), &events, samples);

    for v in 0..3 {
        assert_eq!(c.voice(v).singer().sung(), Some(0), "chord voice {v} sings the first syllable");
    }
    assert_eq!(c.voice(3).singer().sung(), Some(1), "the next group sings the next syllable");
}

#[test]
fn channels_sing_at_their_own_pace() {
    let shared = Shared::default();
    let mut c = choir(&shared);
    let n = lyric_count(&c);
    let pos = [(1, at(2, n))];
    // channel 0 starts at syllable 0, channel 1 at syllable 2
    run(&mut c, &shared, canon(2, &pos), &[(0, Ev::On(60, 0))], ms(50.0) as usize);
    assert_eq!(c.voice(0).singer().sung(), Some(0));
    run(&mut c, &shared, canon(2, &pos), &[(0, Ev::On(62, 1))], ms(60.0) as usize);
    assert_eq!(c.voice(1).singer().sung(), Some(2), "channel 2 starts at its position");
    // both release, then each channel sings its next syllable
    run(&mut c, &shared, canon(2, &pos), &[(0, Ev::Off(60, 0)), (ms(40.0), Ev::Off(62, 1)), (ms(100.0), Ev::On(64, 0)), (ms(200.0), Ev::On(65, 1))], ms(400.0) as usize);
    assert_eq!(c.voice(0).singer().sung(), Some(1), "channel 1 advanced by one of its own notes");
    assert_eq!(c.voice(1).singer().sung(), Some(3), "channel 2 advanced by its own");
}

#[test]
fn a_position_moved_during_a_note_waits_for_the_next_note() {
    let shared = Shared::default();
    let mut c = choir(&shared);
    let n = lyric_count(&c);
    run(&mut c, &shared, canon(2, &[]), &[(0, Ev::On(60, 0))], ms(100.0) as usize);
    assert_eq!(c.voice(0).singer().sung(), Some(0));
    // moved while the note sounds: the note keeps its syllable
    run(&mut c, &shared, canon(2, &[(0, at(2, n))]), &[], ms(100.0) as usize);
    assert_eq!(c.voice(0).singer().sung(), Some(0), "the sounding note doesn't switch");
    // the next note of the channel starts at the moved position
    run(&mut c, &shared, canon(2, &[(0, at(2, n))]), &[(0, Ev::Off(60, 0)), (ms(100.0), Ev::On(64, 0))], ms(200.0) as usize);
    assert_eq!(c.voice(0).singer().sung(), Some(2), "the next note loads the position");
}

#[test]
fn with_one_voice_a_moved_position_is_the_next_syllable() {
    let shared = Shared::default();
    let mut c = choir(&shared);
    let n = lyric_count(&c);
    run(&mut c, &shared, canon(1, &[(5, at(3, n))]), &[(0, Ev::On(60, 0))], ms(50.0) as usize);
    assert_eq!(c.voice(0).singer().sung(), Some(3), "one voice: the position is the instrument's");
}

#[test]
fn the_oldest_voice_is_stolen_when_all_are_busy() {
    let shared = Shared::default();
    let mut c = choir(&shared);
    let events = [(0, Ev::On(60, 0)), (ms(200.0), Ev::On(62, 0)), (ms(400.0), Ev::On(64, 0))];
    run(&mut c, &shared, canon(2, &[]), &events, ms(500.0) as usize);
    assert_eq!(c.voice(0).singer().sounding_note(), Some(64), "the oldest (60) gave way");
    assert_eq!(c.voice(1).singer().sounding_note(), Some(62));
}

#[test]
fn other_modes_use_the_first_voice_alone() {
    let shared = Shared::default();
    let mut c = choir(&shared);
    shared.edit(|p| p.mode = Some(Mode::Play));
    run(&mut c, &shared, canon(4, &[]), &[(0, Ev::On(60, 0))], ms(100.0) as usize);
    assert_eq!(c.voice(0).pitch_key(), Some((60, Some(0))));
    assert_eq!(c.voice(1).pitch_key(), None, "the other voices stay silent in Play");
}

#[test]
fn a_channels_place_is_published_for_the_editor() {
    let shared = Shared::default();
    let mut c = choir(&shared);
    let n = lyric_count(&c);
    let pos = [(1, at(2, n))];
    run(&mut c, &shared, canon(2, &pos), &[(0, Ev::On(60, 0))], ms(50.0) as usize);
    use std::sync::atomic::Ordering::Relaxed;
    assert_eq!(shared.channel_positions[1].load(Relaxed), 3, "channel 2 is in use at syllable 2 (shown as 3)");
    assert_eq!(shared.channel_positions[0].load(Relaxed), 2, "channel 1 played one note: its next is syllable 1 (shown as 2)");
    assert_eq!(shared.channel_positions[5].load(Relaxed), 0, "a channel never used is not shown");
}

#[test]
fn a_silent_voice_sleeps_and_a_note_wakes_it() {
    let shared = Shared::default();
    let mut c = choir(&shared);
    // one note, then silence long enough for the release to finish: the voice sleeps
    run(&mut c, &shared, canon(4, &[]), &[(0, Ev::On(60, 0)), (ms(100.0), Ev::Off(60, 0))], ms(2000.0) as usize);
    for v in 0..4 {
        assert!(c.asleep(v), "voice {v} is silent and sleeps");
    }
    // a note wakes the voice it lands on, and the sound comes back
    let out = run(&mut c, &shared, canon(4, &[]), &[(0, Ev::On(64, 0))], ms(200.0) as usize);
    assert!(!c.asleep(0), "the note woke voice 0");
    assert!(out.iter().any(|x| x.abs() > 1e-3), "and the voice sounds again");
}

