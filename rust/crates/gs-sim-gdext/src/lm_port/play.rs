//! `GSSimLookAtMePlay`: Look At Me's per-player tick round the walk: who moves, who rides a lift, every lift car's pose,
//! and for whom an event, a warp or the way out is due. What then happens to a player is the game's own script.

use godot::classes::{Node, Node3D};
use godot::prelude::*;

use crate::any_dict::{element, read as plain};
use crate::names::{alive, held, names, read, write};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary};

pub(super) type Obj = Gd<Object>;

const WARP_REACH: f64 = 0.75;
/// A slab's thickness, twice: what a storey is taller than its rooms by where the document does not say.
const SLABS: f64 = 0.5;
/// Metres off the car's top a rider's feet may be.
const ON_CAR: f64 = 0.08;
/// How far an open gate sinks.
const GATE_SUNK: f64 = 50.0;

pub(super) static LEVEL: Stock = Stock::new(
    "lm_level.gd",
    &[
        "lift_pose",
        "lift_top",
        "lift_gate_open",
        "lift_carry",
        "room_at",
        "is_out",
        "warp_at",
        "storey",
        "in_world",
    ],
);
/// [`LEVEL`]'s hooks that pose a car, that carry a rider, and that say where somebody is.
pub(super) const POSES: u32 = 0b111;
pub(super) const CARRIES: u32 = 0b1111;
const PLACES: u32 = 0b1_1111_0000;

pub(super) static PLAYER: Stock = Stock::new(
    "lm_player.gd",
    &[
        "before_tick",
        "carry_lift",
        "simulate",
        "step_controller",
        "eye_position",
        "look_direction",
        "is_crouching",
        "set_open_doors",
    ],
);

/// [`PLAYER`]'s hooks on a move.
const MOVES: u32 = 0b1111;
/// [`PLAYER`]'s hooks that say where its eye is and which way it looks.
pub(super) const LOOKS: u32 = 0b111_0000;
/// [`PLAYER`]'s `set_open_doors`.
pub(super) const PASSES: u32 = 0b1000_0000;

pub(super) static GAME: Stock = Stock::new(
    "lm_game.gd",
    &[
        "fire_events",
        "_done",
        "_given",
        "_check_warps",
        "_check_exit",
        "level_of",
    ],
);

names!(Keys {
    caught_left,
    sampler,
    lift_level,
    controller,
    state,
    position,
    level,
    events,
    fired,
    slams_waiting,
    holds,
    taken,
    used,
    opened,
    stations,
    doors,
    rooms,
    lifts,
    doc,
    rest,
    travel,
    phase,
    lift_pose,
});

/// One `GSFpsLiftCycle`, read off its script object.
struct Cycle {
    rest: f64,
    travel: f64,
    phase: f64,
}

impl Cycle {
    fn of(lift: &VarDictionary, k: &Keys) -> Option<Self> {
        let cycle = object(&lift.get("cycle")?)?;
        Some(Self {
            rest: read(&cycle, &k.rest),
            travel: read(&cycle, &k.travel),
            phase: read(&cycle, &k.phase),
        })
    }

    /// 0 at the bottom stop, 1 at the top.
    fn fraction(&self, seconds: f64) -> f64 {
        let mut t = (seconds + self.phase).rem_euclid(2.0 * (self.rest + self.travel));
        if t < self.rest {
            return 0.0;
        }
        t -= self.rest;
        if t < self.travel {
            return ease(t / self.travel);
        }
        t -= self.travel;
        if t < self.rest {
            return 1.0;
        }
        1.0 - ease((t - self.rest) / self.travel)
    }
}

fn ease(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

pub(super) fn object(v: &Variant) -> Option<Obj> {
    v.try_to::<Option<Obj>>().ok().flatten()
}

pub(super) fn list(of: &Obj, name: &StringName) -> AnyArray {
    read::<Variant>(of, name)
        .try_to()
        .unwrap_or_else(|_| VarArray::new().upcast_any_array())
}

/// A number of a document, which JSON may have read as either kind.
pub(super) fn number(d: &VarDictionary, key: &str) -> Option<f64> {
    let v = d.get(key)?;
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|n| n as f64))
}

pub(super) fn vector(d: &VarDictionary, key: &str) -> Vector3 {
    d.get(key).and_then(|v| v.try_to().ok()).unwrap_or_default()
}

pub(super) fn table(of: &Obj, name: &StringName) -> VarDictionary {
    element(&read::<Variant>(of, name))
}

pub(super) fn text(d: &VarDictionary, key: &str) -> Option<String> {
    d.get(key).map(|v| v.stringify().to_string())
}

fn flat(x: f32, z: f32) -> f64 {
    f64::from(Vector2::new(x, z).length())
}

fn lists(list: &AnyArray, what: &str) -> bool {
    list.iter_shared().any(|v| v.stringify() == what)
}

/// The room of [param level] that holds [param local]; empty in none.
fn room_at(level: &Obj, local: Vector3, k: &Keys) -> String {
    let doc = table(level, &k.doc);
    let world = doc.contains_key("world");
    let high =
        number(&doc, "storey").unwrap_or_else(|| number(&doc, "height").unwrap_or(3.2) + SLABS);
    let y = f64::from(local.y);
    for (id, room) in table(level, &k.rooms).iter_shared() {
        let room = element(&room);
        let Some(rect) = room.get("rect").and_then(|v| v.try_to::<Rect2>().ok()) else {
            continue;
        };
        if !rect
            .grow(0.05)
            .contains_point(Vector2::new(local.x, local.z))
        {
            continue;
        }
        let inside = if world {
            let own = room.get("doc").map(|v| element(&v)).unwrap_or_default();
            let foot = number(&own, "y").unwrap_or(0.0);
            y >= foot - 1.0 && y < number(&own, "y2").unwrap_or(foot) + 2.0
        } else {
            let base = number(&room, "floor").unwrap_or(0.0) * high;
            y >= base - 0.9 && y < base + number(&room, "floors").unwrap_or(1.0) * high - 0.9
        };
        if inside {
            return id.stringify().to_string();
        }
    }
    String::new()
}

/// Where one player stands on their level, looked up once.
pub(super) struct Here<'a> {
    pub(super) player: &'a Obj,
    pub(super) level: &'a Obj,
    pub(super) local: Vector3,
    pub(super) opened: VarDictionary,
    pub(super) doors: VarDictionary,
    pub(super) k: &'a Keys,
}

impl Here<'_> {
    fn door(&self, id: &Variant) -> Option<VarDictionary> {
        let door = element(&self.doors.get(id)?);
        (!door.is_empty()).then_some(door)
    }

    /// Whether an event's condition holds.
    pub(super) fn done(&self, when: &VarDictionary, room: &str) -> bool {
        if when.is_empty() {
            return false;
        }
        if let Some(item) = text(when, "holds") {
            let has = lists(&list(self.player, &self.k.holds), &item)
                || table(self.player, &self.k.taken).contains_key(item.as_str())
                || self.given(&item);
            if !has {
                return false;
            }
        }
        if text(when, "opened").is_some_and(|id| !self.opened.contains_key(id.as_str())) {
            return false;
        }
        if text(when, "used")
            .is_some_and(|id| !table(self.player, &self.k.used).contains_key(id.as_str()))
        {
            return false;
        }
        text(when, "entered").is_none_or(|id| id == room)
    }

    /// Whether a station they used gives [param item].
    fn given(&self, item: &str) -> bool {
        let stations = table(self.level, &self.k.stations);
        table(self.player, &self.k.used).keys_shared().any(|id| {
            let station = stations.get(&id).map(|v| element(&v)).unwrap_or_default();
            let doc = station.get("doc").map(|v| element(&v)).unwrap_or_default();
            text(&doc, "gives").unwrap_or_default() == item
        })
    }

    /// Whether an event comes true now, or a door waiting to slam is clear of them.
    fn event(&self, slam_clear: f64) -> bool {
        let events = table(self.level, &self.k.events);
        if events.is_empty() || read::<f64>(self.player, &self.k.caught_left) > 0.0 {
            return false;
        }
        let fired = table(self.player, &self.k.fired);
        let waiting = list(self.player, &self.k.slams_waiting);
        let mut room: Option<String> = None;
        for (id, event) in events.iter_shared() {
            if fired.contains_key(&id) || lists(&waiting, &id.stringify().to_string()) {
                continue;
            }
            let when = element(&event)
                .get("when")
                .map(|v| element(&v))
                .unwrap_or_default();
            let room = room.get_or_insert_with(|| room_at(self.level, self.local, self.k));
            if self.done(&when, room) {
                return true;
            }
        }
        waiting.iter_shared().any(|id| {
            let event = events.get(&id).map(|v| element(&v)).unwrap_or_default();
            let Some(door) = event.get("door").and_then(|id| self.door(&id)) else {
                return true;
            };
            let centre = vector(&door, "centre");
            let off = self.local - centre;
            flat(off.x, off.z) >= slam_clear || f64::from(off.y).abs() >= 2.0
        })
    }

    /// Whether they stand in an end of a teleport door they opened.
    fn warps(&self) -> bool {
        warp(&self.doors, &self.opened, self.local).is_some()
    }

    /// Whether they are through the exit doorway and out of the house.
    fn out(&self) -> bool {
        self.opened.contains_key("exit") && outside(self.level, &self.doors, self.local, self.k)
    }
}

/// Where a teleport door of `opened` takes somebody at `local`: the middle and the normal of its other end.
fn warp(
    doors: &VarDictionary,
    opened: &VarDictionary,
    local: Vector3,
) -> Option<(Vector3, Vector3)> {
    opened.keys_shared().find_map(|id| {
        let door = element(&doors.get(&id)?);
        if !door.contains_key("far") {
            return None;
        }
        let near = (vector(&door, "centre"), vector(&door, "normal"));
        let far = (vector(&door, "far"), vector(&door, "far_normal"));
        [(near, far), (far, near)]
            .into_iter()
            .find(|((centre, normal), _)| {
                let off = local - *centre;
                let into = off.dot(*normal);
                let across = off - *normal * into;
                f64::from(into) > -WARP_REACH
                    && f64::from(into) < 0.5
                    && flat(across.x, across.z) < 0.6
                    && f64::from(off.y).abs() < 1.5
            })
            .map(|(_, to)| to)
    })
}

/// Whether `local` is through the exit doorway and out of the house. A converted map's rooms do not fill it, so there it
/// is out of the way out; under the ground is never out, even in a wall between cellar rooms.
fn outside(level: &Obj, doors: &VarDictionary, local: Vector3, k: &Keys) -> bool {
    let exit = doors.get("exit").map(|v| element(&v)).unwrap_or_default();
    if exit.is_empty() {
        return false;
    }
    let centre = vector(&exit, "centre");
    let off = local - centre;
    if f64::from(off.dot(vector(&exit, "normal"))) <= 0.6 {
        return false;
    }
    let clear = if table(level, &k.doc).contains_key("world") {
        flat(off.x, off.z) <= 3.0
    } else {
        f64::from(local.y) > f64::from(centre.y) - 0.9
    };
    clear && room_at(level, local, k).is_empty()
}

/// How far a rider at `local` goes with the car under them between two instants; 0 off every car.
fn ride(level: &Obj, local: Vector3, from: f64, to: f64, k: &Keys) -> f64 {
    for (_, lift) in table(level, &k.lifts).iter_shared() {
        let lift = element(&lift);
        let under = lift
            .get("rect")
            .and_then(|v| v.try_to::<Rect2>().ok())
            .is_some_and(|rect| rect.contains_point(Vector2::new(local.x, local.z)));
        if !under {
            continue;
        }
        let Some(cycle) = Cycle::of(&lift, k) else {
            return 0.0;
        };
        let rise = number(&lift, "rise").unwrap_or(0.0);
        let before = cycle.fraction(from);
        let top = number(&lift, "bottom").unwrap_or(0.0) + before * rise;
        return if (f64::from(local.y) - top).abs() <= ON_CAR {
            (cycle.fraction(to) - before) * rise
        } else {
            0.0
        };
    }
    0.0
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLookAtMePlay {
    /// One byte a player in the roster's order: whether the walk moves them this tick.
    #[var]
    pub(super) on: PackedByteArray,
    /// Who is in play this tick; a caught player waiting to be put back is not.
    #[var]
    pub(super) playing: VarArray,
    /// Whose wait after a catch ended this tick.
    #[var]
    pub(super) back: VarArray,
    /// Whose own script is to be asked before the walk, and their places in `on`.
    #[var]
    pub(super) asked: VarArray,
    #[var]
    pub(super) asked_at: PackedInt32Array,
    k: Keys,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimLookAtMePlay {
    /// The tick up to the walk: everybody's wait after a catch counts down (not while `held`), and with `walk` each
    /// player who moves is put into `on` and carried by the lift under them. A player with this machine's own keys, or
    /// whose script overrides the step before the walk, goes into `asked` instead.
    #[func]
    pub(super) fn begin(
        &mut self,
        players: AnyDictionary,
        held_still: bool,
        walk: bool,
        delta: f64,
        tick: i64,
        tick_rate: i64,
    ) {
        crate::calls::hit("GSSimLookAtMePlay.begin");
        let k = &self.k;
        let rate = tick_rate.max(1) as f64;
        let (from, to) = ((tick - 1) as f64 / rate, tick as f64 / rate);
        let mut on = Vec::new();
        let mut playing = VarArray::new();
        let mut back = VarArray::new();
        let mut asked = VarArray::new();
        let mut asked_at = Vec::new();
        for (_, value) in players.iter_shared() {
            let Some(mut player) = object(&value) else {
                on.push(0);
                continue;
            };
            let caught: f64 = read(&player, &k.caught_left);
            if !held_still && caught > 0.0 {
                write(&mut player, &k.caught_left, caught - delta);
                if caught - delta <= 0.0 {
                    back.push(&value);
                }
                on.push(0);
                continue;
            }
            playing.push(&value);
            if !walk {
                on.push(0);
                continue;
            }
            let lift: Option<Gd<Node3D>> = held(&player, &k.lift_level);
            let own_car = lift.as_ref().is_some_and(|l| LEVEL.own(l) & CARRIES != 0);
            if own_car
                || PLAYER.own(&player) & MOVES != 0
                || held::<Object>(&player, &k.sampler).is_some()
            {
                asked_at.push(on.len() as i32);
                asked.push(&value);
                on.push(0);
                continue;
            }
            // A body the load gate froze does not move.
            if player
                .clone()
                .try_cast::<Node>()
                .is_ok_and(|node| node.is_inside_tree() && !node.can_process())
            {
                on.push(0);
                continue;
            }
            if let Some(level) = lift {
                carry(&player, &level, from, to, k);
            }
            on.push(1);
        }
        self.on = PackedByteArray::from(on);
        self.asked_at = PackedInt32Array::from(asked_at);
        self.playing = playing;
        self.back = back;
        self.asked = asked;
    }

    /// Every level's lift cars and head gates where they are at `seconds` on the shared clock.
    #[func]
    pub(super) fn pose(&self, levels: AnyDictionary, seconds: f64) {
        crate::calls::hit("GSSimLookAtMePlay.pose");
        for (_, value) in levels.iter_shared() {
            let Some(mut level) = object(&value) else {
                continue;
            };
            pose_level(&mut level, seconds, &self.k);
        }
    }

    /// Who of `playing` has an event, a warp or the way out coming to them now. `game`: whose overrides of those steps
    /// make everybody due, as does a level script's own say about where somebody is.
    #[func]
    pub(super) fn due(
        &self,
        game: Option<Obj>,
        playing: AnyArray,
        levels: AnyDictionary,
        slam_clear: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimLookAtMePlay.due");
        let k = &self.k;
        let all = game.is_some_and(|game| GAME.own(&game) != 0);
        let levels = plain(levels);
        let mut out = VarArray::new();
        for value in playing.iter_shared() {
            let Some(player) = object(&value) else {
                continue;
            };
            if all {
                out.push(&value);
                continue;
            }
            let Some(level) = levels
                .get(read::<i64>(&player, &k.level))
                .and_then(|v| object(&v))
            else {
                continue;
            };
            let (Ok(body), Ok(house)) = (
                player.clone().try_cast::<Node3D>(),
                level.clone().try_cast::<Node3D>(),
            ) else {
                continue;
            };
            let here = Here {
                player: &player,
                level: &level,
                local: body.get_global_position() - house.get_position(),
                opened: table(&player, &k.opened),
                doors: table(&level, &k.doors),
                k,
            };
            if LEVEL.own(&level) & PLACES != 0
                || here.event(slam_clear)
                || here.warps()
                || here.out()
            {
                out.push(&value);
            }
        }
        out
    }

    /// `LmLevel.room_at`: the room that holds `local`, or "".
    #[func]
    fn room_at(&self, level: Obj, local: Vector3) -> GString {
        GString::from(room_at(&level, local, &self.k).as_str())
    }

    /// `LmLevel.is_out`: whether `local` is through the exit doorway and out of the house.
    #[func]
    fn is_out(&self, level: Obj, local: Vector3) -> bool {
        outside(&level, &table(&level, &self.k.doors), local, &self.k)
    }

    /// `LmLevel.warp_at`: where somebody at `local` who opened `opened` is taken, stepped out of the door's other end
    /// ({"at", "yaw"} local), or {}.
    #[func]
    fn warp_at(&self, level: Obj, local: Vector3, opened: AnyDictionary) -> VarDictionary {
        warp(&table(&level, &self.k.doors), &plain(opened), local).map_or_else(
            VarDictionary::new,
            |(to, normal)| {
                let at = to - normal * (WARP_REACH + 0.6) as f32 + Vector3::new(0.0, 0.05, 0.0);
                let yaw = f64::from(normal.x).atan2(f64::from(normal.z)).to_degrees();
                vdict! { "at" => at, "yaw" => yaw }
            },
        )
    }

    /// `LmLevel.lift_pose`: every car and head gate of `level` where they are at `seconds`.
    #[func]
    fn stand(&self, level: Obj, seconds: f64) {
        stand_all(&table(&level, &self.k.lifts), seconds, &self.k);
    }

    /// `LmLevel.lift_top`: the height of a car's top, local to its level.
    #[func]
    fn lift_top(&self, level: Obj, room: GString, seconds: f64) -> f64 {
        let lift = self.lift(&level, &room);
        Cycle::of(&lift, &self.k).map_or(0.0, |cycle| {
            number(&lift, "bottom").unwrap_or(0.0)
                + cycle.fraction(seconds) * number(&lift, "rise").unwrap_or(0.0)
        })
    }

    /// `LmLevel.lift_gate_open`: whether a head landing is open, only while the car stands at the top.
    #[func]
    fn lift_gate_open(&self, level: Obj, room: GString, seconds: f64) -> bool {
        Cycle::of(&self.lift(&level, &room), &self.k)
            .is_some_and(|cycle| cycle.fraction(seconds) >= 1.0)
    }

    /// `LmLevel.lift_carry`: how far somebody at `local` goes with the car under them between two instants.
    #[func]
    fn lift_carry(&self, level: Obj, local: Vector3, from: f64, to: f64) -> f64 {
        ride(&level, local, from, to, &self.k)
    }

    fn lift(&self, level: &Obj, room: &GString) -> VarDictionary {
        table(level, &self.k.lifts)
            .get(&room.to_variant())
            .map(|v| element(&v))
            .unwrap_or_default()
    }
}

/// Moves [param player] with the car of [param level] they stand on.
pub(super) fn carry(player: &Obj, level: &Gd<Node3D>, from: f64, to: f64, k: &Keys) {
    let Some(mut state) =
        alive::<Object>(player, &k.controller).and_then(|c| alive::<Object>(&c, &k.state))
    else {
        return;
    };
    let mut at: Vector3 = crate::fps_state::read(&state, "position");
    let house = level.clone().upcast::<Object>();
    let dy = ride(&house, at - level.get_position(), from, to, k);
    if dy != 0.0 {
        at.y = (f64::from(at.y) + dy) as f32;
        write(&mut state, &k.position, at);
    }
}

/// Every lift car and head gate of `level` where they are at `seconds`; a level script's own way of posing them is asked.
pub(super) fn pose_level(level: &mut Obj, seconds: f64, k: &Keys) {
    let lifts = table(level, &k.lifts);
    if lifts.is_empty() {
        return;
    }
    if LEVEL.own(level) & POSES != 0 {
        level.call(&k.lift_pose, &[seconds.to_variant()]);
        return;
    }
    stand_all(&lifts, seconds, k);
}

/// Every car and head gate of `lifts` where they are at `seconds`.
fn stand_all(lifts: &VarDictionary, seconds: f64, k: &Keys) {
    for (_, lift) in lifts.iter_shared() {
        let lift = element(&lift);
        let Some(cycle) = Cycle::of(&lift, k) else {
            continue;
        };
        let at = cycle.fraction(seconds);
        let get = |key: &str| number(&lift, key).unwrap_or(0.0);
        stand(
            &lift,
            "body",
            get("bottom") + at * get("rise") - get("size_y") * 0.5,
        );
        // Shut unless the car is at the head.
        stand(
            &lift,
            "gate",
            get("gate_y") - if at >= 1.0 { GATE_SUNK } else { 0.0 },
        );
    }
}

fn stand(lift: &VarDictionary, key: &str, y: f64) {
    if let Some(mut node) = lift
        .get(key)
        .and_then(|v| v.try_to::<Option<Gd<Node3D>>>().ok().flatten())
    {
        let mut at = node.get_position();
        at.y = y as f32;
        node.set_position(at);
    }
}
