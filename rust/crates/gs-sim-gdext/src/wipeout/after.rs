//! `GSSimWipeoutAfter`: what a Wipeout course does to every player after the motor moved them (ladders, the start pen,
//! carry, bounce, wind, lightning, obstacle knocks), for the whole roster in one call. A rule a developer's script
//! replaces on the course (`OWN_*`) is asked of the course instead, in its place in the order.

use crate::course::GSSimCourseDeck;
use crate::hazards::GSSimHazards;
use crate::roster_tick::{field, put};
use godot::builtin::math::ApproxEq;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node, Node3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use std::cell::RefCell;
use std::collections::HashMap;

/// Columns of a player state's packed values.
const MODE: usize = 9;
const GROUND_ID: usize = 10;
const YAW: usize = 12;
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
/// `GSFpsLadderMode`: how long after a jump, and after a jump off a ladder, nothing is grabbed.
const REGRAB_SECONDS: f64 = 0.15;
const REGRAB_TICKS: i64 = 32;
/// `WoCourseIo.NO_BASE`: the map's clock has not started.
const NO_BASE: i64 = -2147483648;
/// The rules of a course a script may have replaced, as the bits of `run`'s `overridden`.
const OWN_PEN: i64 = 1;
const OWN_CARRY: i64 = 2;
const OWN_BOUNCE: i64 = 4;
const OWN_WIND: i64 = 8;
const OWN_STRIKE: i64 = 16;
const OWN_KNOCK: i64 = 32;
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
    after_batched, after_stock, own_tick, sampler, simulate,
    watching, tick_rate, knock_limits, knocks, _knocked_tick, last_knock_speed, last_knock_struck,
    last_knock_direction, current_command,
    // Its state.
    _f, position, velocity, mode, airborne_time, time_since_jump, tick,
    // Its ladder mode.
    volumes, wish, mode_id, reach, _jumped_off_tick,
    // The course.
    _by_collider, pieces, io, instant, gate_closed, _course, doc, gusts, strikes,
    // Its map's movers.
    _movers, base, rate, alive, pose_delta,
    // The roster rows, and the stamp of a sampled command.
    command_stamp,
    // The rules a script may replace.
    confine_to_start, carry, bounce, wind, strike, knock,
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
    d.get(key)?.try_to_relaxed::<T>().ok()
}

/// What the course says this tick, read once for the whole roster.
struct Course {
    stage: Obj,
    by_collider: AnyDictionary,
    pieces: AnyArray,
    /// The bits of the rules the course's own script replaces.
    own: i64,
    /// The hosted map's movers by collider, its clock's start and its tick rate, once that clock runs.
    movers: Option<(AnyDictionary, i64, i64)>,
    /// How each mover asked about moves this tick.
    rides: RefCell<HashMap<i64, Option<Transform3D>>>,
    /// The shut start pen: where it stands, its yaw in degrees and its size.
    pen: Option<(Vector3, f64, Vector2)>,
    /// The wind of this tick.
    wind: Vector3,
    /// Where each strike of this tick lands, and its radius.
    bolts: Vec<(Vector3, f64)>,
}

impl Course {
    /// Where whoever stands on the map's mover `collider` at `at` is carried by it.
    fn ride(&self, k: &Names, collider: i64, at: Vector3, tick: i64) -> Option<Vector3> {
        let (movers, base, rate) = self.movers.as_ref()?;
        let turn = *self.rides.borrow_mut().entry(collider).or_insert_with(|| {
            let mut mover: Obj = movers.get(collider)?.try_to().ok()?;
            if !field::<bool>(&mover, &k.alive)? {
                return None;
            }
            #[cfg(feature = "movers")]
            return Some(crate::map_movers::ride(&mut mover, tick - base, *rate));
            #[cfg(not(feature = "movers"))]
            {
                let mut pose = |t: i64| {
                    mover
                        .call(&k.pose_delta, vslice![t, *rate])
                        .try_to::<Transform3D>()
                        .ok()
                };
                Some(pose(tick - base)? * pose(tick - base - 1)?.affine_inverse())
            }
        });
        turn.map(|turn| turn * at - at)
    }

    /// One of the course's own script rules.
    fn ask<T: FromGodot>(&self, rule: &StringName, args: &[Variant]) -> Option<T> {
        self.stage.clone().call(rule, args).try_to_relaxed().ok()
    }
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
    /// `GSFpsCommand.move`, whose name is a Rust keyword.
    #[init(val = StringName::from("move"))]
    move_name: StringName,
}

impl GSSimWipeoutAfter {
    fn course(&self, stage: Obj, tick: i64, own: i64) -> Option<Course> {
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
        let movers = field::<Obj>(&stage, &k.io).and_then(|io| {
            let base: i64 = field(&io, &k.base)?;
            (base != NO_BASE).then_some(())?;
            Some((field(&io, &k._movers)?, base, field(&io, &k.rate)?))
        });
        let mut course = Course {
            by_collider: field(&stage, &k._by_collider)?,
            pieces: field(&stage, &k.pieces)?,
            own,
            movers,
            rides: RefCell::default(),
            pen,
            wind: Vector3::ZERO,
            bolts: self.bolts(&stage, tick).unwrap_or_default(),
            stage,
        };
        course.wind = if own & OWN_WIND != 0 {
            course.ask(&k.wind, &[tick.to_variant()])?
        } else {
            self.gust(&course.stage, tick).unwrap_or(Vector3::ZERO)
        };
        Some(course)
    }

    /// The wind at `tick`: a gust eases in and out over its first and last second.
    fn gust(&self, stage: &Obj, tick: i64) -> Option<Vector3> {
        let (k, keys) = (&self.k, &self.keys);
        let list: AnyArray = field(stage, &k.gusts)?;
        let mut out = Vector3::ZERO;
        if list.is_empty() {
            return Some(out);
        }
        let ease = field::<i64>(stage, &k.tick_rate)? as f64;
        for gust in list.iter_shared() {
            let gust: AnyDictionary = gust.try_to().ok()?;
            let (from, to): (i64, i64) = (read(&gust, &keys.from)?, read(&gust, &keys.to)?);
            if tick < from || tick >= to {
                continue;
            }
            let dir: Vector2 = read(&gust, &keys.dir)?;
            let strength: f64 = read(&gust, &keys.strength)?;
            let envelope = (((tick - from) as f64) / ease)
                .min(((to - tick) as f64) / ease)
                .min(1.0);
            out += Vector3::new(dir.x, 0.0, dir.y) * strength as f32 * envelope as f32;
        }
        Some(out)
    }

    /// Where the strikes of `tick` land, and their radii.
    fn bolts(&self, stage: &Obj, tick: i64) -> Option<Vec<(Vector3, f64)>> {
        let keys = &self.keys;
        let list: AnyArray = field(stage, &self.k.strikes)?;
        let mut bolts = Vec::new();
        for bolt in list.iter_shared() {
            let bolt: AnyDictionary = bolt.try_to().ok()?;
            if read::<i64>(&bolt, &keys.tick)? == tick {
                bolts.push((read(&bolt, &keys.at)?, read(&bolt, &keys.radius)?));
            }
        }
        Some(bolts)
    }

    /// The piece under `ground_id`: its number and itself.
    fn piece(&self, course: &Course, ground_id: i64) -> Option<(usize, AnyDictionary)> {
        let found: AnyArray = course.by_collider.get(ground_id)?.try_to().ok()?;
        let index = usize::try_from(found.get(0)?.try_to::<i64>().ok()?).ok()?;
        let piece = course.pieces.get(index)?.try_to().ok()?;
        Some((index, piece))
    }

    /// The ladder part of a row (`GSFpsLadderMode.update`): the boxes and the wish are spent here.
    fn ladder(
        &self,
        player: &Obj,
        controller: &Obj,
        state: &Obj,
        f: &[f64],
        boxes: &Array<Aabb>,
        row: &mut Row,
    ) -> Option<()> {
        let k = &self.k;
        let mut ladder: Obj = field(player, &k.ladder)?;
        put(&mut ladder, &k.volumes, boxes.clone());
        if boxes.is_empty() {
            return Some(());
        }
        put(&mut ladder, &k.wish, Vector3::ZERO);
        let mode_id: i64 = field(&ladder, &k.mode_id)?;
        if mode_id < 0 || row.mode == mode_id || row.mode == NOCLIP {
            return Some(());
        }
        let motor: Obj = field(controller, &k.motor)?;
        let tunables: Obj = field(&motor, &k.tunables)?;
        let radius: f64 = field(&tunables, &k.radius)?;
        let stand: f64 = field(&tunables, &k.stand_height)?;
        let crouch: f64 = field(&tunables, &k.crouch_height)?;
        let reach: f64 = field(&ladder, &k.reach)?;
        let height = stand + (crouch - stand) * f[CROUCH].clamp(0.0, 1.0);
        let side = (radius + reach) as f32;
        let feet = row.position;
        let from = feet - Vector3::new(side, 0.0, side);
        let to = from
            + Vector3::new(
                ((radius + reach) * 2.0) as f32,
                height as f32,
                ((radius + reach) * 2.0) as f32,
            );
        // `AABB.intersects`: a shared face is not a touch.
        let touched = boxes.iter_shared().find(|b| {
            let (p, q) = (b.position, b.position + b.size);
            p.x < to.x && q.x > from.x && p.y < to.y && q.y > from.y && p.z < to.z && q.z > from.z
        });
        let Some(touched) = touched.filter(|b| b.size != Vector3::ZERO) else {
            return Some(());
        };
        if field::<f64>(state, &k.time_since_jump)? < REGRAB_SECONDS
            || field::<i64>(state, &k.tick)? - field::<i64>(&ladder, &k._jumped_off_tick)?
                < REGRAB_TICKS
        {
            return Some(());
        }
        let intent = field::<Obj>(controller, &k.current_command)
            .and_then(|command| field::<Vector2>(&command, &self.move_name))
            .map_or(Vector3::ZERO, |go| {
                let view = Basis::from_axis_angle(Vector3::UP, f[YAW] as f32);
                let wish = view.col_a() * go.x - view.col_c() * go.y;
                Vector3::new(wish.x, 0.0, wish.z).normalized_or_zero()
            });
        let out = away(touched.position, touched.size, feet);
        let into = -Vector3::new(row.velocity.x, 0.0, row.velocity.z).dot(out);
        let top = f64::from(touched.position.y) + f64::from(touched.size.y) - 0.3;
        let pushing = f64::from(-intent.dot(out)) > 0.5 && f64::from(feet.y) < top;
        if (row.mode != GROUND && row.velocity.y < 0.0) || f64::from(into) > 0.25 || pushing {
            row.mode = mode_id;
            row.velocity = Vector3::ZERO;
        }
        Some(())
    }

    /// Does one player's after-move.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        player: &mut Obj,
        course: Option<&Course>,
        deck: &Gd<GSSimCourseDeck>,
        hazards: &Gd<GSSimHazards>,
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
        let watching: bool = field(player, &k.watching)?;
        // Watching, settling under the load cover, or on no course: nothing acts on them.
        let course = course.filter(|c| {
            !watching
                && !node.has_meta(settling)
                && field::<Obj>(player, &k.stage)
                    .is_some_and(|own| own.instance_id() == c.stage.instance_id())
        });
        let Some(course) = course else {
            node.set_global_position(row.position);
            return Some(());
        };
        let was = (row.position, row.velocity, row.mode);
        let _ = self.ladder(player, &controller, &state, f, boxes, &mut row);

        let held = if course.own & OWN_PEN != 0 {
            course.ask(&k.confine_to_start, &[row.position.to_variant()])
        } else {
            course
                .pen
                .map(|(at, yaw, size)| confine(row.position, at, yaw, size))
        };
        if let Some(held) = held.filter(|held| !held.approx_eq(&row.position)) {
            row.position = held;
            row.velocity.x = 0.0;
            row.velocity.z = 0.0;
        }

        let ground_id = ((f[GROUND_ID + 1] as i64) << 32) | f[GROUND_ID] as i64;
        if row.mode == GROUND && ground_id != 0 {
            self.ground(course, deck, ground_id, tick, &mut row);
        }

        if course.wind != Vector3::ZERO {
            let rate: i64 = field(player, &k.tick_rate)?;
            let hold: f32 = if row.mode == GROUND { 0.5 } else { 1.0 };
            row.velocity += course.wind * hold * (1.0 / rate.max(1) as f64) as f32;
        }

        let bolt = if course.own & OWN_STRIKE != 0 {
            course
                .ask(&k.strike, &[row.position.to_variant(), tick.to_variant()])
                .unwrap_or(Vector3::ZERO)
        } else {
            strike(row.position, &course.bolts)
        };
        if bolt != Vector3::ZERO {
            self.knocked(player, &mut row, tick, bolt, true);
        }
        if tick - field::<i64>(player, &k._knocked_tick)? > KNOCK_GAP {
            let p = row.position;
            let limits: Vector3 = field(player, &k.knock_limits)?;
            let crouched = f[CROUCH] > CROUCHED;
            let thrown = if course.own & OWN_KNOCK != 0 {
                let asked = [
                    p.to_variant(),
                    crouched.to_variant(),
                    tick.to_variant(),
                    limits.to_variant(),
                ];
                course.ask(&k.knock, &asked).unwrap_or(Vector3::ZERO)
            } else {
                let thrown = hazards.bind().table.knock(
                    Vec3::new(p.x, p.y, p.z),
                    crouched,
                    tick,
                    Vec3::new(limits.x, limits.y, limits.z),
                );
                Vector3::new(thrown.x, thrown.y, thrown.z)
            };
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
                let time = if row.mode == AIR {
                    airborne + delta
                } else {
                    0.0
                };
                put(&mut state, &k.airborne_time, time);
            }
        }
        node.set_global_position(row.position);
        Some(())
    }

    /// Whoever stands on a piece rides it and is thrown up by a bouncer.
    fn ground(
        &self,
        course: &Course,
        deck: &Gd<GSSimCourseDeck>,
        ground_id: i64,
        tick: i64,
        row: &mut Row,
    ) {
        let (k, keys) = (&self.k, &self.keys);
        let piece = self.piece(course, ground_id);
        let moved = if course.own & OWN_CARRY != 0 {
            let asked = [
                ground_id.to_variant(),
                row.position.to_variant(),
                tick.to_variant(),
            ];
            course.ask(&k.carry, &asked)
        } else {
            piece.as_ref().and_then(|(index, piece)| {
                read::<bool>(piece, &keys.carrier)?.then_some(())?;
                if course.movers.is_some() && read::<GString>(piece, &keys.kind)? == "world" {
                    return course.ride(k, ground_id, row.position, tick);
                }
                let p = row.position;
                // Borrowed only here: a script's rule may ask the deck and the hazards itself.
                let moved = deck
                    .bind()
                    .deck
                    .carry(*index, Vec3::new(p.x, p.y, p.z), tick);
                Some(Vector3::new(moved.x, moved.y, moved.z))
            })
        };
        if let Some(moved) = moved {
            row.position += moved;
        }
        let up = if course.own & OWN_BOUNCE != 0 {
            course.ask(&k.bounce, &[ground_id.to_variant()])
        } else {
            piece.and_then(|(_, piece)| {
                (read::<GString>(&piece, &keys.kind)? == "bouncer").then_some(())?;
                read::<AnyDictionary>(&piece, &keys.spec)?
                    .get(&keys.power)?
                    .try_to_relaxed::<f64>()
                    .ok()
            })
        };
        if let Some(up) = up.filter(|&up| up > 0.0) {
            row.velocity.y = up as f32;
            row.mode = AIR;
        }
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

/// `GSFpsLadderMode`'s way out of a ladder's box: across its thin side, to where `feet` are.
fn away(at: Vector3, size: Vector3, feet: Vector3) -> Vector3 {
    let centre = at + size * 0.5;
    let sign = |d: f32| if d != 0.0 { d.signum() } else { 1.0 };
    if size.x < size.z {
        Vector3::new(sign(feet.x - centre.x), 0.0, 0.0)
    } else {
        Vector3::new(0.0, 0.0, sign(feet.z - centre.z))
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
    /// Before the world's one walk, a row a player: `[on, airborne]`. `on` is 0 for a player the walk leaves out;
    /// `airborne` is the air time before the walk, for [method run] once every move is made (-1 for a row it cannot
    /// read). A player with a sampler has its keys read (`read_keys`); one whose `own_tick` says a script replaced
    /// `simulate` is ticked through it here and left out of the walk. [param batched] leaves the stock after-moves due,
    /// until [method release].
    #[func]
    pub(super) fn gather(
        &self,
        players: AnyArray,
        batched: bool,
        tick: i64,
        delta: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimWipeoutAfter.gather");
        let k = &self.k;
        let (mut on, mut airborne) = (PackedByteArray::new(), PackedFloat64Array::new());
        for p in players.iter_shared() {
            let mut walks = false;
            let mut air = IN_TICK;
            if let Ok(mut player) = p.try_to::<Obj>()
                && let Some(mut controller) = field::<Obj>(&player, &k.controller)
            {
                let stock = field(&player, &k.after_stock).unwrap_or(false);
                put(&mut controller, &k.after_batched, batched && stock);
                air = field::<Obj>(&controller, &k.state)
                    .and_then(|s| field::<f64>(&s, &k.airborne_time))
                    .unwrap_or(IN_TICK);
                walks = player
                    .clone()
                    .try_cast::<Node>()
                    .map_or(true, |n| !n.is_inside_tree() || n.can_process());
                if walks && field(&player, &k.own_tick).unwrap_or(false) {
                    player.call(&k.simulate, &[tick.to_variant(), delta.to_variant()]);
                    walks = false;
                } else if walks && field::<Obj>(&player, &k.sampler).is_some() {
                    super::walk::keys(self, &player, delta);
                }
            }
            on.push(u8::from(walks));
            airborne.push(air);
        }
        varray![&on, &airborne]
    }

    /// The whole tick of [param players], who are seated in [param rows] (gs-player-controller's roster rows) in this order:
    /// [method gather], the one walk, [method run] on [param stage] (nothing on it acts while it, its deck or its hazards
    /// are null) and [method release]. Nobody moves while the rows are not ready.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn step(
        &self,
        rows: Gd<Object>,
        players: AnyArray,
        stage: Option<Gd<Object>>,
        deck: Option<Gd<GSSimCourseDeck>>,
        hazards: Option<Gd<GSSimHazards>>,
        boxes: Array<Aabb>,
        settling: StringName,
        tick: i64,
        delta: f64,
        overridden: i64,
    ) {
        crate::calls::hit("GSSimWipeoutAfter.step");
        let mut rows = rows;
        let Some(gathered) = super::walk::advance(
            self,
            &mut rows,
            players.clone(),
            stage.is_some(),
            tick,
            delta,
        ) else {
            return;
        };
        if let (Some(stage), Some(deck), Some(hazards)) = (stage, deck, hazards) {
            self.run(
                players.clone(),
                Some(stage),
                deck,
                hazards,
                boxes,
                settling,
                tick,
                gathered.at(1).to(),
                overridden,
            );
        }
        self.release(players);
    }

    /// The keys of the player at this machine: its `sampler` read once, the command given to `command_stamp` when there
    /// is one, then applied to its controller.
    #[func]
    pub(super) fn keys(&self, player: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimWipeoutAfter.keys");
        let k = &self.k;
        let (Some(sampler), Some(controller)) = (
            field::<Obj>(&player, &k.sampler),
            field::<Obj>(&player, &k.controller),
        ) else {
            return;
        };
        let sampled = super::walk::sample(sampler, delta);
        if let Some(stamp) =
            field::<Callable>(&player, &k.command_stamp).filter(|stamp| stamp.is_valid())
        {
            let client = stamp.object().filter(|client| {
                stamp.method_name().is_some_and(|name| name == "_stamp")
                    && crate::stock::Stock::new("wo_client.gd", &["_stamp"]).extends(client)
            });
            if let Some(mut client) = client
                && let Ok(view) = client
                    .get("_frame")
                    .try_to::<Gd<super::view::GSSimWipeoutView>>()
            {
                if let Ok(command) = sampled.try_to::<Obj>() {
                    view.bind().buttons(&mut client, &command);
                }
            } else {
                stamp.call(std::slice::from_ref(&sampled));
            }
        }
        crate::controller_turn::give(&controller, &sampled);
    }

    /// After [method run]: a tick run outside the world's walk (a client's prediction) does its after-move at once.
    #[func]
    fn release(&self, players: AnyArray) {
        crate::calls::hit("GSSimWipeoutAfter.release");
        let k = &self.k;
        for p in players.iter_shared() {
            let Ok(player) = p.try_to::<Obj>() else {
                continue;
            };
            if let Some(mut controller) = field::<Obj>(&player, &k.controller) {
                put(&mut controller, &k.after_batched, false);
            }
        }
    }

    /// The after-move of [param players] at [param tick] on [param stage]. [param airborne] is what [method gather]
    /// answered before the walk, or empty when this runs inside the tick: with it, a row is done only if its
    /// controller's `after_due` is set, which this clears. [param overridden] has a bit for each rule the course's
    /// script replaces: 1 the pen, 2 carry, 4 bounce, 8 wind, 16 lightning, 32 knocks.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run(
        &self,
        players: AnyArray,
        stage: Option<Gd<Object>>,
        deck: Gd<GSSimCourseDeck>,
        hazards: Gd<GSSimHazards>,
        boxes: Array<Aabb>,
        settling: StringName,
        tick: i64,
        airborne: PackedFloat64Array,
        overridden: i64,
    ) {
        crate::calls::hit("GSSimWipeoutAfter.run");
        let k = &self.k;
        let late = !airborne.is_empty();
        let course = stage.and_then(|stage| self.course(stage, tick, overridden));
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
            let _ = self.row(
                &mut player,
                course.as_ref(),
                &deck,
                &hazards,
                &boxes,
                &settling,
                tick,
                before,
            );
        }
    }

    /// `WoCourse.wind`: the push of every gust blowing at [param tick] on [param stage].
    #[func]
    fn wind(&self, stage: Gd<Object>, tick: i64) -> Vector3 {
        crate::calls::hit("GSSimWipeoutAfter.wind");
        self.gust(&stage, tick).unwrap_or(Vector3::ZERO)
    }

    /// `WoCourse.strike`: the throw of a strike landing at [param tick] near [param feet], or zero.
    #[func]
    fn strike(&self, stage: Gd<Object>, feet: Vector3, tick: i64) -> Vector3 {
        crate::calls::hit("GSSimWipeoutAfter.strike");
        strike(feet, &self.bolts(&stage, tick).unwrap_or_default())
    }
}
