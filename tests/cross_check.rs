//! Two independently written simulators agree: `examples/support/sim.rs`
//! (integer staleness, Fenwick-tree bookkeeping) reproduces workload W1
//! (`deadband_sync::workload::run_deadband`) sync for sync and byte for byte
//! on the README's seed, with the max-key local-drift estimate and no digest
//! charge.

#[path = "../examples/support/sim.rs"]
mod sim;

use deadband_sync::workload::run_deadband;
use sim::{Config, Estimate, Policy};

#[test]
fn sim_reproduces_workload_w1_exactly() {
    for delta in [0.0, 1.0, 2.0, 4.0] {
        let policy = Policy {
            estimate: if delta == 0.0 {
                Estimate::Always
            } else {
                Estimate::LocalDriftMax
            },
            delta,
            digest_every: u32::MAX,
        };
        let r = sim::run(&Config::README, &policy);
        let w = run_deadband(delta);
        assert_eq!(r.syncs, w.syncs, "syncs at delta {delta}");
        assert_eq!(r.delta_bytes, w.bytes, "bytes at delta {delta}");
    }
}
