//! `GSSimCourseTick`: a movement course's loops over its players around the move: what the map does to each of them after
//! it (Airdrift's `airdrift_player.gd` `_on_simulated`), the figures filed about it (`airdrift_progress.gd` `sample`) and
//! the resting weapons of its deathmatch (`airdrift_combat.gd` `tick`). Those scripts are the specification.
//! Each pass takes the quiet rows whole and names the others with what is left to do, so a script hook, an event or
//! a teleport still runs in script.

use crate::roster_tick::{field, put};
use crate::zones::{GSSimHullRider, GSSimHullVolumes, hull_of, v3};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_weapon::lanes;
use gs_sim_zones::{Body, CONVEYOR, FALLS, HURTS, Hull, PUSH, Rules, SANK};

/// What is left of a row for the script, in bits: everything, the hurt and the sunk block's event, the swim and ladder
/// modes, the timer's rules.
const WHOLE: i32 = 1;
const HURT: i32 = 2;
const SUNK: i32 = 4;
const MODES: i32 = 8;
const SETTLE: i32 = 16;

/// Columns of a player state's packed values.
const MODE: usize = 9;
const YAW: usize = 12;
const CROUCH: usize = 30;
const COLUMNS: usize = 31;
/// `GSFpsState.Mode`.
const GROUND: i64 = 0;
const NOCLIP: i64 = 2;
/// Above this a player counts as crouched (`GSFpsState.is_crouched`).
const CROUCHED: f64 = 0.001;

/// Values of a posture row, the still flag last (`GSSimWeaponIdleBatch.run`).
const POSTURE: usize = 10;

/// What [method GSSimCourseTick.sample] files, by number.
const JUMPS: i64 = 0;
const TOP: i64 = 3;
const DISTANCE: i64 = 4;
const PLAYTIME: i64 = 5;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        #[allow(non_snake_case)]
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    // A player.
    controller, mechanics, rider, replay, swim, ladder, timer, movement_style, prespeed_limit, _assisted, is_bot, held_weapon,
    // Its controller.
    motor, state, stats, tick_rate, static_world, tunables, radius, stand_height, crouch_height, gravity,
    _f, tick, velocity, modifiers, pitch,
    // Its rider, its modes and its timer.
    native, last_index, waist, reach, _inside, _effects,
    // The figures.
    jumps, perfect_jumps, strafes, max_speed, base_tunables,
    // A kit.
    entity, health, arsenal, alive, regen_per_second, _slots, _current, def, id, lane_row, _revision_box,
    airdrift_fire, airdrift_fire_previous, buttons, slot, yaw, copy_from,
}

type Obj = Gd<Object>;

/// A state's packed columns, or None for one that has not got them.
fn columns(state: &Obj, k: &Names) -> Option<PackedFloat64Array> {
    field::<PackedFloat64Array>(state, &k._f).filter(|f| f.len() >= COLUMNS)
}

fn at(f: &[f64], i: usize) -> Vector3 {
    Vector3::new(f[i] as f32, f[i + 1] as f32, f[i + 2] as f32)
}

/// `GSFpsTunables.height_at`.
fn height_at(stand: f64, crouch: f64, fraction: f64) -> f64 {
    stand + (crouch - stand) * fraction.clamp(0.0, 1.0)
}

/// Whether `p` is in one of `boxes`, faces counted as in: the most any script test of the same boxes lets through.
fn inside(boxes: &[Aabb], p: Vector3) -> bool {
    boxes.iter().any(|b| {
        let (from, to) = (b.position, b.position + b.size);
        p.x >= from.x && p.y >= from.y && p.z >= from.z && p.x <= to.x && p.y <= to.y && p.z <= to.z
    })
}

/// The course's own numbers, handed over when the map changes.
#[derive(Default)]
struct Course {
    mechanics: Option<InstanceId>,
    volumes: Option<Gd<GSSimHullVolumes>>,
    water: Vec<Aabb>,
    ladders: Vec<Hull>,
    lethal: f64,
    touch_below: f64,
    block_reach: f64,
    speed_limit: i64,
    /// The scripts of the stock swim and ladder modes; any other is asked itself.
    swim: Option<InstanceId>,
    ladder: Option<InstanceId>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCourseTick {
    #[init(val = Names::new())]
    k: Names,
    course: Course,
    left: Vec<i32>,
}

impl GSSimCourseTick {
    /// The map's part of a row: the bits it leaves, or None when the script does the row whole.
    fn ride(&self, player: &Obj, c: &Obj, motor: &Obj, state: &mut Obj, f: &[f64]) -> Option<i32> {
        let k = &self.k;
        let course = &self.course;
        if player.get(&k.mechanics).object_id_unchecked() != course.mechanics {
            return None;
        }
        if course.volumes.is_none() && course.water.is_empty() && course.ladders.is_empty() {
            return Some(0);
        }
        let mode = f[MODE] as i64;
        let tunables: Obj = field(motor, &k.tunables)?;
        let radius: f64 = field(&tunables, &k.radius)?;
        let stand: f64 = field(&tunables, &k.stand_height)?;
        let crouch: f64 = field(&tunables, &k.crouch_height)?;
        let height = height_at(stand, crouch, f[CROUCH]);
        let feet = at(f, 0);
        let mut bits = 0;
        if self.wants_modes(player, feet, radius, height)? {
            bits |= MODES;
        }
        let Some(volumes) = &course.volumes else {
            return Some(bits);
        };
        let below = course.touch_below;
        let hull = hull_of(Aabb::new(
            feet - Vector3::new(radius as f32, below as f32, radius as f32),
            Vector3::new(
                (radius * 2.0) as f32,
                (height + below) as f32,
                (radius * 2.0) as f32,
            ),
        ));
        let grounded = mode == GROUND;
        let mut rider: Obj = field(player, &k.rider)?;
        let mut native: Gd<GSSimHullRider> = field(&rider, &k.native)?;
        let tick: i64 = field(state, &k.tick)?;
        let bound = volumes.bind();
        let touched = bound.volumes.touches(&hull, v3(feet), radius);
        // A push or a belt moves the body with the engine's own sweep, so those ticks are the script's.
        if touched & (1 << PUSH) != 0
            || (grounded && touched & (1 << CONVEYOR) != 0)
            || native.bind().rider.holds_push(tick)
        {
            return None;
        }
        let rate: i64 = field(c, &k.tick_rate)?;
        let rules = Rules {
            lethal: course.lethal,
            gravity: field(&tunables, &k.gravity)?,
            delta: 1.0 / rate.max(1) as f64,
        };
        let body = Body {
            hull,
            feet: v3(feet),
            radius,
            block_reach: radius * course.block_reach,
            grounded,
        };
        let (did, fall, last) = {
            let mut n = native.bind_mut();
            let did = n.rider.step(&bound.volumes, &body, tick, &rules);
            (did, n.rider.fall, n.rider.last)
        };
        if did & FALLS != 0 {
            let mut v = at(f, 3);
            v.y = (f64::from(v.y) + fall) as f32;
            put(state, &k.velocity, v);
        }
        if did & (HURTS | SANK) != 0 {
            put(&mut rider, &k.last_index, last);
            bits |= if did & HURTS != 0 { HURT } else { SUNK };
        }
        Some(bits)
    }

    /// Whether the swim or the ladder mode has something to ask at `feet`.
    fn wants_modes(&self, player: &Obj, feet: Vector3, radius: f64, height: f64) -> Option<bool> {
        let k = &self.k;
        let course = &self.course;
        if !course.water.is_empty() {
            let swim: Obj = field(player, &k.swim)?;
            let waist: f64 = field(&swim, &k.waist)?;
            if swim.get_script().map(|s| s.instance_id()) != course.swim
                || inside(&course.water, feet + Vector3::UP * waist as f32)
            {
                return Some(true);
            }
        }
        if !course.ladders.is_empty() {
            let ladder: Obj = field(player, &k.ladder)?;
            let reach: f64 = field(&ladder, &k.reach)?;
            let side = radius + reach;
            let hull = hull_of(Aabb::new(
                feet - Vector3::new(side as f32, 0.0, side as f32),
                Vector3::new((side * 2.0) as f32, height as f32, (side * 2.0) as f32),
            ));
            if ladder.get_script().map(|s| s.instance_id()) != course.ladder
                || course.ladders.iter().any(|b| b.intersects(&hull))
            {
                return Some(true);
            }
        }
        Some(false)
    }

    /// Whether the timer's rules have something to say about this row.
    fn wants_settle(&self, player: &Obj, state: &Obj) -> bool {
        let k = &self.k;
        let Some(timer) = field::<Option<Obj>>(player, &k.timer).flatten() else {
            return false;
        };
        let helped = field::<AnyArray>(state, &k.modifiers).is_none_or(|m| !m.is_empty());
        if helped || field(player, &k._assisted).unwrap_or(true) {
            return true;
        }
        let holds = |name: &StringName| field::<AnyDictionary>(&timer, name);
        if holds(&k._effects).is_none_or(|e| e.contains_key(self.course.speed_limit)) {
            return true;
        }
        let limit = field::<Option<Obj>>(player, &k.movement_style)
            .flatten()
            .map_or(0.0, |s| field(&s, &k.prespeed_limit).unwrap_or(1.0));
        limit > 0.0 && holds(&k._inside).is_none_or(|i| !i.is_empty())
    }

    /// The bits a moved player leaves the script.
    fn moved(&self, player: &Obj, answers: bool, is_static: bool) -> i32 {
        let k = &self.k;
        let parts = || -> Option<(Obj, Obj, Obj)> {
            let c: Obj = field(player, &k.controller)?;
            let motor: Obj = field(&c, &k.motor)?;
            let state: Obj = field(&c, &k.state)?;
            Some((c, motor, state))
        };
        let Some((c, mut motor, mut state)) = parts() else {
            return WHOLE;
        };
        let Some(f) = columns(&state, k) else {
            return WHOLE;
        };
        let replaying = field::<Option<Obj>>(player, &k.replay).flatten().is_some();
        if replaying || f.as_slice()[MODE] as i64 == NOCLIP {
            return WHOLE;
        }
        if answers {
            put(&mut motor, &k.static_world, is_static);
        }
        let Some(mut bits) = self.ride(player, &c, &motor, &mut state, f.as_slice()) else {
            return WHOLE;
        };
        if self.wants_settle(player, &state) {
            bits |= SETTLE;
        }
        if bits & (HURT | SUNK | MODES) == 0
            && let Ok(mut body) = player.clone().try_cast::<Node3D>()
        {
            body.set_global_position(at(f.as_slice(), 0));
        } else {
            bits |= SETTLE;
        }
        bits
    }
}

#[godot_api]
impl GSSimCourseTick {
    /// The map's volumes for [method after_moves]: the shared [param mechanics], its [param volumes] (null when nothing on the
    /// map is ridden), the water and ladder boxes, and [param rules]: lethal damage, the reach under the feet, the share of
    /// the radius a block is stood on by, and the timer's speed limit kind. [param stock] is the swim and the ladder
    /// script whose tests are the ones made here.
    #[func]
    fn set_course(
        &mut self,
        mechanics: Option<Gd<Object>>,
        volumes: Option<Gd<GSSimHullVolumes>>,
        water: Array<Aabb>,
        ladders: Array<Aabb>,
        rules: PackedFloat64Array,
        stock: AnyArray,
    ) {
        crate::calls::hit("GSSimCourseTick.set_course");
        let rule = |i: usize| rules.get(i).unwrap_or(0.0);
        let script = |i: usize| stock.get(i).and_then(|s| s.object_id_unchecked());
        self.course = Course {
            mechanics: mechanics.map(|m| m.instance_id()),
            volumes,
            water: water.iter_shared().collect(),
            ladders: ladders.iter_shared().map(hull_of).collect(),
            lethal: rule(0),
            touch_below: rule(1),
            block_reach: rule(2),
            speed_limit: rule(3) as i64,
            swim: script(0),
            ladder: script(1),
        };
    }

    /// What the map does to each of [param movers] after its move. [param answers] says whether the game tells if its world is
    /// static, [param is_static] what it says. Answers pairs of a row and what is left of it: 1 all of it (nothing was done),
    /// 2 the hurt event, 4 the sunk block event, 8 the swim and ladder modes, 16 its place in the world and the timer's rules.
    #[func]
    fn after_moves(
        &mut self,
        movers: AnyArray,
        answers: bool,
        is_static: bool,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimCourseTick.after_moves");
        let mut left = std::mem::take(&mut self.left);
        left.clear();
        for (row, mover) in movers.iter_shared().enumerate() {
            let bits = match mover.try_to::<Gd<Object>>() {
                Ok(player) => self.moved(&player, answers, is_static),
                Err(_) => continue,
            };
            if bits != 0 {
                left.extend([row as i32, bits]);
            }
        }
        let out = PackedInt32Array::from(left.as_slice());
        self.left = left;
        out
    }

    /// Where each of [param ids] stands in [param players] (Airdrift's `airdrift_bots.gd` `_gather`): the place and the speed
    /// of each in turn, both zero for an id nobody holds.
    #[func]
    fn standing(&self, ids: AnyArray, players: AnyDictionary) -> PackedVector3Array {
        crate::calls::hit("GSSimCourseTick.standing");
        let k = &self.k;
        let mut out = Vec::with_capacity(ids.len() * 2);
        for id in ids.iter_shared() {
            let f = players
                .get(&id)
                .and_then(|p| p.try_to::<Obj>().ok())
                .and_then(|p| field::<Option<Obj>>(&p, &k.controller).flatten())
                .and_then(|c| field::<Obj>(&c, &k.state))
                .and_then(|s| columns(&s, k));
            match f {
                Some(f) => out.extend([at(f.as_slice(), 0), at(f.as_slice(), 3)]),
                None => out.extend([Vector3::ZERO; 2]),
            }
        }
        PackedVector3Array::from(out)
    }

    /// Every player's top speed put back to their base tunables' (`airdrift_effects.gd` `_apply_movement` with no scale live).
    #[func]
    fn base_speeds(&self, players: AnyDictionary) {
        crate::calls::hit("GSSimCourseTick.base_speeds");
        let k = &self.k;
        for (_, player) in players.iter_shared() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            let live = field::<Option<Obj>>(&player, &k.controller)
                .flatten()
                .and_then(|c| field::<Option<Obj>>(&c, &k.tunables).flatten());
            let base = field::<Option<Obj>>(&player, &k.base_tunables).flatten();
            let (Some(mut live), Some(base)) = (live, base) else {
                continue;
            };
            let speed: Option<f64> = field(&base, &k.max_speed);
            if let Some(speed) = speed.filter(|s| field::<f64>(&live, &k.max_speed) != Some(*s)) {
                put(&mut live, &k.max_speed, speed);
            }
        }
    }

    /// The figures of a tick over [param players]: jumps, perfect jumps, strafes and top speed against [param filed], distance
    /// from [param last] into [param owed], time into [param played]. The dictionaries are the script's own and stay as it would
    /// leave them. Answers id, figure and value of each record to file, in order: 0 jumps, 1 perfect, 2 strafes, 3 top speed in
    /// metres a second, 4 distance, 5 a whole second played (the script takes it off).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn sample(
        &mut self,
        players: AnyDictionary,
        filed: VarDictionary,
        last: VarDictionary,
        owed: VarDictionary,
        played: VarDictionary,
        delta: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimCourseTick.sample");
        let k = &self.k;
        let (mut filed, mut last, mut owed, mut played) = (filed, last, owed, played);
        let mut out = VarArray::new();
        let mut file = |id: &Variant, what: i64, value: f64| {
            out.push(id);
            out.push(&what.to_variant());
            out.push(&value.to_variant());
        };
        for (id, player) in players.iter_shared() {
            let Ok(player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            if field(&player, &k.is_bot).unwrap_or(false) {
                continue;
            }
            let Some(c) = field::<Option<Obj>>(&player, &k.controller).flatten() else {
                continue;
            };
            if let Some(stats) = field::<Obj>(&c, &k.stats) {
                let mut held = match filed.get(&id).map(|h| h.try_to::<VarDictionary>()) {
                    Some(Ok(held)) => held,
                    _ => {
                        let made = VarDictionary::new();
                        filed.set(&id, &made);
                        made
                    }
                };
                let before = |held: &VarDictionary, key: &str| {
                    held.get(key)
                        .and_then(|v| v.try_to_relaxed::<f64>().ok())
                        .unwrap_or(0.0)
                };
                for (i, (key, name)) in [
                    ("jumps", &k.jumps),
                    ("perfect", &k.perfect_jumps),
                    ("strafes", &k.strafes),
                ]
                .into_iter()
                .enumerate()
                {
                    let now = field::<i64>(&stats, name).unwrap_or(0) as f64;
                    let was = before(&held, key);
                    if now == was && held.contains_key(key) {
                        continue;
                    }
                    held.set(key, now);
                    let more = if now >= was { now - was } else { now };
                    if more > 0.0 {
                        file(&id, JUMPS + i as i64, more);
                    }
                }
                let top: f64 = field(&stats, &k.max_speed).unwrap_or(0.0);
                if top > before(&held, "top") {
                    held.set("top", top);
                    file(&id, TOP, top);
                }
            }
            let place = field::<Obj>(&c, &k.state).and_then(|s| columns(&s, k));
            if let Some(f) = place {
                let now = at(f.as_slice(), 0);
                let was = last.get(&id).and_then(|v| v.try_to::<Vector3>().ok());
                if was != Some(now) {
                    last.set(&id, now);
                }
                if let Some(was) = was {
                    let gone = Vector2::new(
                        (f64::from(now.x) - f64::from(was.x)) as f32,
                        (f64::from(now.z) - f64::from(was.z)) as f32,
                    );
                    let gone = f64::from(gone.length());
                    if gone > 0.0 && gone < 0.5 {
                        let so_far = owed
                            .get(&id)
                            .and_then(|v| v.try_to_relaxed::<f64>().ok())
                            .unwrap_or(0.0)
                            + gone;
                        let full = so_far >= 1.0;
                        if full {
                            file(&id, DISTANCE, so_far);
                        }
                        owed.set(&id, if full { 0.0 } else { so_far });
                    }
                }
            }
            if let Some(so_far) = played.get(&id).and_then(|v| v.try_to_relaxed::<f64>().ok()) {
                let now = so_far + delta;
                played.set(&id, now);
                if now >= 1.0 {
                    file(&id, PLAYTIME, now);
                }
            }
        }
        out
    }

    /// The deathmatch's tick over [param kits]: the weapon in hand told to its player, the eye each shot is judged from put into
    /// [param origins], and the command of each resting weapon taken. A resting weapon's posture goes into the rows of
    /// the answer, ten values each, in the order answered. Answers the ids whose weapon rests as [code]idle[/code], and those
    /// the script ticks whole as [code]rest[/code]; a dead player and one with no command need nothing more.
    #[func]
    fn hands(
        &mut self,
        kits: AnyDictionary,
        players: AnyDictionary,
        origins: Dictionary<i64, Vector3>,
        tick: i64,
        idle: Array<StringName>,
        rest: Array<StringName>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimCourseTick.hands");
        let (mut origins, mut idle, mut rest) = (origins, idle, rest);
        idle.clear();
        rest.clear();
        let mut postures: Vec<f64> = Vec::new();
        for (id, kit) in kits.iter_shared() {
            let player = players.get(&id).and_then(|p| p.try_to::<Gd<Object>>().ok());
            let (Some(mut player), Ok(name)) = (player, id.try_to::<StringName>()) else {
                continue;
            };
            let kit = crate::any_dict::element(&kit);
            match self.hand(&mut player, &kit, &mut origins, tick) {
                Some(Hand::Rests(row)) => {
                    postures.extend(row);
                    idle.push(&name);
                }
                Some(Hand::Nothing) => {}
                None => rest.push(&name),
            }
        }
        PackedFloat64Array::from(postures)
    }
}

/// What a kit's tick came to.
enum Hand {
    Nothing,
    Rests([f64; POSTURE]),
}

impl GSSimCourseTick {
    /// One kit's tick, or None when the script does it whole (only the weapon in hand and the eye are told by then).
    fn hand(
        &self,
        player: &mut Obj,
        kit: &VarDictionary,
        origins: &mut Dictionary<i64, Vector3>,
        tick: i64,
    ) -> Option<Hand> {
        let k = &self.k;
        let part = |name: &StringName| kit.get(name)?.try_to::<Obj>().ok();
        let arsenal = part(&k.arsenal)?;
        let current: i64 = field(&arsenal, &k._current)?;
        let held = field::<AnyDictionary>(&arsenal, &k._slots)?
            .get(current)
            .and_then(|s| s.try_to::<Obj>().ok())
            .and_then(|s| field::<Obj>(&s, &k.def))
            .and_then(|d| field::<StringName>(&d, &k.id))
            .unwrap_or_default();
        if field::<StringName>(player, &k.held_weapon).as_ref() != Some(&held) {
            put(player, &k.held_weapon, held);
        }
        let health = part(&k.health)?;
        if !field::<bool>(&health, &k.alive)? {
            return Some(Hand::Nothing);
        }
        if field::<f64>(&health, &k.regen_per_second)? != 0.0 {
            return None;
        }
        let c: Obj = field(player, &k.controller)?;
        let state: Obj = field(&c, &k.state)?;
        let f = columns(&state, k)?;
        let f = f.as_slice();
        let motor: Obj = field(&c, &k.motor)?;
        let tunables: Obj = field(&motor, &k.tunables)?;
        let radius: f64 = field(&tunables, &k.radius)?;
        let height = height_at(
            field(&tunables, &k.stand_height)?,
            field(&tunables, &k.crouch_height)?,
            f[CROUCH],
        );
        let entity: i64 = kit.get(&k.entity)?.try_to().ok()?;
        let eye = at(f, 0) + Vector3::UP * (height - radius * 0.5) as f32;
        origins.set(entity, eye);
        if !player.has_meta(&k.airdrift_fire) {
            return Some(Hand::Nothing);
        }
        let mut command = player.get_meta(&k.airdrift_fire).try_to::<Obj>().ok()?;
        // The first command of a player has no earlier one to copy into, so the script makes it.
        let mut previous = if player.has_meta(&k.airdrift_fire_previous) {
            player
                .get_meta(&k.airdrift_fire_previous)
                .try_to::<Obj>()
                .ok()?
        } else {
            return None;
        };
        let buttons: i64 = field(&command, &k.buttons)?;
        if buttons != 0 {
            return None;
        }
        let row: PackedInt64Array = field(&arsenal, &k.lane_row)?;
        let revision = field::<AnyArray>(&arsenal, &k._revision_box)?
            .get(0)?
            .try_to::<i64>()
            .ok()?;
        let ask = lanes::Ask {
            revision,
            buttons,
            slot: field(&command, &k.slot)?,
            prev_buttons: field(&previous, &k.buttons)?,
            tick,
            ..Default::default()
        };
        if lanes::lane(&lanes::Rules::default(), row.as_slice(), &ask) != lanes::IDLE {
            return None;
        }
        player.remove_meta(&k.airdrift_fire);
        put(&mut command, &k.yaw, f[YAW]);
        let pitch: f64 = field(&state, &k.pitch)?;
        put(&mut command, &k.pitch, pitch);
        previous.call(&k.copy_from, &[command.to_variant()]);
        let v = at(f, 3);
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        Some(Hand::Rests([
            f64::from(Vector2::new(v.x, v.z).length()),
            flag(f[MODE] as i64 != GROUND),
            flag(f[CROUCH] > CROUCHED),
            0.0,
            0.0,
            0.0,
            0.0,
            tick as f64,
            -1.0,
            0.0,
        ]))
    }
}
