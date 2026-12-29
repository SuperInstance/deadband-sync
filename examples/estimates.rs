//! Which divergence estimate to feed the planner: prints the README's
//! "Choosing the divergence estimate" tables.
//!
//! The workload, cost model and staleness measures are documented in
//! `examples/support/sim.rs`. Everything is seeded; the integration test
//! `tests/readme_tables.rs` checks that the README shows exactly this
//! output, and `tests/cross_check.rs` that this simulator reproduces
//! workload W1 (`examples/proving_ground.rs`) exactly.
//!
//! Run: cargo run --release --example estimates

#[path = "support/sim.rs"]
mod sim;

fn main() {
    let cfg = sim::Config::README;
    println!(
        "Workload: {} replicas, {} keys, {} rounds, {} writes per round, seed {:#x}; \
         digest every 32 syncs in the first table.\n",
        cfg.n, cfg.k, cfg.rounds, cfg.writes_per_round, cfg.seed
    );
    println!("{}", sim::main_table(&cfg));
    println!(
        "Digest cadence, versions-behind estimate at δ = {}:\n",
        sim::DIGEST_TABLE_DELTA
    );
    println!("{}", sim::digest_table(&cfg));
    println!("The 0.1.0 table, re-run by this simulator (max-key local-drift estimate, no digests charged; same syncs and bytes as W1):\n");
    println!("{}", sim::continuity_table(&cfg));
}
