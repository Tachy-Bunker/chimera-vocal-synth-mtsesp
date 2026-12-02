//! What the voices cost: the choir rendering one second of audio at 48 kHz, with 1, 4 and 8 voices
//! sounding, and with 8 voices in use but only one sounding (the others sleep).
//!
//!   cargo run --release -p chimera-plugin --example poly_cost

use std::time::Instant;

use chimera_plugin::choir::{Canon, Choir};
use chimera_plugin::core::{Core, MAX_VOICES, Prepared, Settings, Shared, Transport, VoiceParams};
use chimera_plugin::retune::{RetuneSettings, Retuner};
use chimera_plugin::mts::MtsClient;

const FS: f64 = 48000.0;
const BLOCK: usize = 512;

fn params() -> VoiceParams {
    VoiceParams { vibrato: 35.0, vibrato_rate: 6.0, breath: 8.0, pressed: 0.5, bright: 0.25, breathy: 0.15, rough: 0.1, fry: 0.0, glide: 0.06, ring: 0.0, restart: true, mpe: true }
}

fn choir(shared: &Shared) -> Choir {
    let settings = Settings::default();
    let prepared = Prepared::of(&settings, shared);
    shared.restart(FS);
    let cores = (0..MAX_VOICES).map(|_| Core::new(FS, &settings, &prepared, params(), shared)).collect();
    let c = Choir::new(cores, FS);
    shared.adopt(prepared);
    c
}

/// Render one second with `keys` held on channel 0 from the start, in blocks as the host does.
fn second(c: &mut Choir, shared: &Shared, voices: usize, keys: &[u8], out: &mut [f32]) -> f64 {
    let canon = Canon { voices, positions: [0.0; 16], restart: false };
    let mut retune = Retuner::new(None::<MtsClient>);
    let s = RetuneSettings { enabled: false, mpe: false, continuous: true };
    let t = Instant::now();
    let mut first = true;
    for block in out.chunks_mut(BLOCK) {
        c.begin_block(&params(), Transport { playing: true, position: Some(0.0), beats: None, tempo: None, samples: block.len() }, shared, canon);
        if first {
            for &k in keys {
                c.note_on(k, 96.0, 0);
            }
            first = false;
        }
        c.render(block, &mut retune, s);
        c.end_block(block.len(), shared);
    }
    t.elapsed().as_secs_f64()
}

fn main() {
    let mut out = vec![0.0f32; FS as usize];
    for (name, voices, keys) in [
        ("1 voice, 1 sounding", 1usize, vec![60u8]),
        ("4 voices, 4 sounding", 4, vec![60, 64, 67, 72]),
        ("8 voices, 8 sounding", 8, vec![60, 62, 64, 65, 67, 69, 71, 72]),
        ("8 voices, 1 sounding", 8, vec![60]),
    ] {
        let shared = Shared::default();
        let mut c = choir(&shared);
        // warm up: the first second includes the attack
        second(&mut c, &shared, voices, &keys, &mut out);
        let dt = second(&mut c, &shared, voices, &keys, &mut out);
        println!("{name:<24} {:5.1}% of one core in real time", 100.0 * dt);
    }
}
