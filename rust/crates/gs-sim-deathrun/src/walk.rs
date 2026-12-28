//! A stand-in activator's walkway, to the bit of `dr_game_bots.gd` (`_bot_walk_distance`, `_walkway_shortcut`): how
//! far it has to walk to each trap's button. The world is asked through [`World`].

use gs_sim_math::Vec3;
use std::collections::HashMap;

/// Fewest walkway points a round's first step may skip.
const SKIP_MIN: i64 = 8;

/// What the walkway asks of the world.
pub trait World {
    /// Nothing solid between the two points.
    fn clear(&mut self, from: Vec3, to: Vec3) -> bool;
    /// Something to stand on under the point.
    fn floored(&mut self, at: Vec3) -> bool;
}

/// A course's walkway and, per trap, its button and the walkway point it is pressed from (-1: none).
#[derive(Default)]
pub struct Walkway {
    pub(crate) points: Vec<Vec3>,
    lengths: Vec<f64>,
    pub(crate) buttons: Vec<Vec3>,
    stops: Vec<i64>,
}

pub(crate) fn flat(to: Vec3, from: Vec3) -> f64 {
    let (x, z) = (to.x - from.x, to.z - from.z);
    f64::from((x * x + z * z).sqrt())
}

/// What the rays already answered for one player: each point's sight line, and the way on from it either way.
#[derive(Default)]
struct Seen {
    clear: HashMap<i64, bool>,
    onward: HashMap<i64, bool>,
}

impl Walkway {
    pub fn new(points: Vec<Vec3>, buttons: Vec<Vec3>, stops: Vec<i64>) -> Self {
        let mut total = 0.0;
        let lengths = (0..points.len())
            .map(|i| {
                if i > 0 {
                    total += flat(points[i], points[i - 1]);
                }
                total
            })
            .collect();
        Self {
            points,
            lengths,
            buttons,
            stops,
        }
    }

    pub(crate) fn stop(&self, trap: usize) -> i64 {
        let stop = self.stops.get(trap).copied().unwrap_or(-1);
        if stop < self.points.len() as i64 {
            stop
        } else {
            -1
        }
    }

    /// The walkway point already reached on the way to `stop` from `at`: the one nearest the stop that is close and in
    /// the open, else `here`.
    pub fn shortcut(&self, world: &mut impl World, at: Vec3, here: i64, stop: i64) -> i64 {
        let stop = stop.min(self.points.len() as i64 - 1);
        self.shortcut_seen(world, &mut Seen::default(), at, here, stop)
    }

    fn shortcut_seen(
        &self,
        world: &mut impl World,
        seen: &mut Seen,
        at: Vec3,
        here: i64,
        stop: i64,
    ) -> i64 {
        let last = self.points.len() as i64 - 1;
        let low = (stop - (stop - here).abs() + SKIP_MIN).max(0);
        let mut i = stop.min(last);

        while i >= low {
            let index = i;
            i -= 1;
            if index == here {
                continue;
            }
            let point = self.points[index as usize];
            if flat(point, at) > 8.0 || f64::from((point.y - at.y).abs()) > 1.0 {
                continue;
            }
            let way = (stop - index).signum();
            let onward = self.points[(index + way).clamp(0, last) as usize];
            if !*seen
                .clear
                .entry(index)
                .or_insert_with(|| world.clear(at, point))
            {
                continue;
            }
            let open = *seen
                .onward
                .entry(index * 3 + way)
                .or_insert_with(|| world.clear(at, onward) && floored(world, at, onward));
            if open {
                return index;
            }
        }

        here
    }

    /// The seconds a player at `at` running at `speed`, having reached walkway point `here` (-1: still at the spawn),
    /// needs to each of `traps`' buttons. A ray is asked once however many traps share the point.
    pub fn distances(
        &self,
        world: &mut impl World,
        at: Vec3,
        here: i64,
        traps: &[i32],
        speed: f64,
    ) -> Vec<f64> {
        let mut seen = Seen::default();
        traps
            .iter()
            .map(|&trap| {
                let trap = trap.max(0) as usize;
                let button = self.buttons.get(trap).copied().unwrap_or(at);
                let stop = self.stop(trap);
                if stop < 0 {
                    return flat(button, at) / speed;
                }
                let mut from = here.min(self.points.len() as i64 - 1);
                if from < 0 {
                    from = self.shortcut_seen(world, &mut seen, at, from, stop);
                }
                if from == stop {
                    return flat(button, at) / speed;
                }
                let next = from + if from < stop { 1 } else { -1 };
                (flat(self.points[next as usize], at)
                    + (self.lengths[stop as usize] - self.lengths[next as usize]).abs())
                    / speed
            })
            .collect()
    }
}

/// Whether there is floor under the whole of the straight line between two points.
fn floored(world: &mut impl World, from: Vec3, to: Vec3) -> bool {
    (1..9).all(|step| {
        let weight = f64::from(step) / 8.0;
        let w = weight as f32;
        let x = from.x + (to.x - from.x) * w;
        let z = from.z + (to.z - from.z) * w;
        let y = (f64::from(from.y) + (f64::from(to.y) - f64::from(from.y)) * weight) as f32;
        world.floored(Vec3::new(x, y, z))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Floor everywhere and nothing in the way, counting the questions.
    #[derive(Default)]
    struct Open(usize);

    impl World for Open {
        fn clear(&mut self, _from: Vec3, _to: Vec3) -> bool {
            self.0 += 1;
            true
        }

        fn floored(&mut self, _at: Vec3) -> bool {
            true
        }
    }

    fn line(n: usize, stops: &[i64]) -> Walkway {
        let points = (0..n)
            .map(|i| Vec3::new(i as f32 * 2.0, 0.0, 0.0))
            .collect();
        let buttons = stops
            .iter()
            .map(|&s| Vec3::new(s.max(0) as f32 * 2.0, 0.0, 1.0))
            .collect();
        Walkway::new(points, buttons, stops.to_vec())
    }

    #[test]
    fn walks_the_points_to_the_stop() {
        let walk = line(30, &[20, -1]);
        let got = walk.distances(
            &mut Open::default(),
            Vec3::new(1.0, 0.0, 0.0),
            0,
            &[0, 1],
            1.0,
        );
        assert_eq!(got[0], 1.0 + 38.0);
        assert_eq!(got[1], f64::from(2.0f32.sqrt()));
    }

    #[test]
    fn shares_the_rays_between_traps_of_one_stop() {
        let walk = line(30, &[20, 20]);
        let mut world = Open::default();
        let got = walk.distances(&mut world, Vec3::new(8.0, 0.0, 0.0), -1, &[0, 1], 1.0);
        // Point 8 (16 m) is the farthest within reach of a player at 8 m; the walk goes on from point 9.
        assert_eq!(got, vec![10.0 + 22.0; 2]);
        assert_eq!(
            walk.shortcut(&mut Open::default(), Vec3::new(8.0, 0.0, 0.0), -1, 20),
            8
        );
        assert_eq!(world.0, 2);
    }
}
