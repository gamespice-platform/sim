//! The world of a map that is only a floor and boxes: `GSTraceFlat`'s answers, to the bit.

use crate::walls::{Surface, Walls};
use gs_sim_trace::{Bvh, Found};
use gs_sim_weapon::bullet::{V3, WorldHit, add, distance, scale, sub};

/// A floor plane and axis-aligned boxes as [`Walls`]. Unlike the other walls, a hit is as far as the ray's own
/// parameter says, and a ray that starts inside a box meets it at once: the script's trace does both.
pub struct FlatWalls {
    bvh: Bvh,
    /// Position and size of every box, as the script holds them: a face's normal is worked out from these.
    boxes: Vec<[V3; 2]>,
    /// By box.
    surfaces: Vec<Surface>,
    floor_y: f64,
    /// The floor, and a box without a row.
    plain: Surface,
}

impl FlatWalls {
    /// `floor_y` of negative infinity is no floor.
    pub fn new(boxes: Vec<[V3; 2]>, surfaces: Vec<Surface>, floor_y: f64, plain: Surface) -> Self {
        let corners: Vec<V3> = boxes.iter().flat_map(|b| [b[0], add(b[0], b[1])]).collect();
        Self {
            bvh: Bvh::new(&corners),
            boxes,
            surfaces,
            floor_y,
            plain,
        }
    }
}

/// `GSTraceFlat._box_normal`: the axis the point is furthest out on, the first on a tie.
fn box_normal([position, size]: [V3; 2], point: V3) -> V3 {
    let half = scale(size, 0.5);
    let offset = sub(point, add(position, half));
    let mut scaled = [0.0f32; 3];
    for a in 0..3 {
        scaled[a] = (f64::from(offset[a]) / f64::from(half[a]).max(0.0001)) as f32;
    }
    let mut axis = 0;
    for a in 1..3 {
        if scaled[a].abs() > scaled[axis].abs() {
            axis = a;
        }
    }
    let mut normal = [0.0; 3];
    normal[axis] = if scaled[axis] == 0.0 {
        0.0
    } else {
        scaled[axis].signum()
    };
    normal
}

impl Walls for FlatWalls {
    fn ray(&mut self, from: V3, direction: V3, max: f64) -> Option<WorldHit> {
        let (t, struck) = match self.bvh.world_ray(self.floor_y, from, direction, max) {
            Found::Miss => return None,
            Found::Floor(t) => (t, None),
            Found::Box(i, t) => (t, Some(i)),
        };
        let point = add(from, scale(direction, t));
        let made = struck
            .and_then(|i| self.surfaces.get(i))
            .unwrap_or(&self.plain);
        Some(WorldHit {
            distance: t,
            point,
            normal: struck.map_or([0.0, 1.0, 0.0], |i| box_normal(self.boxes[i], point)),
            material: made.material,
            resistance: made.resistance,
            ricochet: made.ricochet,
            sheet: made.sheet,
            pane: made.pane,
        })
    }

    fn clear(&mut self, from: V3, to: V3) -> bool {
        let away = distance(from, to);
        if f64::from(away) <= 0.0001 {
            return true;
        }
        let direction = sub(to, from).map(|v| v / away);
        matches!(
            self.bvh
                .world_ray(self.floor_y, from, direction, f64::from(away)),
            Found::Miss
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(material: i64) -> Surface {
        Surface {
            material,
            resistance: material as f64 * 10.0,
            ..Surface::default()
        }
    }

    fn walls(floor_y: f64) -> FlatWalls {
        FlatWalls::new(
            vec![
                [[4.0, 0.0, -2.0], [1.0, 3.0, 4.0]],
                [[8.0, 0.0, -2.0], [1.0, 3.0, 4.0]],
            ],
            vec![made(1), made(2)],
            floor_y,
            made(0),
        )
    }

    #[test]
    fn meets_the_near_box_on_its_face() {
        let hit = walls(0.0).ray([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], 50.0);
        let hit = hit.expect("a box is in the way");
        assert_eq!(
            (hit.distance, hit.point, hit.normal, hit.material),
            (4.0, [4.0, 1.0, 0.0], [-1.0, 0.0, 0.0], 1)
        );
    }

    #[test]
    fn meets_the_far_face_from_behind() {
        let hit = walls(0.0).ray([12.0, 1.0, 0.0], [-1.0, 0.0, 0.0], 50.0);
        let hit = hit.expect("a box is in the way");
        assert_eq!(
            (hit.distance, hit.normal, hit.material),
            (3.0, [1.0, 0.0, 0.0], 2)
        );
    }

    #[test]
    fn a_ray_from_inside_a_box_meets_it_at_once() {
        let hit = walls(0.0).ray([4.5, 1.0, 0.0], [1.0, 0.0, 0.0], 50.0);
        assert_eq!(hit.map(|h| (h.distance, h.material)), Some((0.0, 1)));
    }

    #[test]
    fn the_floor_is_plain_and_faces_up() {
        let hit = walls(0.0).ray([0.0, 2.0, 0.0], [0.0, -1.0, 0.0], 50.0);
        let hit = hit.expect("the floor is under the shot");
        assert_eq!(
            (hit.distance, hit.normal, hit.material),
            (2.0, [0.0, 1.0, 0.0], 0)
        );
    }

    #[test]
    fn without_a_floor_or_in_reach_nothing_is_met() {
        let down = [0.0, -1.0, 0.0];
        assert!(
            walls(f64::NEG_INFINITY)
                .ray([0.0, 2.0, 0.0], down, 50.0)
                .is_none()
        );
        assert!(walls(0.0).ray([0.0, 2.0, 0.0], down, 1.0).is_none());
    }

    #[test]
    fn sight_stops_at_boxes_and_the_floor() {
        let mut w = walls(0.0);
        assert!(w.clear([0.0, 1.0, 0.0], [3.9, 1.0, 0.0]));
        assert!(!w.clear([0.0, 1.0, 0.0], [6.0, 1.0, 0.0]));
        assert!(!w.clear([0.0, 1.0, 0.0], [0.0, -1.0, 0.0]));
        assert!(w.clear([4.5, 1.0, 0.0], [4.5, 1.0, 0.0]));
    }
}
