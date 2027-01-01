//! Propositions 4 and 5 of "The mathematics under the fleet", run on the
//! crate's own [`SyncPlanner`]: a deadband bounds what its estimate bounds.
//!
//! One replica tracks a value `x` that changes by `step(t)` each sample; the
//! other side holds the value from the last sync. Each sample the planner is
//! fed one of three estimates, and when it is due the replica syncs (the held
//! value becomes `x`, and `plan()` resets the estimate):
//!
//! - `observe(step)`: accumulates the size of every change since the last
//!   sync. Anchored, and an upper bound on the distance (triangle inequality).
//! - `set_divergence(x − held)`: the distance from the last synced value
//!   itself. Anchored and exact.
//! - `set_divergence(x − previous sample)`: compares consecutive samples.
//!   Not anchored: drift slower than δ per sample never makes it due.
//!
//! Shared by `examples/proving_ground.rs` (which prints the table) and
//! `tests/readme_tables.rs` (which checks the README shows exactly that).

#![allow(dead_code)] // each including crate uses part of the API

use deadband_sync::SyncPlanner;

/// The deadband in every run.
pub const DELTA: f64 = 1.0;
/// Samples per run.
pub const SAMPLES: usize = 1000;

/// What the planner is fed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estimate {
    ObserveSteps,
    DistanceFromSynced,
    ConsecutiveSamples,
}

impl Estimate {
    pub const ALL: [Estimate; 3] = [
        Estimate::ObserveSteps,
        Estimate::DistanceFromSynced,
        Estimate::ConsecutiveSamples,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Estimate::ObserveSteps => "`observe(step)`: sum of changes since the last sync",
            Estimate::DistanceFromSynced => {
                "`set_divergence(x − held)`: distance from the last sync"
            }
            Estimate::ConsecutiveSamples => {
                "`set_divergence(x − previous)`: change since the previous sample"
            }
        }
    }
}

/// The input: a steady drift, or a value that swings back and forth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Drift(f64),
    Swing(f64),
}

impl Input {
    pub const ALL: [Input; 4] = [
        Input::Drift(0.3),
        Input::Drift(0.9),
        Input::Drift(1.5),
        Input::Swing(0.6),
    ];

    pub fn step(self, t: usize) -> f64 {
        match self {
            Input::Drift(r) => r,
            Input::Swing(a) => {
                if t % 2 == 0 {
                    a
                } else {
                    -a
                }
            }
        }
    }

    pub fn label(self) -> String {
        match self {
            Input::Drift(r) => format!("drift {r} per sample"),
            Input::Swing(a) => format!("swing ±{a}"),
        }
    }
}

/// One run: syncs, the largest |x − held| after any check, the last one, and
/// the first `trace_len` samples as (x, held).
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub syncs: u64,
    pub max_error: f64,
    pub final_error: f64,
    pub trace: Vec<(f64, f64)>,
}

pub fn run(estimate: Estimate, input: Input, trace_len: usize) -> Run {
    let mut planner = SyncPlanner::new(DELTA, 32);
    let (mut x, mut prev, mut held) = (0.0f64, 0.0f64, 0.0f64);
    let mut max_error = 0.0f64;
    let mut trace = Vec::new();
    for t in 0..SAMPLES {
        let step = input.step(t);
        x += step;
        match estimate {
            Estimate::ObserveSteps => planner.observe(step),
            Estimate::DistanceFromSynced => planner.set_divergence(x - held),
            Estimate::ConsecutiveSamples => planner.set_divergence(x - prev),
        }
        if planner.due() {
            planner.plan();
            held = x;
        }
        prev = x;
        let err = (x - held).abs();
        max_error = max_error.max(err);
        if t < trace_len {
            trace.push((x, held));
        }
    }
    Run {
        syncs: planner.syncs(),
        max_error,
        final_error: (x - held).abs(),
        trace,
    }
}

/// The README's anchoring table, as markdown.
pub fn table() -> String {
    let mut s = String::from(
        "| input | estimate fed to `SyncPlanner` (δ = 1) | syncs in 1,000 samples | largest error after a check | error at the end |\n\
         |---|---|---|---|---|\n",
    );
    for input in Input::ALL {
        for est in Estimate::ALL {
            let r = run(est, input, 0);
            s.push_str(&format!(
                "| {} | {} | {} | {:.2} | {:.2} |\n",
                input.label(),
                est.label(),
                r.syncs,
                r.max_error,
                r.final_error
            ));
        }
    }
    s
}
