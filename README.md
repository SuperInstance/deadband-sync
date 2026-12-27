# deadband-sync

Deadband-gated synchronisation for replicated state: a replica syncs only
when its *estimated divergence* from the last synced state crosses a
threshold, and pays for a full version-vector digest only on a slow
cadence. Pure logic, zero dependencies — the planner moves no bytes; your
transport executes the plan it returns.

Born from the 2026-12-27 Thor revisit of the CRDT intra-chip research
package (SuperInstance-papers `white-papers/CRDT_Research_Package`). The
original package claimed ≥50% traffic reduction for CRDT sync but never
charged merge traffic honestly. At Thor scale (up to 4,096 replicas) the
revisit found the claim is **false for naive gossip** (a full version
vector on every merge makes CRDT move 1.4×–8.1× *more* bytes than MESI)
and **true for the disciplined version**: deltas every round, digest
amortised 1-in-32 → 74–91% traffic reduction. The other half of the
trade: freshness. Local writes are O(1), but the fraction of *stale*
reads was 53% at 64 replicas and 97% at 4,096 under the same gossip —
plan for staleness, don't let a "100% hit rate" hide it.

## Measured (AGX Thor, 2026-12-27, seeded Python model, N=512, K=256)

Deadband sweep, same workload as `examples/proving_ground.rs`:

| deadband δ | sync bytes | vs always-sync | p95 per-node staleness |
|---|---|---|---|
| 0 (always) | 194,764,800 | 1× | 0 |
| 1 | 17,978,272 | 10.8× less | 7.98 |
| 2 | 3,006,912 | **65× less** | 14.87 |
| 4 | 12,480 | ~15,000× less | 21.87 |

Honest limits: δ≥4 is a cliff in this workload — syncs nearly stop (3 in
2,000 rounds) because per-node divergence estimates saturate; the usable
region is δ≈1–2. Staleness is workload drift, not a constant: size δ to
your drift rate, not for comfort.

## Use

```rust
use deadband_sync::{SyncPlanner, SyncPlan};

let mut peer = SyncPlanner::new(2.0, 32); // delta, digest every 32 syncs
peer.observe(local_change_magnitude);
if peer.due() {
    match peer.plan() {
        SyncPlan::Delta => send_deltas_since_last_sync(),
        SyncPlan::FullDigest => send_deltas_and_version_vector(),
    }
}
```

One planner per peer (or per key-set). `observe` accumulates absolute
change in any consistent unit — value drift, versions behind, bytes.

## When NOT to use

- You need a *budget invariant* across replicas (never overspend a
  shared total), not just freshness: `escrow-crdt`.
- You are filtering a *signal* with a deadband, not planning syncs:
  `deadband-filter`, `deadband-primitive`.
- Fixed-frame sensor state with snap-to-grid semantics: `csi-snap`.
- Strong consistency: this planner deliberately trades freshness for
  bytes. If stale reads are unacceptable, no deadband setting fixes that.

## Near misses — where to look next

- Close but you must *detect* divergence going wrong (a peer
  equivocating): monitor the merge-conflict stream with `e-process`
  (see its `conflict_watch` example).
- Close but allocation under caps/floors on one node:
  `constraint-governor`.
- Close but the divergence estimate itself is the hard part: pair with
  `agent-perception` (reliable tells over sampled estimates).

## Goes with

`escrow-crdt` (what must never diverge), `e-process` (watching the sync
stream), `constraint-governor` (single-node allocation). Improve/expand
invitations: a planner that sizes δ from measured drift rate, and a
digest cadence driven by observed digest usefulness, are both open —
PRs with seeded measurements welcome.
