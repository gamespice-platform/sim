//! The face bounds change no answer: random casts over uneven faces, with the bounds and with
//! every near face sent to GJK, compared to the bit.

use super::*;
use crate::mirror::Mirror;
use crate::piece::Piece;
use std::cell::Cell;

thread_local! {
    /// Makes this thread's casts skip the bounds: the reference.
    pub(super) static UNBOUNDED: Cell<bool> = const { Cell::new(false) };
}

/// Faces tried one by one, and casts a scene; a release run tries many more.
const SAMPLES: usize = if cfg!(debug_assertions) {
    600_000
} else {
    60_000_000
};
const CASTS: usize = if cfg!(debug_assertions) { 1500 } else { 30_000 };

fn rng(state: &mut u64) -> f64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 11) as f64 / (1u64 << 53) as f64
}

fn lerp(a: F3, b: F3, w: f64) -> V3 {
    [0, 1, 2].map(|i| f64::from(a[i]) * (1.0 - w) + f64::from(b[i]) * w)
}

fn span(s: &mut u64, half: f64) -> f64 {
    (rng(s) * 2.0 - 1.0) * half
}

/// A rough `n` by `n` grid of `cell`-sized squares, two faces each, `bump` high.
fn terrain(s: &mut u64, n: usize, cell: f64, bump: f64) -> Vec<F3> {
    let side = n + 1;
    let heights: Vec<f64> = (0..side * side).map(|_| rng(s) * bump).collect();
    let mid = n as f64 * 0.5;
    let at = |x: usize, z: usize| {
        narrow([
            (x as f64 - mid) * cell,
            heights[z * side + x],
            (z as f64 - mid) * cell,
        ])
    };
    let mut faces = Vec::new();
    for z in 0..n {
        for x in 0..n {
            let (a, b) = (at(x, z), at(x + 1, z));
            let (c, d) = (at(x + 1, z + 1), at(x, z + 1));
            faces.extend([a, b, c, a, c, d]);
        }
    }
    faces
}

/// Loose faces of every size: needles, slivers, some with no area at all.
fn shards(s: &mut u64, count: usize) -> Vec<F3> {
    let mut faces = Vec::new();
    for _ in 0..count {
        let c = [span(s, 4.0), span(s, 2.0), span(s, 4.0)];
        let size = 10.0_f64.powf(rng(s) * 4.0 - 3.0);
        let a = narrow(c);
        let b = narrow([
            c[0] + span(s, size),
            c[1] + span(s, size),
            c[2] + span(s, size),
        ]);
        let thin = 10.0_f64.powf(-rng(s) * 6.0) * size;
        let d = match (rng(s) * 8.0) as u32 {
            0 => b,
            1 => narrow([0, 1, 2].map(|i| f64::from(a[i] + b[i]) * 0.5)),
            2..=4 => narrow([0, 1, 2].map(|i| f64::from(b[i]) + span(s, thin))),
            _ => narrow([0, 1, 2].map(|i| c[i] + span(s, size))),
        };
        faces.extend([a, b, d]);
    }
    faces
}

/// A rotation about a random axis by up to `turn`, scaled a little when `scale` is set.
fn pose(s: &mut u64, origin: V3, turn: f64, scale: bool) -> Xf {
    let axis = piece::unit([span(s, 1.0), span(s, 1.0), span(s, 1.0)]).unwrap_or([0.0, 1.0, 0.0]);
    let (sin, cos) = span(s, turn).sin_cos();
    let grow = if scale {
        [0, 1, 2].map(|_| 0.5 + rng(s))
    } else {
        [1.0; 3]
    };
    let mut rows = [[0.0_f32; 3]; 3];
    for (i, row) in rows.iter_mut().enumerate() {
        for (j, c) in row.iter_mut().enumerate() {
            let mut e = [0.0; 3];
            e[j] = grow[j];
            let turned = piece::cross(axis, e)[i] * sin;
            *c = (e[i] * cos + turned + axis[i] * piece::dot(axis, e) * (1.0 - cos)) as f32;
        }
    }
    Xf {
        rows,
        origin: narrow(origin),
    }
}

fn add_shape(faces: Vec<F3>, xf: Xf, pieces: &mut Vec<Piece>, shapes: &mut Vec<GShape>) {
    let first = pieces.len() as u32;
    for t in faces.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|v| xf.xform(v).map(f64::from));
        pieces.extend(Piece::triangle(a, b, c, 1));
    }
    let id = shapes.len() as u32;
    let range = [first, pieces.len() as u32];
    let geom = Geom::faces(faces).expect("faces");
    shapes.push(GShape::new(geom, xf, 1, id, range));
}

/// Both answers to one query, as bits.
fn both<R: PartialEq + std::fmt::Debug>(query: impl Fn() -> R, what: impl Fn() -> String) -> R {
    let got = query();
    UNBOUNDED.set(true);
    let want = query();
    UNBOUNDED.set(false);
    assert_eq!(got, want, "{}", what());
    got
}

/// Casts `count` movers at the mirror about `centre`; returns how many were stopped.
fn compare(m: &Mirror, s: &mut u64, centre: V3, reach: V3, count: usize) -> usize {
    let mut stopped = 0;
    let mut rest: Option<(V3, Mover, V3)> = None;
    for q in 0..count {
        // Half the casts start where the last one stopped: resting contact, sliding along.
        let resumed = rest.take().filter(|_| rng(s) < 0.6);
        let (from, mover, half) = resumed.unwrap_or_else(|| {
            let from = [0, 1, 2].map(|i| centre[i] + span(s, reach[i]));
            let r = 0.05 + rng(s) * 0.6;
            let half = [r, r + rng(s) * 0.7, if rng(s) < 0.5 { r } else { r * 0.6 }];
            let mover = if rng(s) < 0.6 {
                Mover::Capsule {
                    radius: r as f32,
                    height: (half[1] * 2.0) as f32,
                }
            } else {
                Mover::Box(narrow(half))
            };
            (from, mover, half)
        });
        let len = 10.0_f64.powf(rng(s) * 3.5 - 2.5);
        let mut motion = [span(s, len), span(s, len), span(s, len)];
        match (rng(s) * 5.0) as u32 {
            0 => motion = [0.0, -len, 0.0],
            1 => motion[1] = 0.0,
            _ => {}
        }
        let what = || format!("query {q}: {from:?} {motion:?} {mover:?}");
        let (safe, _) = both(
            || {
                let (a, b) = m.cast_motion(from, motion, mover, 1);
                (a.to_bits(), b.to_bits())
            },
            what,
        );
        let safe = f64::from(f32::from_bits(safe));
        if safe < 1.0 {
            stopped += 1;
            rest = Some((piece::add(from, piece::scale(motion, safe)), mover, half));
        }
        both(
            || {
                m.sweep(from, motion, half, 1)
                    .map(|h| (h.fraction.to_bits(), h.normal.map(f64::to_bits)))
            },
            what,
        );
    }
    stopped
}

#[test]
fn bounds_change_no_cast_over_terrain() {
    let mut s = 0x2545_F491_4F6C_DD1D_u64;
    let mut stopped = 0;
    for round in 0..60 {
        let far = [0.0, 50.0, 400.0, 3000.0][round % 4];
        let centre = [
            span(&mut s, far),
            span(&mut s, far * 0.1),
            span(&mut s, far),
        ];
        let cell = 0.15 + rng(&mut s) * 1.5;
        let bump = [0.0, 0.05, 0.3, 1.5][round / 4 % 4];
        let (mut pieces, mut shapes) = (Vec::new(), Vec::new());
        // Two overlapping sheets, so a carried fraction meets a second shape.
        for turn in [0.05, 1.0] {
            let xf = pose(&mut s, centre, turn, round % 3 == 0);
            add_shape(
                terrain(&mut s, 10, cell, bump),
                xf,
                &mut pieces,
                &mut shapes,
            );
        }
        let m = Mirror::with_shapes(pieces, shapes);
        let reach = [cell * 4.0, 1.5 + bump, cell * 4.0];
        stopped += compare(&m, &mut s, centre, reach, CASTS);
    }
    assert!(stopped > CASTS * 6, "{stopped}");
}

#[test]
fn bounds_change_no_cast_over_shards() {
    let mut s = 0x9E37_79B9_7F4A_7C15_u64;
    let mut stopped = 0;
    for round in 0..60 {
        let far = [0.0, 50.0, 400.0, 3000.0][round % 4];
        let centre = [
            span(&mut s, far),
            span(&mut s, far * 0.1),
            span(&mut s, far),
        ];
        let (mut pieces, mut shapes) = (Vec::new(), Vec::new());
        for _ in 0..3 {
            let xf = pose(&mut s, centre, 3.0, round % 3 == 0);
            add_shape(shards(&mut s, 60), xf, &mut pieces, &mut shapes);
        }
        let m = Mirror::with_shapes(pieces, shapes);
        stopped += compare(&m, &mut s, centre, [5.0, 3.0, 5.0], CASTS);
    }
    assert!(stopped > CASTS * 6, "{stopped}");
}

#[test]
fn bounds_change_no_cast_past_large_faces() {
    let mut s = 0xD1B5_4A32_D192_ED03_u64;
    let mut stopped = 0;
    for round in 0..40 {
        let size = [20.0, 100.0, 500.0, 2000.0][round % 4];
        let (mut pieces, mut shapes) = (Vec::new(), Vec::new());
        for _ in 0..3 {
            let xf = pose(&mut s, [0.0; 3], 0.6, false);
            add_shape(terrain(&mut s, 2, size, 4.0), xf, &mut pieces, &mut shapes);
        }
        let m = Mirror::with_shapes(pieces, shapes);
        stopped += compare(&m, &mut s, [0.0; 3], [8.0, 6.0, 8.0], CASTS);
    }
    assert!(stopped > CASTS * 4, "{stopped}");
}

/// The rule the bounds rest on, face by face: whatever a bound calls clear for the whole motion,
/// GJK calls separated. Faces of every shape and size, about their planes, edges and corners.
#[test]
fn gjk_never_touches_a_face_a_bound_skips() {
    let mut s = 0xA076_1D64_78BD_642F_u64;
    let mut checked = 0;
    for k in 0..SAMPLES {
        let far = [0.0, 100.0, 1000.0, 4000.0][k % 4];
        let c = [
            span(&mut s, far),
            span(&mut s, far * 0.1),
            span(&mut s, far),
        ];
        let size = 0.02 * 10.0_f64.powf(rng(&mut s) * 3.0);
        let flat = [0.001, 0.1, 1.0][k / 4 % 3] * size;
        let mut v = [[0.0_f32; 3]; 3];
        for p in &mut v {
            *p = narrow(piece::add(
                c,
                [span(&mut s, size), span(&mut s, flat), span(&mut s, size)],
            ));
        }
        if rng(&mut s) < 0.25 {
            let (w, thin) = (rng(&mut s), size * 10.0_f64.powf(-rng(&mut s) * 5.0));
            let on = lerp(v[0], v[1], w);
            v[2] = narrow(on.map(|x| x + span(&mut s, thin)));
        }
        let face = FaceBound::new(&v);
        if face.normal == [0.0; 3] {
            continue;
        }
        // An axis and a point of the face farthest along it: its plane, an edge or a corner.
        let turn = [span(&mut s, 1.0), span(&mut s, 1.0), span(&mut s, 1.0)];
        let (n, on) = match (rng(&mut s) * 3.0) as u32 {
            0 => {
                let side = if turn[0] < 0.0 { -1.0 } else { 1.0 };
                let edge = narrow(lerp(v[0], v[1], rng(&mut s)));
                let on = lerp(edge, v[2], rng(&mut s));
                (Some(face.normal.map(|x| x * side)), on)
            }
            1 => {
                let along = piece::sub(v[1].map(f64::from), v[0].map(f64::from));
                let on = lerp(v[0], v[1], rng(&mut s));
                (piece::unit(piece::cross(along, turn)), on)
            }
            _ => (piece::unit(turn), v[0].map(f64::from)),
        };
        let Some(n) = n else { continue };
        let top = v.iter().map(|p| piece::dot(n, p.map(f64::from)));
        let top = top.fold(f64::NEG_INFINITY, f64::max);
        let r = 0.05 + rng(&mut s) * 0.6;
        let half = [r, r + rng(&mut s) * 0.7, r];
        let mover = if rng(&mut s) < 0.7 {
            Mover::Capsule {
                radius: r as f32,
                height: (half[1] * 2.0) as f32,
            }
        } else {
            Mover::Box(narrow(half))
        };
        let gap = 0.0101 * 10.0_f64.powf(rng(&mut s) * 2.0);
        let len = 10.0_f64.powf(rng(&mut s) * 3.5 - 2.0);
        let mut motion = [span(&mut s, len), span(&mut s, len), span(&mut s, len)];
        if piece::dot(n, motion) < 0.0 {
            motion = motion.map(|x| -x);
        }
        let rise = gap + mover.reach(n) + top - piece::dot(n, on);
        let (from, motion) = (
            narrow(piece::add(on, piece::scale(n, rise))),
            narrow(motion),
        );
        let sweep = Sweep {
            from: from.map(f64::from),
            motion: motion.map(f64::from),
            mover,
        };
        let clear = sweep.clear_until(n, top).max(sweep.clear_of_plane(&face));
        if !sweep.is_short() || clear <= 1.0 {
            continue;
        }
        checked += 1;
        let probe = Probe {
            from,
            shape: mover,
            motion,
        };
        assert!(
            separated(&probe, Conv::Face(&v), &Xf::IDENTITY),
            "sample {k}: {v:?} {from:?} {motion:?} {mover:?} gap {gap}"
        );
    }
    assert!(checked > SAMPLES / 2, "{checked}");
}
