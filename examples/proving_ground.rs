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
//! It then prints the README's anchoring table (Propositions 4 and 5 of
//! "The mathematics under the fleet", run on `SyncPlanner` itself; see
//! `examples/support/anchoring.rs`), which `tests/readme_tables.rs` checks
//! against the README. With the argument `json` it prints only the data the
//! anchoring figure is drawn from (`docs/figures/make_figures.py`).
//!
//! Run: `cargo run --example proving_ground --release`

use deadband_sync::workload::run_deadband;

#[path = "support/anchoring.rs"]
mod anchoring;

fn json() {
    use anchoring::{run, Estimate, Input};
    let mut parts = Vec::new();
    for est in Estimate::ALL {
        let r = run(est, Input::Drift(0.3), 40);
        let pts: Vec<String> = r
            .trace
            .iter()
            .map(|(x, h)| format!("[{x:.4},{h:.4}]"))
            .collect();
        parts.push(format!("\"{est:?}\":[{}]", pts.join(",")));
    }
    println!(
        "{{\"delta\":{},\"drift\":0.3,{}}}",
        anchoring::DELTA,
        parts.join(",")
    );
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("json") {
        json();
        return;
    }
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
    println!();
    println!(
        "anchoring: one replica, δ = {}, {} samples (Propositions 4 and 5)",
        anchoring::DELTA,
        anchoring::SAMPLES
    );
    println!();
    print!("{}", anchoring::table());
    println!();
    println!(
        "size_of::<SyncPlanner>() = {} bytes on this target",
        std::mem::size_of::<deadband_sync::SyncPlanner>()
    );
}
