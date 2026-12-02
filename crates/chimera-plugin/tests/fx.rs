//! The FX core (`Core::set_fx`): the oscillator is off, so it makes no sound on its own, and the host's
//! input, sung through the tract, is what comes out.
use chimera_plugin::core::{Core, Event, Prepared, Settings, Shared, Transport, VoiceParams};

const FS: f64 = 48000.0;

fn params() -> VoiceParams {
    VoiceParams { vibrato: 35.0, vibrato_rate: 6.0, breath: 8.0, pressed: 0.5, bright: 0.25, breathy: 0.15, rough: 0.1, fry: 0.0, glide: 0.06, ring: 0.0, restart: true, mpe: true }
}

fn fx_core(shared: &Shared) -> Core {
    let settings = Settings::default();
    let prepared = Prepared::of(&settings, shared);
    shared.restart(FS);
    let mut c = Core::new(FS, &settings, &prepared, params(), shared);
    c.set_fx(true);
    shared.adopt(prepared);
    c
}

/// Render `input` through the FX core in blocks of 512, with `on` held from the start.
fn run(c: &mut Core, shared: &Shared, input: &[f32], on: bool) -> Vec<f32> {
    if on {
        c.event(Event::NoteOn { midi: 60, velocity: 96.0, channel: 0 });
    }
    let mut out = vec![0.0f32; input.len()];
    for (x, y) in input.chunks(512).zip(out.chunks_mut(512)) {
        c.begin_block(&params(), Transport::default(), shared);
        c.render_driven(x, y);
        c.end_block(y.len(), shared);
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |p, v| if v.is_finite() { p.max(v.abs()) } else { f32::INFINITY })
}

#[test]
fn with_no_input_the_fx_is_silent_even_with_a_note() {
    let shared = Shared::default();
    let mut c = fx_core(&shared);
    let silence = vec![0.0f32; FS as usize / 2];
    let out = run(&mut c, &shared, &silence, true);
    // after the start-up (a quarter second): the steady state
    let steady = &out[FS as usize / 4..];
    assert!(peak(steady) < 1e-3, "no oscillator: silence in gives silence out, peak {:.2e}", peak(steady));
}

#[test]
fn the_host_input_is_sung_through_the_tract() {
    let shared = Shared::default();
    let mut c = fx_core(&shared);
    let n = FS as usize / 2;
    let saw: Vec<f32> = (0..n).map(|i| (2.0 * ((i as f64 * 110.0 / FS) % 1.0) - 1.0) as f32 * 0.5).collect();
    let out = run(&mut c, &shared, &saw, true);
    assert!(out.iter().all(|x| x.is_finite()), "the output stays finite");
    assert!(peak(&out) > 0.01, "the input comes out, peak {:.2e}", peak(&out));
}
