//! `GSSimBodyTicks`: a map body's part of a player's tick around the motor (`GSFpsHullBody`, `GSFpsPhysicsBody`,
//! `GSFpsFlatBody`): the tick's start and end, the native body a batch runs on, and the counters afterwards. The batches here
//! call the functions; a body whose class overrides one of them is asked in script.

use godot::classes::Engine;
use godot::prelude::*;

use crate::motor::GSSimFpsBody;
use crate::names::{held, names, read, write};
use crate::stock::Stock;

pub(crate) type Obj = Gd<Object>;

names!(Keys {
    inner,
    exclude,
    hull_world,
    collision_mask,
    pass_out_mask,
    world_touches,
    hull_blocks,
    hull_stops,
    native_ticks,
    floor_y,
    boxes,
    planes,
    _in_tick,
    _gathered,
    _sent,
    _native,
    _space,
    _native_space,
    _native_exclude,
    _hull_world,
    _hull_slot,
    _hull_world_sent,
    _static_world_sent,
    _refused_sent,
    _trace_world_sent,
    _revision,
    _sent_revision,
    _sent_boxes,
    _sent_planes,
    _sent_floor,
    _sync,
    begin_tick,
    end_tick,
    native_batch,
    native_batch_open,
    native_batch_done,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const HOOKS: &[&str] = &[
    "begin_tick",
    "end_tick",
    "native_batch",
    "native_batch_open",
    "_sync",
    "native_batch_done",
    "native_tick",
    "revalidate",
    "_nat",
    "_hull_list",
    "collider_node",
    "refuse_ground",
    "overlaps",
    "sweep",
    "rest_contact",
    "native_slide",
];
const BEGIN: u32 = 1;
const END: u32 = 1 << 1;
const BATCH: u32 = 1 << 2;
const OPEN: u32 = 1 << 3;
pub(crate) const SYNC: u32 = 1 << 4;
const DONE: u32 = 1 << 5;
const SINGLE: u32 = 1 << 6;
const REVALIDATE: u32 = 1 << 7;
const NATIVE: u32 = 1 << 8;
const HULL_LIST: u32 = 1 << 9;
const COLLIDER: u32 = 1 << 10;
const REFUSE: u32 = 1 << 11;
pub(crate) const OVERLAPS: u32 = 1 << 12;
pub(crate) const SWEEP: u32 = 1 << 13;
pub(crate) const REST: u32 = 1 << 14;
pub(crate) const SLIDE: u32 = 1 << 15;
/// What a tick opened by the batch leaves out.
const TICK: u32 = BEGIN | END | BATCH | OPEN | SYNC;

/// The hulls mode of a body whose hulls the shared hull world gathers.
const WORLD: i64 = 3;

static HULL: Stock = Stock::new("gs_fps_hull_body.gd", HOOKS);
static PHYSICS: Stock = Stock::new("gs_fps_physics_body.gd", HOOKS);
static FLAT: Stock = Stock::new("gs_fps_flat_body.gd", HOOKS);

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Hull,
    Physics,
    Flat,
    Other,
}

/// What `body` is, and the hooks its class overrides.
pub(crate) fn kind(body: &Obj) -> (Kind, u32) {
    for (stock, kind) in [
        (&HULL, Kind::Hull),
        (&PHYSICS, Kind::Physics),
        (&FLAT, Kind::Flat),
    ] {
        if stock.extends(body) {
            return (kind, stock.own(body));
        }
    }
    (Kind::Other, u32::MAX)
}

/// Sets value `i` of a packed array the script holds too.
fn place(list: &Variant, i: i64, value: i64) {
    list.call("set", &[i.to_variant(), value.to_variant()]);
}

fn add(body: &mut Obj, name: &StringName, by: i64) {
    if by != 0 {
        let now: i64 = read(body, name);
        write(body, name, now + by);
    }
}

pub(crate) fn begin(body: &mut Obj) {
    let (kind, own) = kind(body);
    if own & BEGIN != 0 {
        KEYS.with(|k| body.call(&k.begin_tick, &[]));
    } else {
        edge(body, kind, true);
    }
}

pub(crate) fn end(body: &mut Obj) {
    let (kind, own) = kind(body);
    if own & END != 0 {
        KEYS.with(|k| body.call(&k.end_tick, &[]));
    } else {
        edge(body, kind, false);
    }
}

/// The stock start (`on`) or end of a tick.
fn edge(body: &mut Obj, kind: Kind, on: bool) {
    KEYS.with(|k| {
        write(body, &k._in_tick, on);
        if kind == Kind::Hull {
            write(body, &k._gathered, false);
            write(body, &k._sent, false);
            if let Some(mut inner) = held::<Object>(body, &k.inner) {
                if on {
                    begin(&mut inner);
                } else {
                    end(&mut inner);
                }
            }
            return;
        }
        if let Some(mut native) = held::<GSSimFpsBody>(body, &k._native) {
            let mut native = native.bind_mut();
            if on {
                native.begin_tick();
            } else {
                native.end_tick();
            }
        }
    });
}

/// The native body of `body` for a batched tick, its hulls mode and masks written at `at` of `meta`; nil when the tick must run
/// through the script.
pub(crate) fn batch(body: &mut Obj, meta: &Variant, at: i64, mode: i64) -> Variant {
    let (kind, own) = kind(body);
    if own & BATCH != 0 {
        let args = [meta.clone(), at.to_variant(), mode.to_variant()];
        return KEYS.with(|k| body.call(&k.native_batch, &args));
    }
    stock_batch(body, kind, own, meta, at, mode)
}

fn stock_batch(
    body: &mut Obj,
    kind: Kind,
    own: u32,
    meta: &Variant,
    at: i64,
    mode: i64,
) -> Variant {
    KEYS.with(|k| {
        if kind == Kind::Hull {
            let on = |name: &StringName| read::<bool>(body, name);
            if mode != 0
                || body.get(&k.hull_world).is_nil()
                || !on(&k._in_tick)
                || on(&k._gathered)
                || on(&k._sent)
            {
                return Variant::nil();
            }
            return through(k, body, own, meta, at);
        }
        let Some(mut native) = native(k, body, kind, own) else {
            return Variant::nil();
        };
        if mode == WORLD {
            let world = body.get(&k._hull_world);
            if world.is_nil() {
                return Variant::nil();
            }
            if !read::<bool>(body, &k._hull_world_sent) {
                native
                    .bind_mut()
                    .set_hull_world(world.to(), body.get(&k._hull_slot).to());
                write(body, &k._hull_world_sent, true);
            }
        }
        place(meta, at, mode);
        place(meta, at + 1, read(body, &k.collision_mask));
        place(meta, at + 2, read(body, &k.pass_out_mask));
        native.to_variant()
    })
}

/// A hull body's inner body, with the wrapper's masks and exclusions, gathering from the hull world.
fn through(k: &Keys, body: &mut Obj, own: u32, meta: &Variant, at: i64) -> Variant {
    let Some(mut inner) = held::<Object>(body, &k.inner) else {
        return Variant::nil();
    };
    sync(body, own, &mut inner);
    batch(&mut inner, meta, at, WORLD)
}

/// A hull body's masks and exclusions onto its inner body (`GSFpsHullBody._sync`).
pub(crate) fn sync(body: &mut Obj, own: u32, inner: &mut Obj) {
    KEYS.with(|k| {
        if own & SYNC != 0 {
            body.call(&k._sync, &[]);
            return;
        }
        for name in [&k.collision_mask, &k.pass_out_mask, &k.exclude] {
            let ours = body.get(name);
            if inner.get(name) != ours {
                inner.set(name, &ours);
            }
        }
    });
}

/// The native body of a map body, up to date; `None` when it has no space yet or is none of the stock ones.
pub(crate) fn native_of(body: &mut Obj, kind: Kind, own: u32) -> Option<Gd<GSSimFpsBody>> {
    if !matches!(kind, Kind::Physics | Kind::Flat) {
        return None;
    }
    KEYS.with(|k| native(k, body, kind, own))
}

/// Match the physics space only at a point where the engine allows queries.
fn space(body: &mut Obj, own: u32) -> bool {
    if own & REVALIDATE != 0 {
        return body.call("revalidate", &[]).booleanize();
    }
    let Ok(owner) = body.get("_owner").try_to::<Gd<Node3D>>() else {
        return false;
    };
    if !owner.is_inside_tree()
        || (body.get("threaded_physics").booleanize() && !Engine::singleton().is_in_physics_frame())
    {
        return false;
    }
    let Some(space) = owner
        .get_world_3d()
        .and_then(|w| w.get_direct_space_state())
    else {
        return false;
    };
    body.set("_space", &space.to_variant());
    true
}

fn native(k: &Keys, body: &mut Obj, kind: Kind, own: u32) -> Option<Gd<GSSimFpsBody>> {
    let physics = kind == Kind::Physics;
    if physics && body.get(&k._space).is_nil() && !space(body, own) {
        return None;
    }
    if own & NATIVE != 0 {
        return body.call("_nat", &[]).try_to().ok();
    }
    let mut native = held::<GSSimFpsBody>(body, &k._native).unwrap_or_else(|| {
        let mut native = GSSimFpsBody::new_gd();
        body.set(&k._native, &native.to_variant());
        write(body, &k._hull_world_sent, false);
        if physics {
            write(body, &k._static_world_sent, false);
            write(body, &k._refused_sent, false);
            let trace_empty = body.get("_trace_world").is_nil();
            write(body, &k._trace_world_sent, trace_empty);
            body.set(&k._native_space, &Variant::nil());
            write(body, &k._native_exclude, Array::<Rid>::new());
        } else {
            write(body, &k._sent_revision, -1i64);
        }
        let mut owned = native.bind_mut();
        owned.set_perf_caches(body.get("perf_caches").booleanize());
        if read::<bool>(body, &k._in_tick) {
            owned.begin_tick();
        }
        drop(owned);
        native
    });
    if physics {
        if !read::<bool>(body, &k._static_world_sent)
            || !read::<bool>(body, &k._refused_sent)
            || !read::<bool>(body, &k._trace_world_sent)
        {
            native.bind_mut().send_pending(body.clone());
        }
        let space = body.get(&k._space);
        if space != body.get(&k._native_space) {
            body.set(&k._native_space, &space);
            native.bind_mut().set_space(space.to());
        }
        let exclude = body.get(&k.exclude);
        if exclude != body.get(&k._native_exclude) {
            let list = exclude.to::<Array<Rid>>();
            native.bind_mut().set_exclude(list.clone());
            write(body, &k._native_exclude, list.duplicate_shallow());
        }
    } else {
        let boxes = crate::names::read_array(body, &k.boxes);
        let planes = crate::names::read_array(body, &k.planes);
        let revision = body.get(&k._revision);
        let floor = body.get(&k.floor_y);
        let (nb, np) = (boxes.len() as i64, planes.len() as i64);
        if revision != body.get(&k._sent_revision)
            || nb != read::<i64>(body, &k._sent_boxes)
            || np != read::<i64>(body, &k._sent_planes)
            || floor != body.get(&k._sent_floor)
        {
            native.bind_mut().send_flat_boxes(floor.to(), boxes, planes);
            body.set(&k._sent_revision, &revision);
            write(body, &k._sent_boxes, nb);
            write(body, &k._sent_planes, np);
            body.set(&k._sent_floor, &floor);
        }
    }
    Some(native)
}

pub(crate) fn overlaps(body: &mut Obj, at: gs_sim_math::Vec3, h: f64, r: f64) -> bool {
    let (kind, own) = kind(body);
    if own & OVERLAPS != 0 {
        return body
            .call("overlaps", vslice![Vector3::new(at.x, at.y, at.z), h, r])
            .booleanize();
    }
    if kind == Kind::Hull {
        let mut hit = false;
        if let Ok(mut inner) = body.get("inner").try_to::<Obj>() {
            for name in ["collision_mask", "exclude", "pass_out_mask"] {
                let ours = body.get(name);
                if inner.get(name) != ours {
                    inner.set(name, &ours);
                }
            }
            hit = overlaps(&mut inner, at, h, r);
        }
        if hit {
            return true;
        }
        let list = hulls(body);
        let boxes = list
            .iter_shared()
            .filter_map(|v| v.try_to::<Aabb>().ok())
            .map(|b| {
                let v = |p: Vector3| gs_sim_math::Vec3::new(p.x, p.y, p.z);
                (v(b.position), v(b.size))
            });
        return gs_sim_motor::crouch::hull_above(boxes, at, h, r);
    }
    KEYS.with(|k| native(k, body, kind, own))
        .is_some_and(|mut native| {
            native.bind_mut().crouch_overlaps(
                at,
                h,
                r,
                body.get("collision_mask").to(),
                body.get("pass_out_mask").to(),
            )
        })
}

pub(crate) fn collider(body: &Obj, id: i64) -> Variant {
    let (kind, own) = kind(body);
    if own & COLLIDER != 0 {
        return body.clone().call("collider_node", &[id.to_variant()]);
    }
    if kind != Kind::Physics {
        return Variant::nil();
    }
    godot::obj::InstanceId::try_from_i64(id)
        .and_then(|id| Gd::<Node3D>::try_from_instance_id(id).ok())
        .to_variant()
}

pub(crate) fn refuse(body: &mut Obj, id: i64) {
    let (kind, own) = kind(body);
    if own & REFUSE != 0 {
        body.call("refuse_ground", vslice![id, true]);
        return;
    }
    if kind == Kind::Hull
        && let Ok(mut inner) = body.get("inner").try_to::<Obj>()
    {
        refuse(&mut inner, id);
    }
    if kind == Kind::Physics {
        let mut refused = body.get("_refused").to::<Dictionary<i64, bool>>();
        refused.set(id, true);
        if body.get("_refused_sent").booleanize()
            && let Ok(mut native) = body.get("_native").try_to::<Gd<GSSimFpsBody>>()
        {
            native.bind_mut().refuse_ground(id, true);
        }
    }
}

pub(crate) fn hulls(body: &mut Obj) -> VarArray {
    if HULL.own(body) & HULL_LIST != 0 {
        return body.call("_hull_list", &[]).try_to().unwrap_or_default();
    }
    let ticking = body.get("_in_tick").booleanize();
    if ticking && body.get("_gathered").booleanize() {
        return body.get("_boxes").to();
    }
    let source = body.get("hulls_fn").to::<Callable>();
    let boxes = if let Some(boxes) = crate::fc_tick::hulls::gather_player(&source) {
        boxes
    } else if source.is_valid() {
        source.callv(&VarArray::new()).try_to().unwrap_or_default()
    } else {
        VarArray::new()
    };
    body.set("_boxes", &boxes.to_variant());
    body.set("_gathered", &ticking.to_variant());
    body.set("_sent", &false.to_variant());
    boxes
}

pub(crate) fn single(
    body: &mut Obj,
    phase: i64,
    state: PackedFloat64Array,
    tun: PackedFloat64Array,
    mode: i64,
    boxes: VarArray,
) -> PackedFloat64Array {
    let (kind, own) = kind(body);
    if own & SINGLE != 0 {
        return body
            .call("native_tick", vslice![phase, state, tun, mode, boxes])
            .try_to()
            .unwrap_or_default();
    }
    stock_single(body, kind, own, phase, state, tun, mode, boxes)
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn stock_single(
    body: &mut Obj,
    kind: Kind,
    own: u32,
    phase: i64,
    state: PackedFloat64Array,
    tun: PackedFloat64Array,
    mode: i64,
    boxes: VarArray,
) -> PackedFloat64Array {
    if kind == Kind::Hull {
        let Some(mut inner) = body.get("inner").try_to::<Obj>().ok().filter(|_| mode == 0) else {
            return PackedFloat64Array::new();
        };
        sync(body, own, &mut inner);
        let ticking = body.get("_in_tick").booleanize();
        let sent = ticking && body.get("_sent").booleanize();
        let world =
            !body.get("hull_world").is_nil() && !(ticking && body.get("_gathered").booleanize());
        let mut out = if sent || world {
            single(
                &mut inner,
                phase,
                state.clone(),
                tun.clone(),
                if sent { 2 } else { 3 },
                VarArray::new(),
            )
        } else {
            PackedFloat64Array::new()
        };
        if out.is_empty() && !sent {
            out = single(&mut inner, phase, state, tun, 1, hulls(body));
        }
        if out.len() >= 23 {
            KEYS.with(|k| {
                write(body, &k._sent, ticking);
                for (name, value) in [&k.world_touches, &k.hull_blocks, &k.hull_stops]
                    .into_iter()
                    .zip(&out.as_slice()[20..23])
                {
                    add(body, name, *value as i64);
                }
            });
        }
        return out;
    }
    let meta = PackedInt64Array::from([0, 0, 0]).to_variant();
    let Ok(mut native) = stock_batch(body, kind, own, &meta, 0, mode).try_to::<Gd<GSSimFpsBody>>()
    else {
        return PackedFloat64Array::new();
    };
    KEYS.with(|k| add(body, &k.native_ticks, 1));
    let mask = body.get("collision_mask").to();
    let pass = body.get("pass_out_mask").to();
    let mut native = native.bind_mut();
    match phase {
        0 => native.motor_pre(state, tun, mode, boxes, mask, pass),
        2 => native.motor_tick(state, tun, mode, boxes, mask, pass),
        _ => native.motor_post(state, tun, mode, boxes, mask, pass),
    }
}

pub(crate) fn batch_open(body: &mut Obj, meta: &Variant, at: i64) -> Variant {
    let (kind, own) = kind(body);
    if own & OPEN != 0 {
        let args = [meta.clone(), at.to_variant()];
        return KEYS.with(|k| body.call(&k.native_batch_open, &args));
    }
    stock_open(body, kind, own, meta, at)
}

fn stock_open(body: &mut Obj, kind: Kind, own: u32, meta: &Variant, at: i64) -> Variant {
    KEYS.with(|k| {
        let on = |name: &StringName| read::<bool>(body, name);
        // A flat body has no opened tick of its own: only a wrapper's.
        if own & TICK != 0 || kind == Kind::Flat || on(&k._in_tick) {
            return Variant::nil();
        }
        if kind == Kind::Physics {
            return stock_batch(body, kind, own, meta, at, 0);
        }
        if body.get(&k.hull_world).is_nil() || on(&k._gathered) || on(&k._sent) {
            return Variant::nil();
        }
        let stock = held::<Object>(body, &k.inner).is_some_and(|inner| {
            let (kind, own) = self::kind(&inner);
            kind != Kind::Hull && own & TICK == 0
        });
        if !stock {
            return Variant::nil();
        }
        through(k, body, own, meta, at)
    })
}

/// A batched tick of `body` ran: the contacts it counted (`[touches, blocks, stops]`).
pub(crate) fn batch_done(body: &mut Obj, counts: [i64; 3]) {
    let (kind, own) = kind(body);
    if own & DONE != 0 {
        KEYS.with(|k| body.call(&k.native_batch_done, &counts.map(|c| c.to_variant())));
    } else {
        stock_done(body, kind, counts);
    }
}

fn stock_done(body: &mut Obj, kind: Kind, counts: [i64; 3]) {
    KEYS.with(|k| {
        if kind != Kind::Hull {
            add(body, &k.native_ticks, 1);
            return;
        }
        let ticking: bool = read(body, &k._in_tick);
        write(body, &k._sent, ticking);
        for (name, by) in [&k.world_touches, &k.hull_blocks, &k.hull_stops]
            .into_iter()
            .zip(counts)
        {
            add(body, name, by);
        }
        if let Some(mut inner) = held::<Object>(body, &k.inner) {
            batch_done(&mut inner, counts);
        }
    });
}

/// The same for a script that drives a body itself, and for an override's `super` call: each does the stock part of the body it
/// is given.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimBodyTicks {}

#[godot_api]
impl GSSimBodyTicks {
    #[func]
    fn native_tick(
        &self,
        mut body: Obj,
        phase: i64,
        state: PackedFloat64Array,
        tun: PackedFloat64Array,
        mode: i64,
        boxes: VarArray,
    ) -> PackedFloat64Array {
        let (kind, own) = kind(&body);
        stock_single(&mut body, kind, own, phase, state, tun, mode, boxes)
    }
    #[func]
    fn sync_body(&self, mut body: Obj) -> Option<Gd<GSSimFpsBody>> {
        let (kind, own) = kind(&body);
        KEYS.with(|k| native(k, &mut body, kind, own & !NATIVE))
    }

    #[func]
    fn begin_tick(&self, mut body: Obj) {
        crate::calls::hit("GSSimBodyTicks.begin_tick");
        let (kind, _) = kind(&body);
        if kind != Kind::Other {
            edge(&mut body, kind, true);
        }
    }

    #[func]
    fn end_tick(&self, mut body: Obj) {
        crate::calls::hit("GSSimBodyTicks.end_tick");
        let (kind, _) = kind(&body);
        if kind != Kind::Other {
            edge(&mut body, kind, false);
        }
    }

    #[func]
    fn native_batch(&self, mut body: Obj, meta: Variant, at: i64, mode: i64) -> Variant {
        crate::calls::hit("GSSimBodyTicks.native_batch");
        match kind(&body) {
            (Kind::Other, _) => Variant::nil(),
            (kind, own) => stock_batch(&mut body, kind, own, &meta, at, mode),
        }
    }

    #[func]
    fn native_batch_open(&self, mut body: Obj, meta: Variant, at: i64) -> Variant {
        crate::calls::hit("GSSimBodyTicks.native_batch_open");
        match kind(&body) {
            (Kind::Other, _) => Variant::nil(),
            (kind, own) => stock_open(&mut body, kind, own, &meta, at),
        }
    }

    #[func]
    fn native_batch_done(&self, mut body: Obj, touches: i64, blocks: i64, stops: i64) {
        crate::calls::hit("GSSimBodyTicks.native_batch_done");
        let (kind, _) = kind(&body);
        if kind != Kind::Other {
            stock_done(&mut body, kind, [touches, blocks, stops]);
        }
    }
}
