//! Proving ground: the deadband-sync workload from the Thor revisit of
//! the CRDT intra-chip research package (SuperInstance-papers,
//! white-papers/CRDT_Research_Package), re-implemented against this
//! crate's planner.
//!
//! N=512 replicas track a shared K=256 vector. 8 writers per round add
//! Gaussian drift to random keys for 2000 rounds. A replica syncs (pays
//! 16 B per changed key + 64 B header, receives the true state) only
//! when its SyncPlanner says due. Prints the bytes-vs-staleness Pareto
//! for several deadbands. Reference numbers from the Thor run of the
//! same workload (Python model, 2026-12-27): delta=0 -> 194,764,800 B;
//! delta=1 -> 17,978,272 B; delta=2 -> 3,006,912 B (65x below always-sync)
//! at p95 per-node staleness 14.9 vs 8.0 for delta=1.
//!
//! Run: cargo run --example proving_ground --release

use deadband_sync::SyncPlanner;

// tiny deterministic RNG (xorshift64*) + Box-Muller, no dependencies
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12; x ^= x << 25; x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
    fn gauss(&mut self) -> f64 {
        let u1 = ((self.next() >> 11) as f64 + 1.0) / (1u64 << 53) as f64;
        let u2 = (self.next() >> 11) as f64 / (1u64 << 53) as f64;
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

fn run(delta: f64) -> (u64, f64) {
    const N: usize = 512;
    const K: usize = 256;
    const ROUNDS: usize = 2000;
    let mut rng = Rng(0x5EED_0011);
    let mut truth = vec![0.0f64; K];
    let mut synced: Vec<Vec<f64>> = vec![vec![0.0; K]; N];
    let mut est: Vec<Vec<f64>> = vec![vec![0.0; K]; N];
    let mut planners: Vec<SyncPlanner> =
        (0..N).map(|_| SyncPlanner::new(delta.max(1e-9), u32::MAX)).collect();
    let mut bytes: u64 = 0;
    let mut stale_sum = 0.0f64;
    let mut samples = 0u64;
    for rd in 0..ROUNDS {
        for _ in 0..8 {
            let w = rng.below(N);
            let k = rng.below(K);
            let dv = rng.gauss();
            truth[k] += dv;
            est[w][k] += dv;
        }
        for i in 0..N {
            // divergence estimate: max |est - synced| over keys
            let div = est[i].iter().zip(&synced[i])
                .map(|(a, b)| (a - b).abs()).fold(0.0f64, f64::max);
            planners[i].set_divergence(div);
            if planners[i].due() {
                let changed = synced[i].iter().zip(&truth)
                    .filter(|(a, b)| a != b).count() as u64;
                bytes += changed * 16 + 64;
                planners[i].plan();
                synced[i].copy_from_slice(&truth);
                est[i].copy_from_slice(&truth);
            }
        }
        if rd % 50 == 0 {
            let mut per_node = 0.0;
            for i in 0..N {
                per_node += est[i].iter().zip(&truth)
                    .map(|(a, b)| (a - b).abs()).fold(0.0f64, f64::max);
            }
            stale_sum += per_node / N as f64;
            samples += 1;
        }
    }
    (bytes, stale_sum / samples as f64)
}

fn main() {
    println!("delta   bytes_total   mean_pernode_max_staleness");
    for d in [0.0, 1.0, 2.0, 4.0, 8.0] {
        // delta=0 in the reference model means "sync every round"; the
        // planner requires delta > 0, so emulate with a hair above zero.
        let (b, s) = run(if d == 0.0 { 1e-6 } else { d });
        println!("{d:>5}   {b:>11}   {s:.2}");
    }
}
