//! Can voices render on worker threads in step with the audio thread? Renders N airway voices for
//! 2 s at 48 kHz, one after another on one thread, and then with each voice on its own worker, the
//! audio thread waiting for all of them after every 128-sample block (a spin barrier, as a plugin
//! would use). Reports the real-time share and the barrier's cost per block:
//! `cargo run --release -p chimera --example parallel_voices`.
use chimera::anatomy::human::BODY_MALE;
use chimera::control::score::Gesture;
use chimera::voice::human_voice::{HumanVoice, SourcePatch};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const FS: f64 = 48000.0;
const BLOCK: usize = 128;
const SECS: f64 = 2.0;

fn phrase() -> Vec<Gesture> {
    let root = env!("CARGO_MANIFEST_DIR");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{root}/tests/golden/voice.json")).unwrap()).unwrap();
    let s = v.as_array().unwrap().iter().find(|s| s["name"] == "speech-male").unwrap();
    serde_json::from_value(s["ops"][0]["gestures"].clone()).unwrap()
}

fn voice(f0: f64) -> HumanVoice {
    let mut v = HumanVoice::new(FS, BODY_MALE, 2);
    v.set_source(&SourcePatch::f0(f0));
    let mut g = phrase();
    for x in g.iter_mut() {
        x.t0 += 0.03;
        x.t1 += 0.03;
    }
    v.schedule(&g);
    v.set_gate(1.0);
    v
}

fn serial(n: usize) -> f64 {
    let mut voices: Vec<HumanVoice> = (0..n).map(|i| voice(110.0 * (1.0 + 0.01 * i as f64))).collect();
    let mut out = vec![0.0f32; BLOCK];
    let blocks = (FS * SECS) as usize / BLOCK;
    let t = Instant::now();
    for _ in 0..blocks {
        for v in voices.iter_mut() {
            v.render(&mut out);
        }
    }
    t.elapsed().as_secs_f64()
}

/// Workers wait on `ticket` for the next block, render it, and count themselves into `done`.
fn parallel(n: usize) -> (f64, f64) {
    let ticket = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicUsize::new(0));
    let blocks = (FS * SECS) as usize / BLOCK;
    let mut handles = Vec::new();
    for i in 0..n {
        let (ticket, done) = (ticket.clone(), done.clone());
        let mut v = voice(110.0 * (1.0 + 0.01 * i as f64));
        handles.push(std::thread::spawn(move || {
            let mut out = vec![0.0f32; BLOCK];
            let mut seen = 0;
            loop {
                let g = loop {
                    let g = ticket.load(Ordering::Acquire);
                    if g != seen {
                        break g;
                    }
                    std::hint::spin_loop();
                };
                if g == usize::MAX {
                    break;
                }
                seen = g;
                v.render(&mut out);
                done.fetch_add(1, Ordering::Release);
            }
        }));
    }
    let t = Instant::now();
    let mut barrier_ns = 0u128;
    for b in 1..=blocks {
        let before = Instant::now();
        done.store(0, Ordering::Relaxed);
        ticket.store(b, Ordering::Release);
        while done.load(Ordering::Acquire) < n {
            std::hint::spin_loop();
        }
        barrier_ns += before.elapsed().as_nanos();
    }
    let total = t.elapsed().as_secs_f64();
    ticket.store(usize::MAX, Ordering::Release);
    for h in handles {
        h.join().unwrap();
    }
    (total, barrier_ns as f64 / blocks as f64 / 1000.0)
}

/// The sync floor: the same ticket and done handshake with no rendering at all.
fn floor(n: usize) -> f64 {
    let ticket = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicUsize::new(0));
    let blocks = (FS * SECS) as usize / BLOCK;
    let mut handles = Vec::new();
    for _ in 0..n {
        let (ticket, done) = (ticket.clone(), done.clone());
        handles.push(std::thread::spawn(move || {
            let mut seen = 0;
            loop {
                let g = loop {
                    let g = ticket.load(Ordering::Acquire);
                    if g != seen {
                        break g;
                    }
                    std::hint::spin_loop();
                };
                if g == usize::MAX {
                    break;
                }
                seen = g;
                done.fetch_add(1, Ordering::Release);
            }
        }));
    }
    let t = Instant::now();
    for b in 1..=blocks {
        done.store(0, Ordering::Relaxed);
        ticket.store(b, Ordering::Release);
        while done.load(Ordering::Acquire) < n {
            std::hint::spin_loop();
        }
    }
    let total = t.elapsed().as_secs_f64();
    ticket.store(usize::MAX, Ordering::Release);
    for h in handles {
        h.join().unwrap();
    }
    total * 1e6 / blocks as f64
}

fn main() {
    let budget_ms = 1000.0 * BLOCK as f64 / FS;
    println!("block {BLOCK} samples at {FS} Hz: budget {budget_ms:.2} ms per block, {SECS} s rendered");
    for n in [1, 2, 4, 8] {
        let s = serial(n);
        let (p, barrier_us) = parallel(n);
        println!(
            "{n} voices: serial {:5.1}% of one core | parallel {:5.1}% wall, {:.0} us per block in the barrier",
            100.0 * s / SECS,
            100.0 * p / SECS,
            barrier_us
        );
        println!("         sync floor with {n} workers and no rendering: {:.0} us per block", floor(n));
    }
}
