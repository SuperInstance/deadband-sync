# deadband-sync

Deadband-gated synchronisation for replicated state: a replica syncs only
when its *estimated divergence* from the last synced state crosses a
threshold, and pays for a full version-vector digest only on a slow
cadence. Pure logic, zero dependencies; the planner is `no_std` and
allocation-free. It moves no bytes; your transport executes the plan it
returns.

![Left: stale reads against bytes for each divergence estimate; right: the most versions any replica fell behind against the deadband, on the line delta minus 1 for versions behind and thousands above it for local drift](docs/figures/estimates.svg)

**What it is for.** Many replicas of one state, a link that costs bytes,
and a tolerance for some staleness: you want each replica to sync only
when it has drifted far enough to matter, and to say in advance how far
that is. **What it is not.** It does not move data, merge state or detect
lost messages, and it bounds only what its divergence estimate bounds: fed
"versions behind", no replica is `δ` or more versions behind after a check; fed
local change, replicas that rarely write can fall thousands of versions
behind (the figure). See [The mathematics: what a deadband
bounds](#the-mathematics-what-a-deadband-bounds) and [What this version
does and does not do](#what-this-version-does-and-does-not-do).

```text
[dependencies]
deadband-sync = "0.3"
# no_std targets (the planner only; no `workload` module):
# deadband-sync = { version = "0.3", default-features = false }
```

## Why a deadband, and why a digest cadence

Born from the 2026-12-27 Thor revisit of the CRDT intra-chip research
package (SuperInstance-papers `white-papers/CRDT_Research_Package`). The
original package claimed ≥50% traffic reduction for CRDT sync but never
charged merge traffic honestly. The revisit — and, since 0.2.0, this
crate's own Rust ports of the same seeded models — found the claim is
**false for naive gossip** and **true for the disciplined version**:

- A full version vector on *every* merge makes CRDT gossip move
  **1.4×–8.1× more bytes than MESI** coherence traffic on the same op
  stream (worse as replicas grow).
- Deltas every round with the digest **amortised 1-in-32** reverses
  it: **74–91% less traffic than MESI**.
- Neither discipline buys freshness. Under the same gossip, the
  fraction of *stale* reads was **53% at 64 replicas and 97% at
  4,096**. Plan for staleness; don't let a byte win hide it.

The planner in this crate encodes exactly the disciplined version:
a deadband decides *when* a sync is due, and a cadence decides *what*
it carries — deltas, or deltas plus the expensive digest.

## Use

```rust
use deadband_sync::{SyncPlan, SyncPlanner};

let mut peer = SyncPlanner::new(32.0, 32); // δ = 32 versions; digest every 32nd sync
let (global_version, seen_by_me) = (100u64, 60u64); // from your clock and your log
peer.set_divergence((global_version - seen_by_me) as f64);
if peer.due() {
    match peer.next_plan() {            // decide what to send; nothing changes yet
        SyncPlan::Delta => { /* send deltas since the last sync */ }
        SyncPlan::FullDigest => { /* send deltas and the version vector */ }
    }
    peer.plan();                         // commit once the send has succeeded
}
```

One planner per peer (or per key-set). Two ways to feed it, and the
choice decides what the planner bounds (measured below, under
"Choosing the divergence estimate"):

- `set_divergence(versions behind)`: a global write counter (any cheap
  Lamport-style clock carried on messages) minus the versions this
  replica has seen. Consulted after each batch of writes, it keeps a
  replica fewer than `δ` versions behind. Use this when staleness
  matters.
- `observe(change)` for each local change (value drift, bytes): bounds
  only what this replica has not yet *pushed*. It never hears about
  writes elsewhere, so a replica that rarely writes rarely syncs,
  however stale it is. W1 below uses this kind of estimate.

`next_plan()` says what the coming sync carries without committing it,
so a failed send leaves the planner unchanged and still due; `plan()`
commits. The first sync is always a `FullDigest` (a fresh peer has no
shared baseline to delta against); after that, sync number `s` carries
a digest exactly when `s − 1` is a multiple of `digest_every`. A NaN or
infinite input makes the planner due at once instead of disabling it
(up to 0.2.0 a NaN stopped synchronisation silently). `try_new`
returns a `ConfigError` for a bad `δ` or cadence; `new` panics. See
`examples/basic.rs` for a runnable version.

## The mathematics: what a deadband bounds

### The intuition

A deadband is a promise to stay quiet while nothing important has
changed. Everything hangs on what "changed" is measured against. Measure
each moment against the moment before, and a slow, steady drift never
looks like a change, so the replica never syncs while it walks away from
the truth. Measure against the last thing you sent, and the drift adds
up until it crosses the line. And whatever you measure, the deadband
bounds that and nothing else: count your own edits, and you learn
nothing about edits made elsewhere.

### Definitions

- The **divergence** `D` is the quantity you want to keep small: for
  example the versions a replica has not seen (a global write counter
  minus the versions it has seen), or the distance `|x − held|` between
  a value and the copy made at the last sync.
- The **estimate** `E` is what you feed the planner: `observe(c)` adds
  `|c|` to it, `set_divergence(e)` replaces it with `|e|`, and `plan()`
  resets it to 0. A NaN or infinite input makes it `+∞`.
- `due()` is `E ≥ δ`. A **check** is one call to `due()`, followed by a
  sync (`plan()`, after your send succeeds) when it is true.
- A deadband is **anchored** when `E` measures change since the last
  sync, and **consecutive** when it measures change since the previous
  sample.

These are the fleet's "deadbands that act against the last value sent"
(structure #3 in "The mathematics under the fleet"), the same pattern as
send-on-delta sampling and event-triggered control.

### The precise statements

**Proposition 5 (a deadband bounds what its estimate bounds;** proven,
and tested). If at every check the estimate is at least the true
divergence (`E ≥ D`), and a sync resets both to zero, then after every
check `D < δ`. If the estimate is not an upper bound, nothing is bounded.

*Proof.* At a check either `E < δ`, so `D ≤ E < δ`; or `E ≥ δ`, and the
sync sets `D = 0`. ∎ With versions behind as the estimate, `E = D`, and
since versions are integers the lag after a check is at most `δ − 1`. The
estimate table under "Measured" shows exactly that (maximum 7, 31, 127,
511 at `δ` = 8, 32, 128, 512), `tests/estimates.rs` checks it for five
deadbands, and local-drift estimates, which never hear about other
replicas' writes, leave 85.0% to 98.6% of reads stale. This is the
math doc's Proposition 5, and the numbers agree with it.

**Proposition 4 (deadbands must be anchored;** proven, and tested on the
crate's own planner). `observe` is anchored: the sum of the changes since
the last sync is at least the distance moved since then (the triangle
inequality), so by Proposition 5 the error after a check stays below `δ`.
Feeding `set_divergence` the change since the previous sample is not:
drift slower than `δ` per sample never makes the planner due, and the
error grows without bound.

![A value drifting 0.3 per sample: the anchored planner syncs every fourth sample and keeps the held value within delta; the consecutive one is never due and stays at zero](docs/figures/anchoring.svg)

`cargo run --release --example proving_ground` runs one replica through
1,000 samples under each estimate (`examples/support/anchoring.rs`;
`tests/readme_tables.rs` checks that this table is what it prints):

| input | estimate fed to `SyncPlanner` (δ = 1) | syncs in 1,000 samples | largest error after a check | error at the end |
|---|---|---|---|---|
| drift 0.3 per sample | `observe(step)`: sum of changes since the last sync | 250 | 0.90 | 0.00 |
| drift 0.3 per sample | `set_divergence(x − held)`: distance from the last sync | 250 | 0.90 | 0.00 |
| drift 0.3 per sample | `set_divergence(x − previous)`: change since the previous sample | 0 | 300.00 | 300.00 |
| drift 0.9 per sample | `observe(step)`: sum of changes since the last sync | 500 | 0.90 | 0.00 |
| drift 0.9 per sample | `set_divergence(x − held)`: distance from the last sync | 500 | 0.90 | 0.00 |
| drift 0.9 per sample | `set_divergence(x − previous)`: change since the previous sample | 0 | 900.00 | 900.00 |
| drift 1.5 per sample | `observe(step)`: sum of changes since the last sync | 1000 | 0.00 | 0.00 |
| drift 1.5 per sample | `set_divergence(x − held)`: distance from the last sync | 1000 | 0.00 | 0.00 |
| drift 1.5 per sample | `set_divergence(x − previous)`: change since the previous sample | 1000 | 0.00 | 0.00 |
| swing ±0.6 | `observe(step)`: sum of changes since the last sync | 500 | 0.60 | 0.00 |
| swing ±0.6 | `set_divergence(x − held)`: distance from the last sync | 0 | 0.60 | 0.00 |
| swing ±0.6 | `set_divergence(x − previous)`: change since the previous sample | 0 | 0.60 | 0.00 |

The first row reproduces the math doc's test exactly (anchored error
0.90, consecutive error 300 after 1,000 samples). The last three rows show
the price of `observe`'s upper bound: on a value that swings back and
forth it syncs 500 times although the value never moves more than 0.6
from the last sync, while the exact distance never syncs. Both are sound;
the sum is cheaper to compute and costs syncs on noisy input.

### A worked example

The `Use` block above: `δ = 32`, a digest every 32 syncs, a global
counter at 100 and 60 versions seen. The estimate is 40, `40 ≥ 32`, so
the planner is due; `next_plan()` is `FullDigest` because this is the
first sync; `plan()` commits it and resets the estimate to 0. Had the
replica seen 70 versions, the estimate would be 30 and the replica would
stay quiet, 30 versions behind, which is inside the promise "fewer than
32". Later syncs carry a digest on syncs 1, 33, 65 and 97 of the first
hundred (a unit test pins this).

In the anchoring table, a drift of 0.3 per sample sums to 0.3, 0.6, 0.9
(quiet), then 1.2 (due): one sync every four samples, 250 in 1,000, and
the largest error after a check is 0.9. At 0.9 per sample it is due every
second sample (500 syncs); at 1.5, every sample.

**Cost.** `due`, `observe`, `set_divergence`, `next_plan` and `plan` are
O(1) with no allocation; a `SyncPlanner` is 32 bytes on x86_64 (printed
by the proving ground). The planner is `no_std` with
`default-features = false`.

## Measured — reproduced by this crate

Every number in this section is generated by this crate's own code.
W1 and W2 come from `src/workload.rs`, are pinned by
`tests/reproduction.rs`, and were preregistered in `docs/PREREG.md`
(0.2.0); the estimate tables come from a second, independent simulator
(0.3.0, pinned as described there). Regenerate with:

```text
$ cargo run --example proving_ground --release
$ cargo run --example gossip_freshness --release
$ cargo run --example estimates --release
```

### Deadband sweep (workload W1: N=512, K=256, 2,000 rounds, seeded)

| deadband δ | sync bytes | vs always-sync | p95 per-node staleness | syncs |
|---|---|---|---|---|
| 0 (always) | 194,863,104 | 1× | 0.00 | 1,024,000 |
| 1 | 17,919,456 | 10.9× less | 8.67 | 5,034 |
| 2 | 3,096,224 | **62.9× less** | 14.83 | 773 |
| 4 | 28,992 | 6,721× less | 19.59 | 7 |

Honest limits: δ≥4 is a cliff in this workload — syncs nearly stop
(7 in 2,000 rounds). 0.2.0 attributed this to the estimates
saturating; 0.3.0's second simulator shows the cause is the estimate
itself: W1's estimate is the largest drift of a replica's *own* writes
on any one key, so at δ = 4 it needs one write of about 4σ (probability
≈ 6×10⁻⁵ per write), and 505 of 512 replicas never sync at all (next
section). Read the usable region δ≈1–2 as "usable for this estimate":
even there 85–96% of reads are stale. Staleness is workload drift, not a
constant: size δ to your drift rate, not for comfort. W1 charges no
digest bytes (16 B per changed key + 64 B header per sync); digest
cost is what W2 measures.

### Gossip freshness and digest cadence (workload W2: K=1024, 600 rounds, seeded)

| replicas N | naive gossip vs MESI | amortised digest vs MESI | stale reads |
|---|---|---|---|
| 64 | 1.43× **more** bytes | 91.2% less | 52.9% |
| 256 | 3.80× more | 85.1% less | 72.6% |
| 1,024 | 6.64× more | 77.7% less | 87.6% |
| 4,096 | 8.13× more | 73.9% less | 97.3% |

"Naive" pays a full version vector on every merge under a bandwidth
budget; "amortised" pays deltas every round and the digest 1-in-32 —
the cadence `SyncPlanner::new(delta, 32)` encodes.

### Choosing the divergence estimate (0.3.0: integer staleness, second simulator)

W1 measures value drift under one estimate. This section asks what the
planner actually bounds under four estimates on W1's workload (512
replicas, 256 keys, 2,000 rounds, 8 writes per round, seed `0x5eed0011`),
measuring staleness as integers: *versions behind* counts writes a
replica has not seen; *stale reads* is the fraction of (replica, key)
reads missing another replica's write. A sync costs a 64 B header plus
16 B per distinct key written since the replica's last sync, plus 8 B per
replica for a digest. Printed by `cargo run --release --example
estimates` (simulator: `examples/support/sim.rs`), and pinned three ways:
`tests/readme_tables.rs` fails if these tables differ from what it
prints, `tests/estimates.rs` cross-checks its bookkeeping against a
brute-force re-implementation, and `tests/cross_check.rs` checks that,
run with W1's estimate and no digest charge, it reproduces W1's syncs
and bytes exactly at every δ.

Digest every 32 syncs:

| estimate | δ | syncs | bytes | vs always | versions behind p95 / max | stale reads | never synced |
|---|---|---|---|---|---|---|---|
| always sync | - | 1,024,000 | 326,983,680 | 1x | 0 / 0 | 0.0% | 0 |
| versions behind | 8 | 1,008,309 | 323,824,816 | 1.0x less | 0 / 7 | 0.0% | 0 |
| versions behind | 32 | 251,982 | 173,244,112 | 1.9x less | 24 / 31 | 4.6% | 0 |
| versions behind | 128 | 62,921 | 115,877,936 | 2.8x less | 120 / 127 | 20.4% | 0 |
| versions behind | 512 | 15,420 | 58,140,976 | 5.6x less | 487 / 511 | 56.6% | 0 |
| local drift, sum | 2 | 4,699 | 20,462,256 | 16.0x less | 3,062 / 7,331 | 85.0% | 0 |
| local drift, sum | 8 | 1,254 | 7,312,880 | 44.7x less | 6,758 / 13,664 | 94.7% | 0 |
| local drift, max key | 1 | 5,034 | 20,016,608 | 16.3x less | 4,479 / 14,114 | 85.3% | 0 |
| local drift, max key | 2 | 773 | 4,734,624 | 69.1x less | 13,256 / 15,980 | 96.3% | 112 |
| local drift, max key | 4 | 7 | 57,664 | 5,670x less | 15,176 / 15,984 | 98.6% | 505 |

- **Versions behind is the honest trade.** The maximum lag is always
  `δ − 1` (a tested invariant), and bytes fall 1.9× at `δ = 32` and
  5.6× at `δ = 512`. `δ = 8` saves nothing here, because 8 writes land
  every round, so every replica is due every round: set `δ` above the
  per-round write rate.
- **The figure at the top draws this table.** Left, every row as stale
  reads against bytes; right, the maximum lag against `δ`, where the
  versions-behind rows sit on the line `δ − 1` (Proposition 5).
- **Local drift buys its savings with freshness.** 16–5,670× fewer
  bytes, but replicas end thousands of versions behind and 85–99% of
  reads are stale. The max-key rows are W1's estimate: same 5,034 / 773 /
  7 syncs.

Digest cadence, versions-behind estimate at δ = 32:

| digest every | digests | digest bytes | delta bytes | total bytes | digest share |
|---|---|---|---|---|---|
| 1 | 251,982 | 1,032,118,272 | 139,689,680 | 1,171,807,952 | 88.1% |
| 4 | 63,168 | 258,736,128 | 139,689,680 | 398,425,808 | 64.9% |
| 32 | 8,192 | 33,554,432 | 139,689,680 | 173,244,112 | 19.4% |
| 256 | 1,024 | 4,194,304 | 139,689,680 | 143,883,984 | 2.9% |
| first sync only | 512 | 2,097,152 | 139,689,680 | 141,786,832 | 1.5% |

With 512 replicas a digest is 4 KB, about 7× a typical delta sync here,
so digesting on every sync spends 88% of all bytes on digests; one in 32
cuts the total 6.8× and leaves digests at 19%, the same direction as
W2. The digest's job (repairing replicas that missed deltas) is not
simulated: this workload loses no messages, so the table prices the
cadence and does not show what a rarer digest risks.

### What changed from the 0.1.0 table (the disagreement, honestly)

The 0.1.0 README's table came from a seeded **Python** model (Sim C2,
seed 11); the crate's own example printed a different metric and
different δ=0 bytes, so the crate did not reproduce its own claims.
The table above is the Rust regeneration (same workload semantics and
parameters; a different RNG stream — xorshift64\* here, NumPy PCG64
there). The two agree closely, and differ where the stream matters:

| δ | Python bytes (0.1.0) | Rust bytes (0.2.0) | Python p95 | Rust p95 |
|---|---|---|---|---|
| 0 | 194,764,800 | 194,863,104 | 0 | 0.00 |
| 1 | 17,978,272 | 17,919,456 | 7.98 | 8.67 |
| 2 | 3,006,912 | 3,096,224 | 14.87 | 14.83 |
| 4 | 12,480 | 28,992 | 21.87 | 19.59 |

The material disagreement is δ=4 sync counts — **3 (Python) vs 7
(Rust)** — a cliff-edge count that a different random stream moves;
both agree the cliff exists and that δ≈1–2 is the usable region. The
W2 ranges likewise reproduce the Python Sim A/A2 ranges (naive
1.44×→8.10×, amortised 91.1%→74.0%, stale 52.7%→97.2%) to within
stream noise. Where they had disagreed materially, the regenerated
numbers govern — that is the point of the release. Full claim-by-claim
accounting: `docs/CLAIM-AUDIT.md`.

The second simulator re-runs the same four rows (`cargo run --release
--example estimates`, last table): the max-key local-drift estimate with
no digest bytes charged gives W1's syncs and bytes exactly
(`tests/cross_check.rs`). Its error column is a different statistic from
W1's: the p95 over (replica, sample) of the largest per-key error, where
W1 reports the p95 over rounds of the cross-replica mean of per-node
error, so the two columns are not expected to match.

| δ | 0.1.0 sync bytes (Python) | this simulator, sync bytes | ratio | 0.1.0 p95 staleness | p95 max-key drift error | syncs |
|---|---|---|---|---|---|---|
| 0 (always) | 194,764,800 | 194,863,104 | 1.001 | 0.00 | 0.00 | 1,024,000 |
| 1 | 17,978,272 | 17,919,456 | 0.997 | 7.98 | 13.42 | 5,034 |
| 2 | 3,006,912 | 3,096,224 | 1.030 | 14.87 | 19.04 | 773 |
| 4 | 12,480 | 28,992 | 2.323 | 21.87 | 19.97 | 7 |

## When NOT to use

- You need a *budget invariant* across replicas (never overspend a
  shared total), not just freshness: `escrow-crdt`.
- You are filtering a *signal* with a deadband, not planning syncs:
  `deadband-filter`, `deadband-primitive`.
- Fixed-frame sensor state with snap-to-grid semantics: `csi-snap`.
- Strong consistency: this planner deliberately trades freshness for
  bytes. If stale reads are unacceptable, no deadband setting fixes
  that — and W2's stale-read column is the size of what you'd accept.

## Near misses — where to look next

- Close but you must *detect* divergence going wrong (a peer
  equivocating): monitor the merge-conflict stream with `e-process`.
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

## What this version does and does not do

Checked against 0.3.0 (`next/` at 60d16cf) on 2026-12-29 with the tests,
`proving_ground` and `estimates`:

1. **It bounds the estimate, not the staleness.** Nothing in the planner
   knows what your estimate means. Fed local change, it keeps each
   replica's unpushed change small and says nothing about how far behind
   the replica is (85.0% to 98.6% stale reads above).
2. **The versions-behind bound holds at checks.** "Fewer than `δ`
   versions behind" is true after each check (Proposition 5). Between
   checks a replica can fall further behind; consult the planner after
   every batch of writes, as the simulator does after every round.
3. **`observe` over-approximates.** It sums sizes of changes, an upper
   bound on the distance moved, so on input that swings back and forth it
   syncs when the value has not moved (500 syncs against 0 for the exact
   distance in the anchoring table). Sound, but not free.
4. **No message loss, no repair.** The planner does not detect failed or
   lost syncs; `next_plan()` and `plan()` only let a failed send leave the
   planner due. The digest's repair job is not simulated.
5. **The δ ≥ 4 cliff is a property of W1's estimate,** not of the
   planner (505 of 512 replicas never sync); 0.2.0's explanation was
   wrong and is corrected above and in the CHANGELOG.

## Reproduce the numbers and figures

```text
cargo test --all-features                      # unit, integration and README doctests, incl. tests/readme_tables.rs
cargo run --release --example proving_ground   # W1, the anchoring table, the planner's size
cargo run --release --example gossip_freshness # W2
cargo run --release --example estimates        # the estimate, digest-cadence and 0.1.0 tables
python3 docs/figures/make_figures.py           # redraw both figures from the last two commands
```

The figure script needs only the Python standard library;
`docs/figures/svgkit.py` draws the SVGs.

## References

Cited from memory, not re-checked against the papers.

- R. D. Luce. Semiorders and a theory of utility discrimination. *Econometrica* 24(2), 1956 (indifference that is not transitive: why consecutive deadbands drift).
- M. Miśkowicz. Send-on-delta concept: an event-based data reporting strategy. *Sensors* 6(1), 2006.
- P. Tabuada. Event-triggered real-time scheduling of stabilizing control tasks. *IEEE Trans. Automatic Control* 52(9), 2007.
- K. J. Åström, B. Bernhardsson. Comparison of Riemann and Lebesgue sampling for first order stochastic systems. *CDC* 2002.
- D. S. Parker et al. Detection of mutual inconsistency in distributed systems. *IEEE Trans. Software Engineering* SE-9(3), 1983 (version vectors).
- M. Shapiro, N. Preguiça, C. Baquero, M. Zawirski. Conflict-free replicated data types. *SSS* 2011.
- M. S. Papamarcos, J. H. Patel. A low-overhead coherence solution for multiprocessors with private cache memories. *ISCA* 1984 (MESI).
- Casey, "The mathematics under the fleet" (2026-12-29): Propositions 4 (anchoring) and 5 (a deadband bounds what its estimate bounds).

**Reading this crate as an agent?** Start with `AGENTS.md` — the
decision tree, failure-mode table and copyable recipes — and
`docs/PREREG.md` for what the test battery promised.
