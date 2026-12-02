//! How many nodes each tube of the human airway has, at its simulation rate (96 kHz, the voice at 2x).
//! `cargo run --release -p chimera --example tube_nodes`
use chimera::anatomy::human::BODY_MALE;
use chimera::voice::human_airway::HumanAirway;

fn main() {
    let air = HumanAirway::new(96000.0, BODY_MALE);
    let t = [("trachea", air.trachea.n), ("pharynx", air.pharynx.n), ("oral", air.oral.n), ("nasal", air.nasal.n), ("piriform", air.fossa.n)];
    let total: usize = t.iter().map(|x| x.1).sum();
    for (name, n) in t {
        println!("{name:<9} {n:>3} sections ({:.0}%)", 100.0 * n as f64 / total as f64);
    }
    println!("total {total} sections; the network has {} nodes and {} branches", air.net.n_nodes, air.net.n_branches);
}
