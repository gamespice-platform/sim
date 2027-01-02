//! `GSSimBodyQueries`: the one-off questions a script asks a player's body and motor between ticks (a custom move mode's
//! slide, a parachute's probe, a spawn's overlap). The batches and the settled tick do the same work inside
//! `gs_sim_motor`. A body whose class overrides one of the queries is asked in script.

use std::cell::{OnceCell, RefCell};

use godot::builtin::AnyDictionary;
use godot::classes::{ResourceLoader, Script, Time};
use godot::prelude::*;
use gs_sim_motor::slide::{Aabb, nearest_hull};

use super::bodies::{self, Kind, Obj};
use crate::fps_rows::{height, slope, value};
use crate::motor::{mv, packed};
use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    inner,
    hull_world,
    collision_mask,
    pass_out_mask,
    world_touches,
    hull_blocks,
    hull_stops,
    native_slides,
    native_ticks,
    cost_system,
    enabled,
    add_query,
    _in_tick,
    _sent,
    _hull_world,
    _hull_slot,
    _hull_world_sent,
    hit,
    fraction,
    normal,
    point,
    depth,
    collider_id,
    position,
    velocity,
    body,
    tunables,
    stuck_ticks,
    crease_leg_ticks,
    split_leg_ticks,
    q_sweep = "native_sweep",
    q_rest = "native_rest",
    q_slide = "native_slide",
});

/// A long probe's margin, as a share of its length (`GSFpsMotor.SWEEP_TOLERANCE`).
const SWEEP_TOLERANCE: f64 = 0.02;

static MOTOR: Stock = Stock::new(
    "gs_fps_motor.gd",
    &["probe", "move_and_slide", "set_mode", "categorise_ground"],
);
static MODE: Stock = Stock::new("gs_fps_move_mode.gd", &["_enter", "_exit"]);

/// The hull boxes of the sweep in progress, kept for their room.
#[derive(Default)]
struct Near {
    boxes: Vec<Aabb>,
    near: Vec<Aabb>,
    index: Vec<usize>,
}

/// One capsule query.
#[derive(Clone, Copy)]
struct Capsule {
    at: Vector3,
    height: f64,
    radius: f64,
}

/// One slide.
#[derive(Clone, Copy)]
struct Slide<'a> {
    from: Vector3,
    velocity: Vector3,
    motion: Vector3,
    height: f64,
    mode: i64,
    flag: bool,
    tun: &'a PackedFloat64Array,
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimBodyQueries {
    keys: Keys,
    near: RefCell<Near>,
    costs: OnceCell<Option<Gd<Script>>>,
}

fn bump(of: &mut Obj, name: &StringName, by: i64) {
    if by != 0 {
        let now: i64 = read(of, name);
        write(of, name, now + by);
    }
}

impl GSSimBodyQueries {
    /// What `state`'s capsule meets on its way from `feet` along `motion`, in the layout [`packed`] writes; empty for
    /// nothing.
    fn probed(
        &self,
        motor: &Obj,
        state: &Obj,
        feet: Vector3,
        motion: Vector3,
    ) -> PackedFloat64Array {
        let k = &self.keys;
        let length = f64::from(motion.length());
        let (Some(t), Some(mut body)) = (
            held::<Object>(motor, &k.tunables),
            held::<Object>(motor, &k.body),
        ) else {
            return PackedFloat64Array::new();
        };
        if length <= 0.0 {
            return PackedFloat64Array::new();
        }
        let height = height(motor, state);
        // Proportional to the sweep, never less than the skin: a fixed margin fits a short slide step and is far too small
        // for a long probe.
        let margin = value(&t, "skin_width").max(length * SWEEP_TOLERANCE);
        let c = Capsule {
            at: centre(feet, height),
            height,
            radius: value(&t, "radius"),
        };
        let along = motion + motion / length as f32 * margin as f32;
        let mut a = self.sweep_at(&mut body, false, c, along);
        if let Some(fraction) = a.as_mut_slice().first_mut() {
            *fraction = (*fraction * (length + margin) - margin).clamp(0.0, length) / length;
        }
        a
    }

    /// Whether [`Self::probed`] meets anything; a motor with its own `probe` is asked.
    pub(crate) fn blocked(
        &self,
        motor: &mut Obj,
        state: &Obj,
        feet: Vector3,
        motion: Vector3,
    ) -> bool {
        if MOTOR.extends(motor) && MOTOR.own(motor) & 1 == 0 {
            return self.probed(motor, state, feet, motion).len() >= 10;
        }
        motor
            .call(
                "probe",
                &[state.to_variant(), feet.to_variant(), motion.to_variant()],
            )
            .try_to::<Obj>()
            .is_ok_and(|hit| hit.get(&self.keys.hit).booleanize())
    }

    /// `move_and_slide` without the stairs; a motor with its own is asked.
    pub(crate) fn slide(&self, motor: &mut Obj, state: &Obj, delta: f64) {
        if MOTOR.extends(motor) && MOTOR.own(motor) & 2 == 0 {
            self.move_and_slide(motor.clone(), state.clone(), delta, false);
        } else {
            motor.call("move_and_slide", &[state.to_variant(), delta.to_variant()]);
        }
    }

    /// `GSFpsMotor.set_mode`; a motor with its own is asked, and so is a mode with its own `_enter` or `_exit`.
    pub(crate) fn set_mode(&self, motor: &mut Obj, state: &mut Obj, id: i64) {
        if !MOTOR.extends(motor) || MOTOR.own(motor) & 4 != 0 {
            motor.call("set_mode", &[state.to_variant(), id.to_variant()]);
            return;
        }
        let now = state
            .get("mode")
            .try_to_relaxed::<i64>()
            .unwrap_or_default();
        if now == id {
            return;
        }
        let modes = motor.get("_modes").try_to::<AnyDictionary>().ok();
        let mode = |id: i64| modes.as_ref()?.get(id)?.try_to::<Obj>().ok();
        if let Some(mut leaving) = mode(now)
            && (!MODE.extends(&leaving) || MODE.own(&leaving) & 2 != 0)
        {
            leaving.call("_exit", &[state.to_variant(), motor.to_variant()]);
        }
        state.set("mode", &id.to_variant());
        if let Some(mut entering) = mode(id)
            && (!MODE.extends(&entering) || MODE.own(&entering) & 1 != 0)
        {
            entering.call("_enter", &[state.to_variant(), motor.to_variant()]);
        }
    }

    /// `GSFpsMotor.categorise_ground`; a motor with its own is asked.
    pub(crate) fn ground(&self, motor: &mut Obj, state: &Obj) {
        if MOTOR.extends(motor) && MOTOR.own(motor) & 8 == 0 {
            crate::fps_glue::GSSimFpsSettle {}.categorise(motor.clone(), state.clone());
        } else {
            motor.call("categorise_ground", &[state.to_variant()]);
        }
    }

    /// When the query started; 0 while nothing is profiled.
    fn since(&self) -> i64 {
        let costs = self.costs.get_or_init(|| {
            ResourceLoader::singleton()
                .load("res://addons/gs_core/profile/gs_frame_cost.gd")
                .and_then(|found| found.try_cast::<Script>().ok())
        });
        match costs {
            Some(costs) if costs.get(&self.keys.enabled).booleanize() => {
                Time::singleton().get_ticks_usec() as i64
            }
            _ => 0,
        }
    }

    fn charge(&self, body: &Obj, kind: &StringName, since: i64, queries: i64) {
        if since > 0
            && let Some(Some(costs)) = self.costs.get()
        {
            let system = body.get(&self.keys.cost_system);
            costs.clone().call(
                &self.keys.add_query,
                &[
                    system,
                    kind.to_variant(),
                    since.to_variant(),
                    queries.max(1).to_variant(),
                ],
            );
        }
    }

    /// A script's `GSFpsBody.Hit` in the layout [`packed`] writes.
    fn read_script_hit(&self, answer: &Variant) -> PackedFloat64Array {
        let k = &self.keys;
        let Ok(hit) = answer.try_to::<Obj>() else {
            return PackedFloat64Array::new();
        };
        if !read::<bool>(&hit, &k.hit) {
            return PackedFloat64Array::new();
        }
        let n: Vector3 = read(&hit, &k.normal);
        let p: Vector3 = read(&hit, &k.point);
        let id = read::<i64>(&hit, &k.collider_id) as u64;
        PackedFloat64Array::from(
            &[
                read::<f64>(&hit, &k.fraction),
                f64::from(n.x),
                f64::from(n.y),
                f64::from(n.z),
                f64::from(p.x),
                f64::from(p.y),
                f64::from(p.z),
                read::<f64>(&hit, &k.depth),
                (id & 0xffff_ffff) as f64,
                (id >> 32) as f64,
            ][..],
        )
    }

    /// The layout [`packed`] writes, into a new `GSFpsBody.Hit`.
    fn fill(&self, mut hit: Obj, a: &PackedFloat64Array) -> Obj {
        let a = a.as_slice();
        if a.len() < 10 {
            return hit;
        }
        let k = &self.keys;
        let v3 = |i: usize| Vector3::new(a[i] as f32, a[i + 1] as f32, a[i + 2] as f32);
        write(&mut hit, &k.hit, true);
        write(&mut hit, &k.fraction, a[0]);
        write(&mut hit, &k.normal, v3(1));
        write(&mut hit, &k.point, v3(4));
        write(&mut hit, &k.depth, a[7]);
        write(
            &mut hit,
            &k.collider_id,
            a[8] as i64 | ((a[9] as i64) << 32),
        );
        hit
    }

    fn masks(&self, body: &Obj) -> (i64, i64) {
        (
            read(body, &self.keys.collision_mask),
            read(body, &self.keys.pass_out_mask),
        )
    }

    /// `stock`: the stock script asks, so its own function is not called again.
    fn sweep_at(
        &self,
        body: &mut Obj,
        stock: bool,
        c: Capsule,
        motion: Vector3,
    ) -> PackedFloat64Array {
        let k = &self.keys;
        let (kind, own) = bodies::kind(body);
        if !stock && own & bodies::SWEEP != 0 {
            let answer = body.call("sweep", vslice![c.at, motion, c.height, c.radius]);
            return self.read_script_hit(&answer);
        }
        if kind != Kind::Hull {
            let Some(mut native) = bodies::native_of(body, kind, own) else {
                return PackedFloat64Array::new();
            };
            let (cm, pm) = self.masks(body);
            let since = if kind == Kind::Physics {
                self.since()
            } else {
                0
            };
            let mut native = native.bind_mut();
            let before = native.query_count();
            let hit = native.sweep(c.at, motion, c.height, c.radius, cm, pm);
            let asked = native.query_count() - before;
            drop(native);
            self.charge(body, &k.q_sweep, since, asked);
            return hit;
        }
        let world = match held::<Object>(body, &k.inner) {
            Some(mut inner) => {
                bodies::sync(body, own, &mut inner);
                self.sweep_at(&mut inner, false, c, motion)
            }
            None => PackedFloat64Array::new(),
        };
        if !world.is_empty() {
            bump(body, &k.world_touches, 1);
        }
        let list = bodies::hulls(body);
        if list.is_empty() {
            return world;
        }
        let mut near = self.near.borrow_mut();
        let Near { boxes, near, index } = &mut *near;
        boxes.clear();
        // An entry that is no box keeps its place, so the ids after it stay right.
        boxes.extend(list.iter_shared().map(|v| {
            let b = v.try_to::<godot::builtin::Aabb>().unwrap_or_default();
            Aabb {
                pos: mv(b.position),
                size: mv(b.size),
            }
        }));
        let hull = nearest_hull(mv(c.at), mv(motion), c.height, c.radius, boxes, near, index);
        let limit = world.as_slice().first().copied().unwrap_or(f64::INFINITY);
        match hull {
            Some(h) if limit > h.fraction => {
                bump(body, &k.hull_stops, 1);
                bump(body, &k.hull_blocks, 1);
                packed(&h)
            }
            _ => world,
        }
    }

    fn rest_at(&self, body: &mut Obj, stock: bool, c: Capsule) -> PackedFloat64Array {
        let k = &self.keys;
        let (kind, own) = bodies::kind(body);
        if !stock && own & bodies::REST != 0 {
            let answer = body.call("rest_contact", vslice![c.at, c.height, c.radius]);
            return self.read_script_hit(&answer);
        }
        if kind == Kind::Hull {
            let Some(mut inner) = held::<Object>(body, &k.inner) else {
                return PackedFloat64Array::new();
            };
            bodies::sync(body, own, &mut inner);
            return self.rest_at(&mut inner, false, c);
        }
        let Some(mut native) = bodies::native_of(body, kind, own) else {
            return PackedFloat64Array::new();
        };
        let (cm, pm) = self.masks(body);
        let since = if kind == Kind::Physics {
            self.since()
        } else {
            0
        };
        let mut native = native.bind_mut();
        let before = native.query_count();
        let hit = native.rest_contact(c.at, c.height, c.radius, cm, pm);
        let asked = native.query_count() - before;
        drop(native);
        self.charge(body, &k.q_rest, since, asked);
        hit
    }

    fn overlaps_at(&self, body: &mut Obj, stock: bool, c: Capsule) -> bool {
        let (kind, own) = bodies::kind(body);
        if !stock && own & bodies::OVERLAPS != 0 {
            return body
                .call("overlaps", vslice![c.at, c.height, c.radius])
                .booleanize();
        }
        if kind == Kind::Hull {
            let Some(mut inner) = held::<Object>(body, &self.keys.inner) else {
                return false;
            };
            bodies::sync(body, own, &mut inner);
            return self.overlaps_at(&mut inner, false, c);
        }
        let (cm, pm) = self.masks(body);
        bodies::native_of(body, kind, own)
            .is_some_and(|mut native| native.bind_mut().overlaps(c.at, c.height, c.radius, cm, pm))
    }

    /// Through the shared hull world: who stands where, without gathering a box list. Empty when it has no answer.
    fn slide_world(&self, body: &mut Obj, s: Slide) -> PackedFloat64Array {
        let k = &self.keys;
        let (kind, own) = bodies::kind(body);
        if !matches!(kind, Kind::Physics | Kind::Flat) || own & (bodies::SLIDE | bodies::SYNC) != 0
        {
            return PackedFloat64Array::new();
        }
        let world = body.get(&k._hull_world);
        if world.is_nil() {
            return PackedFloat64Array::new();
        }
        let Some(mut native) = bodies::native_of(body, kind, own) else {
            return PackedFloat64Array::new();
        };
        if !read::<bool>(body, &k._hull_world_sent) {
            native
                .bind_mut()
                .set_hull_world(world.to(), read(body, &k._hull_slot));
            write(body, &k._hull_world_sent, true);
        }
        let (cm, pm) = self.masks(body);
        self.slid(body, kind, &mut native, |native| {
            native.move_slide_world(
                s.from,
                s.velocity,
                s.motion,
                s.height,
                s.mode,
                s.flag,
                s.tun.clone(),
                cm,
                pm,
            )
        })
    }

    /// Runs a slide on a map body, counted and charged.
    fn slid(
        &self,
        body: &mut Obj,
        kind: Kind,
        native: &mut Gd<crate::motor::GSSimFpsBody>,
        run: impl FnOnce(&mut crate::motor::GSSimFpsBody) -> PackedFloat64Array,
    ) -> PackedFloat64Array {
        let k = &self.keys;
        let physics = kind == Kind::Physics;
        let since = if physics { self.since() } else { 0 };
        let mut native = native.bind_mut();
        let before = native.query_count();
        let out = run(&mut native);
        let asked = native.query_count() - before;
        drop(native);
        if !out.is_empty() {
            let count = if physics {
                &k.native_slides
            } else {
                &k.native_ticks
            };
            bump(body, count, 1);
        }
        self.charge(body, &k.q_slide, since, asked);
        out
    }

    fn slide_at(
        &self,
        body: &mut Obj,
        stock: bool,
        s: Slide,
        hulls: Option<VarArray>,
    ) -> PackedFloat64Array {
        let k = &self.keys;
        let (kind, own) = bodies::kind(body);
        if !stock && own & bodies::SLIDE != 0 {
            let has = hulls.is_some();
            let hulls = hulls.unwrap_or_default();
            return body
                .call(
                    "native_slide",
                    &[
                        s.from.to_variant(),
                        s.velocity.to_variant(),
                        s.motion.to_variant(),
                        s.height.to_variant(),
                        s.mode.to_variant(),
                        s.flag.to_variant(),
                        s.tun.to_variant(),
                        has.to_variant(),
                        hulls.to_variant(),
                    ],
                )
                .try_to()
                .unwrap_or_default();
        }
        if kind != Kind::Hull {
            let Some(mut native) = bodies::native_of(body, kind, own) else {
                return PackedFloat64Array::new();
            };
            let (cm, pm) = self.masks(body);
            let has = hulls.is_some();
            let hulls = hulls.unwrap_or_default();
            return self.slid(body, kind, &mut native, |native| {
                native.move_slide(
                    s.from,
                    s.velocity,
                    s.motion,
                    s.height,
                    s.mode,
                    s.flag,
                    s.tun.clone(),
                    has,
                    hulls,
                    cm,
                    pm,
                )
            });
        }
        // A hull body wrapping another one has no answer: one box list per call.
        let (Some(mut inner), None) = (held::<Object>(body, &k.inner), hulls) else {
            return PackedFloat64Array::new();
        };
        bodies::sync(body, own, &mut inner);
        let ticking = read::<bool>(body, &k._in_tick);
        // Outside a tick (a push volume after it) nothing is gathered yet: the hull world knows who stands where.
        let mut out = if !ticking && !body.get(&k.hull_world).is_nil() {
            self.slide_world(&mut inner, s)
        } else {
            PackedFloat64Array::new()
        };
        if out.is_empty() {
            let boxes = bodies::hulls(body);
            out = self.slide_at(&mut inner, false, s, Some(boxes));
        }
        if out.len() >= 13 {
            write(body, &k._sent, ticking);
            let r = out.as_slice();
            bump(body, &k.world_touches, r[10] as i64);
            bump(body, &k.hull_blocks, r[11] as i64);
            bump(body, &k.hull_stops, r[12] as i64);
        }
        out
    }
}

/// The middle of a capsule standing at `feet`.
fn centre(feet: Vector3, height: f64) -> Vector3 {
    feet + Vector3::UP * (height * 0.5) as f32
}

#[godot_api]
impl GSSimBodyQueries {
    /// `GSFpsBody.sweep` of the stock bodies, into a new `Hit`.
    #[func]
    fn sweep(
        &self,
        mut body: Obj,
        hit: Obj,
        from: Vector3,
        motion: Vector3,
        height: f64,
        radius: f64,
    ) -> Obj {
        crate::calls::hit("GSSimBodyQueries.sweep");
        let c = Capsule {
            at: from,
            height,
            radius,
        };
        let a = self.sweep_at(&mut body, true, c, motion);
        self.fill(hit, &a)
    }

    /// `GSFpsBody.rest_contact` of the stock bodies, into a new `Hit`.
    #[func]
    fn rest_contact(&self, mut body: Obj, hit: Obj, at: Vector3, height: f64, radius: f64) -> Obj {
        crate::calls::hit("GSSimBodyQueries.rest_contact");
        let a = self.rest_at(&mut body, true, Capsule { at, height, radius });
        self.fill(hit, &a)
    }

    /// `GSFpsBody.overlaps` of the stock bodies: the map only.
    #[func]
    fn overlaps(&self, mut body: Obj, at: Vector3, height: f64, radius: f64) -> bool {
        crate::calls::hit("GSSimBodyQueries.overlaps");
        self.overlaps_at(&mut body, true, Capsule { at, height, radius })
    }

    /// `GSFpsMotor.move_and_slide`: moves `state` along its velocity for `delta`.
    #[func]
    pub(crate) fn move_and_slide(&self, mut motor: Obj, mut state: Obj, delta: f64, step: bool) {
        crate::calls::hit("GSSimBodyQueries.move_and_slide");
        let k = &self.keys;
        let velocity: Vector3 = crate::fps_state::read(&state, "velocity");
        let motion = velocity * delta as f32;
        if motion.length_squared() <= 0.0 {
            return;
        }
        let (Some(t), Some(mut body)) = (
            held::<Object>(&motor, &k.tunables),
            held::<Object>(&motor, &k.body),
        ) else {
            return;
        };
        let tun = PackedFloat64Array::from(
            &[
                value(&t, "max_slide_iterations"),
                value(&t, "crease_slide"),
                value(&t, "skin_width"),
                value(&t, "max_slide_planes"),
                value(&t, "step_height"),
                value(&t, "radius"),
                slope(&t),
            ][..],
        );
        let slide = Slide {
            from: crate::fps_state::read(&state, "position"),
            velocity,
            motion,
            height: height(&motor, &state),
            mode: 1,
            flag: step,
            tun: &tun,
        };
        let out = self.slide_at(&mut body, false, slide, None);
        let r = out.as_slice();
        if r.len() < 13 {
            return;
        }
        let v3 = |i: usize| Vector3::new(r[i] as f32, r[i + 1] as f32, r[i + 2] as f32);
        write(&mut state, &k.position, v3(0));
        write(&mut state, &k.velocity, v3(3));
        bump(&mut motor, &k.crease_leg_ticks, r[8] as i64);
        bump(&mut motor, &k.split_leg_ticks, r[9] as i64);
        if r[7] as i64 & 2 != 0 {
            bump(&mut motor, &k.stuck_ticks, 1);
        }
    }

    /// `GSFpsMotor.probe`: what `state`'s capsule meets on its way from `feet` along `motion`, into a new `Hit`.
    #[func]
    fn probe(&self, motor: Obj, hit: Obj, state: Obj, feet: Vector3, motion: Vector3) -> Obj {
        crate::calls::hit("GSSimBodyQueries.probe");
        let a = self.probed(&motor, &state, feet, motion);
        self.fill(hit, &a)
    }

    /// `GSFpsMotor.would_overlap`: whether `state`'s capsule standing at `feet` is inside the map.
    #[func]
    fn would_overlap(&self, motor: Obj, state: Obj, feet: Vector3) -> bool {
        crate::calls::hit("GSSimBodyQueries.would_overlap");
        let k = &self.keys;
        let (Some(t), Some(mut body)) = (
            held::<Object>(&motor, &k.tunables),
            held::<Object>(&motor, &k.body),
        ) else {
            return false;
        };
        let height = height(&motor, &state);
        let c = Capsule {
            at: centre(feet, height),
            height,
            radius: value(&t, "radius"),
        };
        self.overlaps_at(&mut body, false, c)
    }

    /// `GSFpsMotor.eye_position`.
    #[func]
    fn eye_position(&self, motor: Obj, state: Obj) -> Vector3 {
        crate::calls::hit("GSSimBodyQueries.eye_position");
        let k = &self.keys;
        let radius = held::<Object>(&motor, &k.tunables).map_or(0.0, |t| value(&t, "radius"));
        let up = height(&motor, &state) - radius * 0.5;
        crate::fps_state::read::<Vector3>(&state, "position") + Vector3::UP * up as f32
    }

    /// `GSFpsMotor.aim_for`: where a yaw and a pitch in degrees look. -Z is ahead.
    #[func]
    fn aim_for(&self, yaw_degrees: f64, pitch_degrees: f64) -> Vector3 {
        crate::calls::hit("GSSimBodyQueries.aim_for");
        let (yaw, pitch) = (yaw_degrees.to_radians(), pitch_degrees.to_radians());
        Vector3::new(
            (-yaw.sin() * pitch.cos()) as f32,
            pitch.sin() as f32,
            (-yaw.cos() * pitch.cos()) as f32,
        )
    }
}
