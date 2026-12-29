//! The divergence-estimate simulator behind the README's "Choosing the
//! divergence estimate" tables.
//!
//! Shared by `examples/estimates.rs` (which prints the tables) and the
//! integration tests (which check its invariants, that the README's tables
//! are exactly what it prints, and that it reproduces workload W1 exactly).
//! It is independent of `deadband_sync::workload`: a second simulator, written
//! separately, measuring integer staleness (versions behind, stale reads)
//! rather than value drift. Everything is deterministic from the seed.
//!
//! # Workload
//!
//! `n` replicas hold an additive `k`-key state (a counter CRDT: a key's value
//! is the sum of every write's drift to it, so concurrent writes merge by
//! adding). Each round, `writes_per_round` writes land: a random replica adds
//! Gaussian drift to a random key, and sees its own write at once. Then every
//! replica consults its [`SyncPlanner`]; a replica that syncs exchanges with
//! the merged state (pushes its writes, pulls everyone else's) and is then
//! fully current.
//!
//! # Costs
//!
//! A sync costs `header_bytes` plus `key_bytes` for each distinct key written
//! (by anyone) since the replica's last sync, plus `digest_entry_bytes * n`
//! when the plan is [`SyncPlan::FullDigest`] (a version vector with one entry
//! per replica). The always-sync baseline syncs every replica every round.
//!
//! # Staleness, measured after each round's syncs every `sample_every` rounds
//!
//! - *versions behind*: writes made anywhere that the replica has not seen;
//! - *stale reads*: the fraction of (replica, key) reads whose value misses
//!   some other replica's write.
//!
//! Both are integer counts, so they do not depend on floating-point details.
//!
//! # How the bookkeeping stays cheap
//!
//! Counting the distinct keys written since time `s` is a range query over
//! the write log. Each key keeps one mark, at the time of its latest write, in
//! a Fenwick tree indexed by write time; the keys written after `s` are the
//! marks after `s`, so one prefix sum answers it in `O(log T)`. Deciding
//! whether replica `i` misses a write to key `k` needs the latest write to `k`
//! by anyone *other than* `i`; keeping the latest writer and the latest write
//! by anyone else per key answers that in `O(1)`.

#![allow(dead_code)] // each including crate uses part of the API

use deadband_sync::{SyncPlan, SyncPlanner};

/// Workload and cost model.
#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub n: usize,
    pub k: usize,
    pub rounds: usize,
    pub writes_per_round: usize,
    pub seed: u64,
    pub sample_every: usize,
    pub header_bytes: u64,
    pub key_bytes: u64,
    pub digest_entry_bytes: u64,
    /// Also track every replica's values, to measure drift error (costs
    /// `n * k` floats and an `O(k)` copy per sync).
    pub track_values: bool,
}

impl Config {
    /// The README's workload: the 0.1.0 proving ground's sizes.
    pub const README: Config = Config {
        n: 512,
        k: 256,
        rounds: 2000,
        writes_per_round: 8,
        seed: 0x5EED_0011,
        sample_every: 10,
        header_bytes: 64,
        key_bytes: 16,
        digest_entry_bytes: 8,
        track_values: false,
    };
}

/// Which divergence estimate each replica feeds its planner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Estimate {
    /// Not a planner: every replica syncs every round.
    Always,
    /// `set_divergence(versions behind)`: global write count minus the
    /// versions this replica has seen.
    VersionsBehind,
    /// `observe(drift)` on each local write: total absolute local drift.
    LocalDriftSum,
    /// `set_divergence(max over keys of |local drift since sync|)`: the 0.1.0
    /// example's estimate.
    LocalDriftMax,
}

impl Estimate {
    pub fn label(self) -> &'static str {
        match self {
            Estimate::Always => "always sync",
            Estimate::VersionsBehind => "versions behind",
            Estimate::LocalDriftSum => "local drift, sum",
            Estimate::LocalDriftMax => "local drift, max key",
        }
    }
}

/// One planner configuration.
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub estimate: Estimate,
    pub delta: f64,
    pub digest_every: u32,
}

/// What one run measured.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub syncs: u64,
    pub digests: u64,
    pub delta_bytes: u64,
    pub digest_bytes: u64,
    pub behind_p50: u64,
    pub behind_p95: u64,
    pub behind_max: u64,
    pub stale_reads: u64,
    pub reads: u64,
    /// Replicas that never synced in the whole run.
    pub never_synced: usize,
    /// p95 over (replica, sample) of `max_k |view - truth|`; only with
    /// `track_values`, else 0.
    pub drift_error_p95: f64,
}

impl Report {
    pub fn total_bytes(&self) -> u64 {
        self.delta_bytes + self.digest_bytes
    }

    pub fn stale_read_frac(&self) -> f64 {
        self.stale_reads as f64 / self.reads as f64
    }
}

/// xorshift64* with Box-Muller Gaussians: tiny, dependency-free, seeded.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `0..n` (modulo bias is below 2^-50 for the sizes used).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    pub fn gauss(&mut self) -> f64 {
        let u1 = ((self.next_u64() >> 11) as f64 + 1.0) / (1u64 << 53) as f64;
        let u2 = (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        (-2.0 * u1.ln()).sqrt() * (2.0 * core::f64::consts::PI * u2).cos()
    }
}

/// Fenwick (binary indexed) tree of counts over positions `1..=len`.
struct Fenwick(Vec<i64>);

impl Fenwick {
    fn new(len: usize) -> Self {
        Fenwick(vec![0; len + 1])
    }

    fn add(&mut self, mut pos: usize, v: i64) {
        while pos < self.0.len() {
            self.0[pos] += v;
            pos += pos & pos.wrapping_neg();
        }
    }

    /// Sum over positions `1..=pos`.
    fn prefix(&self, mut pos: usize) -> i64 {
        let mut s = 0;
        while pos > 0 {
            s += self.0[pos];
            pos -= pos & pos.wrapping_neg();
        }
        s
    }
}

const NONE: u32 = u32::MAX;

/// Run one policy on one workload.
pub fn run(cfg: &Config, policy: &Policy) -> Report {
    assert!(cfg.n >= 2 && cfg.k >= 1 && cfg.writes_per_round >= 1 && cfg.sample_every >= 1);
    let (n, k) = (cfg.n, cfg.k);
    let total_writes = cfg.rounds * cfg.writes_per_round;
    let mut rng = Rng::new(cfg.seed);

    // per key: latest write time and writer, latest write time by anyone else
    let mut last_time = vec![0usize; k];
    let mut last_writer = vec![NONE; k];
    let mut last_time_other = vec![0usize; k];
    let mut marks = Fenwick::new(total_writes);
    let mut marked_keys: i64 = 0;

    // per replica
    let mut sync_time = vec![0usize; n];
    let mut own_since = vec![0usize; n];
    let mut synced_ever = vec![false; n];
    let delta = if policy.estimate == Estimate::Always {
        1.0
    } else {
        policy.delta
    };
    let mut planners: Vec<SyncPlanner> = (0..n)
        .map(|_| SyncPlanner::new(delta, policy.digest_every))
        .collect();
    // LocalDriftMax: per (replica, key) drift since sync, valid when the
    // stamp equals the replica's sync generation
    let track_max = policy.estimate == Estimate::LocalDriftMax;
    let cells = if track_max { n * k } else { 0 };
    let mut drift = vec![0.0f64; cells];
    let mut stamp = vec![0u32; cells];
    let mut generation = vec![1u32; n];
    let mut touched: Vec<Vec<u32>> = vec![Vec::new(); if track_max { n } else { 0 }];

    let mut t = 0usize; // writes so far = current global version
    let mut report = Report {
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
    let mut truth = vec![0.0f64; if cfg.track_values { k } else { 0 }];
    let mut view = vec![0.0f64; if cfg.track_values { n * k } else { 0 }];
    let mut err_samples: Vec<f64> = Vec::new();
    let mut behind_samples: Vec<u64> = Vec::new();
    let digest_cost = cfg.digest_entry_bytes * n as u64;

    for round in 1..=cfg.rounds {
        for _ in 0..cfg.writes_per_round {
            let w = rng.below(n);
            let key = rng.below(k);
            let dv = rng.gauss();
            t += 1;
            if last_writer[key] != w as u32 {
                last_time_other[key] = last_time[key];
            }
            if last_time[key] > 0 {
                marks.add(last_time[key], -1);
            } else {
                marked_keys += 1;
            }
            marks.add(t, 1);
            last_time[key] = t;
            last_writer[key] = w as u32;
            own_since[w] += 1;
            if cfg.track_values {
                truth[key] += dv;
                view[w * k + key] += dv;
            }
            match policy.estimate {
                Estimate::LocalDriftSum => planners[w].observe(dv),
                Estimate::LocalDriftMax => {
                    let c = w * k + key;
                    if stamp[c] != generation[w] {
                        stamp[c] = generation[w];
                        drift[c] = 0.0;
                        touched[w].push(key as u32);
                    }
                    drift[c] += dv;
                    let m = touched[w]
                        .iter()
                        .map(|&kk| drift[w * k + kk as usize].abs())
                        .fold(0.0f64, f64::max);
                    planners[w].set_divergence(m);
                }
                Estimate::Always | Estimate::VersionsBehind => {}
            }
        }

        for i in 0..n {
            if policy.estimate == Estimate::VersionsBehind {
                let behind = t - sync_time[i] - own_since[i];
                planners[i].set_divergence(behind as f64);
            }
            let sync = policy.estimate == Estimate::Always || planners[i].due();
            if !sync {
                continue;
            }
            let changed = (marked_keys - marks.prefix(sync_time[i])) as u64;
            report.delta_bytes += cfg.header_bytes + cfg.key_bytes * changed;
            if planners[i].plan() == SyncPlan::FullDigest {
                report.digest_bytes += digest_cost;
            }
            sync_time[i] = t;
            own_since[i] = 0;
            synced_ever[i] = true;
            if cfg.track_values {
                view[i * k..(i + 1) * k].copy_from_slice(&truth);
            }
            if track_max {
                generation[i] += 1;
                touched[i].clear();
            }
        }

        if round % cfg.sample_every == 0 {
            for i in 0..n {
                behind_samples.push((t - sync_time[i] - own_since[i]) as u64);
                let iu = i as u32;
                let st = sync_time[i];
                let stale = (0..k)
                    .filter(|&kk| {
                        let foreign = if last_writer[kk] == iu {
                            last_time_other[kk]
                        } else {
                            last_time[kk]
                        };
                        foreign > st
                    })
                    .count();
                report.stale_reads += stale as u64;
                report.reads += k as u64;
                if cfg.track_values {
                    let e = view[i * k..(i + 1) * k]
                        .iter()
                        .zip(&truth)
                        .map(|(a, b)| (a - b).abs())
                        .fold(0.0f64, f64::max);
                    err_samples.push(e);
                }
            }
        }
    }

    report.syncs = planners.iter().map(SyncPlanner::syncs).sum();
    report.digests = planners.iter().map(SyncPlanner::digests).sum();
    report.never_synced = synced_ever.iter().filter(|s| !**s).count();
    behind_samples.sort_unstable();
    let pct = |p: usize| -> u64 {
        // nearest-rank percentile
        let rank = (p * behind_samples.len() + 99) / 100;
        behind_samples[rank.max(1) - 1]
    };
    report.behind_p50 = pct(50);
    report.behind_p95 = pct(95);
    report.behind_max = *behind_samples.last().unwrap_or(&0);
    if !err_samples.is_empty() {
        err_samples.sort_unstable_by(f64::total_cmp);
        let rank = (95 * err_samples.len() + 99) / 100;
        report.drift_error_p95 = err_samples[rank.max(1) - 1];
    }
    report
}

/// The policies in the README's main table, in order.
pub fn main_table_policies() -> Vec<Policy> {
    let p = |estimate, delta| Policy {
        estimate,
        delta,
        digest_every: 32,
    };
    vec![
        p(Estimate::Always, 0.0),
        p(Estimate::VersionsBehind, 8.0),
        p(Estimate::VersionsBehind, 32.0),
        p(Estimate::VersionsBehind, 128.0),
        p(Estimate::VersionsBehind, 512.0),
        p(Estimate::LocalDriftSum, 2.0),
        p(Estimate::LocalDriftSum, 8.0),
        p(Estimate::LocalDriftMax, 1.0),
        p(Estimate::LocalDriftMax, 2.0),
        p(Estimate::LocalDriftMax, 4.0),
    ]
}

/// The digest cadences in the README's second table.
pub const DIGEST_CADENCES: [u32; 5] = [1, 4, 32, 256, u32::MAX];

/// The deadband used for the digest-cadence table.
pub const DIGEST_TABLE_DELTA: f64 = 32.0;

fn group(x: u64) -> String {
    let s = x.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn ratio(base: u64, x: u64) -> String {
    if x == 0 {
        return "no syncs".to_string();
    }
    let r = base as f64 / x as f64;
    if r >= 100.0 {
        format!("{}x less", group(r.round() as u64))
    } else {
        format!("{r:.1}x less")
    }
}

/// The README's main table, as markdown.
pub fn main_table(cfg: &Config) -> String {
    let mut s = String::from(
        "| estimate | δ | syncs | bytes | vs always | versions behind p95 / max | stale reads | never synced |\n\
         |---|---|---|---|---|---|---|---|\n",
    );
    let pols = main_table_policies();
    let base = run(cfg, &pols[0]).total_bytes();
    for pol in &pols {
        let r = run(cfg, pol);
        let delta = if pol.estimate == Estimate::Always {
            "-".to_string()
        } else {
            format!("{}", pol.delta)
        };
        let vs = if pol.estimate == Estimate::Always {
            "1x".to_string()
        } else {
            ratio(base, r.total_bytes())
        };
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} / {} | {:.1}% | {} |\n",
            pol.estimate.label(),
            delta,
            group(r.syncs),
            group(r.total_bytes()),
            vs,
            group(r.behind_p95),
            group(r.behind_max),
            100.0 * r.stale_read_frac(),
            r.never_synced,
        ));
    }
    s
}

/// The README's digest-cadence table, as markdown.
pub fn digest_table(cfg: &Config) -> String {
    let mut s = String::from(
        "| digest every | digests | digest bytes | delta bytes | total bytes | digest share |\n\
         |---|---|---|---|---|---|\n",
    );
    for de in DIGEST_CADENCES {
        let r = run(
            cfg,
            &Policy {
                estimate: Estimate::VersionsBehind,
                delta: DIGEST_TABLE_DELTA,
                digest_every: de,
            },
        );
        let label = if de == u32::MAX {
            "first sync only".to_string()
        } else {
            de.to_string()
        };
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {:.1}% |\n",
            label,
            group(r.digests),
            group(r.digest_bytes),
            group(r.delta_bytes),
            group(r.total_bytes()),
            100.0 * r.digest_bytes as f64 / r.total_bytes() as f64,
        ));
    }
    s
}

/// The 0.1.0 README's table (seeded Python model, AGX Thor, 2026-12-27):
/// (deadband, sync bytes, p95 per-node staleness). Delta 0 was "always".
pub const PUBLISHED_0_1_0: [(f64, u64, f64); 4] = [
    (0.0, 194_764_800, 0.0),
    (1.0, 17_978_272, 7.98),
    (2.0, 3_006_912, 14.87),
    (4.0, 12_480, 21.87),
];

/// The 0.1.0 table's rows re-run here: the max-key local-drift estimate,
/// sync bytes without digests (the 0.1.0 table charged none), and drift
/// error measured as p95 over (replica, sample) of the max-key error.
pub fn continuity_table(cfg: &Config) -> String {
    let cfg = Config {
        track_values: true,
        ..*cfg
    };
    let mut s = String::from(
        "| δ | 0.1.0 sync bytes (Python) | this simulator, sync bytes | ratio | 0.1.0 p95 staleness | p95 max-key drift error | syncs |\n\
         |---|---|---|---|---|---|---|\n",
    );
    for (delta, py_bytes, py_stale) in PUBLISHED_0_1_0 {
        let pol = if delta == 0.0 {
            Policy {
                estimate: Estimate::Always,
                delta: 0.0,
                digest_every: u32::MAX,
            }
        } else {
            Policy {
                estimate: Estimate::LocalDriftMax,
                delta,
                digest_every: u32::MAX,
            }
        };
        let r = run(&cfg, &pol);
        let label = if delta == 0.0 {
            "0 (always)".to_string()
        } else {
            format!("{delta}")
        };
        s.push_str(&format!(
            "| {} | {} | {} | {:.3} | {:.2} | {:.2} | {} |\n",
            label,
            group(py_bytes),
            group(r.delta_bytes),
            r.delta_bytes as f64 / py_bytes as f64,
            py_stale,
            r.drift_error_p95,
            group(r.syncs),
        ));
    }
    s
}
