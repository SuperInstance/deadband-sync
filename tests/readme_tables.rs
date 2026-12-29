//! The README's "Choosing the divergence estimate" tables are exactly what
//! `examples/estimates.rs` prints.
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
