# Changelog

## 0.3.1 (2027-01-01)

Docs-only release; no code change from 0.3.0. The README, which is also the
crate's front page on docs.rs and crates.io, now explains the math behind the crate from
the intuition to the exact statements, with figures, references, runnable examples and the
numbers those examples print.

## 0.3.0 — 2026-12-29

Minor release: new API and two behaviour fixes on top of 0.2.0. Code
written against 0.2.0 compiles unchanged with default features.

### Fixed
- A NaN passed to `observe` or `set_divergence` made `due()` false
  forever, silently stopping synchronisation. Any non-finite input now
  makes the planner due until the next `plan()`, so a broken estimate
  costs one sync.
- `new` rejected NaN but accepted an infinite `delta`, which is never
  due. It now panics on it (message still starts "deadband delta must
  be positive"); `try_new` returns `ConfigError::Delta`. This is the
  behaviour change that makes this a minor release.
- The README's explanation of W1's δ≥4 cliff ("per-node divergence
  estimates saturate") was wrong. W1's estimate is the largest drift of
  a replica's *own* writes on one key, so at δ = 4 a single write of
  about 4σ is needed and 505 of 512 replicas never sync. Corrected in
  the README and AGENTS.md, with the measurement below.
- 0.2.0 failed `cargo fmt --check` and `cargo clippy -D warnings`
  (`needless_range_loop` in `workload`); its README `Use` block did not
  compile. All fixed; the README is now a doctest.

### Added
- `SyncPlanner::next_plan`: what the next sync carries, without
  committing, so a failed send leaves the planner unchanged and due.
- `SyncPlanner::try_new` and `ConfigError` (`std::error::Error` with
  feature `std`).
- `no_std` and allocation-free planner with `default-features = false`;
  the `workload` module moves behind the new default feature `std`.
  Builds for `thumbv7em-none-eabihf`. `rust-version = "1.70"`, checked.
- `SyncPlan` derives `Hash`; `SyncPlanner` derives `PartialEq`.
- "Choosing the divergence estimate": a second, independently written
  simulator (`examples/support/sim.rs`, `cargo run --release --example
  estimates`) measures staleness as integers under four estimates on
  W1's workload. Versions behind keeps every replica under δ versions
  behind (4.6% stale reads and 1.9× fewer bytes at δ = 32); local-drift
  estimates save 16–5,670× bytes with 85–99% of reads stale. Plus a
  digest-cadence table (digesting every sync spends 88% of bytes on
  digests; 1-in-32 spends 19%).
- `tests/cross_check.rs`: the second simulator reproduces W1's syncs and
  bytes exactly at δ = 0, 1, 2, 4. `tests/estimates.rs`: its Fenwick-tree
  bookkeeping matches a brute-force re-implementation, versions behind
  never reaches δ, digest accounting, a pinned small run.
  `tests/readme_tables.rs`: the README's new tables are what it prints.
- Planner unit tests: the closed-form digest cadence equals the 0.2.0
  state machine over 5,000 syncs for eight cadences (the implementation
  now uses the closed form; behaviour unchanged), `next_plan` does not
  commit, non-finite input, config errors.
- Documentation for every public item of `workload` (`missing_docs` is
  now on). CI workflow: stable and 1.70, `no_std` target build, fmt,
  clippy, rustdoc, package.

## 0.2.0 — 2026-12-28

The depth release that pays 0.1.0's claim debt (see
`docs/CLAIM-AUDIT.md`): the crate now reproduces its own measured
tables from its own Rust code.

- New `workload` module: seeded Rust ports of the Thor revisit's
  Python models with the same semantics and parameters —
  `run_deadband` (W1, the deadband sweep, Sim C/C2) and `run_gossip`
  (W2, gossip freshness and digest cadence, Sim A/A2).
- README measured tables regenerated from the Rust workloads. They
  agree closely with the 0.1.0 Python-model tables; the one material
  disagreement (δ=4 sync count, 3 Python vs 7 Rust — an RNG-stream
  effect at a cliff edge) is reported in the README, and the
  regenerated numbers govern.
- The gossip results the 0.1.0 README stated without a reproducer
  (naive gossip 1.4×–8.1× MESI bytes; amortised digest 74–91%
  reduction; stale reads 53% at 64 replicas, 97% at 4,096) are now
  reproduced by `run_gossip` and the `gossip_freshness` example.
- `examples/proving_ground` now prints the actual README table
  (p95 per-node staleness, exact δ=0 semantics) instead of a
  different metric; new `examples/gossip_freshness` and
  `examples/basic`.
- Reproduction battery preregistered in `docs/PREREG.md`;
  `tests/reproduction.rs` checks the preregistered criteria plus an
  exact-value snapshot of the W1 table.
- `AGENTS.md` added (decision tree, failure-mode table, recipes) per
  the fleet's agentic-docs standard.
- Planner API unchanged; added `delta()` and `digest_every()`
  accessors and tests for the inclusive due-boundary, sign handling,
  the exact 1-in-32 digest cadence, and counter monotonicity.

## 0.1.0 — 2026-12-28

- `SyncPlanner`: deadband-gated sync planning with amortised
  full-digest cadence. README measured table from a seeded Python
  model (Sim C2) — superseded by 0.2.0's Rust regeneration.
