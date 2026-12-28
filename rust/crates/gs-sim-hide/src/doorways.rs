//! Doors: through them, round them, and shut behind. A door's own panel is what a bot is most
//! often stuck on, and the game refuses a use while the user stands in its sweep.

use gs_sim_doors::state::{Motion, detour, open_near};
use gs_sim_math::Vec3;

use crate::{Mode, NEVER, Opening, Shut, Turn, flat, len};

const DOOR_CLEAR: f64 = 1.4;
const SHUT_FAILED_FOR: f64 = 10.0;
const DETOUR_LOOK: f64 = 1.6;
const DETOUR_SECONDS: f64 = 4.0;
const DETOUR_AGAIN: f64 = 10.0;

impl Turn<'_> {
    /// How far open a door is, 0 to 1.
    pub(crate) fn open_by(&self, index: usize) -> f64 {
        self.doors[index].swing.fraction(self.scene.tick)
    }

    /// Which way a door stands open, or last did.
    pub(crate) fn flip(&self, index: usize) -> bool {
        self.doors[index].swing.flip
    }

    fn is_open(&self, index: usize) -> bool {
        self.doors[index].swing.open
    }

    fn moving(&self, index: usize) -> bool {
        self.doors[index].swing.moving(self.scene.tick)
    }

    /// Where a panel's middle is, that far open.
    fn panel_at(&self, index: usize, open: f64) -> Vec3 {
        self.doors[index].spec.panel(open, self.flip(index)).origin
    }

    /// Whether a panel going from one opening to another passes through this bot stood at `feet`.
    pub(crate) fn sweeps(&self, index: usize, feet: Vec3, from: f64, to: f64, flip: bool) -> bool {
        self.doors[index]
            .spec
            .sweeps(feet, self.scene.shape.radius, self.me.hull, from, to, flip)
    }

    /// The nearest open door's panel within reach of a place.
    pub(crate) fn open_near(&self, at: Vec3, reach: f64) -> Option<usize> {
        open_near(self.doors, at, reach, self.scene.tick, &self.door_body)
    }

    fn note_shut_failed(&mut self, index: usize) {
        self.mind.shut_failed = Some((index, self.scene.now));
    }

    pub(crate) fn shut_failed(&self, index: usize) -> bool {
        self.mind
            .shut_failed
            .is_some_and(|(i, at)| i == index && self.scene.now - at < SHUT_FAILED_FOR)
    }

    /// Presses the use key when the view, as it is before this tick's command, is on the door.
    fn press(&mut self, index: usize) {
        self.order.use_now = self.world.door_for(self.me.eye, self.me.aim, None) == Some(index)
            && !self.moving(index);
    }

    /// Notes a doorway walked through, and shuts its door from the far side when nobody is
    /// close behind.
    pub(crate) fn note_doorway(&mut self, goal: Vec3) {
        if self.doors.is_empty() {
            return;
        }
        let at = self.me.at;
        let Some(index) = self.mind.door_through else {
            if let Some(door) = self.me.door {
                self.mind.door_through = Some(door);
                self.mind.door_side = at;
            }
            return;
        };
        if index >= self.doors.len() {
            self.mind.door_through = None;
            return;
        }
        let frame = self.panel_at(index, 0.0);
        let away = len(flat(at - frame));
        if away < DOOR_CLEAR {
            return;
        }
        self.mind.door_through = None;
        if away > DOOR_CLEAR + 1.5 || !self.is_open(index) {
            return;
        }
        if len(flat(at - self.mind.door_side)) < DOOR_CLEAR {
            return;
        }
        let chased = self.mind.mode == Mode::Fleeing
            && self.mind.threat.is_some_and(|threat| {
                let near = crate::dist(threat, at);
                near > 3.0 && crate::dist(threat, frame) < near + 1.0
            });
        let settling = self.mind.mode == Mode::Going && crate::dist(goal, at) < 9.0;
        if chased || settling {
            self.mind.shut = Some(Shut {
                index,
                until: self.scene.now + 1.2,
                count: true,
            });
        }
    }

    /// Turns back to a door and shuts it; true while at it.
    pub(crate) fn shut_door(&mut self) -> bool {
        let Some(shut) = self.mind.shut else {
            return false;
        };
        let there = shut.index < self.doors.len();
        let open = there && self.is_open(shut.index);
        if !open || self.scene.now > shut.until {
            if there && !open && shut.count {
                self.tally.doors_shut += 1;
            }
            if open {
                self.note_shut_failed(shut.index);
            }
            self.mind.shut = None;
            return false;
        }
        self.order.walk = (0.0, 0.0);
        self.order.crouch = self.mind.crouch;
        self.look(self.panel_at(shut.index, 0.0));
        self.press(shut.index);
        true
    }

    /// A shut door that would swing into this bot: a spot clear of it to open it from.
    pub(crate) fn plan_open_from_clear(&mut self, dir: Vec3) -> bool {
        let now = self.scene.now;
        if len(dir) < 0.01 || now < self.mind.open_check {
            return false;
        }
        let eye = self.me.eye;
        let Some(index) = self
            .world
            .door_for(eye, dir.normalized(), Some(DETOUR_LOOK))
        else {
            return false;
        };
        if self.is_open(index)
            || self.moving(index)
            || self.doors[index].spec.motion != Motion::Swing
        {
            return false;
        }
        let at = self.me.at;
        let flip = self.doors[index].spec.flips_for(eye);
        if !self.sweeps(index, at, 0.0, 1.0, flip) {
            return false;
        }
        self.mind.open_check = now + 1.0;
        let frame = self.doors[index].spec.panel(0.0, self.flip(index));
        let z = frame.basis_xform(Vec3::new(0.0, 0.0, 1.0)).normalized();
        let mut normal = flat(z);
        if f64::from(normal.dot(at - frame.origin)) < 0.0 {
            normal = -normal;
        }
        let clear = self.doors[index].spec.size[0] + self.scene.shape.radius + 0.2;
        let mut point = Vec3::new(frame.origin.x, at.y, frame.origin.z) + normal.scale(clear);
        if self.world.nav_ready() {
            let Some(floor) = self.floor_at(point, 0.5) else {
                self.give_up_goal();
                return true;
            };
            point = floor;
        }
        if self.sweeps(index, point, 0.0, 1.0, flip) {
            self.give_up_goal();
            return true;
        }
        self.mind.opening = Some(Opening {
            index,
            at: point,
            until: now + 3.0,
            open: true,
            pressing: None,
        });
        true
    }

    /// An open door this bot stands in the swing of: a spot clear of it to shut it from.
    pub(crate) fn plan_shut_from_clear(&mut self, index: usize) -> bool {
        let at = self.me.at;
        let open = self.open_by(index);
        let flip = self.flip(index);
        let hinge = self.doors[index].spec.ends(open, flip)[0];
        let out = flat(at - hinge);
        if len(out) < 0.05 {
            return false;
        }
        let clear = self.doors[index].spec.size[0] + self.scene.shape.radius + 0.25;
        let point = Vec3::new(hinge.x, at.y, hinge.z) + out.normalized().scale(clear);
        if !self.world.nav_ready() {
            return false;
        }
        let Some(floor) = self.floor_at(point, 0.5) else {
            return false;
        };
        if self.sweeps(index, floor, open, 0.0, flip) {
            return false;
        }
        self.mind.opening = Some(Opening {
            index,
            at: floor,
            until: self.scene.now + 3.0,
            open: false,
            pressing: None,
        });
        true
    }

    /// Steps clear of a door's swing and uses it from there; true while at it.
    pub(crate) fn open_from_clear(&mut self) -> bool {
        let Some(job) = self.mind.opening else {
            return false;
        };
        let now = self.scene.now;
        let index = job.index;
        let there = index < self.doors.len();
        if !there || now > job.until || self.is_open(index) == job.open {
            self.mind.opening = None;
            self.mind.path.clear();
            if there && self.is_open(index) != job.open {
                self.mind.open_check = now + 2.0;
                self.give_up_goal();
                if !job.open {
                    self.note_shut_failed(index);
                }
            }
            return false;
        }
        let at = self.me.at;
        let open = self.open_by(index);
        self.look(self.panel_at(index, open));
        let in_swing = if job.open {
            let flip = self.doors[index].spec.flips_for(self.me.eye);
            self.sweeps(index, at, 0.0, 1.0, flip)
        } else {
            self.sweeps(index, at, open, 0.0, self.flip(index))
        };
        if in_swing && len(flat(job.at - at)) > 0.2 {
            self.walk(job.at - at);
            return true;
        }
        self.order.walk = (0.0, 0.0);
        if let Some(opening) = self.mind.opening.as_mut() {
            match opening.pressing {
                None => opening.pressing = Some(now),
                // The game has refused it for a second: somebody else is in the way.
                Some(since)
                    if now - since > 1.0 && !self.doors[index].swing.moving(self.scene.tick) =>
                {
                    opening.until = now;
                }
                Some(_) => {}
            }
        }
        self.press(index);
        true
    }

    /// The corner to walk at when an open panel stands across the way; true to stand still.
    pub(crate) fn detour_step(&mut self, corner: Vec3, seeker: bool) -> (bool, Vec3) {
        let now = self.scene.now;
        let at = self.me.at;
        if self.mind.detour.is_empty()
            && now >= self.mind.detour_check
            && let Some((index, points)) = self.door_detour(corner, seeker)
        {
            if points.is_empty() {
                let failed = self.shut_failed(index);
                let open = self.open_by(index);
                if !failed && !self.sweeps(index, at, open, 0.0, self.flip(index)) {
                    self.mind.shut = Some(Shut {
                        index,
                        until: now + 1.5,
                        count: false,
                    });
                    self.mind.detour_check = now + 0.7;
                } else {
                    if failed || !self.plan_shut_from_clear(index) {
                        self.give_up_goal();
                    }
                    self.mind.detour_check = now + 1.0;
                    return (true, corner);
                }
            } else if self.mind.detour_door == Some(index)
                && now - self.mind.detour_at < DETOUR_AGAIN
            {
                // Round the same panel again already: this way does not go.
                self.mind.detour_door = None;
                self.give_up_goal();
                self.mind.detour.clear();
                return (true, corner);
            } else {
                self.mind.detour = points;
                self.mind.detour_door = Some(index);
                self.mind.detour_at = now;
                self.mind.detour_until = now + DETOUR_SECONDS;
                self.mind.detour_pose = self.open_by(index);
            }
        }
        if self.mind.detour.is_empty() {
            return (false, corner);
        }
        let swung = self.mind.detour_door.is_some_and(|i| {
            i < self.doors.len() && (self.open_by(i) - self.mind.detour_pose).abs() > 0.05
        });
        if swung {
            self.mind.detour.clear();
            self.mind.detour_check = NEVER;
        } else if now > self.mind.detour_until {
            self.mind.detour.clear();
            self.mind.detour_check = now + 1.0;
        } else if len(flat(self.mind.detour[0] - at)) < 0.35 {
            self.mind.detour.remove(0);
            if self.mind.detour.is_empty() {
                self.mind.path.clear();
            }
        }
        (false, self.mind.detour.first().copied().unwrap_or(corner))
    }

    /// The panel across the way and the points round its free edge; no points when a body does
    /// not fit.
    fn door_detour(&mut self, corner: Vec3, seeker: bool) -> Option<(usize, Vec<Vec3>)> {
        let found = detour(
            self.doors,
            self.me.at,
            corner,
            self.scene.tick,
            &self.door_body,
        )?;
        if !self.world.los(found.edge, found.reach)
            || (seeker && !self.world.los(found.edge, found.pinch))
        {
            return Some((found.index, Vec::new()));
        }
        let mut points = found.points.to_vec();
        if self.world.nav_ready() {
            for point in &mut points {
                match self.floor_at(*point, 0.45) {
                    Some(floor) => *point = floor,
                    None => return Some((found.index, Vec::new())),
                }
            }
        }
        Some((found.index, points))
    }

    /// Stuck within a metre of an open doorway the walk goes through: square to its middle on
    /// this side, then past it on the far side. The path is baked at exactly a body's radius
    /// from the frame, so a bot a little off caught the jamb.
    pub(crate) fn through_doorway(&mut self) -> bool {
        if self.doors.is_empty() || !self.world.nav_ready() {
            return false;
        }
        let at = self.me.at;
        let shape = self.scene.shape;
        let corner = self.next_corner();
        for index in 0..self.doors.len() {
            let spec = self.doors[index].spec;
            let half = spec.size[1] / 2.0;
            let over = spec.at[1] - half - f64::from(at.y);
            let on_level = over < shape.step + 0.1
                && spec.at[1] + half - f64::from(at.y) > self.door_body.above;
            if !on_level || self.open_by(index) < 0.9 {
                continue;
            }
            let frame = self.doors[index].spec.panel(0.0, self.flip(index));
            let middle = Vec3::new(frame.origin.x, at.y, frame.origin.z);
            if len(flat(middle - at)) > 1.2 {
                continue;
            }
            let normal = flat(frame.basis_xform(Vec3::new(0.0, 0.0, 1.0)));
            if len(normal) < 0.01 {
                continue;
            }
            let normal = normal.normalized();
            let here = sign(normal.dot(at - middle));
            if here == sign(normal.dot(corner - middle)) {
                continue;
            }
            let near = if here == 0.0 { 1.0 } else { here };
            let mut out = vec![
                middle + normal.scale(near).scale(0.6),
                middle - normal.scale(near).scale(0.8),
            ];
            for point in &mut out {
                let floor = self.world.closest(*point);
                if (f64::from(floor.y) - f64::from(at.y)).abs() > shape.step + 0.3 {
                    return false;
                }
                *point = if len(flat(floor - *point)) > 0.45 {
                    Vec3::new(point.x, at.y, point.z)
                } else {
                    floor
                };
            }
            self.mind.detour = out;
            self.mind.detour_until = self.scene.now + 3.0;
            self.mind.detour_door = None;
            self.mind.sidestep_until = NEVER;
            return true;
        }
        false
    }
}

/// `signf`: 0 for 0, which `f32::signum` is not.
fn sign(v: f32) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}
