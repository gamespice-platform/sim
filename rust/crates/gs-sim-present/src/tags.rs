//! Bodies whose name tag shows nothing and cannot until the crosshair comes near them (game-fatal-contact's
//! `_present_health_tag` for an enemy whose tag is drawn on hover only). The script says once that a body is quiet and
//! skips its tag from then on; each frame [`TagWatch::wake`] names the quiet bodies the look line may touch.

use gs_sim_math::Vec3;
use std::collections::HashSet;

/// The quiet bodies, by instance id.
#[derive(Debug, Default)]
pub struct TagWatch {
    quiet: HashSet<i64>,
}

impl TagWatch {
    pub fn watch(&mut self, id: i64) {
        self.quiet.insert(id);
    }

    pub fn clear(&mut self) {
        self.quiet.clear();
    }

    /// Quiet bodies.
    pub fn len(&self) -> usize {
        self.quiet.len()
    }

    pub fn is_empty(&self) -> bool {
        self.quiet.is_empty()
    }

    /// Pushes to `out` the index of every quiet body of `ids` that the look line from `eye` along `forward` (unit) may
    /// touch, and stops watching it. `feet` is three floats a body. A body is judged by a ball of `reach` metres around
    /// the point `lift` above its feet, no farther along the line than `range` (0: unlimited): wider than the body, so
    /// a body the exact test would hit is always named. A position that is not a number is named too.
    #[allow(clippy::too_many_arguments)]
    pub fn wake(
        &mut self,
        ids: &[i64],
        feet: &[f32],
        eye: Vec3,
        forward: Vec3,
        lift: f64,
        reach: f64,
        range: f64,
        out: &mut Vec<i32>,
    ) {
        if self.quiet.is_empty() {
            return;
        }
        let e = [f64::from(eye.x), f64::from(eye.y), f64::from(eye.z)];
        let f = [
            f64::from(forward.x),
            f64::from(forward.y),
            f64::from(forward.z),
        ];
        for (i, (id, p)) in ids.iter().zip(feet.as_chunks::<3>().0).enumerate() {
            let w = [
                f64::from(p[0]) - e[0],
                f64::from(p[1]) + lift - e[1],
                f64::from(p[2]) - e[2],
            ];
            let along = w[0] * f[0] + w[1] * f[1] + w[2] * f[2];
            let off2 = w[0] * w[0] + w[1] * w[1] + w[2] * w[2] - along * along;
            let clear =
                along < -reach || (range > 0.0 && along > range + reach) || off2 > reach * reach;
            if !clear && self.quiet.remove(id) {
                out.push(i as i32);
            }
        }
        // Bodies freed while quiet are never asked about again: swept once they outnumber the crowd.
        if self.quiet.len() > ids.len() * 2 {
            self.quiet.retain(|id| ids.contains(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYE: Vec3 = Vec3::new(0.0, 1.7, 0.0);
    const AHEAD: Vec3 = Vec3::new(0.0, 0.0, -1.0);

    fn wake(w: &mut TagWatch, ids: &[i64], feet: &[f32], range: f64) -> Vec<i32> {
        let mut out = Vec::new();
        w.wake(ids, feet, EYE, AHEAD, 0.7, 2.75, range, &mut out);
        out
    }

    #[test]
    fn names_only_quiet_bodies_near_the_line_and_once() {
        let feet = [
            0.0, 0.0, -20.0, // on the line
            9.0, 0.0, -20.0, // beside it
            0.0, 0.0, 20.0, // behind
            1.0, 0.0, -30.0, // near it, not quiet
            0.0, 0.0, -90.0, // past the range
        ];
        let ids = [1, 2, 3, 4, 5];
        let mut w = TagWatch::default();
        for id in [1, 2, 3, 5] {
            w.watch(id);
        }
        assert_eq!(wake(&mut w, &ids, &feet, 80.0), [0]);
        assert!(wake(&mut w, &ids, &feet, 80.0).is_empty());
        assert_eq!(wake(&mut w, &ids, &feet, 0.0), [4]);
        assert_eq!(w.len(), 2);
    }

    #[test]
    fn a_position_that_is_no_number_is_named() {
        let mut w = TagWatch::default();
        w.watch(7);
        assert_eq!(wake(&mut w, &[7], &[f32::NAN, 0.0, 0.0], 80.0), [0]);
    }

    #[test]
    fn freed_bodies_are_swept() {
        let mut w = TagWatch::default();
        for id in 1..=9 {
            w.watch(id);
        }
        wake(&mut w, &[1], &[0.0, 0.0, 50.0], 80.0);
        assert_eq!(w.len(), 1);
        w.clear();
        assert!(w.is_empty());
    }
}
