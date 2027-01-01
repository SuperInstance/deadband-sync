//! Seeded workloads that produce every measured number in the README.
//!
//! Two models, both ports of the Thor revisit's seeded Python models
//! (same workload semantics and parameters; a different RNG stream —
//! xorshift64\* + Box–Muller here, NumPy PCG64 there — so exact values
//! differ from the Python outputs and the README says where):
//!
//! * **W1, the deadband sweep** ([`run_deadband`]) — Sim C/C2 of
//!   `crdt_sim_bcd.py` / `crdt_sim_b2c2.py`: N=512 replicas track a
//!   shared K=256 vector under Gaussian drift; a replica syncs only
//!   when its estimated divergence reaches the deadband δ.
//! * **W2, gossip freshness and digest cadence** ([`run_gossip`]) —
//!   Sim A/A2 of `crdt_sim_a.py` / `crdt_sim_a2.py`: Zipf key traffic,
//!   MESI byte accounting on the same op stream, and CRDT gossip under
//!   two digest disciplines — a full version vector on every merge
//!   (naive) vs deltas every round with the digest amortised 1-in-32
//!   (this crate's discipline).
//!
//! The pass criteria for both workloads were preregistered in
//! `docs/PREREG.md` before this code was run.

use crate::SyncPlanner;

/// Deterministic RNG: xorshift64* with a Box–Muller Gaussian.
/// Zero dependencies; the stream is fixed by the seed alone.
#[derive(Debug, Clone)]
pub struct Rng(pub u64);

impl Rng {
    /// A generator whose whole stream is fixed by `seed`.
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }

    /// Next raw 64-bit output (xorshift64*).
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }

    /// Uniform in [0, n).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    /// Uniform in [0, 1).
    pub fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Standard normal (Box–Muller, cosine half).
    pub fn gauss(&mut self) -> f64 {
        let u1 = ((self.next_u64() >> 11) as f64 + 1.0) / (1u64 << 53) as f64;
        let u2 = (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }

    /// Fisher–Yates shuffle of `0..n`.
    pub fn permutation(&mut self, n: usize) -> Vec<usize> {
        let mut v: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
        v
    }
}

/// One row of the W1 deadband sweep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeadbandRow {
    /// The deadband this row was run at (0 means always sync).
    pub delta: f64,
    /// Total sync bytes charged (16 B per changed key + 64 B header
    /// per sync; no digest bytes — see [`run_deadband`]).
    pub bytes: u64,
    /// Total syncs across all replicas and rounds.
    pub syncs: u64,
    /// Mean of the per-round staleness samples (each sample is the
    /// cross-replica mean of per-node max |estimate − truth|).
    pub mean_staleness: f64,
    /// p95 of the same samples (NumPy-style linear interpolation).
    pub p95_staleness: f64,
}

/// NumPy-compatible percentile with linear interpolation.
fn percentile(samples: &[f64], p: f64) -> f64 {
    let mut s = samples.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if s.len() == 1 {
        return s[0];
    }
    let rank = p / 100.0 * (s.len() - 1) as f64;
    let lo = rank.floor() as usize;
    let hi = (lo + 1).min(s.len() - 1);
    let frac = rank - lo as f64;
    s[lo] * (1.0 - frac) + s[hi] * frac
}

/// W1: the deadband sweep (Sim C/C2 semantics).
///
/// N=512 replicas, K=256 keys, 2,000 rounds. Each round, 8 writers add
/// independent standard-normal increments to random keys of a shared
/// truth vector; a writer's own estimate absorbs its write, nobody
/// else's does. A replica's divergence estimate is the max over keys
/// of |estimate − last synced|; it syncs (paying 16 B per key where
/// its synced state differs from truth, plus a 64 B header, and
/// adopting truth) when the estimate reaches `delta`.
///
/// δ=0 is *always sync*: in the Python model `div >= 0` holds for
/// every replica every round, including zero-divergence replicas, so
/// this function syncs every replica every round for δ=0 rather than
/// approximating it with a tiny positive deadband (the 0.1.0 example's
/// approximation is why its δ=0 row disagreed with the table).
///
/// No digest bytes are charged: the Python model charged none, and
/// the planner is constructed with `digest_every = u32::MAX` so its
/// cadence cannot affect the byte count. Digest cost is measured in
/// W2, where the model actually charges it.
///
/// Staleness is sampled every 50 rounds (40 samples): per-node max
/// |estimate − truth|, averaged across nodes. This is Sim C2's
/// corrected per-node metric; Sim C's global-max metric is not used.
pub fn run_deadband(delta: f64) -> DeadbandRow {
    const N: usize = 512;
    const K: usize = 256;
    const ROUNDS: usize = 2000;
    let mut rng = Rng::new(0x5EED_0011);
    let mut truth = vec![0.0f64; K];
    let mut synced: Vec<Vec<f64>> = vec![vec![0.0; K]; N];
    let mut est: Vec<Vec<f64>> = vec![vec![0.0; K]; N];
    let mut planners: Vec<SyncPlanner> = (0..N)
        .map(|_| SyncPlanner::new(delta.max(1e-9), u32::MAX))
        .collect();
    let mut bytes: u64 = 0;
    let mut syncs: u64 = 0;
    let mut samples: Vec<f64> = Vec::new();
    for rd in 0..ROUNDS {
        for _ in 0..8 {
            let w = rng.below(N);
            let k = rng.below(K);
            let dv = rng.gauss();
            truth[k] += dv;
            est[w][k] += dv;
        }
        for i in 0..N {
            let due = if delta == 0.0 {
                true // Python semantics: div >= 0 is always true
            } else {
                let div = est[i]
                    .iter()
                    .zip(&synced[i])
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f64, f64::max);
                planners[i].set_divergence(div);
                planners[i].due()
            };
            if due {
                let changed = synced[i].iter().zip(&truth).filter(|(a, b)| a != b).count() as u64;
                bytes += changed * 16 + 64;
                syncs += 1;
                if delta != 0.0 {
                    planners[i].plan();
                }
                synced[i].copy_from_slice(&truth);
                est[i].copy_from_slice(&truth);
            }
        }
        if rd % 50 == 0 {
            let mut per_node = 0.0;
            for e in &est {
                per_node += e
                    .iter()
                    .zip(&truth)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f64, f64::max);
            }
            samples.push(per_node / N as f64);
        }
    }
    let mean = samples.iter().sum::<f64>() / samples.len() as f64;
    DeadbandRow {
        delta,
        bytes,
        syncs,
        mean_staleness: mean,
        p95_staleness: percentile(&samples, 95.0),
    }
}

/// How W2's gossip pays for version information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigestDiscipline {
    /// Full version vector (4 B × N) on every merge, merges served
    /// cheapest-first under a per-round bandwidth budget (Sim A).
    Naive,
    /// Deltas every round; the full digest only on rounds where
    /// `round % 32 == 0` (Sim A2) — the cadence [`SyncPlanner`]
    /// encodes as `digest_every`.
    Amortised,
}

/// Configuration for W2. The defaults ([`GossipConfig::full`]) are
/// Sim A/A2's: K=1024, 600 rounds.
#[derive(Debug, Clone, Copy)]
pub struct GossipConfig {
    /// Number of replicas.
    pub n: usize,
    /// Number of keys (Zipf-distributed traffic).
    pub k: usize,
    /// Gossip rounds to simulate.
    pub rounds: usize,
    /// RNG seed; the whole run is fixed by it.
    pub seed: u64,
}

impl GossipConfig {
    /// Sim A/A2's configuration at `n` replicas: K=1024, 600 rounds,
    /// the README's seed.
    pub fn full(n: usize) -> Self {
        GossipConfig {
            n,
            k: 1024,
            rounds: 600,
            seed: 0x5EED_00A2,
        }
    }
}

/// One W2 run's accounting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GossipRow {
    /// Number of replicas in this run.
    pub n: usize,
    /// The digest discipline this run used.
    pub discipline: DigestDiscipline,
    /// MESI bytes on the same op stream.
    pub mesi_bytes: u64,
    /// CRDT gossip bytes under the chosen discipline.
    pub crdt_bytes: u64,
    /// Fraction of reads whose key view was behind the global latest
    /// version at read time.
    pub stale_frac: f64,
    /// Number of reads counted (the denominator of `stale_frac`).
    pub reads: u64,
}

impl GossipRow {
    /// Traffic reduction of CRDT vs MESI, in percent (negative when
    /// CRDT moves *more* bytes than MESI).
    pub fn traffic_reduction_pct(&self) -> f64 {
        100.0 * (1.0 - self.crdt_bytes as f64 / self.mesi_bytes.max(1) as f64)
    }
}

fn zipf_cdf(k: usize, s: f64) -> Vec<f64> {
    let mut cdf = Vec::with_capacity(k);
    let mut acc = 0.0;
    for r in 1..=k {
        acc += 1.0 / (r as f64).powf(s);
        cdf.push(acc);
    }
    for v in &mut cdf {
        *v /= acc;
    }
    cdf
}

/// W2: gossip freshness and digest cadence (Sim A/A2 semantics).
///
/// Each round, every node issues one op on a Zipf(1.1)-popular key:
/// a write with probability 0.2, else a read. MESI bytes are charged
/// on the same stream (write: `sharers × 24 + 64`; read on an invalid
/// copy: 64). CRDT local ops are free of byte charges; all CRDT cost
/// is in the gossip merges that follow each round's ops:
///
/// * [`DigestDiscipline::Naive`]: nodes pair up by random permutation;
///   a pair's merge costs `16 × (union of dirty keys) + 4N`. Pairs are
///   served in ascending-cost order under a bandwidth budget of
///   64 KiB per node per round; the first pair that does not fit stops
///   the round (the Python model's `break`), and unmerged writes stay
///   dirty.
/// * [`DigestDiscipline::Amortised`]: every pair merges every round,
///   paying `20 × dirty keys` (key+version+value deltas), plus `4N`
///   per pair on digest rounds (`round % 32 == 0`).
///
/// A merged pair's views become the element-wise maximum; a key stays
/// dirty for the pair iff either side had unmerged writes and the
/// merged view is still behind the global version.
pub fn run_gossip(cfg: GossipConfig, discipline: DigestDiscipline) -> GossipRow {
    let (n, k, rounds) = (cfg.n, cfg.k, cfg.rounds);
    let mut rng = Rng::new(cfg.seed);
    let cdf = zipf_cdf(k, 1.1);
    // view/dirty are node-major [node][key]; valid is key-major
    // [key][node] so MESI column invalidation is a contiguous fill.
    let mut view = vec![0i32; n * k];
    let mut dirty = vec![false; n * k];
    let mut valid = vec![false; k * n];
    let mut sharers = vec![0i32; k];
    let mut gver = vec![0i32; k];
    let mut mesi_bytes: u64 = 0;
    let mut crdt_bytes: u64 = 0;
    let mut stale: u64 = 0;
    let mut reads: u64 = 0;
    let bw_budget: u64 = 64 * n as u64 * 1024;

    let sample_key = |rng: &mut Rng| -> usize {
        let u = rng.uniform();
        cdf.partition_point(|&c| c < u).min(k - 1)
    };

    for rd in 0..rounds {
        // One op per node, drawn first so MESI and CRDT see the
        // identical stream (as in the Python model).
        let mut keys = Vec::with_capacity(n);
        let mut is_write = Vec::with_capacity(n);
        for _ in 0..n {
            keys.push(sample_key(&mut rng));
            is_write.push(rng.uniform() < 0.2);
        }
        // ---- MESI accounting ----
        let mut written_keys: Vec<usize> = Vec::new();
        for node in 0..n {
            if is_write[node] {
                let key = keys[node];
                mesi_bytes += (sharers[key] as u64) * 24 + 64;
                if !written_keys.contains(&key) {
                    written_keys.push(key);
                }
            }
        }
        for &key in &written_keys {
            for v in &mut valid[key * n..(key + 1) * n] {
                *v = false;
            }
            sharers[key] = 0;
        }
        // Batch, as in the Python model: all writers are marked valid
        // after all invalidations, then reads are charged.
        for node in 0..n {
            if is_write[node] {
                let key = keys[node];
                if !valid[key * n + node] {
                    valid[key * n + node] = true;
                    sharers[key] += 1;
                }
            }
        }
        for node in 0..n {
            let key = keys[node];
            if !is_write[node] && !valid[key * n + node] {
                mesi_bytes += 64;
                valid[key * n + node] = true;
                sharers[key] += 1;
            }
        }
        // ---- CRDT ops ----
        // Batch, as in the Python model (np.add.at, then assignment):
        // every writer of a key this round is assigned the post-batch
        // global version, so co-writers of the same key in one round
        // are never behind each other. Assigning each writer the
        // version at its own write instead lets dirty flags persist
        // and spread epidemically — a different (and wrong, here)
        // model; see docs/PREREG.md.
        for node in 0..n {
            if is_write[node] {
                gver[keys[node]] += 1;
            }
        }
        for node in 0..n {
            let key = keys[node];
            if is_write[node] {
                view[node * k + key] = gver[key];
                dirty[node * k + key] = true;
            } else {
                reads += 1;
                if gver[key] - view[node * k + key] > 0 {
                    stale += 1;
                }
            }
        }
        // ---- CRDT gossip merges ----
        let perm = rng.permutation(n);
        let half = n / 2;
        let pairs: Vec<(usize, usize)> = (0..half).map(|i| (perm[i], perm[half + i])).collect();
        let pair_dirty: Vec<u64> = pairs
            .iter()
            .map(|&(a, b)| {
                (0..k)
                    .filter(|&j| dirty[a * k + j] || dirty[b * k + j])
                    .count() as u64
            })
            .collect();
        let merge = |view: &mut Vec<i32>, dirty: &mut Vec<bool>, a: usize, b: usize| {
            for j in 0..k {
                let m = view[a * k + j].max(view[b * k + j]);
                view[a * k + j] = m;
                view[b * k + j] = m;
                let d = (dirty[a * k + j] || dirty[b * k + j]) && m < gver[j];
                dirty[a * k + j] = d;
                dirty[b * k + j] = d;
            }
        };
        match discipline {
            DigestDiscipline::Naive => {
                let mut order: Vec<usize> = (0..half).collect();
                order.sort_by_key(|&i| pair_dirty[i] * 16 + 4 * n as u64);
                let mut spent: u64 = 0;
                for &i in &order {
                    let cost = pair_dirty[i] * 16 + 4 * n as u64;
                    if spent + cost <= bw_budget {
                        spent += cost;
                        let (a, b) = pairs[i];
                        merge(&mut view, &mut dirty, a, b);
                    } else {
                        break; // the Python model stops, not skips
                    }
                }
                crdt_bytes += spent;
            }
            DigestDiscipline::Amortised => {
                let digest_round = rd % 32 == 0;
                for (i, &(a, b)) in pairs.iter().enumerate() {
                    let mut cost = pair_dirty[i] * 20;
                    if digest_round {
                        cost += 4 * n as u64;
                    }
                    crdt_bytes += cost;
                    merge(&mut view, &mut dirty, a, b);
                }
            }
        }
    }
    GossipRow {
        n,
        discipline,
        mesi_bytes,
        crdt_bytes,
        stale_frac: stale as f64 / reads.max(1) as f64,
        reads,
    }
}
