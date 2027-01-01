# Claim audit — deadband-sync 0.1.0 → 0.2.0

## Changes in 0.3.0 (2026-12-29)

| Claim | Status |
|---|---|
| "δ≥4 is a cliff because per-node estimates saturate" (0.2.0 README) | **false as explained**; the cliff is the local max-key estimate needing a ≈4σ own write. Narrowed; measured in the estimate table |
| "the usable region is δ≈1–2" | **narrowed** to "for this estimate": 85–96% stale reads there |
| `set_divergence(versions behind)` bounds lag at δ − 1 | **tested** (`versions_behind_bounds_staleness_by_delta`) and measured |
| Local-drift estimates do not bound staleness | **tested** (`local_estimates_do_not_bound_staleness`) and measured |
| Two simulators agree on W1 | **tested** exactly (`tests/cross_check.rs`) |
| NaN cannot stop synchronisation | was **false** (0.2.0 bug); fixed and tested |
| README code compiles | was **false** (0.2.0 `Use` block used undefined names); now a doctest |
| no_std, allocation-free planner; MSRV 1.70 | **tested** (thumbv7em build; `cargo +1.70.0 test`) |

Method (claim-debt rule, Duet Round 6 Q3): every capability and number
in the 0.1.0 description, README, crate docs and CONTRACT is listed and
marked **implemented+tested**, **implemented, untested**, or **absent**,
as published in 0.1.0. Anything not in the first column is debt; 0.2.0
pays it by implementing+testing, or narrows the text.

| # | 0.1.0 claim (source) | 0.1.0 status | 0.2.0 disposition |
|---|---|---|---|
| 1 | Deadband gating: sync due only when estimated divergence ≥ δ (README, docs, CONTRACT) | implemented+tested (`due_only_at_threshold`) | kept; more tests (exact-boundary, negative magnitudes) |
| 2 | Amortised full-digest cadence: every `digest_every`-th sync is a FullDigest; first sync always digests (README, docs, CONTRACT) | implemented+tested (`plan_resets_and_first_is_digest`, `digest_every_one_always_digests`) | kept; cadence counted exactly for `digest_every=32` (PREREG crit. 8) and costed in workload W2 |
| 3 | Counters `syncs()`/`digests()` monotone (CONTRACT) | implemented, **untested** as stated (values checked, monotonicity across resets not isolated) | tested explicitly |
| 4 | Measured deadband table: bytes + p95 staleness for δ ∈ {0,1,2,4} (README) | **absent from the crate's own code**: numbers are Sim C2 Python outputs (verified 2026-12-28: Python reproduces them exactly, seed 11). The Rust example printed a different metric (mean, not p95) and different δ=0 bytes | **paid**: `workload::run_deadband` reproduces the table from Rust; README table replaced by the regenerated numbers; disagreement with the Python table reported in the README |
| 5 | "δ≥4 is a cliff — syncs nearly stop (3 in 2,000 rounds)" (README) | Python-only (Sim C: 3 syncs — verified); Rust example did not report sync counts at all | reproduced in kind by W1 (PREREG crit. 4); README states the Rust sync count and notes the Python count differs by RNG stream |
| 6 | Naive gossip CRDT moves 1.4×–8.1× more bytes than MESI (README) | **absent**: Python Sim A only (verified 2026-12-28: ratio 1.44 at N=64, 8.10 at N=4096, seed 11) | W2 ports Sim A semantics to Rust (`workload::run_gossip`); README reports the Rust range beside the Python range |
| 7 | Amortised digest (1-in-32) → 74–91% traffic reduction vs MESI (README) | **absent**: Python Sim A2 only (verified: 91.1% at N=64, 74.0% at N=4096, seed 11) | same as #6 — W2 amortised arm |
| 8 | Stale reads 53% at 64 replicas, 97% at 4,096 (README) | **absent**: Python Sim A only (verified: 0.527 / 0.972, seed 11) | same as #6 — W2 stale-fraction output at N=64 and N=4096 |
| 9 | "Local writes are O(1)" (README) | a property of the modelled CRDT, not of this crate's code; untestable here | text narrowed: attributed to the gossip model, not stated as a crate property |
| 10 | Near-miss pointers: `e-process` has a `conflict_watch` example; `deadband-filter`, `deadband-primitive`, `csi-snap`, `agent-perception` exist as alternatives (README) | not verifiable from this crate; pointers, not capabilities | kept as pointers (they make no claim about *this* crate); the `conflict_watch` file does exist beside the source models in the revisit folder |
| 11 | "Pure logic, zero dependencies; the planner moves no bytes" (README, docs) | implemented+tested (Cargo.toml has no dependencies; planner API has no I/O) | kept; `cargo package` file list confirms no new dependencies in 0.2.0 |

**Audit result:** one small debt (the table, #4/#5) and one background
block (#6–#8) that the README presented without saying the crate could
not reproduce it. 0.2.0 pays #4/#5 by reproduction and #6–#8 by porting
the gossip model into the crate's workload module; #9 is narrowed.
No claim in 0.2.0's README is stated beyond what `cargo test` or a
named example run produces.
