//! The occluder answer of game-fatal-contact's `FcPlayer._behind_world`, kept per body between frames: whether the
//! solid world hides a body's chest, head and knee from the eye. The rays are the caller's (a closure); this holds
//! what the script holds on each body (`_occluded`, `_occlusion_next_msec`) and the order it asks in.

use gs_sim_math::Vec3;
use std::collections::{HashMap, HashSet};

/// `FcPlayer._OCCLUSION_LIFTS`: chest, head and knee above the feet.
pub const LIFTS: [f32; 3] = [1.0, 1.7, 0.4];

/// How many judgements pass between two sweeps of bodies nobody asked about any more.
const SWEEP_EVERY: u32 = 1024;

/// Every body's last answer and when it is asked again, by instance id.
#[derive(Debug, Default)]
pub struct Occlusion {
    slots: HashMap<i64, (i64, bool)>,
    asked: u32,
    /// Bodies no wall hides (a team-mate seen through walls).
    shown: HashSet<i64>,
}

impl Occlusion {
    /// From now on the bodies `ids`, and only those, are never hidden.
    pub fn set_always_shown(&mut self, ids: &[i64]) {
        self.shown.clear();
        self.shown.extend(ids);
    }

    /// Whether body `id`, standing at `feet`, is hidden at `now` (msec). An answer holds for `recheck` msec. `clear`
    /// casts one ray from the eye to a point and says whether it meets nothing: one clear ray and the body shows.
    /// `None` for a body no ray can be asked about (no world mask, outside the tree): never hidden.
    pub fn hidden<F: FnMut(Vec3) -> bool>(
        &mut self,
        id: i64,
        now: i64,
        recheck: i64,
        feet: Vec3,
        clear: Option<F>,
    ) -> bool {
        if self.shown.contains(&id) {
            return false;
        }
        if let Some(&(next, hidden)) = self.slots.get(&id)
            && now < next
        {
            return hidden;
        }
        let hidden = clear.is_some_and(|mut clear| {
            !LIFTS
                .iter()
                .any(|lift| clear(Vec3::new(feet.x + 0.0, feet.y + lift, feet.z + 0.0)))
        });
        self.asked += 1;
        if self.asked >= SWEEP_EVERY {
            // An expired answer is asked again anyway, so dropping it changes nothing.
            self.asked = 0;
            self.slots.retain(|_, (next, _)| now < *next);
        }
        self.slots.insert(id, (now + recheck, hidden));
        hidden
    }

    /// Bodies with a kept answer.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEET: Vec3 = Vec3 {
        x: 3.0,
        y: 2.0,
        z: -4.0,
    };

    #[test]
    fn asks_chest_head_knee_and_stops_at_the_first_clear_ray() {
        let mut o = Occlusion::default();
        let mut seen = Vec::new();
        let hidden = o.hidden(
            1,
            0,
            100,
            FEET,
            Some(|p: Vec3| {
                seen.push(p.y);
                false
            }),
        );
        assert!(hidden);
        assert_eq!(seen, vec![2.0 + 1.0, 2.0 + 1.7, 2.0 + 0.4]);
        let mut n = 0;
        let hidden = o.hidden(
            2,
            0,
            100,
            FEET,
            Some(|_: Vec3| {
                n += 1;
                n == 2
            }),
        );
        assert!(!hidden);
        assert_eq!(n, 2);
    }

    #[test]
    fn an_answer_holds_until_the_recheck() {
        let mut o = Occlusion::default();
        assert!(o.hidden(1, 50, 100, FEET, Some(|_: Vec3| false)));
        assert!(o.hidden(1, 149, 100, FEET, Some(|_: Vec3| true)));
        assert!(!o.hidden(1, 150, 100, FEET, Some(|_: Vec3| true)));
        assert!(!o.hidden(1, 249, 100, FEET, Some(|_: Vec3| false)));
    }

    #[test]
    fn no_rays_is_shown_and_still_waits_for_the_recheck() {
        let mut o = Occlusion::default();
        assert!(!o.hidden(1, 0, 100, FEET, None::<fn(Vec3) -> bool>));
        assert!(!o.hidden(1, 99, 100, FEET, Some(|_: Vec3| false)));
        assert!(o.hidden(1, 100, 100, FEET, Some(|_: Vec3| false)));
    }

    #[test]
    fn an_always_shown_body_is_never_hidden_until_the_list_drops_it() {
        let mut o = Occlusion::default();
        assert!(o.hidden(1, 0, 100, FEET, Some(|_: Vec3| false)));
        o.set_always_shown(&[1]);
        assert!(!o.hidden(1, 1, 100, FEET, Some(|_: Vec3| false)));
        assert!(o.hidden(2, 1, 100, FEET, Some(|_: Vec3| false)));
        o.set_always_shown(&[]);
        assert!(o.hidden(1, 2, 100, FEET, Some(|_: Vec3| false)));
    }

    #[test]
    fn bodies_that_left_are_swept() {
        let mut o = Occlusion::default();
        for id in 0..(2 * i64::from(SWEEP_EVERY)) {
            o.hidden(id, id * 10, 100, FEET, Some(|_: Vec3| true));
        }
        assert!(o.len() < SWEEP_EVERY as usize + 16);
        assert!(!o.is_empty());
    }
}
