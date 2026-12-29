//! Proving ground: regenerate the README's deadband table from this
//! crate's own code.
//!
//! Workload W1 (see `deadband_sync::workload` and `docs/PREREG.md`):
//! N=512 replicas track a shared K=256 vector under Gaussian drift
//! for 2,000 rounds; a replica syncs only when its SyncPlanner says
//! due. The table below is the one in the README — if the printed
//! numbers ever differ from the README, the README is stale, because
//! `tests/reproduction.rs` pins these exact outputs.
//!
//! Run: `cargo run --example proving_ground --release`

use deadband_sync::workload::run_deadband;

fn main() {
    println!("deadband sweep — W1, N=512, K=256, 2000 rounds, seeded (Rust)");
    println!(
        "{:<6} {:>14} {:>10} {:>22} {:>10}",
        "delta", "bytes", "vs δ=0", "p95 per-node staleness", "syncs"
    );
    let base = run_deadband(0.0);
    for d in [0.0, 1.0, 2.0, 4.0] {
        let r = run_deadband(d);
        let ratio = base.bytes as f64 / r.bytes.max(1) as f64;
        println!(
            "{:<6} {:>14} {:>9.1}x {:>22.2} {:>10}",
            r.delta, r.bytes, ratio, r.p95_staleness, r.syncs
        );
    }
}
