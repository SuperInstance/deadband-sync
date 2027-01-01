//! The README's "Choosing the divergence estimate" tables are exactly what
//! `examples/estimates.rs` prints, and its anchoring table is exactly what
//! `examples/proving_ground.rs` prints.
//!
//! If this fails after an intended change to the simulator, regenerate the
//! tables with `cargo run --release --example estimates`, paste them into
//! README.md, and say why in CHANGELOG.md.

#[path = "../examples/support/sim.rs"]
mod sim;

fn readme() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/README.md")).unwrap()
}

#[test]
fn estimate_table_matches_readme() {
    let t = sim::main_table(&sim::Config::README);
    assert!(
        readme().contains(&t),
        "README estimate table is stale:\n{t}"
    );
}

#[test]
fn digest_table_matches_readme() {
    let t = sim::digest_table(&sim::Config::README);
    assert!(readme().contains(&t), "README digest table is stale:\n{t}");
}

#[path = "../examples/support/anchoring.rs"]
mod anchoring;

/// The README's anchoring table (Propositions 4 and 5) is exactly what
/// `examples/proving_ground.rs` prints.
#[test]
fn anchoring_table_matches_readme() {
    let t = anchoring::table();
    assert!(
        readme().contains(&t),
        "README anchoring table is stale:\n{t}"
    );
}

/// The claims the README draws from that table.
#[test]
fn anchored_estimates_stay_below_delta_and_consecutive_does_not() {
    use anchoring::{run, Estimate, Input, DELTA};
    for input in Input::ALL {
        for est in [Estimate::ObserveSteps, Estimate::DistanceFromSynced] {
            assert!(run(est, input, 0).max_error < DELTA, "{est:?} {input:?}");
        }
    }
    let slow = run(Estimate::ConsecutiveSamples, Input::Drift(0.3), 0);
    assert_eq!(slow.syncs, 0);
    assert!(slow.final_error > 299.0);
}
