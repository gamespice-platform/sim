//! Getting there: the path, its corners, steps round what is in the way, and giving up.

use gs_sim_seek::walk::{CROUCH, JUMP, hop_and_duck, next_corner};

use crate::{Turn, dist, flat, len, rise, turned};
use gs_sim_math::Vec3;

const STUCK_SECONDS: f64 = 0.6;
const STUCK_LEFT: f64 = 1.5;
const LINGER_POCKET: f64 = 2.5;
const LINGER_SHUT: f64 = 5.0;
const LINGER_GIVE_UP: f64 = 8.0;
const SHUN_FOR: f64 = 30.0;
const CHASE_OFF_FOR: f64 = 4.0;
/// How far round a doorway a bot that is not getting anywhere looks for an open door.
const LINGER_DOOR: f64 = 2.0;

impl Turn<'_> {
    /// Walks at `goal`; true once it is there. `gaze` turns the view along the way, `seeker`
    /// is somebody who may be held up by a door they cannot see past.
    pub(crate) fn walk_to(&mut self, goal: Vec3, sprint: bool, gaze: bool, seeker: bool) -> bool {
        if self.shut_door() || self.open_from_clear() {
            return false;
        }
        let now = self.scene.now;
        let at = self.me.at;
        if self.me.held {
            self.mind.mark = at;
            self.mind.mark_at = now;
            self.mind.linger_at = None;
            return false;
        }
        let far = len(flat(goal - at));
        if far < 0.6 && (f64::from(goal.y) - f64::from(at.y)).abs() < 1.2 {
            self.mind.path.clear();
            self.mind.stuck_at = None;
            self.mind.stuck_count = 0;
            self.mind.linger_at = None;
            return true;
        }
        self.note_lingering();
        if self.linger_by_door() {
            return false;
        }
        let moved = self.mind.goal.is_none_or(|g| dist(g, goal) > 1.0);
        if self.mind.path.is_empty() || moved || now - self.mind.path_at > 3.0 {
            let mut path = self.world.path(at, goal);
            let short = path.len() == 2 && len(flat(path[1] - at)) < 0.5 && far > 2.0;
            if path.len() < 2 || short {
                path = vec![at, goal];
            }
            self.mind.path = path;
            self.mind.corner = 1;
            self.mind.goal = Some(goal);
            self.mind.path_at = now;
        }
        let corner = self.next_corner();
        let (stop, corner) = self.detour_step(corner, seeker);
        if stop {
            return false;
        }
        let mut dir = flat(corner - at);
        if self.mind.detour.is_empty() && self.plan_open_from_clear(dir) {
            return false;
        }
        if now < self.mind.sidestep_until && len(dir) > 0.01 {
            dir = turned(dir.normalized(), 110.0 * self.mind.side);
        }
        if gaze {
            let eye = f64::from(self.me.eye.y);
            let y = eye + (f64::from(corner.y) - f64::from(at.y)) * 0.5;
            self.look(Vec3::new(corner.x, y as f32, corner.z));
        }
        self.mind.walk_dir = dir;
        self.walk(dir);
        self.order.sprint = sprint;
        self.hop_and_duck(corner, dir);
        self.unstick();
        false
    }

    pub(crate) fn next_corner(&mut self) -> Vec3 {
        let at = self.me.at;
        if self.mind.path.is_empty() {
            return at;
        }
        let rules = self.walk_rules();
        let world = &mut *self.world;
        let corner = next_corner(
            &rules,
            &self.mind.path,
            self.mind.corner,
            at,
            &mut |a, b| world.corner(a, b),
        );
        self.mind.corner = corner;
        self.mind.path[corner.min(self.mind.path.len() - 1)]
    }

    fn hop_and_duck(&mut self, corner: Vec3, dir: Vec3) {
        let rules = self.walk_rules();
        let world = &mut *self.world;
        let press = hop_and_duck(
            &rules,
            self.me.at,
            corner,
            dir,
            self.scene.shape.height,
            self.me.grounded,
            self.scene.jump_feet.iter().copied(),
            &mut |a, b| world.head(a, b),
        );
        self.order.jump |= press & JUMP != 0;
        self.order.crouch |= press & CROUCH != 0;
    }

    /// Every `STUCK_SECONDS`: a bot that has not moved hops or steps aside, and gives its goal
    /// up at the third time in one place.
    fn unstick(&mut self) {
        let now = self.scene.now;
        let at = self.me.at;
        if now - self.mind.mark_at < STUCK_SECONDS {
            return;
        }
        let stuck = len(flat(at - self.mind.mark)) < 0.3;
        if !stuck {
            let left = self
                .mind
                .stuck_at
                .is_none_or(|s| len(flat(at - s)) >= STUCK_LEFT);
            if left {
                self.mind.stuck_count = 0;
                self.mind.stuck_at = None;
            }
            self.remark();
            return;
        }
        let hung = self.me.airborne && f64::from(self.me.velocity.y).abs() < 1.0;
        if self.me.grounded || hung {
            if self.mind.stuck_at.is_none() {
                self.mind.stuck_at = Some(at);
            }
            self.mind.detour_check = crate::NEVER;
            if self.mind.stuck_count == 0 && self.through_doorway() {
                self.mind.stuck_count = 1;
                self.remark();
                return;
            }
            let corner = self.next_corner();
            let ahead = flat(corner - at);
            let far = len(ahead);
            let waist = at + rise(0.6);
            let headroom = self
                .world
                .los(at + rise(0.5), at + rise(self.scene.shape.height + 0.05));
            let low_only = headroom
                && (far < 0.01
                    || self
                        .world
                        .los(waist, waist + ahead.normalized().scale(0.8)));
            let up = f64::from(corner.y) - f64::from(at.y);
            let hop_up = up > 0.3 && up < 0.8 && far < 0.8 && headroom;
            if (self.mind.stuck_count % 2 == 0 && low_only) || hop_up {
                self.order.jump = true;
            } else {
                self.mind.sidestep_until = now + 0.7;
                self.mind.side = self.sidestep_side(ahead);
            }
            self.mind.path.clear();
            self.mind.stuck_count += 1;
            if self.mind.stuck_count >= 3 {
                self.give_up_goal();
            }
        }
        self.remark();
    }

    fn remark(&mut self) {
        self.mind.mark = self.me.at;
        self.mind.mark_at = self.scene.now;
    }

    /// The side with room on it, or either.
    fn sidestep_side(&mut self, ahead: Vec3) -> f64 {
        if len(ahead) > 0.01 {
            let waist = self.me.at + rise(0.6);
            let heading = ahead.normalized();
            let left = !self
                .world
                .los(waist, waist + turned(heading, 110.0).scale(0.9));
            let right = !self
                .world
                .los(waist, waist + turned(heading, -110.0).scale(0.9));
            if left != right {
                return if left { 1.0 } else { -1.0 };
            }
        }
        if self.mind.stream.next_unit() < 0.5 {
            1.0
        } else {
            -1.0
        }
    }

    /// Notes how long a bot has been walking about one place.
    fn note_lingering(&mut self) {
        let now = self.scene.now;
        let anchor = match self.mind.linger_at {
            Some(anchor) if len(flat(self.me.at - anchor)) <= 1.5 => anchor,
            _ => {
                self.mind.linger_at = Some(self.me.at);
                self.mind.linger_since = Some(now);
                return;
            }
        };
        let held = now - self.mind.linger_since.unwrap_or(now);
        if held > self.tally.longest_stuck && self.open_near(anchor, LINGER_DOOR).is_some() {
            self.tally.longest_stuck = held;
            self.tally.longest_at = anchor;
            self.tally.longest_who.clone_from(&self.mind.who);
        }
    }

    /// A bot held up by an open door shuts it, then gives its goal up.
    fn linger_by_door(&mut self) -> bool {
        let Some(anchor) = self.mind.linger_at else {
            return false;
        };
        let now = self.scene.now;
        let since = self.mind.linger_since.unwrap_or(now);
        let held = now - since;
        let busy = self.mind.spot.is_some() || self.mind.chasing;
        if (LINGER_POCKET..LINGER_SHUT).contains(&held)
            && self.mind.linger_gave != Some(since)
            && busy
        {
            let reach = self.scene.shape.radius + 0.3;
            if let Some(goal) = self.mind.goal
                && self.open_near(goal, reach).is_some()
            {
                self.mind.linger_gave = Some(since);
                self.give_up_goal();
                self.mind.detour.clear();
                return true;
            }
        }
        if held < LINGER_SHUT {
            return false;
        }
        if self.mind.linger_acted == Some(since) {
            if held < LINGER_GIVE_UP
                || now - self.mind.linger_gave_at < 4.0
                || self.open_near(anchor, LINGER_DOOR).is_none()
            {
                return false;
            }
            self.mind.linger_gave = Some(since);
            self.mind.linger_gave_at = now;
            self.give_up_goal();
            self.mind.detour.clear();
            return true;
        }
        let Some(index) = self.open_near(anchor, LINGER_DOOR) else {
            return false;
        };
        self.mind.linger_acted = Some(since);
        let open = self.open_by(index);
        if !self.sweeps(index, self.me.at, open, 0.0, self.flip(index)) {
            self.mind.shut = Some(crate::Shut {
                index,
                until: now + 1.5,
                count: false,
            });
            self.mind.path.clear();
            self.mind.detour.clear();
            return true;
        }
        if self.shut_failed(index) || !self.plan_shut_from_clear(index) {
            self.give_up_goal();
        }
        true
    }

    /// Drops the goal for another, and keeps off the way to this one for a while.
    pub(crate) fn give_up_goal(&mut self) {
        let now = self.scene.now;
        let at = self.me.at;
        self.mind.stuck_count = 0;
        self.mind.stuck_at = None;
        if let Some(goal) = self.mind.place.take()
            && let (Some(i), Some(search)) = (goal.place, self.mind.search.as_mut())
            && let Some(place) = search.places.get_mut(i)
        {
            place.seen_at = now;
        }
        let hider = self.bodies[self.me.body].side == 1;
        if !hider {
            self.mind.chase_off_until = now + CHASE_OFF_FOR;
        }
        self.mind.tour.clear();
        let corner = self.mind.path.get(self.mind.corner.max(1)).copied();
        self.mind.shunned = Some(corner.unwrap_or(at));
        self.mind.shunned_until = now + SHUN_FOR;
        self.mind.path.clear();
        if hider && self.mind.mode != crate::Mode::Hidden {
            let within = if self.mind.mode == crate::Mode::Fleeing {
                14.0
            } else {
                f64::INFINITY
            };
            let avoid = self.mind.spot.map_or(at, |s| s.at);
            self.pick_spot(&[avoid], within);
        }
    }

    /// Whether a way goes by the place this bot gave up on.
    pub(crate) fn by_shunned(&self, path: &[Vec3]) -> bool {
        let Some(shunned) = self.mind.shunned else {
            return false;
        };
        self.scene.now < self.mind.shunned_until
            && path.iter().any(|&p| {
                len(flat(p - shunned)) < 0.8
                    && (f64::from(p.y) - f64::from(shunned.y)).abs() < 2.0
            })
    }

    /// Stands and looks along a level line from the eye.
    pub(crate) fn look_along(&mut self, dir: Vec3) {
        self.look(self.me.eye + dir.scale(5.0));
    }

    /// The unit way in the flat, or none.
    pub(crate) fn heading(v: Vec3) -> Option<Vec3> {
        let flat = flat(v);
        (len(flat) > 0.1).then(|| flat.normalized())
    }
}
