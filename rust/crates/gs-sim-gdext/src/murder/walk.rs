//! Walking: the path, the corner to go for, hops and ducks, and getting loose again.

use super::gather::{AIR, CROUCHED, GROUND, HEIGHT, STEP, apart, flat, gv, over, v3};
use super::minds::{Mind, Press, Scene};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_seek::walk;

const RULES: walk::Rules = walk::Rules {
    radius: 0.35,
    step: STEP,
    corner_close: 0.15,
    level: 0.9,
};
/// A mark is looked at again after this long.
const STUCK_SECONDS: f64 = 0.6;
/// Getting this far from where they stuck is getting loose.
const STUCK_LEFT: f64 = 1.5;
/// A path is asked for again after this long.
const PATH_SECONDS: f64 = 3.0;

/// How somebody walks.
#[derive(Clone, Copy)]
pub(super) struct Gait {
    pub(super) sprint: bool,
    /// Whether they look where they go.
    pub(super) look: bool,
    /// Whether they go for somebody, whom a door's side matters to.
    pub(super) chaser: bool,
}

impl Gait {
    pub(super) fn to(sprint: bool) -> Self {
        Self {
            sprint,
            look: true,
            chaser: false,
        }
    }
}

/// A floor direction of length one, or none.
pub(super) fn unit(way: Vec3) -> Vec3 {
    let way = flat(way);
    if way.length() > 0.0 {
        way.normalized()
    } else {
        Vec3::default()
    }
}

impl Scene<'_> {
    /// One tick of walking to `goal`; true once there.
    pub(super) fn walk_to(
        &mut self,
        m: &mut Mind,
        me: usize,
        press: &mut Press,
        goal: Vec3,
        gait: Gait,
    ) -> bool {
        if self.shut_door(m, me, press) || self.open_from_clear(m, me, press) {
            return false;
        }
        let (at, now) = (self.people[me].at, self.now);
        if self.people[me].modifiers.contains(&m.hold) {
            m.mark = (at, now);
            m.linger_at = None;
            return false;
        }
        if apart(goal, at) < 0.6 && f64::from((goal.y - at.y).abs()) < 1.2 {
            m.path.clear();
            m.stuck_at = None;
            m.stuck_count = 0;
            m.linger_at = None;
            return true;
        }
        self.note_lingering(m, me);
        if self.linger_by_door(m, me) {
            return false;
        }
        self.refresh_path(m, me, goal);
        let mut corner = self.next_corner(m, me);
        if self.plan_detour(m, me, corner, gait.chaser) {
            return false;
        }
        self.follow_detour(m, me);
        let round = m.detour.first().copied();
        if let Some(first) = round {
            corner = first;
        }
        let mut dir = flat(corner - at);
        if round.is_none() && self.plan_open_from_clear(m, me, dir) {
            return false;
        }
        if now < m.sidestep_until && dir.length() > 0.01 {
            let (sin, cos) = (110.0f64.to_radians() * m.sidestep_side).sin_cos();
            let way = unit(dir);
            let (x, z) = (f64::from(way.x), f64::from(way.z));
            dir = Vec3::new((x * cos + z * sin) as f32, 0.0, (z * cos - x * sin) as f32);
        }
        self.step_toward(m, me, press, corner, dir, gait);
        self.unstick(m, me, press);
        false
    }

    fn step_toward(
        &mut self,
        m: &mut Mind,
        me: usize,
        press: &mut Press,
        corner: Vec3,
        dir: Vec3,
        gait: Gait,
    ) {
        let at = self.people[me].at;
        if gait.look {
            let y = self.people[me].eye.y + (corner.y - at.y) * 0.5;
            self.look(m, me, Vec3::new(corner.x, y, corner.z));
        }
        self.head(press, dir);
        press.sprint = gait.sprint;
        let grounded = self.people[me].mode == GROUND;
        let height = self.people[me].hull;
        let feet = self.feet;
        let bits = walk::hop_and_duck(
            &RULES,
            at,
            corner,
            dir,
            height,
            grounded,
            feet.iter().copied(),
            &mut |a, b| self.clear(a, b),
        );
        press.jump |= bits & walk::JUMP != 0;
        press.crouch |= bits & walk::CROUCH != 0;
    }

    /// Points the feet along a floor direction.
    pub(super) fn head(&self, press: &mut Press, dir: Vec3) {
        let way = unit(dir);
        press.way = if flat(dir).length() < 0.01 {
            [0.0; 2]
        } else {
            [way.x, way.z]
        };
    }

    pub(super) fn next_corner(&mut self, m: &mut Mind, me: usize) -> Vec3 {
        let at = self.people[me].at;
        if m.path.is_empty() {
            return at;
        }
        m.corner = walk::next_corner(&RULES, &m.path, m.corner, at, &mut |a, b| self.clear(a, b));
        m.path[m.corner.min(m.path.len() - 1)]
    }

    pub(super) fn body_clear(&mut self, at: Vec3, to: Vec3) -> bool {
        walk::body_clear(&RULES, at, to, &mut |a, b| self.clear(a, b))
    }

    fn nav_path(&self, from: Vec3, to: Vec3) -> Vec<Vec3> {
        self.nav
            .clone()
            .and_then(|mut nav| {
                nav.call(&self.k.path, &[gv(from).to_variant(), gv(to).to_variant()])
                    .try_to::<PackedVector3Array>()
                    .ok()
            })
            .map(|path| path.as_slice().iter().map(|&p| v3(p)).collect())
            .unwrap_or_default()
    }

    /// The nearest place to stand to `at`, if it is within `side` on the floor and `level` in height.
    pub(super) fn snapped(&self, at: Vec3, side: f64, level: f64) -> Option<Vec3> {
        let near = self
            .nav
            .clone()?
            .call(&self.k.closest, &[gv(at).to_variant()])
            .try_to::<Vector3>()
            .ok()
            .map(v3)?;
        (apart(near, at) <= side && f64::from((near.y - at.y).abs()) <= level).then_some(near)
    }

    fn refresh_path(&mut self, m: &mut Mind, me: usize, goal: Vec3) {
        let same = m
            .path_goal
            .is_some_and(|end| f64::from(end.distance_to(goal)) <= 1.0);
        if !m.path.is_empty() && same && self.now - m.path_at <= PATH_SECONDS {
            return;
        }
        let at = self.people[me].at;
        let path = self.nav_path(at, goal);
        // A path that ends where it starts is no path: go straight and see.
        let nowhere = path.len() < 2
            || (path.len() == 2 && apart(path[1], at) < 0.5 && apart(goal, at) > 2.0);
        let path = if nowhere { vec![at, goal] } else { path };
        m.path = self.off_mesh_start(m, at, goal, path);
        m.corner = 1;
        m.path_goal = Some(goal);
        m.path_at = self.now;
    }

    /// Somebody standing off the walkable floor goes back to where they were last on it.
    fn off_mesh_start(&mut self, m: &mut Mind, at: Vec3, goal: Vec3, path: Vec<Vec3>) -> Vec<Vec3> {
        let start = path[0];
        let gap = apart(start, at);
        if gap < 0.5 || f64::from((start.y - at.y).abs()) > STEP || self.body_clear(at, start) {
            if gap < 0.5 {
                m.safe_at = Some(at);
            }
            return path;
        }
        let Some(safe) = m.safe_at else { return path };
        if f64::from(safe.distance_to(at)) > 8.0 || !self.clear(over(at, 0.5), over(safe, 0.5)) {
            return path;
        }
        let mut back = vec![at, safe];
        back.extend(self.nav_path(safe, goal).into_iter().skip(1));
        back
    }

    /// Looks every so often whether they are getting anywhere, and tries something if not.
    pub(super) fn unstick(&mut self, m: &mut Mind, me: usize, press: &mut Press) {
        let (at, now) = (self.people[me].at, self.now);
        if now - m.mark.1 < STUCK_SECONDS {
            return;
        }
        let stuck = apart(at, m.mark.0) < 0.3;
        if !stuck
            && m.stuck_at
                .is_some_and(|first| apart(at, first) < STUCK_LEFT)
        {
            m.mark = (at, now);
            return;
        }
        let hung = self.people[me].mode == AIR && self.people[me].velocity.y.abs() < 1.0;
        if stuck && (self.people[me].mode == GROUND || hung) {
            m.stuck_at.get_or_insert(at);
            m.detour_check = f64::NEG_INFINITY;
            if m.stuck_count == 0 && self.through_doorway(m, me) {
                m.stuck_count = 1;
                m.mark = (at, now);
                return;
            }
            let corner = self.next_corner(m, me);
            let ahead = flat(corner - at);
            let far = f64::from(ahead.length());
            let headroom = self.clear(over(at, 0.5), over(at, HEIGHT + 0.05));
            let waist = over(at, 0.6);
            let low_only =
                headroom && (far < 0.01 || self.clear(waist, waist + unit(ahead).scale(0.8)));
            let up = f64::from(corner.y - at.y);
            let hop_up = up > 0.3 && up < 0.8 && far < 0.8 && headroom;
            if (m.stuck_count % 2 == 0 && low_only) || hop_up {
                press.jump = true;
            } else {
                m.sidestep_until = now + 0.7;
                m.sidestep_side = if m.stream.next_unit() < 0.5 {
                    1.0
                } else {
                    -1.0
                };
            }
            m.path.clear();
            m.stuck_count += 1;
            if m.stuck_count >= 3 {
                self.give_up_goal(m, me);
            }
        } else if !stuck {
            m.stuck_count = 0;
            m.stuck_at = None;
        }
        m.mark = (at, now);
    }

    /// Whether a panel's height is where somebody standing at `at` walks.
    pub(super) fn on_level(centre: Vec3, half: f64, at: Vec3) -> bool {
        let up = f64::from(centre.y - at.y);
        up - half < STEP + 0.1 && up + half > CROUCHED
    }
}
