//! Putting a lying weapon on the surface (gs-weapon's `_lift_clear` and `_sweep_down`): up out of what it is frozen in,
//! then down in short legs. The motion tests are the caller's. `f32` places as the engine's `Vector3`s, `f64`
//! distances as the script's floats.

/// A weapon inside the floor is lifted in steps of this (`LIFT_STEP`), up to `LIFT_MAX`.
pub const LIFT_STEP: f64 = 0.02;
pub const LIFT_MAX: f64 = 0.3;
/// The sweep goes down in legs of this (`SWEEP_LEG`), so it cannot step through a thin edge.
pub const SWEEP_LEG: f64 = 0.05;

pub type V3 = [f32; 3];

/// The motion tests of one weapon, in one attitude.
pub trait World {
    /// Whether it is inside the world with its origin at `at`.
    fn overlaps(&mut self, at: V3) -> bool;
    /// How far it moves from `at` along `motion` before it touches the world.
    fn sweep(&mut self, at: V3, motion: V3) -> V3;
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn down(by: f64) -> V3 {
    [0.0, -(by as f32), 0.0]
}

#[must_use]
pub fn length(v: V3) -> f64 {
    f64::from((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt())
}

/// `from` itself when clear of the world, else straight up to the first clear place; `from` when there is none.
pub fn lift_clear(world: &mut impl World, from: V3) -> V3 {
    if !world.overlaps(from) {
        return from;
    }
    let mut h = LIFT_STEP;
    while h <= LIFT_MAX {
        let at = add(from, [0.0, h as f32, 0.0]);
        if !world.overlaps(at) {
            return at;
        }
        h += LIFT_STEP;
    }
    from
}

/// How far down from `from` it goes, at most `depth`; a leg that ends inside the world is dropped.
pub fn sweep_down(world: &mut impl World, from: V3, depth: f64) -> V3 {
    let mut done = 0.0;
    let mut at = from;
    while done < depth {
        let leg = SWEEP_LEG.min(depth - done);
        let step = world.sweep(at, down(leg));
        let went = length(step);
        if went < leg - 0.0001 {
            return down(done + went);
        }
        let next = add(at, step);
        if world.overlaps(next) {
            return down(done);
        }
        at = next;
        done += leg;
    }
    down(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Solid between `under` and `top`.
    struct Slab {
        under: f32,
        top: f32,
    }

    impl World for Slab {
        fn overlaps(&mut self, at: V3) -> bool {
            at[1] < self.top && at[1] > self.under
        }

        fn sweep(&mut self, at: V3, motion: V3) -> V3 {
            let room = (at[1] - self.top).max(0.0);
            if at[1] >= self.top && -motion[1] > room {
                [0.0, -room, 0.0]
            } else {
                motion
            }
        }
    }

    #[test]
    fn it_comes_up_out_of_the_floor_and_down_onto_it() {
        let mut floor = Slab {
            under: -1.0,
            top: 0.0,
        };
        let at = lift_clear(&mut floor, [2.0, -0.05, 3.0]);
        assert!(at[1] >= 0.0 && at[1] < 0.02, "{at:?}");
        assert_eq!((at[0], at[2]), (2.0, 3.0));
        assert_eq!(lift_clear(&mut floor, [0.0, 1.0, 0.0]), [0.0, 1.0, 0.0]);
        let fell = sweep_down(&mut floor, [0.0, 1.03, 0.0], 40.0);
        assert!((fell[1] + 1.03).abs() < 0.0001, "{fell:?}");
    }

    #[test]
    fn deeper_than_the_lift_it_stays_and_with_no_floor_it_goes_the_whole_way() {
        let mut deep = Slab {
            under: -9.0,
            top: 0.0,
        };
        assert_eq!(lift_clear(&mut deep, [0.0, -1.0, 0.0]), [0.0, -1.0, 0.0]);
        let mut none = Slab {
            under: 0.0,
            top: 0.0,
        };
        assert!(length(sweep_down(&mut none, [0.0, -1.0, 0.0], 2.0)) >= 1.99);
    }
}
