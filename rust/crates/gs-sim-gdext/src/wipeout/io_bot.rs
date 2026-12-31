//! The stand-ins on a course that is a map's own world (mg-wipeout's `WoIoBot`): every one of them walked along gs-bot's
//! navigation mesh in one call a tick. The script bakes the mesh; the plan, the ladders, the platforms, the scripted
//! steps and the volumes that hurt are here, and its objects are asked only when the plan is made again.

use crate::brain::v3 as brain_v3;
use crate::names::{held, names, read, read_array, write};
use crate::vehicle::v3;
use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary, varray, vdict};
use godot::classes::{Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_brain::climb::Climb;
use gs_sim_course::{LegSet, Reach, Walk};
use std::collections::{HashMap, VecDeque};

type Obj = Gd<Object>;

/// `GSFpsState.Mode.GROUND` and `GSFpsCommand.BUTTON_JUMP`.
const GROUND: i64 = 0;
const JUMP: i64 = 1;
/// Ticks a second, as the waits below count them.
const RATE: f64 = 64.0;
/// Metres a path point is reached within, and ticks between new paths.
const REACHED: f32 = 0.6;
const REPATH: i64 = 32;
/// A jump is taken for a point this far above the feet.
const RISE: f32 = 0.4;
/// A step this long in one tick is the map's doing, not the stand-in's.
const TELEPORTED: f32 = 3.0;
/// A second without half a metre of progress is a jump.
const STUCK_TICKS: i64 = 64;
const STUCK_METRES: f32 = 0.5;
/// Metres from the end of the path at which the floor has nothing more to offer.
const STALLED: f32 = 2.0;
/// Flat metres from the finish within which the end of the floor is dived off, straight at it.
const DIVE: f32 = 80.0;
/// Ticks standing where a button or trigger fires before it counts as fired.
const HOLD: i64 = 24;
/// Replans an errand may take, and seconds without progress, before it is given up.
const ERRAND_REPLANS: i64 = 200;
const GIVE_UP: i64 = 5;
/// Ticks a platform is waited for, at a dock or aboard, and ticks one scripted step may take.
const PATIENCE: i64 = 64 * 25;
/// Metres from a leg's start within which a platform is waited for, and from its stop at which it lies there.
const DOCK: f32 = 1.4;
const STOP: f32 = 0.8;
/// How near a hop's start and a ladder's foot have to be.
const LEG: Reach = Reach {
    start: 0.7,
    end: 0.6,
    height: 1.0,
};
/// The groups of the leg table.
const HOPS: i64 = 0;
const LADDERS: i64 = 1;
/// `GSBotLinks`: the first ride ids of hops, ladders and stitches.
const HOP_ID: i64 = 4_000_000;
const LADDER_ID: i64 = 5_000_000;
const STITCH_ID: i64 = 6_000_000;
/// Metres ahead of the feet a hurt volume is looked for.
const LOOK: f32 = 1.3;
/// Ticks held at a kill edge before it is given up, and ticks another mesh point is walked to in its place.
const EDGE: i64 = 96;
const WANDER: i64 = 64 * 12;
/// Flat metres within which a scripted step's point is reached.
const STEP_REACH: f32 = 0.8;
/// Ticks after a button or trigger at which the mesh is baked again: a wall that breaks, a door that goes.
const REBAKE: [i64; 2] = [48, 64 * 5];

names!(Keys {
    alive, apply_command, at, avoid, bounds, buttons, controller, current_command, destinations, disabled,
    enabled, ent, entity, from, hit_frame, id, index, io, is_ready, jump, join, kind, ladders, mesh, next_gadget,
    next_teleport, nodes, now, path, platform, platform_links, platforms, player_id, position, random_point, rate,
    refresh, rides, speed, state, stop_from, stop_to, stops, teleports, to, volume, volumes, wait, yaw,
    use_ = "use", box_ = "box", mode, way = "move",
    a0 = "_a0", v = "_v", t0 = "_t0", ring = "_ring", length = "_length", corners = "_corners", cum = "_cum",
});

/// A map button, trigger or teleport gone to so that it opens the way on.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Touch,
    Use,
    Shoot,
    Teleport,
}

#[derive(Clone, Copy)]
struct Errand {
    index: i64,
    kind: Kind,
    at: Vector3,
    room: Aabb,
}

/// One scripted step of the course's `io_route`.
enum Step {
    Use(i64),
    Wait(i64),
    To { at: Vector3, jump: bool, speed: f32 },
}

/// One way over a moving platform, and the platform itself.
#[derive(Clone, Copy)]
struct Leg {
    from: Vector3,
    to: Vector3,
    platform: usize,
    stop_from: usize,
    stop_to: usize,
}

struct Platform {
    ent: Obj,
    stops: Vec<Vector3>,
}

struct Hurt {
    node: Obj,
    room: Aabb,
}

/// What the stand-in does this tick; an unset field leaves the command as it was.
#[derive(Default)]
struct Press {
    yaw: Option<f64>,
    way: Option<Vector2>,
    jump: bool,
}

impl Press {
    fn toward(&mut self, flat: Vector3, speed: f32) {
        self.yaw = Some(f64::from(-flat.x).atan2(f64::from(-flat.z)).to_degrees());
        self.way = Some(Vector2::new(0.0, speed));
    }
}

fn flat(from: Vector3, to: Vector3) -> Vector3 {
    Vector3::new(to.x - from.x, 0.0, to.z - from.z)
}

fn number(value: &Variant) -> f64 {
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|n| n as f64))
        .unwrap_or(0.0)
}

/// A row's value of the type the script writes, or the default.
fn cell<T: FromGodot + Default>(row: &AnyDictionary, name: &StringName) -> T {
    row.get(name)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

/// A row's array, typed or not; empty when it is none.
fn cell_array(row: &AnyDictionary, name: &StringName) -> AnyArray {
    row.get(name)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_else(crate::any_dict::no_array)
}

fn count(row: &AnyDictionary, name: &StringName) -> usize {
    usize::try_from(cell::<i64>(row, name)).unwrap_or(0)
}

/// The rows of a script array of dictionaries.
fn rows(of: &Obj, name: &StringName) -> Vec<AnyDictionary> {
    read_array(of, name)
        .iter_shared()
        .filter_map(|v| v.try_to().ok())
        .collect()
}

/// A script array of points.
fn points(list: &AnyArray) -> Vec<Vector3> {
    list.iter_shared().filter_map(|v| v.try_to().ok()).collect()
}

fn alive(of: Option<Obj>) -> Option<Obj> {
    of.filter(|o| o.is_instance_valid())
}

fn step_of(row: &AnyDictionary, k: &Keys) -> Step {
    if let Some(id) = row.get(&k.use_) {
        return Step::Use(number(&id) as i64);
    }
    if let Some(seconds) = row.get(&k.wait) {
        return Step::Wait((number(&seconds) * RATE) as i64);
    }
    let to: Vec<f32> = cell_array(row, &k.to)
        .iter_shared()
        .map(|v| number(&v) as f32)
        .collect();
    Step::To {
        at: match to[..] {
            [x, y, z, ..] => Vector3::new(x, y, z),
            _ => Vector3::ZERO,
        },
        jump: cell(row, &k.jump),
        speed: row
            .get(&k.speed)
            .map_or(1.0, |v| number(&v).clamp(0.1, 1.0)) as f32,
    }
}

/// The course's objects: made anew with it, so nothing here outlives the map.
struct Course {
    nav: Obj,
    links: Obj,
    /// The node the map hangs under, for its physics space.
    root: Gd<Node3D>,
    /// The map's own world and its entities; none on a level built by hand.
    world: Option<Obj>,
    io: Option<Obj>,
    rng: Variant,
    goal: Vector3,
    finish: Aabb,
}

impl Course {
    fn path(&mut self, k: &Keys, from: Vector3, to: Vector3) -> Vec<Vector3> {
        self.nav
            .call(&k.path, &[from.to_variant(), to.to_variant()])
            .try_to::<PackedVector3Array>()
            .map(|p| p.to_vec())
            .unwrap_or_default()
    }

    fn reaches(&self, path: &[Vector3]) -> bool {
        path.last()
            .is_some_and(|p| self.finish.grow(1.0).contains_point(*p))
    }

    /// `GSBotLinks.platform_centre`: where a platform lies now, off the mover's own clock.
    fn centre(&self, k: &Keys, platform: &Platform) -> Option<Vector3> {
        let ent = alive(Some(platform.ent.clone()))?;
        let io = self.io.as_ref()?;
        let corners = points(&read_array(&ent, &k.corners));
        let first = *corners.first()?;
        let ticks = read::<i64>(io, &k.now) - read::<i64>(&ent, &k.t0);
        let rate = read::<i64>(io, &k.rate).max(1);
        let (length, ring) = (read::<f64>(&ent, &k.length), read::<bool>(&ent, &k.ring));
        let run = read::<f64>(&ent, &k.a0) + read::<f64>(&ent, &k.v) * ticks as f64 / rate as f64;
        let along = if length <= 0.0 {
            0.0
        } else if ring {
            run.rem_euclid(length)
        } else {
            run.clamp(0.0, length)
        };
        let marks: Vec<f64> = read_array(&ent, &k.cum)
            .iter_shared()
            .map(|v| number(&v))
            .collect();
        let at = on_path(&corners, &marks, length, ring, along);
        Some(read::<Transform3D>(&ent, &k.hit_frame).origin + at - first)
    }
}

/// `GSMapMoverNode.path_point`, for a place already wrapped onto the path.
fn on_path(corners: &[Vector3], marks: &[f64], length: f64, ring: bool, along: f64) -> Vector3 {
    let n = corners.len();
    let legs = if ring { n } else { n - 1 };
    for i in 0..legs {
        let a = marks.get(i).copied().unwrap_or(0.0);
        let b = marks.get(i + 1).copied().unwrap_or(length);
        if along <= b || i == legs - 1 {
            let part = if b > a {
                ((along - a) / (b - a)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            return corners[i].lerp(corners[(i + 1) % n], part as f32);
        }
    }
    corners[n - 1]
}

#[derive(Default)]
struct Mind {
    course: Option<Course>,
    joined: bool,
    clock: i64,
    /// Ticks at which the mesh is baked again; `baking` until the script has done so.
    rebakes: VecDeque<i64>,
    baking: bool,

    path: Vec<Vector3>,
    path_tick: i64,
    last_feet: Option<Vector3>,
    /// The path and the course's tables in the forms asked every tick, written again when `stale`.
    stale: bool,
    walk: Walk,
    teleports: Vec<Aabb>,
    platforms: Vec<Platform>,
    crossings: Vec<Leg>,

    /// The hops and ladders of the mesh `legs_for`, and each ladder's box and landing.
    legs: LegSet,
    legs_for: Option<InstanceId>,
    line: Vec<gs_sim_math::Vec3>,
    ladders: Vec<Option<(Aabb, Vector3)>>,
    climb: Option<Climb>,

    /// The map's volumes that hurt, read once.
    hurt: Option<Vec<Hurt>>,
    ray: Option<Gd<PhysicsRayQueryParameters3D>>,
    avoided: i64,
    edge: i64,
    wander: Vector3,
    wander_until: i64,

    /// Buttons and triggers already gone to (index to true), and the one being walked to.
    done: VarDictionary,
    errand: Option<Errand>,
    held: i64,
    age: i64,
    /// Seconds in a row without half a metre of progress, and where each stand-in stood a second ago.
    stuck: i64,
    marks: HashMap<StringName, (i64, Vector3)>,

    ride: Option<Leg>,
    ride_ticks: i64,

    route: Vec<Step>,
    route_at: usize,
    route_since: i64,
    route_done: i64,
    route_skipped: i64,
}

impl Mind {
    /// Whether there is a mesh to walk; a mesh that has just landed is joined to the map's teleports and ladders first.
    fn is_ready(&mut self, k: &Keys) -> bool {
        let Some(course) = self.course.as_mut().filter(|_| !self.baking) else {
            return false;
        };
        let ready = course.nav.call(&k.is_ready, &[]).booleanize();
        if ready && !self.joined {
            self.joined = true;
            self.stale = true;
            course.links.call(&k.join, &[course.nav.to_variant()]);
        }
        ready
    }

    fn replan_soon(&mut self) {
        self.path_tick = -REPATH;
    }

    fn rebake_later(&mut self) {
        self.rebakes.extend(REBAKE.map(|t| self.clock + t));
    }

    /// `WoIoBot.steer`: one stand-in's heading, movement and jump. `asks` takes what the map is asked for.
    fn steer(
        &mut self,
        k: &Keys,
        feet: Vector3,
        grounded: bool,
        id: StringName,
        asks: &mut VarArray,
    ) -> Press {
        let mut press = Press::default();
        let tick = self.clock;
        // Moved by the map (a teleport): the path ahead is the one from before it.
        if self
            .last_feet
            .is_none_or(|last| last.distance_to(feet) > TELEPORTED)
        {
            self.replan_soon();
            self.climb = None;
            if self.errand.is_some_and(|e| e.kind == Kind::Teleport) {
                self.arrived(asks);
            }
        }
        self.last_feet = Some(feet);
        if tick - self.path_tick >= REPATH {
            self.replan(k, feet);
            self.path_tick = tick;
        }
        self.held = match self.errand {
            Some(errand) if fires(&errand, feet) => self.held + 1,
            _ => 0,
        };
        if self.held >= HOLD {
            // Planned again on the next tick, when the map has answered the button.
            self.arrived(asks);
            self.replan_soon();
        }
        if self.stale {
            self.write_tables(k);
        }
        if self.route_step(feet, grounded, &mut press, asks)
            || self.on_platform(k, feet, &mut press)
            || self.climb_step(feet, &mut press)
        {
            return press;
        }

        let next = self
            .walk
            .next_point(v3(feet))
            .map(|p| Vector3::new(p.x, p.y, p.z));
        let Some(target) = self.teleport_aim(next, feet).or_else(|| self.dive(feet)) else {
            return press;
        };
        let toward = flat(feet, target);
        press.toward(toward, 1.0);
        if grounded && self.kill_ahead(k, feet, toward) {
            press.way = Some(Vector2::ZERO);
            self.edge += 1;
            if self.edge >= EDGE {
                self.edge = 0;
                if let Some(course) = &mut self.course {
                    let to = course
                        .nav
                        .call(&k.random_point, std::slice::from_ref(&course.rng));
                    self.wander = to.try_to().unwrap_or(feet);
                }
                self.wander_until = tick + WANDER;
                self.replan_soon();
            }
            return press;
        }
        self.edge = 0;

        let (since, stood) = *self.marks.entry(id.clone()).or_insert((tick, feet));
        if tick - since >= STUCK_TICKS {
            if grounded && stood.distance_to(feet) < STUCK_METRES {
                press.jump = true;
                self.stuck += 1;
            } else {
                self.stuck = 0;
            }
            self.marks.insert(id, (tick, feet));
        }
        if grounded && (target.y - feet.y > RISE || self.leg_at(HOPS, feet, 0).is_some()) {
            press.jump = true;
        }
        press
    }

    /// The path to the finish, or while that does not end in it, to the nearest button or trigger that opens a teleport.
    fn replan(&mut self, k: &Keys, feet: Vector3) {
        self.stale = true;
        let Some(course) = self.course.as_mut() else {
            return;
        };
        let nav = course.nav.to_variant();
        if let Some(io) = &course.io {
            let fresh = course
                .links
                .call(&k.refresh, &[nav.clone(), io.get(&k.destinations)]);
            if number(&fresh) > 0.0 {
                self.errand = None;
            }
        }
        if self.clock < self.wander_until {
            self.path = course.path(k, feet, self.wander);
            return;
        }
        self.path = course.path(k, feet, course.goal);
        if course.reaches(&self.path) {
            self.errand = None;
            return;
        }
        // An errand that cannot be reached (a door in the way) is given up after a while.
        self.age += 1;
        if let Some(errand) = self.errand
            && (self.age > ERRAND_REPLANS || self.stuck >= GIVE_UP)
        {
            self.stuck = 0;
            self.done.set(errand.index, true);
            self.errand = None;
        }
        let ask = [nav, feet.to_variant(), self.done.to_variant()];
        if self.errand.is_none_or(|e| self.done.contains_key(e.index)) {
            self.errand = errand_of(k, &course.links.call(&k.next_gadget, &ask));
        }
        let stalled = self
            .path
            .last()
            .is_none_or(|end| flat(feet, *end).length() < STALLED);
        // At the end of the floor: a teleport not yet taken, nearest first, before any other button.
        if self.errand.is_none() && stalled {
            self.errand = errand_of(k, &course.links.call(&k.next_teleport, &ask));
        }
        // Held up by a door nothing walks through, or nothing else left: any button in reach may be the way on.
        if self.errand.is_none() && (self.stuck >= 2 || stalled) {
            let [nav, at, done] = ask;
            let any = course
                .links
                .call(&k.next_gadget, &[nav, at, done, true.to_variant()]);
            self.errand = errand_of(k, &any);
        }
        match self.errand {
            Some(errand) => self.path = course.path(k, feet, errand.at),
            None => self.age = 0,
        }
    }

    /// A button is used, a trigger already fired by the stand-in walking into it; neither is gone to again.
    fn arrived(&mut self, asks: &mut VarArray) {
        let Some(errand) = self.errand.take() else {
            return;
        };
        self.rebake_later();
        self.held = 0;
        self.age = 0;
        self.stuck = 0;
        self.done.set(errand.index, true);
        match errand.kind {
            Kind::Use => asks.push(&varray!["use", errand.index].to_variant()),
            Kind::Shoot => asks.push(&varray!["shoot", errand.index].to_variant()),
            Kind::Touch | Kind::Teleport => {}
        }
    }

    /// The path and the course's teleports, platforms and ladders, read when either changed.
    fn write_tables(&mut self, k: &Keys) {
        self.stale = false;
        self.line = self.path.iter().map(|p| v3(*p)).collect();
        self.walk.set_path(self.line.clone());
        let Some(course) = &mut self.course else {
            return;
        };
        let (mut from, mut to) = (Vec::new(), Vec::new());
        self.teleports.clear();
        for row in rows(&course.links, &k.teleports) {
            let start = row.get(&k.from).and_then(|v| v.try_to::<Vector3>().ok());
            from.push(v3(start.unwrap_or(Vector3::INF)));
            to.push(v3(cell(&row, &k.to)));
            self.teleports.push(cell(&row, &k.box_));
        }
        self.walk.set_teleports(&from, &to);
        self.platforms = rows(&course.links, &k.platforms)
            .iter()
            .filter_map(|row| {
                Some(Platform {
                    ent: row.get(&k.ent)?.try_to().ok()?,
                    stops: points(&cell_array(row, &k.stops)),
                })
            })
            .collect();
        self.crossings = rows(&course.links, &k.platform_links)
            .iter()
            .map(|row| Leg {
                from: cell(row, &k.from),
                to: cell(row, &k.to),
                platform: count(row, &k.platform),
                stop_from: count(row, &k.stop_from),
                stop_to: count(row, &k.stop_to),
            })
            .collect();

        let mesh = held::<Object>(&course.nav, &k.mesh).map(|m| m.instance_id());
        if mesh != self.legs_for {
            self.legs_for = mesh;
            self.write_legs(k);
        }
    }

    /// The hop and ladder edges of a new mesh.
    fn write_legs(&mut self, k: &Keys) {
        let Some(course) = &mut self.course else {
            return;
        };
        let ladders = rows(&course.links, &k.ladders);
        let rides: AnyArray = course
            .nav
            .call(&k.rides, &[])
            .try_to()
            .unwrap_or_else(|_| crate::any_dict::no_array());
        self.ladders.clear();
        let mut ends = [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())];
        for ride in rides.iter_shared() {
            let Ok(ride) = ride.try_to::<AnyDictionary>() else {
                continue;
            };
            let id: i64 = cell(&ride, &k.id);
            let group = match id {
                STITCH_ID.. => HOPS,
                LADDER_ID.. => LADDERS,
                HOP_ID.. => HOPS,
                _ => continue,
            };
            if group == LADDERS {
                let ladder = usize::try_from(id - LADDER_ID)
                    .ok()
                    .and_then(|i| ladders.get(i))
                    .filter(|row| row.contains_key(&k.from));
                self.ladders
                    .push(ladder.map(|row| (cell(row, &k.box_), cell(row, &k.to))));
            }
            let (from, to) = &mut ends[group as usize];
            from.push(v3(cell(&ride, &k.from)));
            to.push(v3(cell(&ride, &k.to)));
        }
        self.legs.clear();
        for (group, (from, to)) in ends.iter().enumerate() {
            self.legs.set(group as i64, from, to);
        }
    }

    /// The first leg of `group`, from index `since` on, that starts at the feet and that the path takes.
    fn leg_at(&self, group: i64, feet: Vector3, since: usize) -> Option<usize> {
        let at = self
            .legs
            .leg_at(group, v3(feet), &self.line, LEG, since as i64);
        usize::try_from(at).ok()
    }

    /// Walks the scripted steps; whether it set the command. A step is done when reached, used or waited out.
    fn route_step(
        &mut self,
        feet: Vector3,
        grounded: bool,
        press: &mut Press,
        asks: &mut VarArray,
    ) -> bool {
        let Some(step) = self.route.get(self.route_at) else {
            return false;
        };
        self.route_since += 1;
        match *step {
            Step::Use(id) => {
                asks.push(&varray!["use", id].to_variant());
                self.rebake_later();
                self.finish_step(true);
                false
            }
            Step::Wait(ticks) => {
                if self.route_since >= ticks {
                    self.finish_step(true);
                }
                true
            }
            Step::To { at, jump, speed } => {
                let toward = flat(feet, at);
                let reached = toward.length() < STEP_REACH;
                if reached || self.route_since > PATIENCE {
                    self.finish_step(reached);
                    return false;
                }
                press.toward(toward, speed);
                press.jump |= grounded && (jump || at.y - feet.y > RISE);
                self.replan_soon();
                true
            }
        }
    }

    fn finish_step(&mut self, reached: bool) {
        self.route_at += 1;
        self.route_since = 0;
        if reached {
            self.route_done += 1;
        } else {
            self.route_skipped += 1;
        }
    }

    /// Waits at a dock for the platform, steps aboard when it is there, stays on it until it lies at the far stop, then
    /// steps off. Whether it has set the command.
    fn on_platform(&mut self, k: &Keys, feet: Vector3, press: &mut Press) -> bool {
        let Some(course) = self.course.as_ref().filter(|c| c.io.is_some()) else {
            return false;
        };
        let near =
            |leg: &&Leg| flat(leg.from, feet).length() < DOCK && (leg.from.y - feet.y).abs() < 1.0;
        let leg = match self.ride {
            Some(leg) => leg,
            None => {
                let found = self.crossings.iter().find(near).copied();
                let Some(leg) = found.filter(|leg| self.walk.path_uses(v3(leg.to))) else {
                    self.ride_ticks = 0;
                    return false;
                };
                leg
            }
        };
        let platform = self.platforms.get(leg.platform);
        let Some((platform, centre)) = platform.and_then(|p| Some((p, course.centre(k, p)?)))
        else {
            self.ride = None;
            self.ride_ticks = 0;
            return false;
        };
        let lies_at = |stop: usize| {
            platform
                .stops
                .get(stop)
                .is_some_and(|s| flat(centre, *s).length() < STOP)
        };
        let (at_start, at_end) = (lies_at(leg.stop_from), lies_at(leg.stop_to));

        if self.ride.is_none() {
            self.ride_ticks += 1;
            if self.ride_ticks > PATIENCE {
                self.ride_ticks = 0;
                return false;
            }
            if !at_start {
                return true;
            }
            self.ride = Some(leg);
            self.ride_ticks = 0;
        }
        self.ride_ticks += 1;
        let off = at_end && flat(feet, leg.to).length() < 0.8;
        let left = !at_end && !at_start && flat(feet, centre).length() > 3.0;
        if self.ride_ticks > PATIENCE || off || left {
            self.ride = None;
            self.ride_ticks = 0;
            self.replan_soon();
            return false;
        }
        let toward = flat(feet, if at_end { leg.to } else { centre });
        if toward.length() > 0.4 {
            press.toward(toward, 1.0);
        }
        true
    }

    /// Climbs a ladder the path takes, from its foot to the top. Whether it set the command. A ladder is no hop: a jump
    /// at its foot only bounces off it.
    fn climb_step(&mut self, feet: Vector3, press: &mut Press) -> bool {
        let now = self.clock as f64 / RATE;
        if self.climb.is_none() {
            let mut since = 0;
            while let Some(at) = self.leg_at(LADDERS, feet, since) {
                if let Some((room, to)) = self.ladders.get(at).copied().flatten() {
                    self.climb = Some(Climb::new(
                        brain_v3(room.position),
                        brain_v3(room.size),
                        brain_v3(to),
                        now,
                    ));
                    break;
                }
                since = at + 1;
            }
        }
        let Some(climb) = &mut self.climb else {
            return false;
        };
        let Some(step) = climb.step(brain_v3(feet), now) else {
            self.climb = None;
            self.replan_soon();
            return false;
        };
        press.yaw = (!step.yaw.is_nan()).then_some(step.yaw);
        press.way = Some(Vector2::new(0.0, step.forward as f32));
        press.jump |= step.jump;
        self.edge = 0;
        true
    }

    /// A teleport the path crosses may sit a step off the mesh: walk into its box rather than to its edge point.
    fn teleport_aim(&self, target: Option<Vector3>, feet: Vector3) -> Option<Vector3> {
        let inside = |room: Aabb| {
            let middle = room.center();
            Vector3::new(middle.x, feet.y, middle.z)
        };
        if let Some(errand) = self.errand
            && errand.kind == Kind::Teleport
            && flat(feet, errand.at).length() < 2.0
        {
            return Some(inside(errand.room));
        }
        let target = target?;
        let taken = self.walk.teleport_at(v3(target), v3(feet));
        Some(taken.map_or(target, |i| inside(self.teleports[i])))
    }

    /// At the end of the floor with the finish near and no errand left: straight at it. A finish is often a pool or a
    /// drop below the last ledge, with no floor under it for the mesh to lead to.
    fn dive(&self, feet: Vector3) -> Option<Vector3> {
        let end = *self.path.last().filter(|_| self.errand.is_none())?;
        let goal = self.course.as_ref()?.goal;
        if flat(end, goal).length() > DIVE
            || flat(feet, end).length() > REACHED + 1.0
            || flat(feet, goal).length() < 0.5
        {
            return None;
        }
        Some(Vector3::new(goal.x, feet.y, goal.z))
    }

    /// Whether one more stride would carry the body into a volume that hurts now (one that was off when the mesh was
    /// baked, or hurts less than a kill, is not cut out of it). It is then cut out and the mesh baked again.
    fn kill_ahead(&mut self, k: &Keys, feet: Vector3, toward: Vector3) -> bool {
        let Some(course) = &mut self.course else {
            return false;
        };
        let Some(world) = &course.world else {
            return false;
        };
        if toward.length() < 0.01 {
            return false;
        }
        if self.hurt.is_none() {
            let Some(volumes) = held::<Object>(world, &k.volumes) else {
                return false;
            };
            let found = hurt_volumes(&volumes, k);
            let (at, size): (Vec<_>, Vec<_>) = found
                .iter()
                .map(|h| (v3(h.room.position), v3(h.room.size)))
                .unzip();
            self.walk.set_boxes(&at, &size);
            self.hurt = Some(found);
        }
        let hurt = self.hurt.as_deref().unwrap_or_default();
        let probe = feet + toward.normalized() * LOOK;
        let finish = course.finish.grow(1.0);
        let mut ground = None;
        for i in self.walk.hurt_at(v3(feet), v3(probe)) {
            let Some(Hurt { node, room }) = hurt.get(i as usize) else {
                continue;
            };
            if finish.intersects(*room)
                || room.grow(0.2).contains_point(feet)
                || !is_active(node, k)
            {
                continue;
            }
            let ground = *ground.get_or_insert_with(|| {
                let ray = self
                    .ray
                    .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
                ground_under(&course.root, ray, probe)
            });
            if ground > room.end().y + 0.05 {
                continue;
            }
            let wide = Vector3::new(0.6, 0.0, 0.6);
            let cut = Aabb::new(room.position - wide, room.size + wide * 2.0).to_variant();
            let avoid = course.nav.get(&k.avoid);
            if !avoid.call("has", std::slice::from_ref(&cut)).booleanize() {
                avoid.call("append", &[cut]);
                self.rebakes.push_back(self.clock + 1);
            }
            self.avoided += 1;
            return true;
        }
        false
    }
}

/// `GSBotLinks.at_gadget`: whether a body at `feet` is where the errand fires.
fn fires(errand: &Errand, feet: Vector3) -> bool {
    let chest = feet + Vector3::new(0.0, 0.9, 0.0);
    match errand.kind {
        Kind::Shoot => errand.room.grow(3.0).contains_point(chest),
        Kind::Use => errand.room.grow(1.6).contains_point(chest),
        Kind::Touch | Kind::Teleport => errand.room.grow(0.1).intersects(Aabb::new(
            feet - Vector3::new(0.35, 0.0, 0.35),
            Vector3::new(0.7, 1.8, 0.7),
        )),
    }
}

/// A row of `GSBotLinks.next_gadget` or `next_teleport`; an empty one is no errand.
fn errand_of(k: &Keys, row: &Variant) -> Option<Errand> {
    let row: AnyDictionary = row.try_to().ok()?;
    let index = number(&row.get(&k.index)?) as i64;
    let kind = row.get(&k.kind)?.stringify().to_string();
    Some(Errand {
        index,
        kind: match kind.as_str() {
            "use" => Kind::Use,
            "shoot" => Kind::Shoot,
            "teleport" => Kind::Teleport,
            _ => Kind::Touch,
        },
        at: cell(&row, &k.at),
        room: cell(&row, &k.box_),
    })
}

/// The map's volumes that hurt, and their bounds: neither changes, only whether they are active does.
fn hurt_volumes(volumes: &Obj, k: &Keys) -> Vec<Hurt> {
    read_array(volumes, &k.nodes)
        .iter_shared()
        .filter_map(|node| {
            let node: Obj = node.try_to().ok()?;
            let volume = held::<Object>(&node, &k.volume)?;
            if volume.get(&k.kind).stringify() != "hurt" {
                return None;
            }
            #[cfg(all(feature = "volumes", feature = "movers"))]
            let room = crate::map_geometry::bounds(&volume);
            #[cfg(not(all(feature = "volumes", feature = "movers")))]
            let room = volume.clone().call(&k.bounds, &[]).try_to().ok()?;
            Some(Hurt { node, room })
        })
        .collect()
}

/// `GSMapVolumeNode.active`.
fn is_active(node: &Obj, k: &Keys) -> bool {
    if !node.is_instance_valid() {
        return false;
    }
    match held::<Object>(node, &k.entity) {
        Some(entity) => read(&entity, &k.alive) && read(&entity, &k.enabled),
        None => held::<Object>(node, &k.volume).is_some_and(|v| !read::<bool>(&v, &k.disabled)),
    }
}

/// The height of the floor under `probe`, or minus infinity with none within six metres.
fn ground_under(
    root: &Gd<Node3D>,
    ray: &mut Gd<PhysicsRayQueryParameters3D>,
    probe: Vector3,
) -> f32 {
    ray.set_from(probe + Vector3::new(0.0, 0.4, 0.0));
    ray.set_to(probe - Vector3::new(0.0, 6.0, 0.0));
    ray.set_collision_mask(1);
    root.get_world_3d()
        .and_then(|w| w.get_direct_space_state())
        .and_then(|mut space| space.intersect_ray(&*ray).get("position"))
        .and_then(|at| at.try_to::<Vector3>().ok())
        .map_or(f32::NEG_INFINITY, |at| at.y)
}

/// The stand-ins of one course that is a map's own world.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWipeoutIoBot {
    k: Keys,
    mind: Mind,
}

#[godot_api]
impl GSSimWipeoutIoBot {
    /// A new course. [param map] is its `GSMapWorld`, or null on a level built by hand; [param root] the node it hangs
    /// under; [param rng] the stream a lost stand-in's next point is drawn from.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn setup(
        &mut self,
        nav: Gd<Object>,
        links: Gd<Object>,
        map: Option<Gd<Object>>,
        root: Gd<Node3D>,
        goal: Vector3,
        finish: Aabb,
        rng: Variant,
    ) {
        crate::calls::hit("GSSimWipeoutIoBot.setup");
        self.mind = Mind {
            path_tick: -REPATH,
            stale: true,
            course: Some(Course {
                io: map.as_ref().and_then(|m| held(m, &self.k.io)),
                world: map,
                nav,
                links,
                root,
                rng,
                goal,
                finish,
            }),
            ..Mind::default()
        };
    }

    /// Forgets the course and everything on it.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimWipeoutIoBot.clear");
        self.mind = Mind::default();
    }

    /// The scripted steps walked before the mesh takes over: `{"to": [x, y, z], "jump", "speed"}`, `{"use": entity}`,
    /// `{"wait": seconds}`.
    #[func]
    fn set_route(&mut self, steps: AnyArray) {
        crate::calls::hit("GSSimWipeoutIoBot.set_route");
        self.mind.route = steps
            .iter_shared()
            .filter_map(|v| v.try_to().ok())
            .map(|row| step_of(&row, &self.k))
            .collect();
        self.mind.route_at = 0;
        self.mind.route_since = 0;
    }

    /// Whether the mesh is there to walk.
    #[func]
    fn is_ready(&mut self) -> bool {
        crate::calls::hit("GSSimWipeoutIoBot.is_ready");
        self.mind.is_ready(&self.k)
    }

    /// Whether [param path] ends in the finish.
    #[func]
    fn reaches(&self, path: PackedVector3Array) -> bool {
        crate::calls::hit("GSSimWipeoutIoBot.reaches");
        let course = self.mind.course.as_ref();
        course.is_some_and(|c| c.reaches(path.as_slice()))
    }

    /// Steers every one of [param walkers] for [param tick] and applies its command. Answers what the map is asked for,
    /// in order: `["use", entity]`, `["shoot", entity]`, `["bake"]`.
    #[func]
    pub(super) fn run(&mut self, walkers: AnyArray, tick: i64) -> VarArray {
        crate::calls::hit("GSSimWipeoutIoBot.run");
        let mut asks = VarArray::new();
        self.begin(tick, &mut asks);
        for walker in walkers.iter_shared() {
            let Ok(walker) = walker.try_to::<Obj>() else {
                continue;
            };
            let Some(mut controller) = held::<Object>(&walker, &self.k.controller) else {
                continue;
            };
            let Some(mut command) = held::<Object>(&controller, &self.k.current_command) else {
                continue;
            };
            if let Some(state) = held::<Object>(&controller, &self.k.state) {
                let feet = read(&state, &self.k.position);
                let grounded = read::<i64>(&state, &self.k.mode) == GROUND;
                let id = read(&walker, &self.k.player_id);
                self.one(feet, grounded, id, &mut command, &mut asks);
            }
            crate::controller_turn::give(&controller, &command.to_variant());
        }
        self.mind.baking = false;
        asks
    }

    /// One stand-in that is no player, for the suites: sets [param command] and answers as [method run] does.
    #[func]
    fn steer(
        &mut self,
        feet: Vector3,
        grounded: bool,
        tick: i64,
        id: StringName,
        mut command: Gd<Object>,
    ) -> VarArray {
        crate::calls::hit("GSSimWipeoutIoBot.steer");
        let mut asks = VarArray::new();
        self.begin(tick, &mut asks);
        self.one(feet, grounded, id, &mut command, &mut asks);
        self.mind.baking = false;
        asks
    }

    /// What it is after and has done: `errand`, `done`, `avoided`, `route`, `route_skipped`, `route_size`.
    #[func]
    fn report(&self) -> VarDictionary {
        crate::calls::hit("GSSimWipeoutIoBot.report");
        let mind = &self.mind;
        vdict! {
            "errand" => mind.errand.map_or(-1, |e| e.index),
            "done" => &mind.done.keys_array(),
            "avoided" => mind.avoided,
            "route" => mind.route_done,
            "route_skipped" => mind.route_skipped,
            "route_size" => mind.route.len() as i64,
        }
    }
}

impl GSSimWipeoutIoBot {
    /// Starts a tick: a bake that is due is asked for, and nobody is steered until its mesh has landed.
    fn begin(&mut self, tick: i64, asks: &mut VarArray) {
        let mind = &mut self.mind;
        mind.clock = tick;
        mind.baking = false;
        if mind.rebakes.front().is_some_and(|due| tick >= *due) && mind.is_ready(&self.k) {
            mind.rebakes.pop_front();
            mind.joined = false;
            mind.baking = true;
            asks.push(&varray!["bake"].to_variant());
        }
    }

    fn one(
        &mut self,
        feet: Vector3,
        grounded: bool,
        id: StringName,
        command: &mut Obj,
        asks: &mut VarArray,
    ) {
        let k = &self.k;
        if !self.mind.is_ready(k) {
            return;
        }
        let press = self.mind.steer(k, feet, grounded, id, asks);
        if let Some(yaw) = press.yaw {
            write(command, &k.yaw, yaw);
        }
        if let Some(way) = press.way {
            write(command, &k.way, way);
        }
        if press.jump {
            let buttons: i64 = read(command, &k.buttons);
            write(command, &k.buttons, buttons | JUMP);
        }
    }
}
