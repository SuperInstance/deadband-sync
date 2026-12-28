//! Deadband-gated synchronisation planning for replicated state.
//!
//! A replica that syncs on every change pays full price for freshness it
//! may not need. `deadband-sync` tracks an *estimated divergence* between
//! the local state and the last synced state, and only declares a sync
//! due when that estimate crosses a deadband `delta`. A second, slower
//! cadence decides when a sync must carry a full version-vector digest
//! instead of deltas alone — the measurements behind this crate (see the
//! README and [`workload`]) show the digest cadence, not the delta
//! traffic, is what decides whether CRDT sync beats coherence traffic
//! at scale.
//!
//! The planner is pure logic: it moves no bytes and owns no replicated
//! state. Your transport executes the [`SyncPlan`] it returns.
//!
//! ```rust
//! use deadband_sync::{SyncPlanner, SyncPlan};
//! let mut p = SyncPlanner::new(2.0, 32);
//! p.observe(0.7);
//! assert!(!p.due());
//! p.observe(1.5);
//! assert!(p.due());
//! assert_eq!(p.plan(), SyncPlan::FullDigest); // first sync always digests
//! assert!(!p.due()); // planning resets the divergence estimate
//! ```
//!
//! The [`workload`] module is the seeded simulation that produces every
//! measured number in the README: the deadband sweep (workload W1) and
//! the gossip freshness / digest-cadence model (workload W2). If this
//! file and the README ever disagree, the workload code and its tests
//! win — see `docs/CLAIM-AUDIT.md`.

pub mod workload;

/// What the next sync should carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncPlan {
    /// Deltas only: the keys changed since the last sync.
    Delta,
    /// Deltas plus a full version-vector digest. Expensive; cadence-gated.
    FullDigest,
}

/// Per-peer (or per-key-set) deadband sync planner.
///
/// One planner per peer (or per key-set). Feed it observed change
/// magnitudes with [`observe`](SyncPlanner::observe) (or replace the
/// estimate wholesale with
/// [`set_divergence`](SyncPlanner::set_divergence)), poll
/// [`due`](SyncPlanner::due), and when a sync fires, execute the
/// [`SyncPlan`] returned by [`plan`](SyncPlanner::plan).
#[derive(Debug, Clone)]
pub struct SyncPlanner {
    delta: f64,
    divergence: f64,
    digest_every: u32,
    syncs_since_digest: u32,
    syncs: u64,
    digests: u64,
}

impl SyncPlanner {
    /// `delta`: divergence threshold that makes a sync due. Must be > 0.
    /// `digest_every`: every `digest_every`-th sync is a
    /// [`SyncPlan::FullDigest`]; pass 1 to digest on every sync, or a
    /// large number to (almost) never digest. The first sync after
    /// construction is always a FullDigest regardless.
    ///
    /// # Panics
    /// Panics if `delta <= 0.0` or `digest_every == 0`. A zero deadband
    /// is not a planner setting — it is "sync unconditionally", which
    /// the caller (and workload W1's δ=0 arm) handles explicitly.
    pub fn new(delta: f64, digest_every: u32) -> Self {
        assert!(delta > 0.0, "deadband delta must be positive");
        assert!(digest_every >= 1, "digest_every must be >= 1");
        Self { delta, divergence: 0.0, digest_every,
               syncs_since_digest: 0, syncs: 0, digests: 0 }
    }

    /// The deadband this planner was constructed with.
    pub fn delta(&self) -> f64 { self.delta }

    /// The digest cadence this planner was constructed with.
    pub fn digest_every(&self) -> u32 { self.digest_every }

    /// Accumulate one observed change. `magnitude` is in whatever unit
    /// your divergence means: absolute value drift, versions behind,
    /// bytes changed — the planner is unit-agnostic, but be consistent.
    /// The sign is ignored (`magnitude.abs()` is accumulated).
    pub fn observe(&mut self, magnitude: f64) {
        self.divergence += magnitude.abs();
    }

    /// Replace the divergence estimate outright (e.g. from a cheap
    /// sampled estimate of versions-behind rather than exact tracking).
    /// The sign is ignored.
    pub fn set_divergence(&mut self, estimate: f64) {
        self.divergence = estimate.abs();
    }

    /// Current estimated divergence.
    pub fn divergence(&self) -> f64 { self.divergence }

    /// Is a sync due? True iff the estimated divergence has reached
    /// the deadband (`divergence >= delta`); the boundary is inclusive.
    pub fn due(&self) -> bool { self.divergence >= self.delta }

    /// Plan the due sync and reset the divergence estimate to 0.
    ///
    /// The first sync after construction is always a
    /// [`SyncPlan::FullDigest`] (a fresh peer has no shared baseline to
    /// delta against). After that, a FullDigest occurs whenever
    /// `digest_every` syncs have elapsed since the last one.
    ///
    /// Calling `plan()` when [`due`](SyncPlanner::due) is false is not
    /// an error — it plans a sync anyway and resets the estimate — but
    /// it defeats the deadband; callers should gate on `due()`.
    pub fn plan(&mut self) -> SyncPlan {
        self.syncs += 1;
        self.divergence = 0.0;
        if self.syncs == 1 || self.syncs_since_digest + 1 >= self.digest_every {
            self.syncs_since_digest = 0;
            self.digests += 1;
            SyncPlan::FullDigest
        } else {
            self.syncs_since_digest += 1;
            SyncPlan::Delta
        }
    }

    /// Total syncs planned so far. Monotone; never resets.
    pub fn syncs(&self) -> u64 { self.syncs }
    /// Total full digests planned so far. Monotone; never resets.
    pub fn digests(&self) -> u64 { self.digests }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_only_at_threshold() {
        let mut p = SyncPlanner::new(2.0, 32);
        p.observe(1.9);
        assert!(!p.due());
        p.observe(0.1);
        assert!(p.due());
    }

    #[test]
    fn due_boundary_is_inclusive_and_sign_is_ignored() {
        let mut p = SyncPlanner::new(2.0, 32);
        p.observe(-2.0); // abs() accumulates: exactly at the boundary
        assert!(p.due());
        let mut q = SyncPlanner::new(2.0, 32);
        q.set_divergence(-1.5);
        assert_eq!(q.divergence(), 1.5);
        assert!(!q.due());
    }

    #[test]
    fn plan_resets_and_first_is_digest() {
        let mut p = SyncPlanner::new(1.0, 4);
        p.observe(5.0);
        assert_eq!(p.plan(), SyncPlan::FullDigest);
        assert_eq!(p.divergence(), 0.0);
        p.observe(5.0);
        assert_eq!(p.plan(), SyncPlan::Delta);
        p.observe(5.0);
        assert_eq!(p.plan(), SyncPlan::Delta);
        p.observe(5.0);
        assert_eq!(p.plan(), SyncPlan::Delta);
        p.observe(5.0);
        assert_eq!(p.plan(), SyncPlan::FullDigest);
        assert_eq!(p.syncs(), 5);
        assert_eq!(p.digests(), 2);
    }

    #[test]
    fn digest_every_one_always_digests() {
        let mut p = SyncPlanner::new(0.5, 1);
        for _ in 0..3 {
            p.observe(1.0);
            assert_eq!(p.plan(), SyncPlan::FullDigest);
        }
    }

    #[test]
    fn digest_cadence_32_counts_exactly() {
        // PREREG criterion 8: 100 syncs at digest_every=32 produce
        // exactly 4 digests — on syncs 1, 33, 65, 97 (the first sync
        // always digests; after that, one digest per 32 syncs) — i.e.
        // the digest is amortised 1-in-32, not paid per sync.
        let mut p = SyncPlanner::new(1.0, 32);
        let mut digest_at = Vec::new();
        for i in 1..=100u64 {
            p.observe(1.0);
            if p.plan() == SyncPlan::FullDigest {
                digest_at.push(i);
            }
        }
        assert_eq!(digest_at, vec![1, 33, 65, 97]);
        assert_eq!(p.syncs(), 100);
        assert_eq!(p.digests(), 4);
    }

    #[test]
    fn counters_are_monotone_across_plans() {
        let mut p = SyncPlanner::new(1.0, 3);
        let (mut last_syncs, mut last_digests) = (0, 0);
        for _ in 0..25 {
            p.observe(2.0);
            p.plan();
            assert!(p.syncs() > last_syncs);
            assert!(p.digests() >= last_digests);
            last_syncs = p.syncs();
            last_digests = p.digests();
        }
    }
}
