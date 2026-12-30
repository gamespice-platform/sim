//! `GSSimMapPlaces`: a map's volumes on one player that is not in a [`crate::batch::GSSimMotorBatch`]: a client's own,
//! or one the server ticks alone. The same rules as the batch's, one call a tick.

use crate::motor::GSSimFpsBody;
use crate::motor_places::{Ask, at, read_places};
use crate::names::{held, names, read, write};
use godot::prelude::*;
use gs_sim_motor::cols;
use gs_sim_motor::crouch;
use gs_sim_motor::ladder::LadderTun;
use gs_sim_motor::places::{Places, Visit};
use gs_sim_motor::tick::State;

/// [method visit]'s flags: the player changed, and it is under the map's floor.
const CHANGED: i64 = 1;
const FELL: i64 = 2;

/// The hulls modes of `native_batch`: none, a list, the boxes already sent this tick, the shared hull world.
const HULLS_NONE: i64 = 0;
const HULLS_LIST: i64 = 1;
const HULLS_SENT: i64 = 2;
const HULLS_WORLD: i64 = 3;

names!(Keys {
    body, inner, hull_world, collision_mask, exclude, pass_out_mask, native_batch, tunables, revision, max_speed_scale,
    stuck_ticks, position, velocity, mode, _in_tick, _gathered, _sent, _hull_list, _tun_for, _tun_rev, _tun_scale,
    _tun_cache, _tun_full_cache, _native_tun_now, _build_tick_tun, _native_full_tun, columns = "_f",
});

/// One map's volumes; [method set_places] comes first.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapPlaces {
    places: Places,
    k: Keys,
}

/// The motor's whole tunables row; the scripts build it again only when a value of it changed.
fn tunables(k: &Keys, motor: &mut Gd<Object>) -> PackedFloat64Array {
    if let Some(now) = held::<Object>(motor, &k.tunables)
        && held::<Object>(motor, &k._tun_for).as_ref() == Some(&now)
        && read::<i64>(&now, &k.revision) == read::<i64>(motor, &k._tun_rev)
        && motor.get(&k.max_speed_scale) == motor.get(&k._tun_scale)
        && !read::<PackedFloat64Array>(motor, &k._tun_cache).is_empty()
    {
        let full: PackedFloat64Array = read(motor, &k._tun_full_cache);
        if !full.is_empty() {
            return full;
        }
    }
    let mut tun = motor.call(&k._native_tun_now, &[]);
    if tun
        .try_to::<PackedFloat64Array>()
        .is_ok_and(|t| t.is_empty())
    {
        write(motor, &k._tun_full_cache, PackedFloat64Array::new());
        tun = motor.call(&k._build_tick_tun, &[]);
    }
    motor
        .call(&k._native_full_tun, &[tun])
        .try_to()
        .unwrap_or_default()
}

/// The native body of `body` for a visit in hulls mode `mode`, with its mode and masks.
fn native_body(
    k: &Keys,
    body: &mut Gd<Object>,
    mode: i64,
) -> Option<(Gd<GSSimFpsBody>, PackedInt64Array)> {
    // The body writes its masks into the array it is given, so the variant is kept and read back.
    let meta = PackedInt64Array::from([0, 0, 0]).to_variant();
    let args = [meta.clone(), 0.to_variant(), mode.to_variant()];
    let native = body.call(&k.native_batch, &args);
    Some((native.try_to().ok()?, meta.try_to().ok()?))
}

/// What `GSFpsHullBody._sync` does: the inner body takes the wrapper's masks and exclusions.
fn sync(k: &Keys, body: &Gd<Object>, inner: &mut Gd<Object>) {
    for name in [&k.collision_mask, &k.pass_out_mask] {
        let ours = body.get(name);
        if inner.get(name) != ours {
            inner.set(name, &ours);
        }
    }
    inner.set(&k.exclude, &body.get(&k.exclude));
}

#[godot_api]
impl GSSimMapPlaces {
    /// `GSSimMotorBatch.set_places`' rows, in place of the last ones. False, and no volumes, when a list is not that.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn set_places(
        &mut self,
        rules: PackedFloat64Array,
        pushes: PackedFloat64Array,
        gravities: PackedFloat64Array,
        conveyors: PackedFloat64Array,
        pits: PackedFloat64Array,
        ladder: PackedFloat64Array,
        swim: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimMapPlaces.set_places");
        let read = read_places(
            &rules, &pushes, &gravities, &conveyors, &pits, &ladder, &swim,
        );
        let ok = read.is_some();
        self.places = read.unwrap_or_default();
        ok
    }

    /// The volumes on a player whose move is done. [param meta] is `GSFpsPhysicsBodyNative.native_batch`'s three values
    /// (hulls mode, collision mask, pass-out mask) and [param hulls] the boxes of mode 1. [param columns] is the
    /// player's `GSFpsState` columns, [param tun] its motor's tunables and [param extra] eight values: where its tick
    /// started, where the command wants to go, ticks since its jump off a ladder, delta.
    ///
    /// Answers ten values: flags (1 the player changed, 2 it is under the map's floor, whatever teleport it stands
    /// in), the teleport or -1, moves that ran out of slides, position, velocity, mode. Empty when it cannot be run.
    #[func]
    fn visit(
        &mut self,
        body: Gd<GSSimFpsBody>,
        meta: PackedInt64Array,
        hulls: VarArray,
        columns: PackedFloat64Array,
        tun: PackedFloat64Array,
        extra: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimMapPlaces.visit");
        self.visited(body, &meta, &hulls, &columns, &tun, &extra)
    }

    /// [method visit] for the player [param motor] just moved from [param start]: its body, tunables and columns gathered
    /// here, and its state and stuck count written back. [param wish] is where its command wants to go and
    /// [param since_ladder] the ticks since it jumped off a ladder.
    #[func]
    pub(crate) fn run(
        &mut self,
        mut motor: Gd<Object>,
        mut state: Gd<Object>,
        start: Vector3,
        wish: Vector3,
        since_ladder: i64,
        delta: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimMapPlaces.run");
        self.gathered(&mut motor, &mut state, [start, wish], since_ladder, delta)
            .unwrap_or_default()
    }

    /// Whether the hull at [param feet] touches a ladder of the tail `GSFpsLadderMode.write_native_tail` wrote at
    /// [param at] of [param tail]: a jump lets go of it then.
    #[func]
    fn ladder_touched(&self, tail: PackedFloat64Array, at: i64, feet: Vector3) -> bool {
        crate::calls::hit("GSSimMapPlaces.ladder_touched");
        let feet = gs_sim_motor::Vec3::new(feet.x, feet.y, feet.z);
        tail.as_slice()
            .get(at.max(0) as usize..)
            .and_then(LadderTun::read)
            .is_some_and(|l| l.touching(feet).is_some())
    }
}

impl GSSimMapPlaces {
    fn gathered(
        &self,
        motor: &mut Gd<Object>,
        state: &mut Gd<Object>,
        [start, wish]: [Vector3; 2],
        since_ladder: i64,
        delta: f64,
    ) -> Option<PackedFloat64Array> {
        let k = &self.k;
        let tun = tunables(k, motor);
        let mut body: Gd<Object> = held(motor, &k.body)?;
        // The game's hull body wraps the map's and adds the other players' boxes.
        let wraps = body.has_method(&k._hull_list);
        let mut asked = body.clone();
        let mut mode = HULLS_NONE;
        let mut hulls = VarArray::new();
        if wraps {
            asked = held(&body, &k.inner)?;
            sync(k, &body, &mut asked);
            let in_tick: bool = read(&body, &k._in_tick);
            let gathered = in_tick && read(&body, &k._gathered);
            mode = if in_tick && read(&body, &k._sent) {
                HULLS_SENT
            } else if held::<Object>(&body, &k.hull_world).is_some() && !gathered {
                HULLS_WORLD
            } else {
                hulls = body.call(&k._hull_list, &[]).try_to().unwrap_or_default();
                HULLS_LIST
            };
        }
        let extra = PackedFloat64Array::from([
            f64::from(start.x),
            f64::from(start.y),
            f64::from(start.z),
            f64::from(wish.x),
            f64::from(wish.y),
            f64::from(wish.z),
            since_ladder as f64,
            delta,
        ]);
        let columns: PackedFloat64Array = read(state, &k.columns);
        let (native, meta) = native_body(k, &mut asked, mode)?;
        let mut out = self.visited(native, &meta, &hulls, &columns, &tun, &extra);
        let k = &self.k;
        if out.is_empty() && wraps && meta.get(0) == Some(HULLS_WORLD) {
            // The shared hull world could not be read from here: the same boxes as a list.
            let (native, meta) = native_body(k, &mut asked, HULLS_LIST)?;
            hulls = body.call(&k._hull_list, &[]).try_to().unwrap_or_default();
            out = self.visited(native, &meta, &hulls, &columns, &tun, &extra);
        }
        let &[flags, _, ran_out, px, py, pz, vx, vy, vz, mode] = out.as_slice() else {
            return None;
        };
        let k = &self.k;
        if wraps {
            let in_tick = body.get(&k._in_tick);
            body.set(&k._sent, &in_tick);
        }
        if flags as i64 & CHANGED != 0 {
            let vector = |x, y, z| Vector3::new(x as f32, y as f32, z as f32);
            write(state, &k.position, vector(px, py, pz));
            write(state, &k.velocity, vector(vx, vy, vz));
            write(state, &k.mode, mode as i64);
        }
        if ran_out != 0.0 {
            let stuck = read::<i64>(motor, &k.stuck_ticks) + ran_out as i64;
            write(motor, &k.stuck_ticks, stuck);
        }
        Some(out)
    }

    fn visited(
        &self,
        mut body: Gd<GSSimFpsBody>,
        meta: &PackedInt64Array,
        hulls: &VarArray,
        columns: &PackedFloat64Array,
        tun: &PackedFloat64Array,
        extra: &PackedFloat64Array,
    ) -> PackedFloat64Array {
        let (c, t) = (columns.as_slice(), tun.as_slice());
        let (&[hulls_mode, collision, pass_out], &[.., since_ladder, delta]) =
            (meta.as_slice(), extra.as_slice())
        else {
            return PackedFloat64Array::new();
        };
        if extra.len() != 8 || c.len() != crouch::COLS_LEN {
            return PackedFloat64Array::new();
        }
        let Some(height) = crouch::Tun::read(t).map(|t| t.height_at(c[crouch::FRACTION])) else {
            return PackedFloat64Array::new();
        };
        let mut s = State {
            position: at(c, 0),
            velocity: at(c, 3),
            mode: c[cols::MODE] as i64,
            height,
            ..Default::default()
        };
        let e = extra.as_slice();
        let ask = Ask {
            hulls: hulls_mode,
            collision,
            pass_out,
            wish: at(e, 3),
            start: Some(at(e, 0)),
            since_ladder: since_ladder as i64,
            delta,
        };
        let v = Visit {
            start: at(e, 0),
            radius: 0.0, // the body's own, filled in with its tunables
            since_jump: c[cols::TIME_SINCE_JUMP],
            since_ladder: ask.since_ladder,
            wish: ask.wish,
            delta,
        };
        let done = body
            .bind_mut()
            .visit(&self.places, &mut s, v, t, &ask, hulls);
        let Some(done) = done else {
            return PackedFloat64Array::new();
        };
        let fell = (s.position.y as f64) < self.places.rules.floor;
        let (p, v) = (s.position, s.velocity);
        PackedFloat64Array::from(&[
            ((done.changed as i64 * CHANGED) | (fell as i64 * FELL)) as f64,
            done.pit.map_or(-1.0, |p| p as f64),
            done.ran_out as f64,
            p.x as f64,
            p.y as f64,
            p.z as f64,
            v.x as f64,
            v.y as f64,
            v.z as f64,
            s.mode as f64,
        ])
    }
}
