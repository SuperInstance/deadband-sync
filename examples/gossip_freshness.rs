//! Gossip freshness and digest cadence: workload W2, the Rust port of
//! the Thor revisit's Sim A (naive gossip) and Sim A2 (amortised
//! digest).
//!
//! The lesson the numbers teach: the *digest cadence* decides whether
//! CRDT gossip beats MESI on bytes — a full version vector on every
//! merge loses, badly, at scale; deltas every round with the digest
//! amortised 1-in-32 wins. And neither discipline buys freshness:
//! the stale-read fraction grows with replica count under both. Plan
//! for staleness; do not let a byte win hide it.
//!
//! Full scale (K=1024, 600 rounds) takes a while in debug; run it in
//! release: `cargo run --example gossip_freshness --release`

use deadband_sync::workload::{run_gossip, DigestDiscipline, GossipConfig};

fn main() {
    println!("gossip freshness — W2, K=1024, 600 rounds, seeded (Rust)");
    println!(
        "{:<6} {:<10} {:>16} {:>16} {:>14} {:>10}",
        "N", "discipline", "MESI bytes", "CRDT bytes", "reduction", "stale"
    );
    for n in [64usize, 256, 1024, 4096] {
        for disc in [DigestDiscipline::Naive, DigestDiscipline::Amortised] {
            let r = run_gossip(GossipConfig::full(n), disc);
            let name = match disc {
                DigestDiscipline::Naive => "naive",
                DigestDiscipline::Amortised => "amortised",
            };
            println!(
                "{:<6} {:<10} {:>16} {:>16} {:>13.1}% {:>10.3}",
                r.n,
                name,
                r.mesi_bytes,
                r.crdt_bytes,
                r.traffic_reduction_pct(),
                r.stale_frac
            );
        }
    }
}
