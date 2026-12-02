//! Live check of the MTS-ESP client against whatever master is running (a host with MTS-ESP Mini,
//! say). Registers as a client, then prints once a second what the master tells it, for `secs`
//! seconds (default 20). No audio, no plugin: it's the client code the plugin uses, on its own.
//!
//!   cargo run -p chimera-plugin --example mts_probe -- 30

use chimera_plugin::mts::MtsClient;
use std::time::{Duration, Instant};

fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    let Some(client) = MtsClient::register() else {
        eprintln!("the client could not register");
        std::process::exit(1);
    };
    println!("libMTS version check: should update = {}", client.should_update_library());
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        let master = client.has_master();
        print!("master={master:<5} scale={:?} period={} map={:?}", client.scale_name(), client.period_ratio(), client.map_size());
        for midi in [57u8, 60, 61, 64, 69] {
            let st = client.retuning_in_semitones(midi, None);
            print!("  {midi}:{st:+.2}st");
        }
        println!("  filter60={}", client.should_filter_note(60, None));
        std::thread::sleep(Duration::from_secs(1));
    }
}
