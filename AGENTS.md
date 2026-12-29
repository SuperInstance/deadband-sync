# AGENTS.md — using `deadband-sync` without a tutor

Written for an AI agent (or a human's agent) picking up this crate
cold. Everything here is backed by a doc-test, a unit/integration
test, or an example that runs in CI; if this file and the code ever
disagree, the code and its tests win — file the disagreement as a
documentation bug.

## What this crate is for

Use it when you run **replicated state that may go stale on purpose**:
a replica (or a peer, or a key-set) should sync only when its
estimated divergence from the last synced state crosses a threshold,
and the expensive full version-vector digest should be paid on a slow
cadence, not per sync. The crate is a *planner*: pure logic, zero
dependencies, no I/O, no state storage, no merge semantics. Your
transport executes the plan.

Do not use it for strong consistency (the deadband *is* staleness,
traded deliberately), for budget invariants across replicas (use
`escrow-crdt`), or for filtering a signal with a deadband (different
problem; see the README's "When NOT to use").

## Decision tree

**Which entry point?**

| Your problem | Use |
|---|---|
| One peer/key-set: when to sync, what should it carry | `SyncPlanner` — `observe` / `set_divergence`, poll `due()`, execute `plan()` |
| Reproduce or check the README's measured tables | `workload::run_deadband` (W1) / `workload::run_gossip` (W2), or the `proving_ground` / `gossip_freshness` examples |
| Verify the digest cadence arithmetic | `SyncPlanner` with your `digest_every`; digests land on syncs 1, 1+`digest_every`, 1+2·`digest_every`, … |

**How to feed the planner?**

- You track exact divergence cheaply → `observe(magnitude)` per
  change; magnitudes accumulate as absolute values, in *any one
  consistent unit* (value drift, versions behind, bytes).
- You only have a sampled/estimated divergence → `set_divergence(est)`
  each round, replacing the estimate (this is what workload W1 does:
  max |estimate − synced| over keys).
- Boundary rule: `due()` is `divergence >= delta` — the boundary is
  inclusive; a divergence of exactly δ syncs.

**Choosing δ and `digest_every`**

- δ is in your divergence unit, sized to your *drift rate*: in W1's
  workload (Gaussian drift, 8 writers/round over 256 keys) δ≈1–2 is
  the usable region and δ≥4 is a cliff where syncs nearly stop.
  Your workload's cliff is wherever per-round drift stops reaching
  δ — measure with `workload::run_deadband`'s shape, not by copying
  these numbers.
- `digest_every = 32` is the cadence W2 measured (74–91% traffic
  reduction vs MESI). `digest_every = 1` (digest on every sync)
  recreates the naive discipline W2 shows *losing* to MESI at scale.
  A huge `digest_every` (e.g. `u32::MAX`) means "digest only the
  mandatory first sync" — right for byte-accounting experiments,
  risky in production: the digest is how you notice deltas you
  missed.

## Failure modes and remedies

| Symptom | Cause | Remedy |
|---|---|---|
| Panic: "deadband delta must be positive" | `SyncPlanner::new(0.0, …)` — a zero deadband is not a planner setting | If you truly want always-sync, sync unconditionally at your call site (W1's δ=0 arm does exactly this); otherwise pick δ > 0 |
| Panic: "digest_every must be >= 1" | `SyncPlanner::new(δ, 0)` | Pass 1 (digest every sync) or a real cadence |
| Syncs almost never fire | δ is above your workload's per-round divergence saturation (the δ≥4 cliff) | Lower δ toward the drift rate; verify against a sweep like W1 before deploying |
| Bytes barely drop vs always-sync | δ too small for the drift rate, or the divergence estimate is inflated (e.g. summing where the model needs a max) | Re-check what your estimate means; W1's estimate is a *max* over keys, not a sum |
| Digest traffic dominates | `digest_every` too small — at 1, you are running W2's naive discipline | Raise the cadence (32 is the measured starting point) |
| Freshness is far worse than expected | Expected, not a bug: W2 measures 53% stale reads at 64 replicas, 97% at 4,096 under gossip | If stale reads are unacceptable, this design is wrong for you — no δ fixes it |
| `plan()` called without `due()` | Not an error, but it plans a sync anyway and resets the estimate, silently defeating the deadband | Gate every `plan()` on `due()` at the call site |
| README numbers don't match your run of the examples | You're reading a stale README or a changed workload | `tests/reproduction.rs` pins the exact outputs; if the test passes and the README differs, the README is the bug |

## Recipes (copyable)

### 1. One planner per peer (the march pattern)

See `examples/basic.rs` (runs in CI). Skeleton:

```rust
use deadband_sync::{SyncPlanner, SyncPlan};

let mut peer = SyncPlanner::new(2.0, 32);
peer.observe(local_change_magnitude);
if peer.due() {
    match peer.plan() {
        SyncPlan::Delta => { /* send deltas since last sync */ }
        SyncPlan::FullDigest => { /* send deltas + version vector */ }
    }
}
```

### 2. Sampled divergence estimate

```rust
use deadband_sync::SyncPlanner;

let mut peer = SyncPlanner::new(2.0, 32);
// each round: replace the estimate with your sampled max divergence
let est: f64 = sampled_max_divergence();
peer.set_divergence(est);
if peer.due() { let _plan = peer.plan(); }
```

### 3. Regenerate the measured tables

```console
$ cargo run --example proving_ground --release    # W1 deadband sweep
$ cargo run --example gossip_freshness --release  # W2 freshness/cadence
$ cargo test                                      # prereg criteria + snapshot
```

## Invariants you can rely on

- No sync is *due* before `divergence >= delta`; `plan()` resets the
  divergence estimate to 0.
- The first planned sync is always `FullDigest`; after that, digests
  are spaced exactly `digest_every` syncs apart.
- `syncs()` and `digests()` are monotone and never reset.
- The planner never panics on observed data (any finite or negative
  magnitude is accumulated by absolute value); it panics only on
  invalid construction (`delta <= 0`, `digest_every == 0`).
- The workload module is deterministic: same seed, same numbers, on
  every run — `tests/reproduction.rs` asserts byte-exact equality
  across runs.

## Where the bodies are buried

`docs/PREREG.md` — what the reproduction battery promised before it
ran, including which numbers were *not* preregistered (exact cliff
sync counts are RNG-stream-dependent). `docs/CLAIM-AUDIT.md` — every
0.1.0 claim and how 0.2.0 paid or narrowed it, including the
batch-assignment subtlety in W2's writer semantics (co-writers of a
key in one round receive the post-batch global version; assigning
per-write versions is a different model whose dirty flags spread
epidemically and whose byte totals are wrong against the source
models).
