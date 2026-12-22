//! GameSpice Flashlight's `GSFlashlightCrowd`: where everyone else's beams stand, and which of them are drawn and
//! throw shadows. Vector math in `f32` in the engine's order; the range test in `f64`, as the script's floats are.

use gs_sim_math::Vec3;

/// `CMP_EPSILON`, for `Vector3.is_zero_approx()`.
const EPSILON: f32 = 0.000_01;

struct Beam {
    id: i64,
    lit: bool,
    origin: Option<Vec3>,
    aim: Option<Vec3>,
}

/// A beam's transform: its basis columns and where it stands.
pub type Pose = ([Vec3; 3], Vec3);

/// What [`FlashCrowd::rank`] says of one beam.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub drawn: bool,
    pub shadow: bool,
}

/// The beams, in the order they were made (ids only ever rise, so they stay sorted).
#[derive(Default)]
pub struct FlashCrowd {
    beams: Vec<Beam>,
    made: i64,
    near: Vec<(f32, usize)>,
    looks: Vec<Look>,
}

impl FlashCrowd {
    /// A new beam's id, never used again. `origin` is where its player was last placed, if they were.
    pub fn add(&mut self, lit: bool, origin: Option<Vec3>) -> i64 {
        self.made += 1;
        self.beams.push(Beam {
            id: self.made,
            lit,
            origin,
            aim: None,
        });
        self.made
    }

    /// Beam `id`'s index, for the caller's own list of the same rows.
    pub fn index(&self, id: i64) -> Option<usize> {
        self.beams.binary_search_by_key(&id, |b| b.id).ok()
    }

    /// Drops beam `id`; returns the index it had.
    pub fn remove(&mut self, id: i64) -> Option<usize> {
        let at = self.index(id)?;
        self.beams.remove(at);
        Some(at)
    }

    pub fn set_lit(&mut self, id: i64, lit: bool) {
        if let Some(at) = self.index(id) {
            self.beams[at].lit = lit;
        }
    }

    /// Where beam `id` was last placed.
    pub fn origin(&self, id: i64) -> Option<Vec3> {
        self.beams[self.index(id)?].origin
    }

    /// `GSFlashlightCrowd.place`: the index and pose to write, or `None` for a still beam or a direction of no length.
    pub fn place(&mut self, id: i64, origin: Vec3, direction: Vec3) -> Option<(usize, Pose)> {
        let at = self.index(id)?;
        let beam = &mut self.beams[at];
        if beam.origin == Some(origin) && beam.aim == Some(direction) {
            return None;
        }
        beam.origin = Some(origin);
        if f64::from(direction.length_squared()) <= 0.0001 {
            return None;
        }
        beam.aim = Some(direction);
        Some((at, (looking_at(direction.normalized()), origin)))
    }

    /// `GSFlashlightCrowd.rank`: one [`Look`] per beam in order, then how many are drawn and how many throw shadows.
    /// Beams at the same distance rank in the order they were made.
    pub fn rank(
        &mut self,
        viewer: Vec3,
        range: f64,
        remote: usize,
        shadows: usize,
    ) -> (&[Look], usize, usize) {
        self.near.clear();
        for (at, beam) in self.beams.iter().enumerate() {
            if let Some(origin) = beam.origin.filter(|_| beam.lit) {
                let d = viewer.distance_to(origin);
                if f64::from(d) <= range {
                    self.near.push((d, at));
                }
            }
        }
        self.near.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.looks.clear();
        self.looks.resize(self.beams.len(), Look::default());
        for (place, &(_, at)) in self.near.iter().take(remote).enumerate() {
            self.looks[at] = Look {
                drawn: true,
                shadow: place < shadows,
            };
        }
        let near = self.near.len();
        (&self.looks, near.min(remote), near.min(shadows))
    }
}

/// `Basis.looking_at(target, Vector3.UP)`'s columns.
fn looking_at(target: Vec3) -> [Vec3; 3] {
    let up = Vec3::new(0.0, 1.0, 0.0);
    let n = target.normalized();
    let z = Vec3::new(-n.x, -n.y, -n.z);
    let mut x = up.cross(z);
    if x.x.abs() < EPSILON && x.y.abs() < EPSILON && x.z.abs() < EPSILON {
        // `Vector3.UP.get_any_perpendicular()`: straight up or down has no side of its own.
        x = Vec3::new(0.0, 0.0, -1.0);
    }
    let x = x.normalized();
    [x, z.cross(x), z]
}

#[cfg(test)]
mod tests {
    use super::*;

    const AHEAD: Vec3 = Vec3::new(0.0, 0.0, -1.0);

    fn at(x: f32) -> Vec3 {
        Vec3::new(x, 0.0, 0.0)
    }

    #[test]
    fn a_beam_looks_along_its_aim() {
        let [x, y, z] = looking_at(AHEAD);
        assert_eq!((x, y), (at(1.0), Vec3::new(0.0, 1.0, 0.0)));
        assert_eq!(z, Vec3::new(0.0, 0.0, 1.0));
        let [x, _, z] = looking_at(at(1.0));
        assert_eq!((x, z), (Vec3::new(0.0, 0.0, 1.0), at(-1.0)));
        let [x, y, _] = looking_at(Vec3::new(0.0, 1.0, 0.0));
        assert_eq!((x, y), (Vec3::new(0.0, 0.0, -1.0), at(1.0)));
    }

    #[test]
    fn a_still_beam_is_not_written_again() {
        let mut crowd = FlashCrowd::default();
        let id = crowd.add(true, None);
        assert_eq!(crowd.origin(id), None);
        assert!(crowd.place(id, at(1.0), AHEAD).is_some());
        assert!(crowd.place(id, at(1.0), AHEAD).is_none());
        assert!(crowd.place(id, at(2.0), AHEAD).is_some());
        assert!(crowd.place(id, at(2.0), at(1.0)).is_some());
        assert!(crowd.place(id, at(3.0), Vec3::default()).is_none());
        assert_eq!(crowd.origin(id), Some(at(3.0)));
        assert!(crowd.place(99, at(1.0), AHEAD).is_none());
    }

    #[test]
    fn the_nearest_lit_beams_in_range_are_drawn() {
        let mut crowd = FlashCrowd::default();
        let ids: Vec<i64> = [9.0, 1.0, 5.0, 3.0, 60.0]
            .iter()
            .map(|x| crowd.add(true, Some(at(*x))))
            .collect();
        let _unplaced = crowd.add(true, None);
        crowd.set_lit(ids[1], false);
        let (looks, drawn, shadowed) = crowd.rank(at(0.0), 50.0, 2, 1);
        let shown: Vec<bool> = looks.iter().map(|l| l.drawn).collect();
        assert_eq!(shown, [false, false, true, true, false, false]);
        assert_eq!((looks[3].shadow, looks[2].shadow), (true, false));
        assert_eq!((drawn, shadowed), (2, 1));
        assert_eq!(crowd.remove(ids[0]), Some(0));
        assert_eq!(crowd.index(ids[3]), Some(2));
        let (_, drawn, shadowed) = crowd.rank(at(1000.0), 50.0, 2, 1);
        assert_eq!((drawn, shadowed), (0, 0));
    }
}
