//! Invariants of the divergence-estimate simulator (`examples/support/sim.rs`), and a brute-force cross-check
//! of its bookkeeping (Fenwick-tree key counts, latest-foreign-write times).

#[path = "../examples/support/sim.rs"]
mod sim;

use deadband_sync::{SyncPlan, SyncPlanner};
use sim::{Config, Estimate, Policy, Report, Rng};

const SMALL: Config = Config {
    n: 16,
    k: 8,
    rounds: 120,
    writes_per_round: 3,
    seed: 42,
    sample_every: 1,
    header_bytes: 64,
    key_bytes: 16,
    digest_entry_bytes: 8,
    track_values: true,
};

fn pol(estimate: Estimate, delta: f64, digest_every: u32) -> Policy {
    Policy {
        estimate,
        delta,
        digest_every,
    }
}

/// Straightforward re-implementation: keeps the whole write log and scans it.
/// Supports the estimates whose decisions are integer-valued.
fn brute_force(cfg: &Config, policy: &Policy) -> Report {
    let mut rng = Rng::new(cfg.seed);
    let mut log: Vec<(usize, usize)> = Vec::new(); // (writer, key); time = index + 1
    let mut sync_time = vec![0usize; cfg.n];
    let mut planners: Vec<SyncPlanner> = (0..cfg.n)
        .map(|_| SyncPlanner::new(policy.delta.max(1.0), policy.digest_every))
        .collect();
    let mut r = Report {
        syncs: 0,
        digests: 0,
        delta_bytes: 0,
        digest_bytes: 0,
        behind_p50: 0,
        behind_p95: 0,
        behind_max: 0,
        stale_reads: 0,
        reads: 0,
        never_synced: 0,
        drift_error_p95: 0.0,
    };
    let mut ever = vec![false; cfg.n];
    let mut behind_all = Vec::new();
    let behind = |log: &Vec<(usize, usize)>, st: usize, i: usize| {
        log[st..].iter().filter(|(w, _)| *w != i).count()
    };
    for round in 1..=cfg.rounds {
        for _ in 0..cfg.writes_per_round {
            let w = rng.below(cfg.n);
            let key = rng.below(cfg.k);
            let _ = rng.gauss();
            log.push((w, key));
        }
        for i in 0..cfg.n {
            let b = behind(&log, sync_time[i], i);
            planners[i].set_divergence(b as f64);
            if policy.estimate == Estimate::Always || planners[i].due() {
                let mut keys: Vec<usize> = log[sync_time[i]..].iter().map(|(_, k)| *k).collect();
                keys.sort_unstable();
                keys.dedup();
                r.delta_bytes += cfg.header_bytes + cfg.key_bytes * keys.len() as u64;
                if planners[i].plan() == SyncPlan::FullDigest {
                    r.digest_bytes += cfg.digest_entry_bytes * cfg.n as u64;
                }
                sync_time[i] = log.len();
                ever[i] = true;
            }
        }
        if round % cfg.sample_every == 0 {
            for i in 0..cfg.n {
                behind_all.push(behind(&log, sync_time[i], i) as u64);
                for k in 0..cfg.k {
                    let stale = log[sync_time[i]..]
                        .iter()
                        .any(|(w, kk)| *kk == k && *w != i);
                    r.stale_reads += u64::from(stale);
                    r.reads += 1;
                }
            }
        }
    }
    r.syncs = planners.iter().map(SyncPlanner::syncs).sum();
    r.digests = planners.iter().map(SyncPlanner::digests).sum();
    r.never_synced = ever.iter().filter(|e| !**e).count();
    behind_all.sort_unstable();
    let pct = |p: usize| behind_all[((p * behind_all.len() + 99) / 100).max(1) - 1];
    r.behind_p50 = pct(50);
    r.behind_p95 = pct(95);
    r.behind_max = *behind_all.last().unwrap();
    r
}

#[test]
fn fast_bookkeeping_matches_brute_force() {
    for (estimate, delta) in [
        (Estimate::Always, 0.0),
        (Estimate::VersionsBehind, 1.0),
        (Estimate::VersionsBehind, 4.0),
        (Estimate::VersionsBehind, 17.0),
    ] {
        for de in [1, 3, u32::MAX] {
            let p = pol(estimate, delta, de);
            let cfg = Config {
                track_values: false,
                ..SMALL
            };
            let fast = sim::run(&cfg, &p);
            let slow = brute_force(&cfg, &p);
            assert_eq!(fast, slow, "{estimate:?} delta={delta} digest_every={de}");
        }
    }
}

#[test]
fn versions_behind_bounds_staleness_by_delta() {
    for delta in [1.0, 2.0, 5.0, 9.5, 40.0] {
        let r = sim::run(&SMALL, &pol(Estimate::VersionsBehind, delta, 4));
        // due iff behind >= delta, checked after every round's writes
        assert!(
            (r.behind_max as f64) < delta,
            "delta={delta} max={}",
            r.behind_max
        );
    }
}

#[test]
fn always_sync_is_never_stale() {
    let r = sim::run(&SMALL, &pol(Estimate::Always, 0.0, 1));
    assert_eq!((r.behind_max, r.stale_reads), (0, 0));
    assert_eq!(r.drift_error_p95, 0.0);
    assert_eq!(r.syncs, (SMALL.n * SMALL.rounds) as u64);
}

#[test]
fn digest_accounting() {
    for de in [1, 2, 5, u32::MAX] {
        let r = sim::run(&SMALL, &pol(Estimate::VersionsBehind, 3.0, de));
        assert_eq!(
            r.digest_bytes,
            r.digests * SMALL.digest_entry_bytes * SMALL.n as u64
        );
        if de == 1 {
            assert_eq!(r.digests, r.syncs);
        }
        if de == u32::MAX {
            assert_eq!(r.digests as usize, SMALL.n - r.never_synced);
        }
    }
}

/// Not a theorem (two deadbands' sync windows need not nest), but it holds
/// on this seed and would catch a cost model that charged the wrong window.
#[test]
fn larger_deadband_costs_fewer_bytes_on_this_seed() {
    let mut last = u64::MAX;
    for delta in [1.0, 2.0, 4.0, 8.0, 16.0, 32.0] {
        let b = sim::run(&SMALL, &pol(Estimate::VersionsBehind, delta, u32::MAX)).delta_bytes;
        assert!(b <= last, "delta={delta}");
        last = b;
    }
}

#[test]
fn local_estimates_do_not_bound_staleness() {
    // a local-drift planner only hears its own writes, so the replicas that
    // rarely write fall far behind: the freshness cost the README states
    let local = sim::run(&SMALL, &pol(Estimate::LocalDriftSum, 4.0, 32));
    let versions = sim::run(&SMALL, &pol(Estimate::VersionsBehind, 4.0, 32));
    assert!(local.behind_max > 4);
    assert!(local.stale_read_frac() > versions.stale_read_frac());
}

#[test]
fn golden_small_run() {
    // integer-valued, so independent of platform floating point
    let r = sim::run(&SMALL, &pol(Estimate::VersionsBehind, 6.0, 4));
    let got = (
        r.syncs,
        r.digests,
        r.delta_bytes,
        r.behind_p95,
        r.behind_max,
        r.stale_reads,
    );
    assert_eq!(got, GOLDEN, "update GOLDEN only with a CHANGELOG entry");
}

const GOLDEN: (u64, u64, u64, u64, u64, u64) = (823, 212, 116_160, 5, 5, 3154);
