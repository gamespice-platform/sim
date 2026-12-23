//! Who catches whom this tick: game-hide-n-seek's `_toucher` and `_watcher`, to the bit and in the
//! script's order, over the tick's hunting seekers written once.
//!
//! The rays are the caller's: `walls(from, to)` for a touch, `solid(from, to)` for a look, asked for
//! the same pairs in the same order as the script, so a ray is cast exactly when it would cast it.

use gs_sim_math::Vec3;

/// The rules, at the script's own `f64`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rules {
    /// A touch is within this, flat (`tag_range`).
    pub tag_range: f64,
    /// And within this in height (`TAG_HEIGHT`).
    pub tag_height: f64,
    /// How far a seeker sees (`sight_range`).
    pub sight_range: f64,
    /// Half the view cone in radians (`deg_to_rad(sight_fov * 0.5)`).
    pub half: f64,
}

/// One hunting seeker.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hunter {
    /// Where they stand.
    pub feet: Vec3,
    /// Their eyes.
    pub eye: Vec3,
    /// Where they look.
    pub aim: Vec3,
}

/// `_toucher`: the first hunter touching a hider at `at`, with no wall between.
pub fn toucher(
    hunters: &[Hunter],
    rules: &Rules,
    at: Vec3,
    walls: &mut dyn FnMut(Vec3, Vec3) -> bool,
) -> Option<usize> {
    let middle = Vec3::new(0.0, 0.9, 0.0);
    hunters.iter().position(|hunter| {
        let there = hunter.feet;
        let (dx, dz) = (at.x - there.x, at.z - there.z);
        let flat = f64::from((dx * dx + dz * dz).sqrt());
        if flat > rules.tag_range || (f64::from(at.y) - f64::from(there.y)).abs() > rules.tag_height
        {
            return false;
        }
        walls(there + middle, at + middle)
    })
}

/// `_watcher`: the first hunter with the head or the chest of a hider at `at` in range, in the
/// cone and with nothing solid between.
pub fn watcher(
    hunters: &[Hunter],
    rules: &Rules,
    at: Vec3,
    crouched: bool,
    solid: &mut dyn FnMut(Vec3, Vec3) -> bool,
) -> Option<usize> {
    let heights: [f32; 2] = if crouched { [0.7, 0.45] } else { [1.6, 1.0] };
    let points = heights.map(|h| at + Vec3::new(0.0, h, 0.0));
    hunters.iter().position(|hunter| {
        points.iter().any(|&point| {
            let toward = point - hunter.eye;
            let length = f64::from(toward.length());
            if length > rules.sight_range || length < 0.01 {
                return false;
            }
            if f64::from(hunter.aim.angle_to(toward)) > rules.half {
                return false;
            }
            solid(hunter.eye, point)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        tag_range: 1.2,
        tag_height: 1.6,
        sight_range: 20.0,
        half: 0.6,
    };

    fn hunter(x: f32, z: f32) -> Hunter {
        Hunter {
            feet: Vec3::new(x, 0.0, z),
            eye: Vec3::new(x, 1.6, z),
            aim: Vec3::new(0.0, 0.0, -1.0),
        }
    }

    #[test]
    fn the_first_hunter_in_reach_touches() {
        let hunters = [hunter(3.0, 0.0), hunter(1.0, 0.0), hunter(0.5, 0.0)];
        let at = Vec3::default();
        assert_eq!(toucher(&hunters, &RULES, at, &mut |_, _| true), Some(1));
        // A wall in front of the second only: asked at the middle of both bodies.
        let mut asked = Vec::new();
        let mut walls = |from: Vec3, to: Vec3| {
            asked.push((from, to));
            from.x < 0.9
        };
        assert_eq!(toucher(&hunters, &RULES, at, &mut walls), Some(2));
        assert_eq!(
            asked[0],
            (Vec3::new(1.0, 0.9, 0.0), Vec3::new(0.0, 0.9, 0.0))
        );
        let above = Vec3::new(0.0, 1.7, 0.0);
        assert_eq!(toucher(&hunters, &RULES, above, &mut |_, _| true), None);
    }

    #[test]
    fn a_watcher_needs_range_cone_and_a_clear_line() {
        let hunters = [hunter(0.0, 5.0)];
        let ahead = Vec3::default();
        let mut open = |_: Vec3, _: Vec3| true;
        assert_eq!(watcher(&hunters, &RULES, ahead, false, &mut open), Some(0));
        let behind = Vec3::new(0.0, 0.0, 10.0);
        assert_eq!(watcher(&hunters, &RULES, behind, false, &mut open), None);
        let far = Vec3::new(0.0, 0.0, -30.0);
        assert_eq!(watcher(&hunters, &RULES, far, false, &mut open), None);
        // The head is hidden, the chest is not.
        let mut chest = |_: Vec3, to: Vec3| to.y < 1.2;
        assert_eq!(watcher(&hunters, &RULES, ahead, false, &mut chest), Some(0));
        let mut low = |_: Vec3, to: Vec3| to.y < 0.5;
        assert_eq!(watcher(&hunters, &RULES, ahead, false, &mut low), None);
        assert_eq!(watcher(&hunters, &RULES, ahead, true, &mut low), Some(0));
    }
}
