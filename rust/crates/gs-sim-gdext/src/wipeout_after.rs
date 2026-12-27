//! `GSSimWipeoutAfter`: what a Wipeout course does to every player after the motor moved them (ladders, the start pen,
//! carry, bounce, wind, lightning, obstacle knocks), for the whole roster in one call. `mg-wipeout/game/wo_player.gd`
//! `_after_tick_script` is the specification. A row the batch does not do whole (a ladder to grab, a carrier of the
//! map's own world) is named back before anything on it is written, and runs in script.

use crate::course::GSSimCourseDeck;
use crate::hazards::GSSimHazards;
use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::Vec3;

/// Columns of a player state's packed values.
const MODE: usize = 9;
const GROUND_ID: usize = 10;
const CROUCH: usize = 30;
const COLUMNS: usize = 31;
/// `GSFpsState.Mode`.
const GROUND: i64 = 0;
const AIR: i64 = 1;
const NOCLIP: i64 = 2;
/// Above this a player counts as crouched (`GSFpsState.is_crouched`).
const CROUCHED: f64 = 0.001;
/// Ticks a knocked player is left alone for.
const KNOCK_GAP: i64 = 6;
/// What a row did not have on entry: no airborne time kept (the caller runs inside the tick).
const IN_TICK: f64 = -1.0;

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
    // A player and its controller.
    controller, after_due, state, motor, tunables, radius, stand_height, crouch_height, ladder, stage,
    watching, tick_rate, knock_limits, knocks, _knocked_tick, last_knock_speed, last_knock_struck,
    last_knock_direction,
    // Its state.
    _f, position, velocity, mode, airborne_time,
    // Its ladder mode.
    volumes, wish, mode_id, reach,
    // The course.
    _by_collider, pieces, io, instant, gate_closed, _course, doc, gusts, strikes,
}

/// The dictionary keys read here.
struct Keys {
    carrier: Variant,
    kind: Variant,
    spec: Variant,
    power: Variant,
    from: Variant,
    to: Variant,
    dir: Variant,
    strength: Variant,
    tick: Variant,
    at: Variant,
    radius: Variant,
    start: Variant,
    size: Variant,
    yaw: Variant,
}

impl Keys {
    fn new() -> Self {
        let k = |s: &str| GString::from(s).to_variant();
        Self {
            carrier: k("carrier"),
            kind: k("kind"),
            spec: k("spec"),
            power: k("power"),
            from: k("from"),
            to: k("to"),
            dir: k("dir"),
            strength: k("strength"),
            tick: k("tick"),
            at: k("at"),
            radius: k("radius"),
            start: k("start"),
            size: k("size"),
            yaw: k("yaw"),
        }
    }
}

type Obj = Gd<Object>;

fn read<T: FromGodot>(d: &AnyDictionary, key: &Variant) -> Option<T> {
    d.get(key)?.try_to::<T>().ok()
}

/// What the course says this tick, read once for the whole roster.
struct Course {
    stage: Obj,
    by_collider: AnyDictionary,
    pieces: AnyArray,
    world_io: bool,
    /// The shut start pen: where it stands, its yaw in degrees and its size.
    pen: Option<(Vector3, f64, Vector2)>,
    /// From, to, direction and strength of each gust blowing on this tick.
    gusts: Vec<(i64, i64, Vector2, f64)>,
    /// Where each strike of this tick lands, and its radius.
    bolts: Vec<(Vector3, f64)>,
}

/// One player's state as the batch changes it: what differs from what was read is written back.
struct Row {
    position: Vector3,
    velocity: Vector3,
    mode: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWipeoutAfter {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = Keys::new())]
    keys: Keys,
}

impl GSSimWipeoutAfter {
    fn course(&self, stage: Obj, tick: i64) -> Option<Course> {
        let (k, keys) = (&self.k, &self.keys);
        let gate: bool = field(&stage, &k.gate_closed)?;
        let instant: bool = field(&stage, &k.instant)?;
        let is_course: bool = field(&stage, &k._course)?;
        let pen = if gate && !instant && is_course {
            let doc: AnyDictionary = field(&stage, &k.doc)?;
            let start: AnyDictionary = read(&doc, &keys.start)?;
            Some((
                read(&start, &keys.at)?,
                read(&start, &keys.yaw)?,
                read(&start, &keys.size)?,
            ))
        } else {
            None
        };
        let list: AnyArray = field(&stage, &k.gusts)?;
        let mut gusts = Vec::new();
        for gust in list.iter_shared() {
            let gust: AnyDictionary = gust.try_to().ok()?;
            let (from, to): (i64, i64) = (read(&gust, &keys.from)?, read(&gust, &keys.to)?);
            if tick >= from && tick < to {
                gusts.push((
                    from,
                    to,
                    read(&gust, &keys.dir)?,
                    read(&gust, &keys.strength)?,
                ));
            }
        }
        let list: AnyArray = field(&stage, &k.strikes)?;
        let mut bolts = Vec::new();
        for bolt in list.iter_shared() {
            let bolt: AnyDictionary = bolt.try_to().ok()?;
            if read::<i64>(&bolt, &keys.tick)? == tick {
                bolts.push((read(&bolt, &keys.at)?, read(&bolt, &keys.radius)?));
            }
        }
        Some(Course {
            by_collider: field(&stage, &k._by_collider)?,
            pieces: field(&stage, &k.pieces)?,
            world_io: field::<Gd<Object>>(&stage, &k.io).is_some(),
            pen,
            gusts,
            bolts,
            stage,
        })
    }

    /// The piece under `ground_id`: its number and itself.
    fn piece(&self, course: &Course, ground_id: i64) -> Option<(usize, AnyDictionary)> {
        let found: AnyArray = course.by_collider.get(ground_id)?.try_to().ok()?;
        let index = usize::try_from(found.get(0)?.try_to::<i64>().ok()?).ok()?;
        let piece = course.pieces.get(index)?.try_to().ok()?;
        Some((index, piece))
    }

    /// The ladder part of a row. False when the script must do the row: a ladder to grab, or no way to tell.
    fn ladder(&self, player: &Obj, motor: &Obj, f: &[f64], boxes: &Array<Aabb>) -> Option<bool> {
        let k = &self.k;
        let mut ladder: Obj = field(player, &k.ladder)?;
        put(&mut ladder, &k.volumes, boxes.clone());
        if boxes.is_empty() {
            return Some(true);
        }
        // The script turns the command into a wish and `update` spends it at once.
        put(&mut ladder, &k.wish, Vector3::ZERO);
        let mode_id: i64 = field(&ladder, &k.mode_id)?;
        let mode = f[MODE] as i64;
        if mode_id < 0 || mode == mode_id || mode == NOCLIP {
            return Some(true);
        }
        let tunables: Obj = field(motor, &k.tunables)?;
        let radius: f64 = field(&tunables, &k.radius)?;
        let stand: f64 = field(&tunables, &k.stand_height)?;
        let crouch: f64 = field(&tunables, &k.crouch_height)?;
        let reach: f64 = field(&ladder, &k.reach)?;
        let height = stand + (crouch - stand) * f[CROUCH].clamp(0.0, 1.0);
        let side = (radius + reach) as f32;
        let feet = Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32);
        let from = feet - Vector3::new(side, 0.0, side);
        let to = from
            + Vector3::new(
                ((radius + reach) * 2.0) as f32,
                height as f32,
                ((radius + reach) * 2.0) as f32,
            );
        // `AABB.intersects`: a shared face is not a touch.
        Some(!boxes.iter_shared().any(|b| {
            let (p, q) = (b.position, b.position + b.size);
            p.x < to.x && q.x > from.x && p.y < to.y && q.y > from.y && p.z < to.z && q.z > from.z
        }))
    }

    /// Does one player's after-move. None, with nothing on it written, for a row the script must do.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        player: &mut Obj,
        course: &Course,
        deck: &GSSimCourseDeck,
        hazards: &GSSimHazards,
        boxes: &Array<Aabb>,
        settling: &StringName,
        tick: i64,
        airborne: f64,
    ) -> Option<()> {
        let k = &self.k;
        let controller: Obj = field(player, &k.controller)?;
        let mut state: Obj = field(&controller, &k.state)?;
        let f: PackedFloat64Array =
            field(&state, &k._f).filter(|f: &PackedFloat64Array| f.len() >= COLUMNS)?;
        let f = f.as_slice();
        let mut node: Gd<Node3D> = player.clone().try_cast().ok()?;
        let mut row = Row {
            position: Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32),
            velocity: Vector3::new(f[3] as f32, f[4] as f32, f[5] as f32),
            mode: f[MODE] as i64,
        };
        // Watching, or settling under the load cover: the course does not act on them.
        let watching: bool = field(player, &k.watching)?;
        if watching || node.has_meta(settling) {
            node.set_global_position(row.position);
            return Some(());
        }
        if field::<Obj>(player, &k.stage)?.instance_id() != course.stage.instance_id() {
            return None;
        }
        let ground_id = ((f[GROUND_ID + 1] as i64) << 32) | f[GROUND_ID] as i64;
        // Which piece is underfoot decides now whether the row is ours, before anything is written.
        let ground = (row.mode == GROUND && ground_id != 0)
            .then(|| self.piece(course, ground_id))
            .flatten();
        let mut carrier = None;
        let mut up = 0.0;
        if let Some((index, piece)) = &ground {
            let kind: GString = read(piece, &self.keys.kind)?;
            if read::<bool>(piece, &self.keys.carrier)? {
                if course.world_io && kind == "world" {
                    return None;
                }
                carrier = Some(*index);
            }
            if kind == "bouncer" {
                let spec: AnyDictionary = read(piece, &self.keys.spec)?;
                up = spec.get(&self.keys.power)?.try_to::<f64>().ok()?;
            }
        }
        let motor: Obj = field(&controller, &k.motor)?;
        if !self.ladder(player, &motor, f, boxes)? {
            return None;
        }
        let was = (row.position, row.velocity, row.mode);

        if let Some((at, yaw, size)) = course.pen {
            let held = confine(row.position, at, yaw, size);
            if !(held - row.position).is_zero_approx() {
                row.position = held;
                row.velocity.x = 0.0;
                row.velocity.z = 0.0;
            }
        }
        if let Some(index) = carrier {
            let p = row.position;
            let moved = deck.deck.carry(index, Vec3::new(p.x, p.y, p.z), tick);
            let moved = Vector3::new(moved.x, moved.y, moved.z);
            if moved != Vector3::ZERO {
                row.position += moved;
            }
        }
        if up > 0.0 {
            row.velocity.y = up as f32;
            row.mode = AIR;
        }

        let rate: i64 = field(player, &k.tick_rate)?;
        let mut gust = Vector3::ZERO;
        let ease = field::<i64>(&course.stage, &k.tick_rate)? as f64;
        for &(from, to, dir, strength) in &course.gusts {
            let envelope = (((tick - from) as f64) / ease)
                .min(((to - tick) as f64) / ease)
                .min(1.0);
            gust += Vector3::new(dir.x, 0.0, dir.y) * strength as f32 * envelope as f32;
        }
        if gust != Vector3::ZERO {
            let hold: f32 = if row.mode == GROUND { 0.5 } else { 1.0 };
            row.velocity += gust * hold * (1.0 / rate.max(1) as f64) as f32;
        }

        let bolt = strike(row.position, &course.bolts);
        if bolt != Vector3::ZERO {
            self.knocked(player, &mut row, tick, bolt, true);
        }
        if tick - field::<i64>(player, &k._knocked_tick)? > KNOCK_GAP {
            let p = row.position;
            let limits: Vector3 = field(player, &k.knock_limits)?;
            let thrown = hazards.table.knock(
                Vec3::new(p.x, p.y, p.z),
                f[CROUCH] > CROUCHED,
                tick,
                Vec3::new(limits.x, limits.y, limits.z),
            );
            let thrown = Vector3::new(thrown.x, thrown.y, thrown.z);
            if thrown != Vector3::ZERO {
                self.knocked(player, &mut row, tick, thrown, false);
            }
        }

        if row.position != was.0 {
            put(&mut state, &k.position, row.position);
        }
        if row.velocity != was.1 {
            put(&mut state, &k.velocity, row.velocity);
        }
        if row.mode != was.2 {
            put(&mut state, &k.mode, row.mode);
            // `end_tick` has already counted the air time of a tick it saw end on the ground.
            if airborne != IN_TICK {
                let delta: f64 = 1.0 / field::<i64>(&controller, &k.tick_rate)?.max(1) as f64;
                put(&mut state, &k.airborne_time, airborne + delta);
            }
        }
        node.set_global_position(row.position);
        Some(())
    }

    fn knocked(&self, player: &mut Obj, row: &mut Row, tick: i64, throw: Vector3, struck: bool) {
        let k = &self.k;
        put(player, &k._knocked_tick, tick);
        let knocks: i64 = field(player, &k.knocks).unwrap_or(0);
        put(player, &k.knocks, knocks + 1);
        let speed = f64::from(Vector2::new(throw.x, throw.z).length());
        put(player, &k.last_knock_speed, speed);
        put(player, &k.last_knock_struck, struck);
        put(
            player,
            &k.last_knock_direction,
            Vector3::new(throw.x, 0.0, throw.z).normalized_or_zero(),
        );
        row.velocity = throw;
        row.mode = AIR;
        // Lifted clear, or the motor's ground snap takes the throw straight back on the next tick.
        row.position.y = (f64::from(row.position.y) + 0.05) as f32;
    }
}

/// `WoCourse.confine_to_start` for a shut pen at `start`.
fn confine(at: Vector3, start: Vector3, yaw: f64, size: Vector2) -> Vector3 {
    let basis = Basis::from_axis_angle(Vector3::UP, yaw.to_radians() as f32);
    let mut local = basis.inverse() * (at - start);
    let half = Vector2::new(
        (f64::from(size.x) * 0.5) as f32,
        (f64::from(size.y) * 0.5) as f32,
    );
    let (x, z) = (f64::from(half.x), f64::from(half.y));
    if f64::from(local.x.abs()) > x + 1.0
        || f64::from(local.z.abs()) > z + 1.0
        || local.y.abs() > 6.0
    {
        return at;
    }
    local.x = f64::from(local.x).clamp(-x + 0.3, x - 0.3) as f32;
    local.z = f64::from(local.z).clamp(-z + 0.3, z - 0.3) as f32;
    start + basis * local
}

/// `WoCourse.strike` over the strikes of this tick.
fn strike(feet: Vector3, bolts: &[(Vector3, f64)]) -> Vector3 {
    for &(at, radius) in bolts {
        let away = Vector3::new(feet.x - at.x, 0.0, feet.z - at.z);
        if f64::from(away.length()) > radius {
            continue;
        }
        let push = if f64::from(away.length()) > 0.05 {
            away.normalized()
        } else {
            Vector3::new(1.0, 0.0, 0.0)
        };
        return push * 9.0 + Vector3::new(0.0, 8.0, 0.0);
    }
    Vector3::ZERO
}

#[godot_api]
impl GSSimWipeoutAfter {
    /// Each player's air time before the walk, for [method run] once every move is made: -1 for a row it cannot read.
    #[func]
    fn begin(&self, players: AnyArray) -> PackedFloat64Array {
        crate::calls::hit("GSSimWipeoutAfter.begin");
        let k = &self.k;
        players
            .iter_shared()
            .map(|p| {
                p.try_to::<Obj>()
                    .ok()
                    .and_then(|p| field::<Obj>(&p, &k.controller))
                    .and_then(|c| field::<Obj>(&c, &k.state))
                    .and_then(|s| field::<f64>(&s, &k.airborne_time))
                    .unwrap_or(IN_TICK)
            })
            .collect()
    }

    /// `WoPlayer._after_tick` for [param players] at [param tick] on [param stage], the numbers of the rows left to
    /// the script coming back. [param airborne] is what [method begin] answered before the walk, or empty when this
    /// runs inside the tick: with it, a row is done only if its controller's `after_due` is set, which this clears.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        players: AnyArray,
        stage: Gd<Object>,
        deck: Gd<GSSimCourseDeck>,
        hazards: Gd<GSSimHazards>,
        boxes: Array<Aabb>,
        settling: StringName,
        tick: i64,
        airborne: PackedFloat64Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimWipeoutAfter.run");
        let k = &self.k;
        let late = !airborne.is_empty();
        let mut script = PackedInt32Array::new();
        let course = self.course(stage, tick);
        let (deck, hazards) = (deck.bind(), hazards.bind());
        for (i, player) in players.iter_shared().enumerate() {
            let Ok(mut player) = player.try_to::<Obj>() else {
                continue;
            };
            if late {
                let Some(mut controller) = field::<Obj>(&player, &k.controller) else {
                    continue;
                };
                if !field::<bool>(&controller, &k.after_due).unwrap_or(false) {
                    continue;
                }
                put(&mut controller, &k.after_due, false);
            }
            let before = airborne.get(i).unwrap_or(IN_TICK);
            let done = course.as_ref().and_then(|c| {
                self.row(
                    &mut player,
                    c,
                    &deck,
                    &hazards,
                    &boxes,
                    &settling,
                    tick,
                    before,
                )
            });
            if done.is_none() {
                script.push(i as i32);
            }
        }
        script
    }
}
