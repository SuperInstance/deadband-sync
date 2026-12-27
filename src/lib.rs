//! Deadband-gated synchronisation planning for replicated state.
//!
//! A replica that syncs on every change pays full price for freshness it
//! may not need. `deadband-sync` tracks an *estimated divergence* between
//! the local state and the last synced state, and only declares a sync
//! due when that estimate crosses a deadband `delta`. A second, slower
//! cadence decides when a sync must carry a full version-vector digest
//! instead of deltas alone — the Thor measurements behind this crate
//! (see README) show the digest cadence, not the delta traffic, is what
//! decides whether CRDT sync beats coherence traffic at scale.
//!
//! The planner is pure logic: it moves no bytes and owns no state. Your
//! transport executes the [`SyncPlan`] it returns.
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

/// What the next sync should carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncPlan {
    /// Deltas only: the keys changed since the last sync.
    Delta,
    /// Deltas plus a full version-vector digest. Expensive; cadence-gated.
    FullDigest,
}

/// Per-peer (or per-key-set) deadband sync planner.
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
    /// `delta`: divergence threshold that makes a sync due.
    /// `digest_every`: every `digest_every`-th sync is a [`SyncPlan::FullDigest`];
    /// pass 1 to digest on every sync, or a large number to (almost) never digest.
    pub fn new(delta: f64, digest_every: u32) -> Self {
        assert!(delta > 0.0, "deadband delta must be positive");
        assert!(digest_every >= 1, "digest_every must be >= 1");
        Self { delta, divergence: 0.0, digest_every,
               syncs_since_digest: 0, syncs: 0, digests: 0 }
    }

    /// Accumulate one observed change. `magnitude` is in whatever unit
    /// your divergence means: absolute value drift, versions behind,
    /// bytes changed — the planner is unit-agnostic, but be consistent.
    pub fn observe(&mut self, magnitude: f64) {
        self.divergence += magnitude.abs();
    }

    /// Replace the divergence estimate outright (e.g. from a cheap
    /// sampled estimate of versions-behind rather than exact tracking).
    pub fn set_divergence(&mut self, estimate: f64) {
        self.divergence = estimate.abs();
    }

    /// Current estimated divergence.
    pub fn divergence(&self) -> f64 { self.divergence }

    /// Is a sync due?
    pub fn due(&self) -> bool { self.divergence >= self.delta }

    /// Plan the due sync and reset the divergence estimate.
    /// The first sync after construction is always a [`SyncPlan::FullDigest`]
    /// (a fresh peer has no shared baseline to delta against).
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

    /// Total syncs planned so far.
    pub fn syncs(&self) -> u64 { self.syncs }
    /// Total full digests planned so far.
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
}
