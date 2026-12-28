//! How a stand-in gets on with doors: shutting one behind, stepping out of a panel's way, going
//! round a panel's edge, and not standing by one for ever.

use super::gather::{RADIUS, STEP, apart, flat};
use super::minds::{Did, Mind, Mode, Opening, Press, Scene, Shut, Stuck};
use super::walk::unit;
use gs_sim_brain::aim;
use gs_sim_doors::state::{Motion, detour, open_near};
use gs_sim_math::{Vec3, Xform};

/// How far a hand reaches a door, in metres.
const HAND: f64 = 2.3;
/// A door this far open is open to walk through.
const WIDE: f64 = 0.9;
/// How far off a door standing next to it counts, in metres.
const BY_DOOR: f64 = 2.0;

/// Which way a door's face looks.
fn face(frame: &Xform) -> Vec3 {
    Vec3::new(frame.rows[0].z, frame.rows[1].z, frame.rows[2].z)
}

/// -1, 0 or 1.
fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

impl Scene<'_> {
    fn frame(&self, index: usize) -> Xform {
        let door = &self.doors[index];
        door.spec
            .panel(door.swing.fraction(self.tick), door.swing.flip)
    }

    fn shut_frame(&self, index: usize) -> Xform {
        let door = &self.doors[index];
        door.spec.panel(0.0, door.swing.flip)
    }

    /// Whether the panel shutting goes over a body at `at`.
    fn shuts_over(&self, index: usize, at: Vec3, hull: f64) -> bool {
        let door = &self.doors[index];
        let f = door.swing.fraction(self.tick);
        door.spec.sweeps(at, RADIUS, hull, f, 0.0, door.swing.flip)
    }

    /// Whether the panel opening for whoever uses it from `eye` goes over a body at `at`.
    fn opens_over(&self, index: usize, at: Vec3, hull: f64, eye: Vec3) -> bool {
        let spec = &self.doors[index].spec;
        spec.sweeps(at, RADIUS, hull, 0.0, 1.0, spec.flips_for(eye))
    }

    /// Whether the door they look at is this one and at rest.
    fn at_hand(&self, me: usize, index: usize) -> bool {
        let who = &self.people[me];
        let ahead = self.door_ahead(who.eye, aim::direction(who.yaw, who.pitch), HAND);
        ahead == Some(index) && !self.doors[index].swing.moving(self.tick)
    }

    fn could_not_shut(&self, m: &Mind, index: usize) -> bool {
        m.shut_failed == Some(index) && self.now - m.shut_failed_at < 10.0
    }

    /// Remembers the doorway being walked through; once through, with somebody after them, shuts it.
    pub(super) fn note_doorway(&self, m: &mut Mind, me: usize) {
        if self.doors.is_empty() {
            return;
        }
        let at = self.people[me].at;
        let Some(index) = m.door_through.filter(|&i| i < self.doors.len()) else {
            m.door_through = (0..self.doors.len()).find(|&i| {
                let panel = self.shut_frame(i).origin;
                apart(panel, at) < 0.9 && f64::from((panel.y - at.y).abs()) < 2.0
            });
            if m.door_through.is_some() {
                m.door_side = at;
            }
            return;
        };
        let panel = self.shut_frame(index).origin;
        let away = apart(panel, at);
        if away < 1.4 {
            return;
        }
        m.door_through = None;
        if away > 2.9 || !self.doors[index].swing.open || apart(m.door_side, at) < 1.4 {
            return;
        }
        let chased = m.mode == Mode::Fleeing
            && m.threat.is_some_and(|threat| {
                threat.distance_to(at) > 3.0
                    && threat.distance_to(panel) < threat.distance_to(at) + 1.0
            });
        if chased {
            m.shut = Some(Shut {
                index,
                until: self.now + 1.2,
                count: true,
            });
        }
    }

    /// Turns and shuts the door they mean to; true while it takes the tick.
    pub(super) fn shut_door(&mut self, m: &mut Mind, me: usize, press: &mut Press) -> bool {
        let Some(shut) = m.shut else { return false };
        let open = self
            .doors
            .get(shut.index)
            .is_some_and(|door| door.swing.open);
        if self.now > shut.until || !open {
            if open {
                m.shut_failed = Some(shut.index);
                m.shut_failed_at = self.now;
            } else if shut.count {
                self.did(Did::DoorShut);
            }
            m.shut = None;
            return false;
        }
        press.way = [0.0; 2];
        press.crouch = false;
        self.look(m, me, self.shut_frame(shut.index).origin);
        m.use_now = self.at_hand(me, shut.index);
        true
    }

    /// A shut door ahead that opens onto them: a spot to open it from instead.
    pub(super) fn plan_open_from_clear(&mut self, m: &mut Mind, me: usize, dir: Vec3) -> bool {
        if flat(dir).length() < 0.01 || self.now < m.open_check || self.doors.is_empty() {
            return false;
        }
        let who = &self.people[me];
        let (at, eye, hull) = (who.at, who.eye, who.hull);
        let Some(index) = self.door_ahead(eye, unit(dir), 1.6) else {
            return false;
        };
        let door = &self.doors[index];
        if door.swing.open || door.swing.moving(self.tick) || door.spec.motion != Motion::Swing {
            return false;
        }
        if !self.opens_over(index, at, hull, eye) {
            return false;
        }
        m.open_check = self.now + 1.0;
        let size = door.spec.size[0];
        let shut = self.shut_frame(index);
        let mut normal = flat(face(&shut));
        if normal.dot(at - shut.origin) < 0.0 {
            normal = -normal;
        }
        let mut point =
            Vec3::new(shut.origin.x, at.y, shut.origin.z) + normal.scale(size + RADIUS + 0.2);
        if self.nav.is_some() {
            let Some(floor) = self.snapped(point, 0.5, STEP + 0.1) else {
                self.give_up_goal(m, me);
                return true;
            };
            point = floor;
        }
        if self.opens_over(index, point, hull, eye) {
            self.give_up_goal(m, me);
            return true;
        }
        let until = self.now + 3.0;
        m.opening = Some(Opening {
            index,
            at: point,
            until,
            open: true,
            pressing: None,
        });
        true
    }

    /// An open door that shuts onto them: a spot past its hinge to shut it from.
    fn plan_shut_from_clear(&self, m: &mut Mind, me: usize, index: usize) -> bool {
        let (at, hull) = (self.people[me].at, self.people[me].hull);
        let door = &self.doors[index];
        let hinge = door
            .spec
            .ends(door.swing.fraction(self.tick), door.swing.flip)[0];
        let out = flat(at - hinge);
        if out.length() < 0.05 {
            return false;
        }
        let point = Vec3::new(hinge.x, at.y, hinge.z)
            + out.normalized().scale(door.spec.size[0] + RADIUS + 0.25);
        let Some(point) = self.snapped(point, 0.5, STEP + 0.1) else {
            return false;
        };
        if self.shuts_over(index, point, hull) {
            return false;
        }
        let until = self.now + 3.0;
        m.opening = Some(Opening {
            index,
            at: point,
            until,
            open: false,
            pressing: None,
        });
        true
    }

    /// Goes to that spot and works the door; true while it takes the tick.
    pub(super) fn open_from_clear(&mut self, m: &mut Mind, me: usize, press: &mut Press) -> bool {
        let Some(mut plan) = m.opening else {
            return false;
        };
        let index = plan.index;
        let done = self
            .doors
            .get(index)
            .is_none_or(|door| door.swing.open == plan.open);
        if done || self.now > plan.until {
            m.opening = None;
            m.path.clear();
            if !done {
                m.open_check = self.now + 2.0;
                self.give_up_goal(m, me);
                if !plan.open {
                    m.shut_failed = Some(index);
                    m.shut_failed_at = self.now;
                }
            }
            return false;
        }
        let who = &self.people[me];
        let (at, eye, hull) = (who.at, who.eye, who.hull);
        self.look(m, me, self.frame(index).origin);
        let swept = if plan.open {
            self.opens_over(index, at, hull, eye)
        } else {
            self.shuts_over(index, at, hull)
        };
        if swept && apart(plan.at, at) > 0.2 {
            self.head(press, plan.at - at);
            return true;
        }
        press.way = [0.0; 2];
        match plan.pressing {
            None => plan.pressing = Some(self.now),
            Some(since) if self.now - since > 1.0 && !self.doors[index].swing.moving(self.tick) => {
                plan.until = self.now;
            }
            Some(_) => {}
        }
        m.opening = Some(plan);
        m.use_now = self.at_hand(me, index);
        true
    }

    /// Goes somewhere else, and not back here for a while.
    pub(super) fn give_up_goal(&self, m: &mut Mind, me: usize) {
        let at = self.people[me].at;
        m.stuck_count = 0;
        m.stuck_at = None;
        m.shunned = Some(m.path.get(m.corner).copied().unwrap_or(at));
        m.shunned_until = self.now + self.s.shun;
        m.path.clear();
        m.goal = Some(self.wander_place(m, at, 14.0));
        m.picked_at = self.now;
    }

    /// How long they have stood in one place; the longest by an open door is kept.
    pub(super) fn note_lingering(&mut self, m: &mut Mind, me: usize) {
        let (at, now) = (self.people[me].at, self.now);
        let gap = now - std::mem::replace(&mut m.linger_last, now);
        let anchor = m
            .linger_at
            .filter(|&anchor| gap <= 1.0 && apart(at, anchor) <= 1.5);
        let Some(anchor) = anchor else {
            m.linger_at = Some(at);
            m.linger_since = now;
            m.linger_gave = false;
            return;
        };
        let held = now - m.linger_since;
        if held > self.stuck.seconds
            && open_near(&self.doors, anchor, BY_DOOR, self.tick, &self.body).is_some()
        {
            self.stuck = Stuck {
                seconds: held,
                at: anchor,
                who: self.people[me].name.clone(),
            };
        }
    }

    /// Stood by an open door too long: shut it, or go away.
    pub(super) fn linger_by_door(&self, m: &mut Mind, me: usize) -> bool {
        let Some(anchor) = m.linger_at else {
            return false;
        };
        let held = self.now - m.linger_since;
        if held < 5.0 {
            return false;
        }
        let near = || open_near(&self.doors, anchor, BY_DOOR, self.tick, &self.body);
        if m.linger_acted == m.linger_since {
            if held < 8.0 || m.linger_gave || near().is_none() {
                return false;
            }
            m.linger_gave = true;
            self.give_up_goal(m, me);
            m.detour.clear();
            return true;
        }
        let Some(index) = near() else { return false };
        m.linger_acted = m.linger_since;
        let who = &self.people[me];
        if !self.shuts_over(index, who.at, who.hull) {
            m.shut = Some(Shut {
                index,
                until: self.now + 1.5,
                count: false,
            });
            m.path.clear();
            m.detour.clear();
            return true;
        }
        if self.could_not_shut(m, index) || !self.plan_shut_from_clear(m, me, index) {
            self.give_up_goal(m, me);
        }
        true
    }

    /// An open panel across the way to `corner`: round its free edge, or shut it, or go elsewhere.
    /// True when the way has changed and this tick's step is off.
    pub(super) fn plan_detour(
        &mut self,
        m: &mut Mind,
        me: usize,
        corner: Vec3,
        chaser: bool,
    ) -> bool {
        if !m.detour.is_empty() || self.now < m.detour_check {
            return false;
        }
        let (at, hull) = (self.people[me].at, self.people[me].hull);
        let Some(round) = detour(&self.doors, at, corner, self.tick, &self.body) else {
            return false;
        };
        let index = round.index;
        let open =
            self.clear(round.edge, round.reach) && (!chaser || self.clear(round.edge, round.pinch));
        let points = if !open {
            None
        } else if self.nav.is_some() {
            round
                .points
                .iter()
                .map(|&p| self.snapped(p, 0.45, STEP + 0.1))
                .collect()
        } else {
            Some(round.points.to_vec())
        };
        if let Some(points) = points {
            if m.detour_door == Some(index) && self.now - m.detour_at < 10.0 {
                m.detour_door = None;
                m.detour.clear();
                self.give_up_goal(m, me);
                return true;
            }
            m.detour_door = Some(index);
            m.detour_at = self.now;
            m.detour_until = self.now + 4.0;
            m.detour_pose = self.doors[index].swing.fraction(self.tick);
            m.detour = points;
            return false;
        }
        let tried = self.could_not_shut(m, index);
        if !tried && !self.shuts_over(index, at, hull) {
            m.shut = Some(Shut {
                index,
                until: self.now + 1.5,
                count: false,
            });
            m.detour_check = self.now + 0.7;
            return false;
        }
        m.detour_check = self.now + 1.0;
        if tried || !self.plan_shut_from_clear(m, me, index) {
            self.give_up_goal(m, me);
        }
        true
    }

    /// Drops a detour's points as they are reached, and all of it once the panel moves.
    pub(super) fn follow_detour(&self, m: &mut Mind, me: usize) {
        if m.detour.is_empty() {
            return;
        }
        let moved = m
            .detour_door
            .and_then(|i| self.doors.get(i))
            .is_some_and(|door| (door.swing.fraction(self.tick) - m.detour_pose).abs() > 0.05);
        if moved {
            m.detour.clear();
            m.detour_check = f64::NEG_INFINITY;
        } else if self.now > m.detour_until {
            m.detour.clear();
            m.detour_check = self.now + 1.0;
        } else if apart(m.detour[0], self.people[me].at) < 0.35 {
            m.detour.remove(0);
            if m.detour.is_empty() {
                m.path.clear();
            }
        }
    }

    /// Caught on a doorway's frame: back out to its middle and straight through.
    pub(super) fn through_doorway(&mut self, m: &mut Mind, me: usize) -> bool {
        if self.doors.is_empty() || self.nav.is_none() {
            return false;
        }
        let at = self.people[me].at;
        let corner = self.next_corner(m, me);
        for index in 0..self.doors.len() {
            let door = &self.doors[index];
            let [x, y, z] = door.spec.at;
            let centre = Vec3::new(x as f32, y as f32, z as f32);
            if door.swing.fraction(self.tick) < WIDE
                || !Self::on_level(centre, door.spec.size[1] / 2.0, at)
            {
                continue;
            }
            let frame = self.shut_frame(index);
            let middle = Vec3::new(frame.origin.x, at.y, frame.origin.z);
            let normal = flat(face(&frame));
            if apart(middle, at) > 1.2 || normal.length() < 0.01 {
                continue;
            }
            let normal = normal.normalized();
            let here = sign(f64::from(normal.dot(at - middle)));
            if here == sign(f64::from(normal.dot(corner - middle))) {
                continue;
            }
            let near = if here == 0.0 { 1.0 } else { here };
            let out = [normal.scale(near * 0.6), normal.scale(near * -0.8)];
            let Some(points) = out
                .iter()
                .map(|&off| self.snapped(middle + off, 0.45, STEP + 0.3))
                .collect::<Option<Vec<Vec3>>>()
            else {
                return false;
            };
            m.detour = points;
            m.detour_until = self.now + 3.0;
            m.detour_door = None;
            m.sidestep_until = f64::NEG_INFINITY;
            return true;
        }
        false
    }
}
