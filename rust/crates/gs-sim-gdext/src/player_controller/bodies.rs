//! `GSSimBodyTicks`: a map body's part of a player's tick around the motor (`GSFpsHullBody`, `GSFpsPhysicsBody`,
//! `GSFpsFlatBody`): the tick's start and end, the native body a batch runs on, and the counters afterwards. The batches here
//! call the functions; a body whose class overrides one of them is asked in script.

use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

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
    _nat,
    _sync,
    revalidate,
    set_hull_world,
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
];
const BEGIN: u32 = 1;
const END: u32 = 1 << 1;
const BATCH: u32 = 1 << 2;
const OPEN: u32 = 1 << 3;
const SYNC: u32 = 1 << 4;
const DONE: u32 = 1 << 5;
/// What a tick opened by the batch leaves out.
const TICK: u32 = BEGIN | END | BATCH | OPEN | SYNC;

/// The hulls mode of a body whose hulls the shared hull world gathers.
const WORLD: i64 = 3;

static HULL: Stock = Stock::new("gs_fps_hull_body.gd", HOOKS);
static PHYSICS: Stock = Stock::new("gs_fps_physics_body.gd", HOOKS);
static FLAT: Stock = Stock::new("gs_fps_flat_body.gd", HOOKS);

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Hull,
    Physics,
    Flat,
    Other,
}

/// What `body` is, and the hooks its class overrides.
fn kind(body: &Obj) -> (Kind, u32) {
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
        if let Some(mut native) = held::<Object>(body, &k._native) {
            native.call(if on { &k.begin_tick } else { &k.end_tick }, &[]);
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
        let Some(mut native) = native(k, body, kind) else {
            return Variant::nil();
        };
        if mode == WORLD {
            let world = body.get(&k._hull_world);
            if world.is_nil() {
                return Variant::nil();
            }
            if !read::<bool>(body, &k._hull_world_sent) {
                native.call(&k.set_hull_world, &[world, body.get(&k._hull_slot)]);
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
    if own & SYNC != 0 {
        body.call(&k._sync, &[]);
    } else {
        for name in [&k.collision_mask, &k.pass_out_mask, &k.exclude] {
            let ours = body.get(name);
            if inner.get(name) != ours {
                inner.set(name, &ours);
            }
        }
    }
    batch(&mut inner, meta, at, WORLD)
}

/// The native body, asked of the script only when something of it still has to be made or sent.
fn native(k: &Keys, body: &mut Obj, kind: Kind) -> Option<Obj> {
    let physics = kind == Kind::Physics;
    if physics && body.get(&k._space).is_nil() && !body.call(&k.revalidate, &[]).booleanize() {
        return None;
    }
    if let Some(native) = held::<Object>(body, &k._native) {
        let same = |a: &StringName, b: &StringName| body.get(a) == body.get(b);
        let ready = if physics {
            read::<bool>(body, &k._static_world_sent)
                && read::<bool>(body, &k._refused_sent)
                && read::<bool>(body, &k._trace_world_sent)
                && same(&k._space, &k._native_space)
                && same(&k.exclude, &k._native_exclude)
        } else {
            let len = |name: &StringName| crate::names::read_array(body, name).len() as i64;
            same(&k._revision, &k._sent_revision)
                && len(&k.boxes) == read::<i64>(body, &k._sent_boxes)
                && len(&k.planes) == read::<i64>(body, &k._sent_planes)
                && same(&k.floor_y, &k._sent_floor)
        };
        if ready {
            return Some(native);
        }
    }
    body.call(&k._nat, &[])
        .try_to::<Option<Obj>>()
        .ok()
        .flatten()
}

/// [`batch`] of a row whose tick the batch also opens and closes; nil when this body's tick must be opened by its caller.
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
