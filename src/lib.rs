//! Deadband-gated synchronisation planning for replicated state.
//!
//! A replica that syncs on every change pays full price for freshness it
//! may not need. [`SyncPlanner`] keeps an *estimated divergence* between the
//! replica and the last state it synced, and declares a sync due only when
//! that estimate reaches a deadband `delta`. A second, slower cadence decides
//! which syncs also carry a full version-vector digest: sync number `s`
//! (counting from 1) carries one exactly when `s - 1` is a multiple of
//! `digest_every`, so the first sync always does.
//!
//! The planner is pure logic: it moves no bytes, allocates nothing and runs
//! without the standard library (`default-features = false`). Your
//! transport executes the [`SyncPlan`]. The measurements behind this crate
//! (see the README and `workload`) show the digest cadence, not the delta
//! traffic, is what decides whether CRDT sync beats coherence traffic at
//! scale.
//!
//! ```rust
//! use deadband_sync::{SyncPlan, SyncPlanner};
//! let mut p = SyncPlanner::new(2.0, 32);
//! p.observe(0.7);
//! assert!(!p.due());
//! p.observe(1.5);
//! assert!(p.due());
//! assert_eq!(p.next_plan(), SyncPlan::FullDigest); // what to send; nothing changes yet
//! assert_eq!(p.plan(), SyncPlan::FullDigest);      // commit once the send succeeded
//! assert!(!p.due());                                // the estimate starts again from 0
//! ```
//!
//! # Choosing the divergence estimate
//!
//! What the planner bounds is whatever you feed it, so pick the estimate for
//! the staleness you care about:
//!
//! - [`observe`](SyncPlanner::observe) with the size of each *local* change
//!   bounds what this replica has not yet pushed. It knows nothing about
//!   changes made elsewhere: a replica that never writes never becomes due,
//!   however stale it is.
//! - [`set_divergence`](SyncPlanner::set_divergence) with *versions behind*
//!   (a global write counter minus the versions this replica has seen) bounds
//!   staleness itself: if the planner is consulted after every write, a
//!   replica is never `delta` or more versions behind once its turn ends.
//!
//! `examples/estimates.rs` measures both on the same workload and prints
//! the README's "Choosing the divergence estimate" tables.
//!
//! # Non-finite input
//!
//! A NaN or infinite magnitude or estimate makes the planner due at once, and
//! it stays due until the next [`plan`](SyncPlanner::plan). A broken estimate
//! therefore costs one sync instead of silently disabling synchronisation
//! (up to 0.2.0 a NaN made [`due`](SyncPlanner::due) false forever).
//!
//! # Workloads
//!
//! The `workload` module (feature `std`, on by default) is the seeded
//! simulation that produces the README's W1 and W2 tables: the deadband
//! sweep and the gossip freshness / digest-cadence model. If this file and
//! the README ever disagree, the workload code and its tests win — see
//! `docs/CLAIM-AUDIT.md`.
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "std")]
pub mod workload;

use core::fmt;

/// What the next sync should carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyncPlan {
    /// Deltas only: the keys changed since the last sync.
    Delta,
    /// Deltas plus a full version-vector digest. Expensive; cadence-gated.
    FullDigest,
}

/// A planner configuration that [`SyncPlanner::try_new`] rejects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConfigError {
    /// `delta` was zero, negative, NaN or infinite.
    Delta(f64),
    /// `digest_every` was zero.
    DigestEvery,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Delta(d) => {
                write!(f, "deadband delta must be positive and finite, got {d}")
            }
            ConfigError::DigestEvery => f.write_str("digest_every must be >= 1"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for ConfigError {}

/// Per-peer (or per-key-set) deadband sync planner.
///
/// One planner per peer (or per key-set). Feed it observed change
/// magnitudes with [`observe`](SyncPlanner::observe) (or replace the
/// estimate wholesale with
/// [`set_divergence`](SyncPlanner::set_divergence)), poll
/// [`due`](SyncPlanner::due), send what [`next_plan`](SyncPlanner::next_plan)
/// says, and commit with [`plan`](SyncPlanner::plan) once the send succeeded.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncPlanner {
    delta: f64,
    divergence: f64,
    digest_every: u32,
    syncs: u64,
}

/// `|x|`, with every non-finite value mapped to `+inf` so it makes the
/// planner due. (`f64::abs` is not in `core` on the minimum supported Rust.)
#[inline]
fn magnitude(x: f64) -> f64 {
    if !x.is_finite() {
        f64::INFINITY
    } else if x < 0.0 {
        -x
    } else {
        x
    }
}

impl SyncPlanner {
    /// A planner that becomes due when the divergence estimate reaches
    /// `delta`, and puts a full digest on every `digest_every`-th sync
    /// (the 1st, then the `digest_every + 1`-th, and so on).
    /// Pass `digest_every = 1` to digest on every sync, or `u32::MAX` to
    /// digest (in practice) only on the first.
    ///
    /// # Panics
    ///
    /// If `delta` is not finite and positive, or `digest_every` is 0. Use
    /// [`try_new`](Self::try_new) to get an error instead.
    pub fn new(delta: f64, digest_every: u32) -> Self {
        match Self::try_new(delta, digest_every) {
            Ok(p) => p,
            Err(e) => panic!("{e}"),
        }
    }

    /// Like [`new`](Self::new), but returns an error for a bad configuration.
    pub fn try_new(delta: f64, digest_every: u32) -> Result<Self, ConfigError> {
        if !(delta.is_finite() && delta > 0.0) {
            return Err(ConfigError::Delta(delta));
        }
        if digest_every == 0 {
            return Err(ConfigError::DigestEvery);
        }
        Ok(Self {
            delta,
            divergence: 0.0,
            digest_every,
            syncs: 0,
        })
    }

    /// Accumulate one observed change. Its absolute value is added, in
    /// whatever unit your divergence means (value drift, versions, bytes
    /// changed). Be consistent about the unit.
    pub fn observe(&mut self, magnitude_of_change: f64) {
        self.divergence += magnitude(magnitude_of_change);
    }

    /// Replace the divergence estimate outright, for example with versions
    /// behind from a global write counter, or a sampled estimate. Its
    /// absolute value is used.
    pub fn set_divergence(&mut self, estimate: f64) {
        self.divergence = magnitude(estimate);
    }

    /// Current estimated divergence (non-negative, possibly infinite).
    pub fn divergence(&self) -> f64 {
        self.divergence
    }

    /// Is a sync due? True exactly when the estimate has reached `delta`.
    pub fn due(&self) -> bool {
        self.divergence >= self.delta
    }

    /// What the next sync will carry, without committing it.
    ///
    /// Send what this says, then call [`plan`](Self::plan) once the send has
    /// succeeded. If the send fails, the planner is unchanged and the sync is
    /// still due.
    pub fn next_plan(&self) -> SyncPlan {
        // the coming sync is number syncs + 1; it digests iff syncs is a
        // multiple of digest_every
        if self.syncs % u64::from(self.digest_every) == 0 {
            SyncPlan::FullDigest
        } else {
            SyncPlan::Delta
        }
    }

    /// Commit a sync: returns what it carries (what [`next_plan`](Self::next_plan)
    /// said just before), counts it, and resets the divergence estimate to 0.
    ///
    /// Calling `plan` when no sync is due is allowed (a forced sync).
    pub fn plan(&mut self) -> SyncPlan {
        let p = self.next_plan();
        self.syncs += 1;
        self.divergence = 0.0;
        p
    }

    /// The deadband this planner was built with.
    pub fn delta(&self) -> f64 {
        self.delta
    }

    /// The digest cadence this planner was built with.
    pub fn digest_every(&self) -> u32 {
        self.digest_every
    }

    /// Total syncs committed so far.
    pub fn syncs(&self) -> u64 {
        self.syncs
    }

    /// Total full digests committed so far: `ceil(syncs / digest_every)`.
    pub fn digests(&self) -> u64 {
        let de = u64::from(self.digest_every);
        self.syncs / de + u64::from(self.syncs % de != 0)
    }
}

/// Compiles and runs the README's code blocks as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod tests {
    use super::*;

    /// The 0.1.0 state machine, kept to prove the closed form equal to it.
    struct Reference {
        digest_every: u32,
        since: u32,
        syncs: u64,
    }

    impl Reference {
        fn plan(&mut self) -> SyncPlan {
            self.syncs += 1;
            if self.syncs == 1 || self.since + 1 >= self.digest_every {
                self.since = 0;
                SyncPlan::FullDigest
            } else {
                self.since += 1;
                SyncPlan::Delta
            }
        }
    }

    #[test]
    fn due_only_at_threshold() {
        let mut p = SyncPlanner::new(2.0, 32);
        p.observe(1.9);
        assert!(!p.due());
        p.observe(-0.1);
        assert!(p.due());
    }

    #[test]
    fn plan_resets_and_first_is_digest() {
        let mut p = SyncPlanner::new(1.0, 4);
        let mut seen = [SyncPlan::Delta; 5];
        for s in &mut seen {
            p.observe(5.0);
            *s = p.plan();
            assert_eq!(p.divergence(), 0.0);
        }
        use SyncPlan::*;
        assert_eq!(seen, [FullDigest, Delta, Delta, Delta, FullDigest]);
        assert_eq!((p.syncs(), p.digests()), (5, 2));
    }

    #[test]
    fn digest_every_one_always_digests() {
        let mut p = SyncPlanner::new(0.5, 1);
        for _ in 0..3 {
            p.observe(1.0);
            assert_eq!(p.plan(), SyncPlan::FullDigest);
        }
        assert_eq!(p.digests(), 3);
    }

    #[test]
    fn closed_form_matches_0_1_0_state_machine() {
        for de in [1u32, 2, 3, 4, 7, 32, 1000, u32::MAX] {
            let mut p = SyncPlanner::new(1.0, de);
            let mut r = Reference {
                digest_every: de,
                since: 0,
                syncs: 0,
            };
            let mut digests = 0u64;
            for _ in 0..5000 {
                let peek = p.next_plan();
                let got = p.plan();
                assert_eq!(peek, got);
                assert_eq!(got, r.plan(), "digest_every={de} sync={}", p.syncs());
                digests += u64::from(got == SyncPlan::FullDigest);
                assert_eq!(p.digests(), digests);
            }
        }
    }

    #[test]
    fn next_plan_does_not_commit() {
        let mut p = SyncPlanner::new(1.0, 2);
        p.observe(3.0);
        let before = p.clone();
        let _ = p.next_plan();
        assert_eq!(p, before);
        assert!(p.due());
    }

    #[test]
    fn non_finite_input_makes_due() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut p = SyncPlanner::new(10.0, 4);
            p.observe(bad);
            assert!(p.due(), "observe({bad})");
            p.plan();
            assert!(!p.due());
            p.set_divergence(bad);
            assert!(p.due(), "set_divergence({bad})");
        }
    }

    #[test]
    fn config_errors() {
        assert_eq!(SyncPlanner::try_new(0.0, 1), Err(ConfigError::Delta(0.0)));
        assert!(matches!(
            SyncPlanner::try_new(f64::NAN, 1),
            Err(ConfigError::Delta(_))
        ));
        assert!(matches!(
            SyncPlanner::try_new(f64::INFINITY, 1),
            Err(ConfigError::Delta(_))
        ));
        assert_eq!(SyncPlanner::try_new(1.0, 0), Err(ConfigError::DigestEvery));
        let p = SyncPlanner::try_new(2.5, 9).unwrap();
        assert_eq!((p.delta(), p.digest_every()), (2.5, 9));
    }

    #[test]
    #[should_panic(expected = "digest_every must be >= 1")]
    fn new_panics_on_zero_cadence() {
        let _ = SyncPlanner::new(1.0, 0);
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
    fn digest_cadence_32_counts_exactly() {
        // PREREG criterion 8: 100 syncs at digest_every=32 produce
        // exactly 4 digests, on syncs 1, 33, 65, 97.
        let mut p = SyncPlanner::new(1.0, 32);
        let mut digest_at = [0u64; 4];
        let mut n = 0;
        for i in 1..=100u64 {
            p.observe(1.0);
            if p.plan() == SyncPlan::FullDigest {
                digest_at[n] = i;
                n += 1;
            }
        }
        assert_eq!(digest_at, [1, 33, 65, 97]);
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

    #[test]
    #[should_panic(expected = "deadband delta must be positive and finite")]
    fn new_panics_on_infinite_delta() {
        let _ = SyncPlanner::new(f64::INFINITY, 1);
    }

    #[test]
    fn set_divergence_uses_absolute_value() {
        let mut p = SyncPlanner::new(3.0, 1);
        p.set_divergence(-3.0);
        assert!(p.due());
        assert_eq!(p.divergence(), 3.0);
    }
}
