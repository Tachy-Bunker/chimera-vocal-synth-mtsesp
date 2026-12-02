//! MTS-ESP in the event path, without a host or a master: a fake tuning stands in for the client,
//! and the core is driven as `process` drives it (events on their sample, a retune before each
//! step of the render). The client itself is in tests/mts.rs.
use std::cell::Cell;
use std::rc::Rc;

use chimera_plugin::core::{Core, Event, Prepared, Settings, Shared, Transport, VoiceParams};
use chimera_plugin::retune::{RetuneSettings, Retuner, Tuning};

const FS: f64 = 44100.0;
/// The render step the plugin uses (lib.rs `RETUNE_STEP`).
const STEP: usize = 64;

fn params() -> VoiceParams {
    VoiceParams { vibrato: 35.0, vibrato_rate: 6.0, breath: 8.0, pressed: 0.5, bright: 0.25, breathy: 0.15, rough: 0.1, fry: 0.0, glide: 0.06, ring: 0.0, restart: true, mpe: true }
}

fn core(shared: &Shared) -> Core {
    let settings = Settings::default();
    let prepared = Prepared::of(&settings, shared);
    shared.restart(FS);
    let c = Core::new(FS, &settings, &prepared, params(), shared);
    shared.adopt(prepared);
    c
}

/// A master that filters `unmapped` and retunes every key by `ratio`; it counts its questions.
struct Fake {
    unmapped: Vec<u8>,
    ratio: f64,
    asks: Rc<Cell<usize>>,
}

impl Tuning for Fake {
    fn should_filter(&self, midi: u8, _channel: Option<u8>) -> bool {
        self.unmapped.contains(&midi)
    }
    fn retuning_as_ratio(&self, _midi: u8, _channel: Option<u8>) -> f64 {
        self.asks.set(self.asks.get() + 1);
        self.ratio
    }
    fn parse_sysex(&self, _bytes: &[u8]) {}
}

fn fake(unmapped: &[u8], ratio: f64) -> (Retuner<Fake>, Rc<Cell<usize>>) {
    let asks = Rc::new(Cell::new(0));
    (Retuner::new(Fake { unmapped: unmapped.to_vec(), ratio, asks: asks.clone() }), asks)
}

const ON: RetuneSettings = RetuneSettings { enabled: true, mpe: false, continuous: true };

fn on(midi: u8) -> Event {
    Event::NoteOn { midi, velocity: 96.0, channel: 0 }
}

fn off(midi: u8) -> Event {
    Event::NoteOff { midi }
}

/// The render `process` does: each event on its sample, a retune before each step, and the
/// telemetry a block ends with. `retuner` is `None` for the plain path, which has no retune.
fn run(c: &mut Core, shared: &Shared, mut retuner: Option<&mut Retuner<Fake>>, s: RetuneSettings, events: &[(usize, Event)], samples: usize) -> Vec<f32> {
    let p = params();
    let mut out = vec![0.0f32; samples];
    let mut next = 0;
    for start in (0..samples).step_by(256) {
        let end = (start + 256).min(samples);
        c.begin_block(&p, Transport::default(), shared);
        let mut at = start;
        while next < events.len() && events[next].0 < end {
            let (t, ev) = events[next];
            next += 1;
            let t = t.max(at);
            render(c, retuner.as_deref_mut(), s, &mut out[at..t]);
            at = t;
            let accepted = match retuner.as_deref_mut() {
                Some(r) => r.accept(&ev, s),
                None => true,
            };
            if accepted {
                c.event(ev);
            }
        }
        render(c, retuner.as_deref_mut(), s, &mut out[at..end]);
        c.end_block(end - start, shared);
    }
    out
}

fn render(c: &mut Core, retuner: Option<&mut Retuner<Fake>>, s: RetuneSettings, out: &mut [f32]) {
    match retuner {
        None => c.render(out),
        Some(r) => {
            for part in out.chunks_mut(STEP) {
                r.update(c, 0, s);
                c.render(part);
            }
        }
    }
}

/// The pitch the voice is singing, from the telemetry a watched block carries (as the bend test does).
fn sung_f0(c: &mut Core, shared: &Shared, r: Option<&mut Retuner<Fake>>) -> f64 {
    shared.watch();
    run(c, shared, r, ON, &[], 8192);
    let block = std::mem::take(&mut shared.telemetry.lock().unwrap().block);
    block[3]
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |p, v| p.max(v.abs()))
}

#[test]
fn a_ratio_of_one_gives_exactly_the_plain_sound() {
    let events = [(0, on(57)), (FS as usize / 2, off(57)), (FS as usize / 2 + 300, on(60))];
    let samples = FS as usize;
    let shared = Shared::default();
    let plain = run(&mut core(&shared), &shared, None, ON, &events, samples);
    let shared = Shared::default();
    let (mut r, _) = fake(&[], 1.0);
    let retuned = run(&mut core(&shared), &shared, Some(&mut r), ON, &events, samples);
    assert!(plain == retuned, "a retune of exactly 1.0 must not change a sample");
}

#[test]
fn a_retune_moves_the_sounding_pitch_by_its_ratio() {
    let semitone = 2f64.powf(1.0 / 12.0);
    let events = [(0, on(57))];
    let samples = FS as usize;

    let shared = Shared::default();
    let mut plain = core(&shared);
    run(&mut plain, &shared, None, ON, &events, samples);
    let shared_r = Shared::default();
    let mut up = core(&shared_r);
    let (mut r, _) = fake(&[], semitone);
    run(&mut up, &shared_r, Some(&mut r), ON, &events, samples);

    assert!((up.retune() - semitone).abs() < 1e-12, "the retune is {}", up.retune());
    assert!((up.engine().voice().bend - semitone).abs() < 1e-12, "the bend is {}", up.engine().voice().bend);
    let (f_plain, f_up) = (sung_f0(&mut plain, &shared, None), sung_f0(&mut up, &shared_r, Some(&mut r)));
    let semitones = 12.0 * (f_up / f_plain).log2();
    assert!((semitones - 1.0).abs() < 0.05, "a one-semitone retune should move the voice by one semitone, got {semitones}");
}

#[test]
fn continuous_asks_at_every_step_and_note_on_asks_once_per_press() {
    let samples = 1024;
    let events = [(0, on(57)), (512, on(57))];

    let shared = Shared::default();
    let (mut r, asks) = fake(&[], 1.0);
    run(&mut core(&shared), &shared, Some(&mut r), ON, &events, samples);
    assert_eq!(asks.get(), samples / STEP, "continuous mode asks once per step");

    let shared = Shared::default();
    let (mut r, asks) = fake(&[], 1.0);
    let note_on = RetuneSettings { continuous: false, ..ON };
    run(&mut core(&shared), &shared, Some(&mut r), note_on, &events, samples);
    assert_eq!(asks.get(), 2, "note-on mode asks once for each press, not while the key is held");
}

#[test]
fn a_filtered_key_sounds_nothing() {
    let shared = Shared::default();
    let mut c = core(&shared);
    let (mut r, _) = fake(&[57], 1.0);
    let out = run(&mut c, &shared, Some(&mut r), ON, &[(0, on(57)), (FS as usize / 4, off(57))], FS as usize / 2);
    assert!(peak(&out) < 1e-3, "a note the master leaves unmapped must not sound, peak {}", peak(&out));
}

#[test]
fn the_last_retune_carries_the_release() {
    let semitone = 2f64.powf(1.0 / 12.0);
    let shared = Shared::default();
    let mut c = core(&shared);
    let (mut r, _) = fake(&[], semitone);
    run(&mut c, &shared, Some(&mut r), ON, &[(0, on(57)), (FS as usize / 4, off(57))], FS as usize / 2);
    assert!((c.engine().voice().bend - semitone).abs() < 1e-12, "the release should keep its pitch, bend {}", c.engine().voice().bend);
}

#[test]
fn a_disabled_retuner_leaves_the_pitch_alone() {
    let shared = Shared::default();
    let mut c = core(&shared);
    let (mut r, asks) = fake(&[], 1.5);
    let off_setting = RetuneSettings { enabled: false, ..ON };
    run(&mut c, &shared, Some(&mut r), off_setting, &[(0, on(57))], 4096);
    assert_eq!(asks.get(), 0, "no questions while disabled");
    assert_eq!(c.retune(), 1.0);
}
