//! `GSSimWitchDraw`: mg-look-at-me's houses as a frame draws them for the player at this screen: the witches, the doors
//! they have opened or a witch holds, the lamps, the scripted events, and what their fear does to the fog and the
//! flashlight.
//!
//! The client keeps every value (`_witch_views`, `_dying`, `_dread_level`...), makes a witch (`_make_witch`), sets a
//! glimpse up (`_glimpse_at`) and answers the audio's cues; one call a frame does the rest.

use std::rc::Rc;

use godot::builtin::AnyArray;
use godot::classes::light_3d::Param;
use godot::classes::{
    Engine, Environment, Light3D, Node3D, PhysicsDirectSpaceState3D, RandomNumberGenerator,
    VisualInstance3D,
};
use godot::prelude::*;
use gs_sim_witches::{self as rules, Config, MODE_CHASE, MODE_LISTEN, MODE_TURN, Pose};

use super::scares::{flat, lerp, move_toward, number, place};
use super::watch_all::{gaze_at, part};
use super::{GSSimWitches, Witches, audio as hum, config_of, figure, gv};
use crate::any_dict::element;
use crate::names::{held, names, read, write};

/// Metres a witch walks to a step (`WITCH_STRIDE`).
const WITCH_STRIDE: f64 = 1.35;
/// Radians an open door stands at, and a second (`DOOR_OPEN`, `DOOR_SWING`).
const DOOR_OPEN: f64 = 1.75;
const DOOR_SWING: f64 = 2.5;
/// A doorway without a width of its own (`LmLevel.DOOR_WIDTH`).
const DOOR_WIDTH: f64 = 1.5;
/// When a dying lamp is lit, seconds from its event.
const DYING: [(f64, f64); 5] = [
    (0.0, 0.18),
    (0.26, 0.34),
    (0.45, 0.72),
    (0.8, 0.86),
    (0.98, 1.25),
];
const DYING_SECONDS: f64 = 1.25;
/// Nearer than this a glimpse is gone.
const GLIMPSE_NEAR: f64 = 6.0;
const FOG_CALM: f64 = 0.05;
const FOG_AFRAID: f64 = 0.085;
/// Where a witch's voice hangs over her feet.
const HEAD: Vector3 = Vector3::new(0.0, 1.9, 0.0);

names!(Keys {
    audio,
    caught_left,
    dread_level = "_dread_level",
    dying = "_dying",
    doc,
    door,
    doors,
    energy_scale,
    env = "_env",
    events,
    events_level = "_events_level",
    events_shown = "_events_shown",
    fired,
    fl,
    flicker_left = "_flicker_left",
    flicker_rng = "_flicker_rng",
    gaze,
    glimpse = "_glimpse",
    glimpse_at = "_glimpse_at",
    glimpse_left = "_glimpse_left",
    lamp_flicker,
    lamp_time = "_lamp_time",
    lamps,
    level,
    levels,
    lights_out,
    listen_cue,
    meter,
    new_witch = "_make_witch",
    opened,
    position,
    room_centre,
    rooms,
    scare = "_scare",
    scare_left = "_scare_left",
    slam,
    stinger,
    stride,
    tick,
    tick_rate,
    was_seen = "_was_seen",
    witch_listening = "_witch_listening",
    witch_step,
    witch_views = "_witch_views",
    meta_at = "at",
    meta_facing = "facing",
    meta_rest = "rest",
    meta_swing = "swing",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn meta<T: FromGodot>(of: &Gd<impl Inherits<Object>>, name: &StringName) -> Option<T> {
    let of = of.upcast_ref();
    if of.has_meta(name) {
        of.get_meta(name).try_to_relaxed().ok()
    } else {
        None
    }
}

fn node(v: Option<Variant>) -> Option<Gd<Node3D>> {
    v?.try_to::<Option<Gd<Node3D>>>().ok().flatten()
}

fn truth(v: Option<Variant>) -> bool {
    v.is_some_and(|v| v.booleanize())
}

/// The class's `is_equal_approx(float, float)`.
fn near(a: f64, b: f64) -> bool {
    if a == b {
        return true;
    }
    (a - b).abs() < (1e-5 * a.abs()).max(1e-5)
}

// --- the lamps -------------------------------------------------------------------------------------------------------

/// `GSLampFlicker`'s hash of a lamp and a slot of time, 0 to 1.
fn hash01(a: i64, b: i64) -> f64 {
    let mut h = (a.wrapping_mul(73_856_093) ^ b.wrapping_mul(19_349_663)) & 0x7FFF_FFFF;
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177) & 0x7FFF_FFFF;
    h ^= h >> 16;
    #[allow(clippy::cast_precision_loss)] // 20 bits
    let part = (h & 0xF_FFFF) as f64;
    part / 1_048_576.0
}

/// `GSLampFlicker.scale`: how bright a failing lamp is at `time`.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)] // small whole numbers
fn flicker_scale(seed: i64, time: f64, amount: f64, allow: bool) -> f64 {
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 {
        return 1.0;
    }
    let phase = seed.wrapping_mul(7919).rem_euclid(1000) as f64 * 0.013;
    let rate = 1.7 + seed.wrapping_mul(31).rem_euclid(17) as f64 * 0.19;
    let hum =
        0.5 + 0.25 * (time * rate + phase).sin() + 0.25 * (time * rate * 2.37 + phase * 1.9).sin();
    if !allow {
        return (1.0 - amount * 0.12 * (1.0 - hum)).clamp(0.0, 1.0);
    }
    let mut lit = 1.0 - amount * 0.35 * (1.0 - hum);
    let slot = (time / 0.37).floor();
    if hash01(seed, slot as i64) < 0.35 * amount {
        let dip = ((time / 0.37 - slot) * std::f64::consts::PI).sin();
        lit = lerp(lit, 0.08, (dip * 2.0).clamp(0.0, 1.0));
    }
    lit.clamp(0.0, 1.0)
}

fn shine(lamp: &VarDictionary, energy: f64) {
    if let Some(mut light) = lamp
        .get("light")
        .and_then(|v| v.try_to::<Option<Gd<Light3D>>>().ok().flatten())
    {
        #[allow(clippy::cast_possible_truncation)] // the engine's own number
        light.set_param(Param::ENERGY, energy as f32);
    }
}

fn lamps_of(lamps: &VarDictionary, room: &Variant) -> VarArray {
    lamps
        .get(room)
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default()
}

/// A room's lamps at `fraction` of their light.
fn light_room(lamps: &VarDictionary, room: &Variant, fraction: f64) {
    for lamp in lamps_of(lamps, room).iter_shared() {
        let mut lamp = element(&lamp);
        lamp.set("fraction", fraction);
        shine(&lamp, number(&lamp, "energy") * fraction);
        if let Some(mut bulb) = node(lamp.get("bulb")) {
            bulb.set_visible(fraction > 0.25);
        }
    }
}

/// The failing rooms' lamps at `time`; a dark lamp stays dark.
fn flicker_rooms(level: &Gd<Object>, time: f64, allow: bool, k: &Keys) {
    let lamps: VarDictionary = read(level, &k.lamps);
    let failing: VarDictionary = read(level, &k.lamp_flicker);
    for (room, amount) in failing.iter_shared() {
        let amount = amount.try_to_relaxed::<f64>().unwrap_or_default();
        for lamp in lamps_of(&lamps, &room).iter_shared() {
            let lamp = element(&lamp);
            let lit = number(&lamp, "fraction");
            if lit > 0.0 {
                let seed: i64 = part(&lamp, "seed");
                shine(
                    &lamp,
                    number(&lamp, "energy") * lit * flicker_scale(seed, time, amount, allow),
                );
            }
        }
    }
}

// --- the frame -------------------------------------------------------------------------------------------------------

/// What one frame asks of the screen's player and their house.
struct Frame<'a> {
    k: &'a Keys,
    client: Gd<Object>,
    game: Gd<Object>,
    player: Gd<Object>,
    audio: Option<Gd<Object>>,
    /// The player's level number.
    n: i64,
    delta: f64,
    seconds: f64,
}

/// The house the player is in, with the witches registered for it.
struct House {
    node: Gd<Object>,
    at: Vector3,
    witches: Option<Rc<Witches>>,
}

impl Frame<'_> {
    fn cue(&mut self, name: &StringName, args: &[Variant]) {
        if let Some(audio) = &mut self.audio {
            audio.call(name, args);
        }
    }

    /// Every witch of the house posed between ticks, and whether one sees the player now.
    fn witches(&mut self, house: &House, cfg: &Config, rates: &[f64], drawn: f64) -> bool {
        let k = self.k;
        let Some(here) = &house.witches else {
            return false;
        };
        let gaze: VarDictionary = read(&self.player, &k.gaze);
        let mut views: VarDictionary = read(&self.client, &k.witch_views);
        let mut listening: VarDictionary = read(&self.client, &k.witch_listening);
        let mut seen = false;
        for (i, l) in here.loops.iter().enumerate() {
            let key = format!("{}|{i}", self.n).to_variant();
            let view = match node(views.get(&key)) {
                Some(view) => Some(view),
                None => {
                    let made = self.client.call(
                        &k.new_witch,
                        &[house.node.to_variant(), (i as i64).to_variant()],
                    );
                    views.set(&key, &made);
                    node(Some(made))
                }
            };
            let Some(mut view) = view else { continue };
            let look = gaze_at(&gaze, i);
            let pose = rules::pose_of(cfg, l, i, drawn, look.as_ref());
            let mode = look.as_ref().map(|g| g.mode);
            let listens = mode == Some(MODE_LISTEN);
            let mut walking = l.speed * cfg.speed_scale;
            if mode == Some(MODE_CHASE) {
                walking *= cfg.chase_speed;
            } else if listens || mode == Some(MODE_TURN) {
                walking = 0.0;
            }

            figure::listen(&mut view, listens, self.delta);
            if listens && !truth(listening.get(&key)) {
                self.cue(
                    &k.listen_cue,
                    &[(view.get_global_position() + HEAD).to_variant()],
                );
            }
            listening.set(&key, listens);
            figure::place(
                &mut view,
                house.at + gv(pose.at),
                pose.facing,
                pose.head,
                self.delta,
                walking,
            );
            let sees = rates.get(i).is_some_and(|r| *r > 0.0);
            figure::see(&mut view, sees, self.delta);
            seen |= sees;

            let stride: f64 = read(&view, &k.stride);
            if stride >= WITCH_STRIDE {
                write(&mut view, &k.stride, stride % WITCH_STRIDE);
                self.cue(&k.witch_step, &[view.get_global_position().to_variant()]);
            }
        }
        seen
    }

    /// The witches of the other houses hidden, and the hum of each one drawn hung at her head; one who listens is
    /// silent, and the drones of a house left behind stop.
    fn hums(&self) {
        let k = self.k;
        let views: VarDictionary = read(&self.client, &k.witch_views);
        let listening: VarDictionary = read(&self.client, &k.witch_listening);
        let mut heard = VarDictionary::new();
        for (key, view) in views.iter_shared() {
            let Some(mut view) = node(Some(view)) else {
                continue;
            };
            let n = key
                .to_string()
                .split('|')
                .next()
                .and_then(|n| n.parse::<i64>().ok());
            let here = n == Some(self.n);
            view.set_visible(here);
            if let Some(audio) = &self.audio
                && here
                && !truth(listening.get(&key))
            {
                hum::drone(audio, &key, view.get_global_position() + HEAD);
                heard.set(&key, true);
            }
        }
        if let Some(audio) = &self.audio {
            hum::keep(audio, &heard);
        }
    }

    /// Every door swung towards where it stands: open for a player who opened it, and as far as a witch in its doorway
    /// holds it.
    fn doors(&mut self, house: &House, cfg: &Config, slots: &AnyArray) {
        let k = self.k;
        let mut held_open: Vec<(Variant, f64)> = Vec::new();
        for (i, l) in house
            .witches
            .iter()
            .flat_map(|w| w.loops.iter().enumerate())
        {
            let pose = rules::pose_of(cfg, l, i, self.seconds, None);
            let Some(id) = usize::try_from(pose.door)
                .ok()
                .and_then(|slot| slots.get(slot))
            else {
                continue;
            };
            match held_open.iter_mut().find(|(known, _)| *known == id) {
                Some((_, open)) => *open = open.max(pose.open),
                None => held_open.push((id, pose.open)),
            }
        }
        let opened: VarDictionary = read(&self.player, &k.opened);
        let doors: VarDictionary = read(&house.node, &k.doors);
        for (id, door) in doors.iter_shared() {
            let door = element(&door);
            let Some(mut body) = node(door.get("body")) else {
                continue;
            };
            let mine = opened.contains_key(&id);
            let want = if mine {
                DOOR_OPEN
            } else {
                DOOR_OPEN
                    * held_open
                        .iter()
                        .find(|(known, _)| *known == id)
                        .map_or(0.0, |(_, open)| *open)
            };
            let mut now: f64 = meta(&body, &k.meta_swing).unwrap_or(0.0);
            if want > 0.0 && !mine && now <= 0.0 {
                let at = house.at + place(&door, "centre").unwrap_or_default();
                self.cue(&k.door, &[at.to_variant()]);
            }
            if near(now, want) {
                continue;
            }
            now = if self.delta > 0.0 {
                move_toward(now, want, self.delta * DOOR_SWING)
            } else {
                want
            };
            body.set_meta(&k.meta_swing, &now.to_variant());
            swing(&body, &door, now, k);
        }
    }

    /// The scripted events the player has set off, each shown once, and the lamps.
    fn events(&mut self, house: &House, flashes: bool) {
        let k = self.k;
        let fired: VarDictionary = read(&self.player, &k.fired);
        let mut shown: VarDictionary = read(&self.client, &k.events_shown);
        let mut dying: VarDictionary = read(&self.client, &k.dying);
        let lamps: VarDictionary = read(&house.node, &k.lamps);
        let before: i64 = read(&self.client, &k.events_level);
        if before != self.n || fired.len() < shown.len() {
            relight(&lamps);
            if before != self.n && before != -1 {
                let levels: VarDictionary = read(&self.game, &k.levels);
                if let Some(old) = levels
                    .get(before)
                    .and_then(|v| v.try_to::<Option<Gd<Object>>>().ok().flatten())
                {
                    relight(&read(&old, &k.lamps));
                }
            }
            shown.clear();
            dying.clear();
            write(&mut self.client, &k.glimpse_left, 0.0);
            write(&mut self.client, &k.events_level, self.n);
        }

        let events: VarDictionary = read(&house.node, &k.events);
        for id in fired.keys_array().iter_shared() {
            if shown.contains_key(&id) {
                continue;
            }
            shown.set(&id, true);
            self.begin(
                house,
                &element(&events.get(&id).unwrap_or_default()),
                &mut dying,
            );
        }
        for room in dying.keys_array().iter_shared() {
            let t = dying
                .get(&room)
                .and_then(|v| v.try_to_relaxed::<f64>().ok())
                .unwrap_or_default()
                + self.delta;
            let on = t < DYING_SECONDS && DYING.iter().any(|(from, to)| t >= *from && t < *to);
            light_room(&lamps, &room, if on { 1.0 } else { 0.0 });
            if t >= DYING_SECONDS {
                dying.remove(&room);
            } else {
                dying.set(&room, t);
            }
        }
        for id in fired.keys_array().iter_shared() {
            let event = element(&events.get(&id).unwrap_or_default());
            if !does(&event, "lights") {
                continue;
            }
            for room in rooms_of(&event).iter_shared() {
                let dark = |lamp: Variant| number(&element(&lamp), "fraction") <= 0.0;
                if !dying.contains_key(&room) && !lamps_of(&lamps, &room).iter_shared().all(dark) {
                    light_room(&lamps, &room, 0.0);
                }
            }
        }

        let time = read::<f64>(&self.client, &k.lamp_time) + self.delta;
        write(&mut self.client, &k.lamp_time, time);
        flicker_rooms(&house.node, time, flashes, k);
        self.glimpse();
    }

    /// An event's first frame.
    fn begin(&mut self, house: &House, event: &VarDictionary, dying: &mut VarDictionary) {
        let k = self.k;
        if does(event, "lights") {
            let rooms: VarDictionary = read(&house.node, &k.rooms);
            for room in rooms_of(event).iter_shared() {
                dying.set(&room, 0.0);
                if self.audio.is_some() && rooms.contains_key(&room) {
                    let centre = house.node.clone().call(&k.room_centre, &[room]);
                    let at = house.at
                        + centre.try_to::<Vector3>().unwrap_or_default()
                        + Vector3::new(0.0, 2.6, 0.0);
                    self.cue(&k.lights_out, &[at.to_variant()]);
                }
            }
        } else if does(event, "slam") {
            let doors: VarDictionary = read(&house.node, &k.doors);
            let door = event
                .get("door")
                .and_then(|id| doors.get(&id.to_string().to_variant()))
                .map(|d| element(&d));
            if let Some(centre) = door.and_then(|d| place(&d, "centre")) {
                let at = house.at + centre + Vector3::new(0.0, 1.2, 0.0);
                self.cue(&k.slam, &[at.to_variant()]);
            }
        } else if does(event, "glimpse") {
            self.client.call(
                &k.glimpse_at,
                &[house.node.to_variant(), event.to_variant()],
            );
        }
    }

    /// The figure glimpsed down a corridor: there for a moment, and gone when walked up to.
    fn glimpse(&mut self) {
        let k = self.k;
        let Some(mut shade) = held::<Node3D>(&self.client, &k.glimpse) else {
            return;
        };
        let mut left = read::<f64>(&self.client, &k.glimpse_left) - self.delta;
        let at: Option<Vector3> = meta(&shade, &k.meta_at);
        let me = self
            .player
            .clone()
            .try_cast::<Node3D>()
            .map_or(Vector3::ZERO, |p| p.get_global_position());
        let close = at.is_some_and(|at| f64::from(at.distance_to(me)) < GLIMPSE_NEAR);
        let visible = left > 0.0 && !close;
        if close {
            left = 0.0;
        }
        write(&mut self.client, &k.glimpse_left, left);
        shade.set_visible(visible);
        if visible && let Some(at) = at {
            let facing: f64 = meta(&shade, &k.meta_facing).unwrap_or(0.0);
            figure::place(&mut shade, at, facing, 0.0, self.delta, 0.0);
        }
    }
}

fn does(event: &VarDictionary, what: &str) -> bool {
    event.get("do").is_some_and(|v| v.to_string() == what)
}

fn relight(lamps: &VarDictionary) {
    for room in lamps.keys_array().iter_shared() {
        light_room(lamps, &room, 1.0);
    }
}

/// An event's rooms, as the lamps are keyed: by text.
fn rooms_of(event: &VarDictionary) -> VarArray {
    event
        .get("rooms")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default()
        .iter_shared()
        .map(|room| room.to_string().to_variant())
        .collect()
}

/// A door's drawn parts turned `now` radians on its hinge, away from the room it opens into.
#[allow(clippy::cast_possible_truncation)] // the engine's own vectors
fn swing(body: &Gd<Node3D>, door: &VarDictionary, now: f64, k: &Keys) {
    let normal = place(door, "normal").unwrap_or_default();
    let width = door
        .get("width")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(DOOR_WIDTH);
    let half = (-width / 2.0) as f32;
    let hinge = if normal.z.abs() > 0.5 {
        Vector3::new(half, 0.0, 0.0)
    } else {
        Vector3::new(0.0, 0.0, half)
    };
    let mut way = if normal.z + normal.x > 0.0 { 1.0 } else { -1.0 };
    if door.contains_key("far") {
        way = -way;
    }
    let turn = Basis::from_axis_angle(Vector3::UP, (now * way) as f32);
    let about = Transform3D::new(turn, hinge - turn * hinge);
    for child in body.get_children().iter_shared() {
        let Ok(mut part) = child.try_cast::<VisualInstance3D>() else {
            continue;
        };
        let rest: Transform3D = meta(&part, &k.meta_rest).unwrap_or_else(|| {
            let rest = part.get_transform();
            part.set_meta(&k.meta_rest, &rest.to_variant());
            rest
        });
        part.set_transform(about * rest);
    }
}

/// How the house looks by its document: `LmClientWorld._level_mood`.
fn mood_of(level: Option<&Gd<Object>>, k: &Keys) -> VarDictionary {
    level
        .map(|l| read::<VarDictionary>(l, &k.doc))
        .and_then(|doc| doc.get("mood"))
        .map(|mood| element(&mood))
        .unwrap_or_default()
}

fn colour(mood: &VarDictionary, key: &str, default: Color) -> Color {
    mood.get(key)
        .and_then(|v| Color::from_string(&v.to_string()))
        .unwrap_or(default)
}

/// mg-look-at-me's houses, drawn; see the module.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWitchDraw {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimWitchDraw {
    /// One frame of the house [param player] is in ([param level], null when there is none yet) on [param client]: its
    /// witches, doors, events and lamps. [param slots] is the game's `_witch_slots` of the level, [param flashes]
    /// whether the player's settings allow flashing light.
    #[func]
    #[allow(clippy::too_many_arguments)] // a script's call
    pub(crate) fn world(
        &self,
        client: Gd<Object>,
        game: Gd<Object>,
        player: Gd<Object>,
        level: Option<Gd<Object>>,
        witches: Option<Gd<GSSimWitches>>,
        config: PackedFloat64Array,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        slots: AnyArray,
        flashes: bool,
        delta: f64,
    ) {
        crate::calls::hit("GSSimWitchDraw.world");
        KEYS.with(|k| {
            #[allow(clippy::cast_precision_loss)] // ticks
            let (tick, rate) = (
                read::<i64>(&game, &k.tick) as f64,
                read::<i64>(&game, &k.tick_rate).max(1) as f64,
            );
            let seconds = tick / rate;
            let drawn = seconds + Engine::singleton().get_physics_interpolation_fraction() / rate;
            let mut frame = Frame {
                k,
                audio: held(&client, &k.audio),
                n: read(&player, &k.level),
                delta,
                seconds,
                client,
                game,
                player,
            };
            let cfg = config_of(config.as_slice());
            let house = level.map(|node| House {
                at: read(&node, &k.position),
                witches: witches
                    .as_ref()
                    .and_then(|w| w.bind().levels.get(&node.instance_id().to_i64()).cloned()),
                node,
            });

            let mut seen = false;
            if let (Some(house), Some(cfg)) = (&house, &cfg) {
                let free = read::<f64>(&frame.player, &k.caught_left) <= 0.0;
                let rates = match witches {
                    Some(w) if free => GSSimWitches::rates_at(
                        w,
                        frame.player.clone(),
                        house.node.clone(),
                        config,
                        seconds,
                        space,
                    ),
                    _ => PackedFloat64Array::new(),
                };
                seen = frame.witches(house, cfg, rates.as_slice(), drawn);
            }
            // The first moment of being seen is the one to hear: a stab, once, then the heartbeat.
            if seen
                && !read::<bool>(&frame.client, &k.was_seen)
                && read::<f64>(&frame.player, &k.meter) < 0.5
            {
                frame.cue(&k.stinger, &[]);
            }
            write(&mut frame.client, &k.was_seen, seen);
            frame.hums();

            if let Some(house) = &house {
                if let Some(cfg) = &cfg {
                    frame.doors(house, cfg, &slots);
                }
                frame.events(house, flashes);
            }
        });
    }

    /// The witch that has the player, held in front of [param camera] for what is left of `_scare_left`.
    #[func]
    pub(crate) fn scare(&self, mut client: Gd<Object>, camera: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimWitchDraw.scare");
        KEYS.with(|k| {
            let Some(mut witch) = held::<Node3D>(&client, &k.scare) else {
                return;
            };
            let left: f64 = read(&client, &k.scare_left);
            if left <= 0.0 {
                witch.set_visible(false);
                return;
            }
            write(&mut client, &k.scare_left, left - delta);
            witch.set_visible(true);
            let view = camera.get_global_transform();
            let ahead = flat(-view.basis.col_c(), 0.001);
            let feet = view.origin + ahead * 1.6 - Vector3::new(0.0, 1.85, 0.0);
            let facing = f64::from(ahead.x).atan2(f64::from(ahead.z));
            figure::place(&mut witch, feet, facing, 0.0, delta, -1.0);
            figure::see(&mut witch, true, delta);
        });
    }

    /// What the player's fear does to the air and to their flashlight.
    #[func]
    #[allow(clippy::cast_possible_truncation)] // the engine's own numbers
    pub(crate) fn dread(
        &self,
        mut client: Gd<Object>,
        player: Gd<Object>,
        level: Option<Gd<Object>>,
        caught: bool,
        flashes: bool,
        delta: f64,
    ) {
        crate::calls::hit("GSSimWitchDraw.dread");
        KEYS.with(|k| {
            let fear = if caught {
                0.0
            } else {
                read::<f64>(&player, &k.meter).clamp(0.0, 1.0)
            };
            let dread = move_toward(read(&client, &k.dread_level), fear, delta * 0.5);
            write(&mut client, &k.dread_level, dread);
            if let Some(mut env) = held::<Environment>(&client, &k.env) {
                let mood = mood_of(level.as_ref(), k);
                let or = |key: &str, default: f64| {
                    if mood.contains_key(key) {
                        number(&mood, key)
                    } else {
                        default
                    }
                };
                env.set_fog_density(
                    lerp(or("fog", FOG_CALM), or("fog_afraid", FOG_AFRAID), dread) as f32,
                );
                let calm = colour(&mood, "fog_colour", Color::from_rgb(0.015, 0.015, 0.025));
                env.set_fog_light_color(calm.lerp(Color::from_rgb(0.07, 0.008, 0.008), dread));
                if mood.contains_key("ambient") {
                    env.set_ambient_light_energy(number(&mood, "ambient") as f32);
                    env.set_ambient_light_color(colour(
                        &mood,
                        "ambient_colour",
                        Color::from_rgb(0.45, 0.5, 0.68),
                    ));
                }
            }
            let Some(mut torch) = held::<Object>(&client, &k.fl) else {
                return;
            };
            let left = read::<f64>(&client, &k.flicker_left) - delta;
            write(&mut client, &k.flicker_left, left);
            if left > 0.0 {
                write(&mut torch, &k.energy_scale, 0.12);
                return;
            }
            write(&mut torch, &k.energy_scale, 1.0);
            if flashes
                && dread > 0.3
                && let Some(mut dice) = held::<RandomNumberGenerator>(&client, &k.flicker_rng)
                && f64::from(dice.randf()) < delta * lerp(0.1, 1.2, dread)
            {
                write(
                    &mut client,
                    &k.flicker_left,
                    f64::from(dice.randf_range(0.05, 0.16)),
                );
            }
        });
    }

    /// Where witch [param index] of [param level] stands for [param player] at [param seconds]: `LmGame.witch_pose_for`.
    #[func]
    #[allow(clippy::too_many_arguments)] // a script's call
    pub(crate) fn pose(
        &self,
        witches: Gd<GSSimWitches>,
        config: PackedFloat64Array,
        player: Gd<Object>,
        level: Gd<Object>,
        slots: AnyArray,
        index: i64,
        seconds: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimWitchDraw.pose");
        KEYS.with(|k| {
            let here = witches
                .bind()
                .levels
                .get(&level.instance_id().to_i64())
                .cloned();
            let (Some(cfg), Some(here), Ok(i)) =
                (config_of(config.as_slice()), here, usize::try_from(index))
            else {
                return VarDictionary::new();
            };
            let Some(l) = here.loops.get(i) else {
                return VarDictionary::new();
            };
            let look = gaze_at(&read(&player, &k.gaze), i);
            let mode = look.as_ref().map(|g| g.mode);
            let Pose {
                at,
                facing,
                head,
                door,
                open,
            } = rules::pose_of(&cfg, l, i, seconds, look.as_ref());
            let door = usize::try_from(door)
                .ok()
                .and_then(|slot| slots.get(slot))
                .map_or_else(GString::new, |id| id.to_string().as_str().into());
            vdict! {
                "at" => gv(at),
                "facing" => facing,
                "head" => head,
                "door" => &door,
                "open" => open,
                "listening" => mode == Some(MODE_LISTEN),
                "still" => mode == Some(MODE_LISTEN) || mode == Some(MODE_TURN),
                "running" => mode == Some(MODE_CHASE),
            }
        })
    }

    /// The lamps of [param room] in [param level] at [param fraction] of their light.
    #[func]
    fn set_room_light(&self, level: Gd<Object>, room: Variant, fraction: f64) {
        crate::calls::hit("GSSimWitchDraw.set_room_light");
        KEYS.with(|k| light_room(&read(&level, &k.lamps), &room, fraction));
    }

    /// The failing lamps of [param level] at [param time]; steadier when [param allow] is off.
    #[func]
    fn flicker(&self, level: Gd<Object>, time: f64, allow: bool) {
        crate::calls::hit("GSSimWitchDraw.flicker");
        KEYS.with(|k| flicker_rooms(&level, time, allow, k));
    }
}
