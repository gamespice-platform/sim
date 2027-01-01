//! `GSSimCourseTick`: a movement course's work around its players' moves: what the map does to each of them after the move
//! (Airdrift: the volumes, the swim and ladder modes, the timer's rules, the body's place) and the figures filed about it.
//!
//! [method GSSimCourseTick.moved] is connected straight to a controller's `simulated`, so a served row, a client's replay
//! and a suite's own tick all run here. Between [method GSSimCourseTick.open] and [method GSSimCourseTick.close] the rows
//! wait and are done in one pass. A script is called only for a row whose class overrides a step, and by the rows
//! something rare happens to: a push or a belt goes through the motor's own sweep, a mode is asked by a player standing
//! in its volume, an admin's help is marked by the player.
//!
//! Nothing here is borrowed while a script runs: an event may teleport a player and start another tick.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::player_controller::queries::GSSimBodyQueries;
use crate::roster_tick::{field, put};
use crate::stock::Stock;
use crate::zones::{GSSimHullRider, GSSimHullVolumes, gd, hull_of, v3};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_zones::{Body, CARRIED, FALLS, HURTS, Hull, PUSHED, Rules, SANK};

/// Columns of a player state's packed values.
const MODE: usize = 9;
const CROUCH: usize = 30;
const COLUMNS: usize = 31;
/// `GSFpsState.Mode`.
const GROUND: i64 = 0;
const AIR: i64 = 1;
const NOCLIP: i64 = 2;

/// `AirdriftMapMechanics.Event`.
const EVENT_NONE: i64 = 0;
const EVENT_SANK: i64 = 1;
const EVENT_HURT: i64 = 2;

/// The steps a player's own class may take over: the whole of it, by either name, or one part.
static PLAYER: Stock = Stock::new(
    "airdrift_player.gd",
    &["_on_simulated", "_after_move", "_ask_modes", "_settle"],
);
/// The game, which says whether anything in the world moves by itself.
static WORLD: Stock = Stock::new("airdrift_game_state.gd", &["world_is_static"]);
const OWN_SIMULATED: u32 = 1;
const OWN_AFTER_MOVE: u32 = 2;
const OWN_ASK_MODES: u32 = 4;
const OWN_SETTLE: u32 = 8;
static MECHANICS: Stock = Stock::new("airdrift_map_mechanics.gd", &["simulate"]);
static SWIM: Stock = Stock::new("gs_fps_swim_mode.gd", &["update", "is_in"]);
static LADDER: Stock = Stock::new("airdrift_ladder_mode.gd", &["update"]);

/// How long after any jump, seconds, and after a jump off a ladder, ticks, a ladder takes nobody.
const LADDER_JUMP_SEC: f64 = 0.15;
const LADDER_JUMP_TICKS: i64 = 32;
/// How fast somebody on the ground walks into a ladder to be put on it: 10 units a second, in metres.
const LADDER_PUSH: f64 = 10.0 * 0.01905;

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

pub(crate) use names;

names! {
    // A player.
    controller, mechanics, rider, replay, swim, ladder, timer, movement_style, prespeed_limit, _assisted, is_bot,
    map_event, _on_simulated, _after_move, _ask_modes, _settle, _on_admin_help, _helped_by, taint, world_is_static,
    // Its controller.
    motor, state, stats, tick_rate, static_world, tunables, radius, stand_height, crouch_height, gravity,
    _f, tick, time_since_jump, _jumped_off_tick, velocity, modifiers, set_mode,
    // Its rider, its modes and its timer.
    native, last_index, waist, reach, mode_id, update, _inside, _effects, kind, track, number,
    // The map's volumes.
    _make_twin, pushes, conveyors, hurt, blocks, reindexed, simulate, water, ladders, lethal_damage,
    // The figures.
    jumps, perfect_jumps, strafes, max_speed, base_tunables,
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

/// Horizontal unit vector from the face of the ladder `on` out toward `feet`. A ladder is thin: its normal is the short
/// horizontal axis.
fn away_from(on: &Hull, feet: Vector3) -> Vector3 {
    let out = |axis: usize, at: f32| {
        if at - (on.position[axis] + on.size[axis] * 0.5) < 0.0 {
            -1.0
        } else {
            1.0
        }
    };
    if on.size[0] < on.size[2] {
        Vector3::new(out(0, feet.x), 0.0, 0.0)
    } else {
        Vector3::new(0.0, 0.0, out(2, feet.z))
    }
}

/// `GSTimerRules.clamp_prespeed`: the horizontal speed held to `limit`.
fn clamp_speed(v: Vector3, limit: f64) -> Vector3 {
    let speed = f64::from(Vector2::new(v.x, v.z).length());
    if limit <= 0.0 || speed <= limit || speed <= 0.0 {
        return v;
    }
    let scale = limit / speed;
    Vector3::new(
        (f64::from(v.x) * scale) as f32,
        v.y,
        (f64::from(v.z) * scale) as f32,
    )
}

/// One map's numbers, read again when the map or one of its lists changes.
#[derive(Default)]
struct Course {
    mechanics: Option<InstanceId>,
    /// The map's class has a `simulate` of its own, asked for every row.
    asks: bool,
    volumes: Option<Gd<GSSimHullVolumes>>,
    /// The lengths of the lists `volumes` was written from, and how often the script said one was edited in place.
    lists: [i64; 6],
    water: Vec<Aabb>,
    ladders: Vec<Hull>,
    lethal: f64,
}

/// The game's own constants, in the order [method GSSimCourseTick.set_rules] takes them.
#[derive(Clone, Copy, Default)]
struct Numbers {
    touch_below: f64,
    block_reach: f64,
    speed_limit: i64,
    start: i64,
    metres: f64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCourseTick {
    #[init(val = Names::new())]
    k: Names,
    /// The motor's own sweep.
    #[init(val = GSSimBodyQueries::new_gd())]
    queries: Gd<GSSimBodyQueries>,
    numbers: Cell<Numbers>,
    course: RefCell<Rc<Course>>,
    /// Between open and close: the course was read this tick.
    fresh: Cell<bool>,
    /// Between open and close with no live hulls: moved players wait in `movers`.
    waits: Cell<bool>,
    movers: RefCell<Vec<Obj>>,
}

/// A player's parts, looked up once a row.
struct Row {
    player: Obj,
    controller: Obj,
    motor: Obj,
    state: Obj,
}

impl GSSimCourseTick {
    /// The course of `mechanics`, read again when anything it holds has changed.
    fn take(&self, mechanics: Option<&Obj>) -> Rc<Course> {
        let k = &self.k;
        let held = self.course.borrow().clone();
        let id = mechanics.map(Gd::instance_id);
        if self.fresh.get() && held.mechanics == id {
            return held;
        }
        let made = match mechanics {
            None if held.mechanics.is_none() => return held,
            None => Course::default(),
            Some(m) => {
                let size = |name: &StringName| {
                    field::<AnyArray>(m, name).map_or(0, |list| list.len() as i64)
                };
                let lists = [
                    size(&k.pushes),
                    size(&k.gravity),
                    size(&k.conveyors),
                    size(&k.hurt),
                    size(&k.blocks),
                    field(m, &k.reindexed).unwrap_or(0),
                ];
                let volumes = if held.mechanics == id && held.lists == lists {
                    held.volumes.clone()
                } else {
                    m.clone()
                        .call(&k._make_twin, &[])
                        .try_to::<Option<Gd<GSSimHullVolumes>>>()
                        .ok()
                        .flatten()
                };
                let lethal: f64 = field(m, &k.lethal_damage).unwrap_or(0.0);
                let water: Array<Aabb> = field(m, &k.water).unwrap_or_default();
                let ladders: Array<Aabb> = field(m, &k.ladders).unwrap_or_default();
                if held.mechanics == id
                    && held.volumes == volumes
                    && held.lethal == lethal
                    && held.water.len() == water.len()
                    && held.ladders.len() == ladders.len()
                {
                    return held;
                }
                Course {
                    mechanics: id,
                    asks: MECHANICS.own(m) != 0,
                    volumes,
                    lists,
                    water: water.iter_shared().collect(),
                    ladders: ladders.iter_shared().map(hull_of).collect(),
                    lethal,
                }
            }
        };
        let made = Rc::new(made);
        *self.course.borrow_mut() = made.clone();
        made
    }

    /// Moves the state by `velocity` for one tick through the motor's own sweep, leaving the player's own velocity as it
    /// was: a base velocity is not the player's.
    fn displace(&self, motor: &mut Obj, state: &mut Obj, velocity: Vector3, delta: f64) {
        let k = &self.k;
        let own: Vector3 = crate::fps_state::field(state, "velocity").unwrap_or_default();
        put(state, &k.velocity, velocity);
        self.queries.bind().slide(motor, state, delta);
        put(state, &k.velocity, own);
    }

    /// Lifts a grounded player off the floor before an upward push.
    fn lift(&self, motor: &mut Obj, state: &Obj, push: Vector3) {
        let k = &self.k;
        let grounded = columns(state, k).is_some_and(|f| f.as_slice()[MODE] as i64 == GROUND);
        if push.y > 0.0 && grounded {
            motor.call(&k.set_mode, &[state.to_variant(), AIR.to_variant()]);
        }
    }

    /// One tick of the map's volumes on a moved state: an event, its index left in the rider's `last_index`.
    #[allow(clippy::too_many_arguments)]
    fn ride_volumes(
        &self,
        volumes: Option<&Gd<GSSimHullVolumes>>,
        lethal: f64,
        rider: &mut Obj,
        motor: &mut Obj,
        state: &mut Obj,
        delta: f64,
    ) -> Option<i64> {
        let k = &self.k;
        let f = columns(state, k)?;
        let f = f.as_slice();
        let held: Option<Gd<GSSimHullRider>> = field(rider, &k.native)?;
        let Some(volumes) = volumes.filter(|_| f[MODE] as i64 != NOCLIP) else {
            if held.is_some() {
                put(rider, &k.native, Variant::nil());
            }
            return Some(EVENT_NONE);
        };
        let mut native = held.unwrap_or_else(|| {
            let made = GSSimHullRider::new_gd();
            put(rider, &k.native, made.clone());
            made
        });
        let numbers = self.numbers.get();
        let tunables: Obj = field(motor, &k.tunables)?;
        let radius: f64 = field(&tunables, &k.radius)?;
        let height = height_at(
            field(&tunables, &k.stand_height)?,
            field(&tunables, &k.crouch_height)?,
            f[CROUCH],
        );
        // A little under the feet as well: a trigger lying ON the floor (surf_fruits' pushes are 1-unit sheets) is touched
        // by a player standing on it, and a box test of the hull alone only grazes it.
        let below = numbers.touch_below;
        let feet = at(f, 0);
        let hull = hull_of(Aabb::new(
            feet - Vector3::new(radius as f32, below as f32, radius as f32),
            Vector3::new(
                (radius * 2.0) as f32,
                (height + below) as f32,
                (radius * 2.0) as f32,
            ),
        ));
        let rules = Rules {
            lethal,
            gravity: field(&tunables, &k.gravity)?,
            delta,
        };
        let block_reach = radius * numbers.block_reach;
        // The hull is the one the tick began with; the feet and the footing are read again after every sweep.
        let body = |state: &Obj, radius: f64| -> Option<Body> {
            let f = columns(state, k)?;
            Some(Body {
                hull,
                feet: v3(at(f.as_slice(), 0)),
                radius,
                block_reach,
                grounded: f.as_slice()[MODE] as i64 == GROUND,
            })
        };
        let tick: i64 = field(state, &k.tick)?;
        let start = body(state, radius)?;
        let mut did = native
            .bind_mut()
            .rider
            .step(&volumes.bind().volumes, &start, tick, &rules);
        if did & PUSHED != 0 {
            let (impulses, base, carry) = {
                let n = native.bind();
                (
                    n.rider.impulses.clone(),
                    gd(n.rider.base),
                    gd(n.rider.carry),
                )
            };
            for push in impulses.into_iter().map(gd) {
                let v: Vector3 = crate::fps_state::field(state, "velocity")?;
                put(state, &k.velocity, v + push);
                self.lift(motor, state, push);
            }
            if base != Vector3::ZERO {
                self.lift(motor, state, base);
                self.displace(motor, state, base, delta);
            } else if carry != Vector3::ZERO {
                // Out of it this tick: the base velocity becomes the player's own, which is what makes a booster a
                // booster rather than a moving walkway.
                let v: Vector3 = crate::fps_state::field(state, "velocity")?;
                put(state, &k.velocity, v + carry);
            }
            let moved = body(state, radius)?;
            did = native
                .bind_mut()
                .rider
                .rest(&volumes.bind().volumes, &moved, &rules);
        }
        if did & FALLS != 0 {
            let fall = native.bind().rider.fall;
            let mut v: Vector3 = crate::fps_state::field(state, "velocity")?;
            v.y = (f64::from(v.y) + fall) as f32;
            put(state, &k.velocity, v);
        }
        if did & CARRIED != 0 {
            let belt = gd(native.bind().rider.belt);
            self.displace(motor, state, belt, delta);
            if did & HURTS == 0 {
                let moved = body(state, block_reach)?;
                did |= native
                    .bind_mut()
                    .rider
                    .block(&volumes.bind().volumes, &moved, delta);
            }
        }
        if did & (HURTS | SANK) == 0 {
            return Some(EVENT_NONE);
        }
        let last = native.bind().rider.last;
        put(rider, &k.last_index, last);
        Some(if did & HURTS != 0 {
            EVENT_HURT
        } else {
            EVENT_SANK
        })
    }

    /// The swim and the ladder mode, asked for a player standing in one of their volumes. A ladder wins over water, as in
    /// the engine these maps are from: surf_life_of_duck's climb-out pit is four ladder walls over water, and with water
    /// asked last a climber was put back to swimming every tick.
    fn ask_modes(&self, course: &Course, row: &mut Row) -> Option<()> {
        let k = &self.k;
        if course.water.is_empty() && course.ladders.is_empty() {
            return Some(());
        }
        let f = columns(&row.state, k)?;
        let feet = at(f.as_slice(), 0);
        let mode = f.as_slice()[MODE] as i64;
        let mut ladder: Obj = field(&row.player, &k.ladder)?;
        let climbs: i64 = field(&ladder, &k.mode_id)?;
        let args = [row.motor.to_variant(), row.state.to_variant()];
        if !course.water.is_empty() && mode != climbs {
            let mut swim: Obj = field(&row.player, &k.swim)?;
            let waist: f64 = field(&swim, &k.waist)?;
            let enters = mode != NOCLIP
                && field(&swim, &k.mode_id) != Some(mode)
                && inside(&course.water, feet + Vector3::UP * waist as f32);
            if enters || SWIM.own(&swim) != 0 {
                swim.call(&k.update, &args);
            }
        }
        if course.ladders.is_empty() {
            return Some(());
        }
        if LADDER.own(&ladder) == 0 {
            let mode = columns(&row.state, k)?.as_slice()[MODE] as i64;
            if climbs < 0 || mode == climbs || mode == NOCLIP {
                return Some(());
            }
            let tunables: Obj = field(&row.motor, &k.tunables)?;
            let reach: f64 = field(&ladder, &k.reach)?;
            let side = field::<f64>(&tunables, &k.radius)? + reach;
            let height = height_at(
                field(&tunables, &k.stand_height)?,
                field(&tunables, &k.crouch_height)?,
                f.as_slice()[CROUCH],
            );
            let hull = hull_of(Aabb::new(
                feet - Vector3::new(side as f32, 0.0, side as f32),
                Vector3::new((side * 2.0) as f32, height as f32, (side * 2.0) as f32),
            ));
            let Some(on) = course.ladders.iter().find(|b| b.intersects(&hull)) else {
                return Some(());
            };
            // A jump at the foot of a ladder, or off it, is a jump.
            let since: f64 = field(&row.state, &k.time_since_jump)?;
            let tick: i64 = field(&row.state, &k.tick)?;
            let jumped: i64 = field(&ladder, &k._jumped_off_tick)?;
            if since < LADDER_JUMP_SEC || tick - jumped < LADDER_JUMP_TICKS {
                return Some(());
            }
            let v: Vector3 = field(&row.state, &k.velocity)?;
            let into = -v.dot(away_from(on, feet));
            if (mode != GROUND && v.y < 0.0) || f64::from(into) > LADDER_PUSH {
                row.motor
                    .call(&k.set_mode, &[row.state.to_variant(), climbs.to_variant()]);
                put(&mut row.state, &k.velocity, Vector3::ZERO);
            }
            return Some(());
        }
        ladder.call(&k.update, &args);
        Some(())
    }

    /// Puts the body where the tick left it, and holds it to its timer's rules.
    fn settle(&self, row: &mut Row) -> Option<()> {
        let k = &self.k;
        let f = columns(&row.state, k)?;
        if let Ok(mut body) = row.player.clone().try_cast::<Node3D>() {
            body.set_global_position(at(f.as_slice(), 0));
        }
        let mut timer: Obj = field::<Option<Obj>>(&row.player, &k.timer)??;
        // An admin's help makes the run assisted every tick it is on; the player reads which help it is, and logs it, only
        // when the state's modifiers change.
        if row.state.get(&k.modifiers) != row.player.get(&k._helped_by) {
            row.player.call(&k._on_admin_help, &[]);
        } else if field(&row.player, &k._assisted).unwrap_or(false) {
            timer.call(&k.taint, &[]);
        }
        let numbers = self.numbers.get();
        let limit = field::<Option<Obj>>(&row.player, &k.movement_style)
            .flatten()
            .and_then(|s| field::<f64>(&s, &k.prespeed_limit))
            .unwrap_or(0.0);
        if limit > 0.0 && self.in_zone(&timer, numbers.start) {
            self.hold(&mut row.state, limit * numbers.metres);
        }
        let zone = field::<AnyDictionary>(&timer, &k._effects)?
            .get(numbers.speed_limit)?
            .try_to::<Option<Obj>>()
            .ok()??;
        self.hold(&mut row.state, field(&zone, &k.number)?);
        Some(())
    }

    /// Holds a state's horizontal speed to `limit`; none when it is not above 0.
    fn hold(&self, state: &mut Obj, limit: f64) {
        let Some(v) = crate::fps_state::field::<Vector3>(state, "velocity") else {
            return;
        };
        let held = clamp_speed(v, limit);
        if held != v {
            put(state, &self.k.velocity, held);
        }
    }

    /// `GSTimer.in_zone`: whether the timer is in a zone of `kind` on its own track.
    fn in_zone(&self, timer: &Obj, kind: i64) -> bool {
        let k = &self.k;
        let track: Option<i64> = field(timer, &k.track);
        field::<AnyDictionary>(timer, &k._inside).is_some_and(|zones| {
            zones.iter_shared().any(|(_, zone)| {
                zone.try_to::<Obj>().is_ok_and(|z| {
                    field(&z, &k.kind) == Some(kind) && field::<i64>(&z, &k.track) == track
                })
            })
        })
    }

    /// Everything that follows a player's move. `is_static` is the game's answer, or None to ask the player's parent.
    fn finish_row(&self, player: &Obj, is_static: Option<bool>, own: u32) -> Option<()> {
        let k = &self.k;
        let controller: Obj = field(player, &k.controller)?;
        let mut row = Row {
            player: player.clone(),
            motor: field(&controller, &k.motor)?,
            state: field(&controller, &k.state)?,
            controller,
        };
        let is_static = is_static.or_else(|| {
            let mut world = player.clone().try_cast::<Node>().ok()?.get_parent()?;
            if WORLD.extends(&world) && WORLD.own(&world) == 0 {
                let props = world.get("props").try_to::<Option<Obj>>().ok().flatten();
                return Some(props.is_none() && !world.get("hulls_live").booleanize());
            }
            if !world.has_method(&k.world_is_static) {
                return None;
            }
            world.call(&k.world_is_static, &[]).try_to::<bool>().ok()
        });
        if let Some(is_static) = is_static {
            put(&mut row.motor, &k.static_world, is_static);
        }
        let mechanics = field::<Option<Obj>>(player, &k.mechanics).flatten();
        let replays = field::<Option<Obj>>(player, &k.replay).flatten().is_some();
        if let Some(mut mechanics) = mechanics.filter(|_| !replays) {
            let course = self.take(Some(&mechanics));
            let rate: i64 = field(&row.controller, &k.tick_rate)?;
            let delta = 1.0 / rate.max(1) as f64;
            let mut rider: Obj = field(player, &k.rider)?;
            let event = if course.asks {
                mechanics
                    .call(
                        &k.simulate,
                        &[
                            rider.to_variant(),
                            row.motor.to_variant(),
                            row.state.to_variant(),
                            delta.to_variant(),
                        ],
                    )
                    .try_to_relaxed::<i64>()
                    .unwrap_or(EVENT_NONE)
            } else {
                self.ride_volumes(
                    course.volumes.as_ref(),
                    course.lethal,
                    &mut rider,
                    &mut row.motor,
                    &mut row.state,
                    delta,
                )
                .unwrap_or(EVENT_NONE)
            };
            if own & OWN_ASK_MODES != 0 {
                row.player.call(&k._ask_modes, &[row.state.to_variant()]);
            } else {
                self.ask_modes(&course, &mut row);
            }
            if event != EVENT_NONE {
                let last: i64 = field(&rider, &k.last_index).unwrap_or(-1);
                row.player
                    .emit_signal(&k.map_event, &[event.to_variant(), last.to_variant()]);
            }
        }
        if own & OWN_SETTLE != 0 {
            row.player.call(&k._settle, &[row.state.to_variant()]);
        } else {
            self.settle(&mut row);
        }
        Some(())
    }

    /// One moved player: its own class's step when it has one, else all of it here.
    fn row(&self, player: &Obj, is_static: Option<bool>) {
        let k = &self.k;
        let own = PLAYER.own(player);
        if own & (OWN_SIMULATED | OWN_AFTER_MOVE) == 0 {
            self.finish_row(player, is_static, own);
            return;
        }
        let state = field::<Option<Obj>>(player, &k.controller)
            .flatten()
            .and_then(|c| field::<Obj>(&c, &k.state));
        let Some(state) = state else {
            return;
        };
        let mut player = player.clone();
        if own & OWN_SIMULATED != 0 {
            let tick: i64 = field(&state, &k.tick).unwrap_or(0);
            player.call(&k._on_simulated, &[tick.to_variant(), state.to_variant()]);
        } else {
            player.call(&k._after_move, &[state.to_variant()]);
        }
    }
}

#[godot_api]
impl GSSimCourseTick {
    /// The game's own constants: the reach under the feet, the share of the radius a block is stood on by, the timer's speed
    /// limit and start zone kinds, and the metres in a unit.
    #[func]
    fn set_rules(&self, rules: PackedFloat64Array) {
        crate::calls::hit("GSSimCourseTick.set_rules");
        let rule = |i: usize| rules.get(i).unwrap_or(0.0);
        self.numbers.set(Numbers {
            touch_below: rule(0),
            block_reach: rule(1),
            speed_limit: rule(2) as i64,
            start: rule(3) as i64,
            metres: rule(4),
        });
    }

    /// Starts the tick's moves on [param mechanics]' map. The moved players wait for [method close], unless
    /// [param hulls_live]: where bodies stop each other the next mover's sweep has to find this one where the map left it.
    #[func]
    pub(crate) fn open(&self, mechanics: Option<Gd<Object>>, hulls_live: bool) {
        crate::calls::hit("GSSimCourseTick.open");
        self.fresh.set(false);
        self.take(mechanics.as_ref());
        self.fresh.set(true);
        self.waits.set(!hulls_live);
    }

    /// What the map does to every player that waited, in the order they moved. [param is_static] is the game's
    /// `world_is_static`.
    #[func]
    pub(crate) fn close(&self, is_static: bool) {
        crate::calls::hit("GSSimCourseTick.close");
        self.waits.set(false);
        let mut movers = self.movers.take();
        for player in &movers {
            if player.is_instance_valid() {
                self.row(player, Some(is_static));
            }
        }
        self.fresh.set(false);
        movers.clear();
        if self.movers.borrow().is_empty() {
            self.movers.replace(movers);
        }
    }

    /// A controller's `simulated`, with its player bound behind it.
    #[func]
    fn moved(&self, _tick: i64, _state: Gd<Object>, player: Gd<Object>) {
        crate::calls::hit("GSSimCourseTick.moved");
        if self.waits.get() {
            self.movers.borrow_mut().push(player);
            return;
        }
        // Live hulls are never a static world; outside a pass the player's parent is asked.
        self.row(&player, self.fresh.get().then_some(false));
    }

    /// Everything that follows [param player]'s move, whatever `_after_move` its class has: what an override's `super` runs.
    #[func]
    fn finish(&self, player: Gd<Object>) {
        crate::calls::hit("GSSimCourseTick.finish");
        let own = PLAYER.own(&player) & (OWN_ASK_MODES | OWN_SETTLE);
        self.finish_row(&player, self.fresh.get().then_some(false), own);
    }

    /// One tick of [param mechanics]' volumes on [param state], after [param motor] moved it: its `simulate`.
    #[func]
    fn ride(
        &self,
        mechanics: Gd<Object>,
        mut rider: Gd<Object>,
        motor: Option<Gd<Object>>,
        mut state: Gd<Object>,
        delta: f64,
    ) -> i64 {
        crate::calls::hit("GSSimCourseTick.ride");
        let course = self.take(Some(&mechanics));
        let Some(mut motor) = motor else {
            put(&mut rider, &self.k.native, Variant::nil());
            return EVENT_NONE;
        };
        self.ride_volumes(
            course.volumes.as_ref(),
            course.lethal,
            &mut rider,
            &mut motor,
            &mut state,
            delta,
        )
        .unwrap_or(EVENT_NONE)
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
    pub(crate) fn base_speeds(&self, players: AnyDictionary) {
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
    pub(crate) fn sample(
        &self,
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
}
