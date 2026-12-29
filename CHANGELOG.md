# Changelog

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
