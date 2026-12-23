//! Player capsule casts over uneven terrain (displacement-like faces of about 0.19 m2), by kind
//! of cast. `cargo run --release --example terrain_bench -p gs-sim-trace [spots]`.
//! `answers` sums up every fraction: two builds that print the same one answered the same.

use gs_sim_trace::gjk::{F3, GShape, Geom, Mover, Xf, narrow};
use gs_sim_trace::mirror::Mirror;
use gs_sim_trace::piece::V3;
use std::time::Instant;

const SIDE: usize = 120;
const CELL: f64 = 0.61;
const ROUNDS: usize = 5;

fn rng(state: &mut u64) -> f64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 11) as f64 / (1u64 << 53) as f64
}

fn ground(s: &mut u64) -> Vec<F3> {
    let row = SIDE + 1;
    let rough: Vec<f64> = (0..row * row).map(|_| rng(s) * 0.12).collect();
    let at = |x: usize, z: usize| {
        let (px, pz) = (x as f64 * CELL, z as f64 * CELL);
        let hills = (px * 0.21).sin() * 0.8 + (pz * 0.17).cos() * 0.6;
        narrow([px, hills + rough[z * row + x], pz])
    };
    let mut faces = Vec::new();
    for z in 0..SIDE {
        for x in 0..SIDE {
            let (a, b) = (at(x, z), at(x + 1, z));
            let (c, d) = (at(x + 1, z + 1), at(x, z + 1));
            faces.extend([a, b, c, a, c, d]);
        }
    }
    faces
}

fn main() {
    let spots = std::env::args().nth(1).and_then(|a| a.parse().ok());
    let spots: usize = spots.unwrap_or(20_000);
    let mut s = 0x2545_F491_4F6C_DD1D_u64;
    let geom = Geom::faces(ground(&mut s)).expect("faces");
    let m = Mirror::with_shapes(
        Vec::new(),
        vec![GShape::new(geom, Xf::IDENTITY, 1, 0, [0, 0])],
    );
    let capsule = Mover::Capsule {
        radius: 0.4,
        height: 1.8,
    };
    let mut kinds: [(&str, Vec<(V3, V3)>); 4] =
        ["forward", "step up", "step forward", "down"].map(|n| (n, Vec::new()));
    let far = SIDE as f64 * CELL;
    for _ in 0..spots {
        let x = 2.0 + rng(&mut s) * (far - 4.0);
        let z = 2.0 + rng(&mut s) * (far - 4.0);
        let drop = [0.0, -8.0, 0.0];
        let (safe, _) = m.cast_motion([x, 5.0, z], drop, capsule, 1);
        let gap = 0.001 + rng(&mut s) * 0.02;
        let stand = [x, 5.0 - 8.0 * f64::from(safe) + gap, z];
        let (sin, cos) = (rng(&mut s) * std::f64::consts::TAU).sin_cos();
        let step = 0.05 + rng(&mut s) * 0.06;
        let forward = [cos * step, 0.0, sin * step];
        let raised = [stand[0], stand[1] + 0.45, stand[2]];
        kinds[0].1.push((stand, forward));
        kinds[1].1.push((stand, [0.0, 0.45, 0.0]));
        kinds[2].1.push((raised, forward));
        kinds[3].1.push((raised, [0.0, -0.6, 0.0]));
    }
    let mut total = 0.0;
    for (name, casts) in &kinds {
        let mut best = f64::INFINITY;
        let (mut stopped, mut answers) = (0, 0_u64);
        for _ in 0..ROUNDS {
            (stopped, answers) = (0, 0);
            let start = Instant::now();
            for (from, motion) in casts {
                let (low, hi) = m.cast_motion(*from, *motion, capsule, 1);
                stopped += usize::from(low < 1.0);
                let bits = u64::from(low.to_bits()) << 32 | u64::from(hi.to_bits());
                answers = answers.rotate_left(5).wrapping_mul(0x100_0000_01B3) ^ bits;
            }
            best = best.min(start.elapsed().as_secs_f64() * 1e6 / spots as f64);
        }
        total += best;
        println!("{name}: {best:.3} us/cast, {stopped} stopped of {spots}, answers {answers:016x}");
    }
    println!("all: {:.3} us/cast", total / kinds.len() as f64);
}
