//! Basic use: one planner per peer.
//!
//! A replica observes change magnitudes as its state drifts; the
//! planner decides when a sync is due and what it must carry. Your
//! transport executes the plan — the planner moves no bytes.
//!
//! Run: `cargo run --example basic`

use deadband_sync::{SyncPlan, SyncPlanner};

fn main() {
    let mut peer = SyncPlanner::new(2.0, 32); // δ=2, digest every 32 syncs
    let drift = [0.4, 0.9, 0.3, 1.1, 0.2, 2.5, 0.6, 1.9];
    for (step, &m) in drift.iter().enumerate() {
        peer.observe(m);
        if peer.due() {
            match peer.plan() {
                SyncPlan::Delta => println!("step {step}: sync deltas only"),
                SyncPlan::FullDigest => {
                    println!("step {step}: sync deltas + version-vector digest")
                }
            }
        } else {
            println!(
                "step {step}: divergence {:.1} < δ — stay silent",
                peer.divergence()
            );
        }
    }
    println!(
        "planned {} syncs, {} of them full digests",
        peer.syncs(),
        peer.digests()
    );
}
