# CONTRACT — deadband-sync
Role: decide WHEN a replica pays for synchronisation, and WHAT the sync carries. In: observed change magnitudes (any consistent unit). Out: `due()` verdicts and `SyncPlan` (Delta | FullDigest).
Signatures: `SyncPlanner::new(delta, digest_every)`, `observe(magnitude)`, `set_divergence(estimate)`, `divergence() -> f64`, `due() -> bool`, `plan() -> SyncPlan`, `syncs()`, `digests()`.
Invariants: no sync is planned before divergence >= delta; `plan()` resets divergence to 0; the first planned sync is always FullDigest; at most one FullDigest per `digest_every` syncs after the first; counters are monotone.
Not: transport (moves no bytes), state storage, merge semantics (your CRDT merges; this only schedules), budget invariants (escrow-crdt), signal filtering (deadband-filter).
