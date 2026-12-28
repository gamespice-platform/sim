//! `GSSimKillViewTrack`: one entity's ring of kill-cam view samples, each row built natively.
//!
//! What `GSKillViewRing` holds per entity (gs-replay): time apart,
//! a row is `[0, origin xyz, rotation xyzw, fov, cursor xy, aux 0..AUX]` in `f32`, the rotation
//! `basis.orthonormalized().get_rotation_quaternion()` in the engine's order and rounding
//! (`gs_sim_math::rotation_quaternion`), aux zero-padded or cut to `AUX`, the oldest row
//! overwritten when full. `GSSimKillViewEyes` records a whole tick's eyes in one call.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_math::{Vec3, orthonormalized, rotation_quaternion};

/// Floats per row, as `GSKillViewRing.STRIDE`.
const STRIDE: usize = 23;
/// Game-defined floats per row, as `GSKillViewRing.AUX`.
pub(crate) const AUX: usize = 12;
/// Floats before the aux ones.
const HEAD: usize = STRIDE - AUX;

/// One entity's samples; [method setup] sizes it before the first [method record].
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillViewTrack {
    pub(crate) ring: Ring,
}

#[godot_api]
impl GSSimKillViewTrack {
    /// Holds the newest [param cap] samples (at least one); clears any held.
    #[func]
    fn setup(&mut self, cap: i32) {
        crate::calls::hit("GSSimKillViewTrack.setup");
        self.ring = Ring::new(usize::try_from(cap).unwrap_or(0).max(1));
    }

    /// Stores one sample as the newest, overwriting the oldest when full.
    #[func]
    fn record(
        &mut self,
        time: f64,
        xform: Transform3D,
        fov: f64,
        cursor: Vector2,
        aux: PackedFloat32Array,
    ) {
        crate::calls::hit("GSSimKillViewTrack.record");
        let b = xform.basis.rows;
        let v = |v: Vector3| Vec3::new(v.x, v.y, v.z);
        let o = xform.origin;
        let head = row_head(
            [v(b[0]), v(b[1]), v(b[2])],
            [o.x, o.y, o.z],
            fov,
            [cursor.x, cursor.y],
        );
        self.ring.push(time, &head, aux.as_slice());
    }

    /// How many samples are held.
    #[func]
    fn samples(&self) -> i32 {
        crate::calls::hit("GSSimKillViewTrack.samples");
        self.ring.count as i32
    }

    /// The newest sample's time; only meaningful with samples held.
    #[func]
    fn newest(&self) -> f64 {
        crate::calls::hit("GSSimKillViewTrack.newest");
        self.ring.time_at(self.ring.count.saturating_sub(1))
    }

    /// Sample [param i]'s time, oldest first.
    #[func]
    fn time_at(&self, i: i32) -> f64 {
        crate::calls::hit("GSSimKillViewTrack.time_at");
        self.ring.time_at(usize::try_from(i).unwrap_or(0))
    }

    /// Sample [param i]'s row of `STRIDE` floats, oldest first.
    #[func]
    fn row_at(&self, i: i32) -> PackedFloat32Array {
        crate::calls::hit("GSSimKillViewTrack.row_at");
        PackedFloat32Array::from(self.ring.row_at(usize::try_from(i).unwrap_or(0)))
    }

    /// The rows a clip of [param from] to [param to] needs, end to end: the last one before [param from]
    /// first, so its first instant can be drawn. Each row's time slot is its time after [param kill_time].
    #[func]
    fn clip(&self, from: f64, to: f64, kill_time: f64) -> PackedFloat32Array {
        crate::calls::hit("GSSimKillViewTrack.clip");
        PackedFloat32Array::from(self.ring.clip(from, to, kill_time))
    }
}

crate::names::names!(Keys {
    rules,
    record_hz,
    include_cursor,
    max_entities,
    tracks = "_tracks",
    newest = "_newest",
});

/// Every eye of a tick into its ring's track, in one call: gs-replay's `GSKillViewServer.record`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillViewEyes {
    n: Keys,
}

#[godot_api]
impl GSSimKillViewEyes {
    /// Records each of [param eyes] (`{id, transform, fov?, cursor?, aux?}`) whose turn it is at [param time] into
    /// [param ring] (a `GSKillViewRing`). An entity's first sample makes its track, [param cap] samples long. The
    /// number recorded.
    #[func]
    fn record(
        &mut self,
        ring: Gd<RefCounted>,
        time: f64,
        eyes: AnyArray,
        default_fov: f64,
        cap: i32,
    ) -> i32 {
        crate::calls::hit("GSSimKillViewEyes.record");
        let k = &self.n;
        let Some(rules) = crate::names::held::<Object>(&ring, &k.rules) else {
            return 0;
        };
        let hz: f64 = crate::names::read(&rules, &k.record_hz);
        let with_cursor: bool = crate::names::read(&rules, &k.include_cursor);
        let most: i64 = crate::names::read(&ring, &k.max_entities);
        let mut tracks: VarDictionary = crate::names::read(&ring, &k.tracks);
        let mut newest: VarDictionary = crate::names::read(&ring, &k.newest);
        let mut taken = 0;
        for e in eyes.iter_shared() {
            let eye = crate::any_dict::element(&e);
            let Some(id) = eye.get("id") else {
                continue;
            };
            let last = newest.get(&id).and_then(|v| v.try_to::<f64>().ok());
            if last.is_some_and(|t| time - t < 1.0 / hz - 0.0001) {
                continue;
            }
            let Some(xform) = eye
                .get("transform")
                .and_then(|v| v.try_to::<Transform3D>().ok())
            else {
                continue;
            };
            let held = tracks
                .get(&id)
                .and_then(|v| v.try_to::<Gd<GSSimKillViewTrack>>().ok());
            let mut track = match held {
                Some(track) => track,
                None => {
                    if tracks.len() as i64 >= most {
                        continue;
                    }
                    let mut made = GSSimKillViewTrack::new_gd();
                    made.bind_mut().setup(cap);
                    tracks.set(&id, &made.to_variant());
                    made
                }
            };
            // Whole numbers are allowed: a script's `"fov": 75`.
            let fov = eye.get("fov").map_or(default_fov, |v| {
                v.try_to::<f64>()
                    .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
                    .unwrap_or(default_fov)
            });
            let cursor = if with_cursor {
                eye.get("cursor")
                    .and_then(|v| v.try_to::<Vector2>().ok())
                    .unwrap_or(Vector2::new(0.5, 0.5))
            } else {
                Vector2::ZERO
            };
            let aux = eye
                .get("aux")
                .and_then(|v| v.try_to::<PackedFloat32Array>().ok())
                .unwrap_or_default();
            track.bind_mut().record(time, xform, fov, cursor, aux);
            newest.set(&id, &time.to_variant());
            taken += 1;
        }
        taken
    }
}

/// A row's first `HEAD` floats: the time slot (0), origin, rotation, fov rounded to `f32`, cursor.
pub(crate) fn row_head(
    basis: [Vec3; 3],
    origin: [f32; 3],
    fov: f64,
    cursor: [f32; 2],
) -> [f32; HEAD] {
    let q = rotation_quaternion(&orthonormalized(&basis));
    [
        0.0, origin[0], origin[1], origin[2], q[0], q[1], q[2], q[3], fov as f32, cursor[0],
        cursor[1],
    ]
}

/// Fixed-size ring of rows, oldest overwritten.
#[derive(Default)]
pub(crate) struct Ring {
    cap: usize,
    count: usize,
    start: usize,
    times: Vec<f64>,
    data: Vec<f32>,
}

impl Ring {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            count: 0,
            start: 0,
            times: vec![0.0; cap],
            data: vec![0.0; cap * STRIDE],
        }
    }

    pub(crate) fn push(&mut self, time: f64, head: &[f32; HEAD], aux: &[f32]) {
        if self.cap == 0 {
            *self = Self::new(1);
        }
        let slot = if self.count == self.cap {
            let s = self.start;
            self.start = (self.start + 1) % self.cap;
            s
        } else {
            self.count += 1;
            (self.start + self.count - 1) % self.cap
        };
        self.times[slot] = time;
        let row = &mut self.data[slot * STRIDE..(slot + 1) * STRIDE];
        row[..HEAD].copy_from_slice(head);
        for (k, out) in row[HEAD..].iter_mut().enumerate() {
            *out = aux.get(k).copied().unwrap_or(0.0);
        }
    }

    fn slot(&self, i: usize) -> usize {
        (self.start + i) % self.cap.max(1)
    }

    fn time_at(&self, i: usize) -> f64 {
        self.times.get(self.slot(i)).copied().unwrap_or(0.0)
    }

    fn row_at(&self, i: usize) -> &[f32] {
        let s = self.slot(i) * STRIDE;
        self.data.get(s..s + STRIDE).unwrap_or(&[])
    }

    fn clip(&self, from: f64, to: f64, kill_time: f64) -> Vec<f32> {
        let first = (0..self.count)
            .find(|&i| self.time_at(i) >= from)
            .unwrap_or(self.count);
        let mut out = Vec::new();
        for i in first.saturating_sub(1)..self.count {
            let t = self.time_at(i);
            if i >= first && t > to {
                break;
            }
            let at = out.len();
            out.extend_from_slice(self.row_at(i));
            if let Some(slot) = out.get_mut(at) {
                *slot = (t - kill_time) as f32;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_starts_with_the_row_before_it_and_counts_from_the_kill() {
        let mut r = Ring::new(8);
        for t in 0..6 {
            r.push(f64::from(t), &[0.0; HEAD], &[]);
        }
        let times = |c: Vec<f32>| c.chunks(STRIDE).map(|w| w[0]).collect::<Vec<_>>();
        assert_eq!(times(r.clip(1.5, 3.0, 3.0)), [-2.0, -1.0, 0.0]);
        assert_eq!(times(r.clip(9.0, 10.0, 9.0)), [-4.0]);
        assert_eq!(times(r.clip(-2.0, -1.0, 0.0)), []);
    }

    #[test]
    fn the_ring_keeps_the_newest_rows_in_order_and_pads_aux() {
        let mut r = Ring::new(3);
        let head = |t: f32| {
            let mut h = [0.0; HEAD];
            h[1] = t;
            h
        };
        for t in 0..5 {
            r.push(f64::from(t), &head(t as f32), &[t as f32; 14]);
        }
        assert_eq!(r.count, 3);
        assert_eq!((r.time_at(0), r.time_at(2)), (2.0, 4.0));
        assert_eq!(r.row_at(0)[1], 2.0);
        assert_eq!(r.row_at(2)[STRIDE - 1], 4.0);
        let mut p = Ring::new(2);
        p.push(1.0, &head(1.0), &[7.0]);
        assert_eq!(&p.row_at(0)[HEAD..HEAD + 2], &[7.0, 0.0]);
        assert_eq!(p.row_at(0).len(), STRIDE);
    }

    #[test]
    fn the_head_rounds_fov_once() {
        let id = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        let h = row_head(id, [1.0, 2.0, 3.0], 0.1, [0.5, 0.25]);
        assert_eq!(
            h,
            [0.0, 1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0, 0.1f32, 0.5, 0.25]
        );
    }
}
