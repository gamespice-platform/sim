//! `GSSimHullView`: gs-player-controller's lag-compensated hulls (`GSPlayerHullView`), one call per mover. The server
//! answers from its own ring ([`gs_sim_hull_view`]), a client from the feet its interpolator drew.

use godot::builtin::{AnyArray, AnyDictionary, VarDictionary, real};
use godot::classes::physics_server_3d::BodyState;
use godot::classes::{CollisionObject3D, PhysicsServer3D};
use godot::prelude::*;
use gs_sim_hull_view::{Answer, Ring, View};
use gs_sim_math::Vec3;
use gs_sim_motor::net_pack::snap_range;
use std::rc::Rc;

/// Every player's recorded feet, and the hulls standing in the past.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHullView {
    /// Player key to its place in `rings`, keyed by the engine so any key a game uses compares as in script.
    rows: VarDictionary,
    rings: Vec<Ring>,
    held: Vec<(Rid, Transform3D)>,
    /// The wire grid of a replicated position: min, max and bits.
    grid: Option<(f64, f64, i64)>,
    keys: Rc<Owner>,
}

crate::names::names!(Owner {
    view_fn,
    is_server,
    teleport_cut,
    snap_fn,
    reach,
    client_fn,
    counts,
    moved_total,
    grid_snap_fn = "_grid_snap_fn",
    warn_miss = "_warn_miss",
    ring,
    interp,
    miss,
    teleport,
    none,
});

/// Misses between two warnings.
const WARN_EVERY: i64 = 256;

/// One mover's question, the same for every hull.
struct Ask {
    view: View,
    teleport_cut: f64,
    /// Hulls further than this from the feet, then and now, are left alone.
    near: Option<(Vector3, f64)>,
}

fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn far(a: Vector3, b: Vector3, reach: f64) -> bool {
    let d = (a - b).abs();
    f64::from(d.x.max(d.y).max(d.z)) > reach
}

fn body_transform(server: &Gd<PhysicsServer3D>, rid: Rid) -> Transform3D {
    server
        .body_get_state(rid, BodyState::TRANSFORM)
        .try_to::<Transform3D>()
        .unwrap_or(Transform3D::IDENTITY)
}

/// Drops the native grid of a `GSPlayerHullView` whose snap rule changed. The script is asked on a change only.
#[allow(dead_code)] // Its callers sit behind other features.
pub(crate) fn check_grid(view: &mut Gd<Object>) {
    if let Ok(grid) = view.get("_grid_snap_fn").try_to::<Callable>()
        && grid.is_valid()
        && grid.to_variant() != view.get("snap_fn")
    {
        view.call("_check_grid", &[]);
    }
}

impl GSSimHullView {
    fn ring(&self, key: &Variant) -> Option<&Ring> {
        let row = self.rows.get(key)?.try_to::<i64>().ok()?;
        self.rings.get(row as usize)
    }

    /// Drops every ring whose player is not in `positions`.
    fn forget_absent(&mut self, positions: &VarDictionary) {
        let mut rows = VarDictionary::new();
        let mut rings = Vec::with_capacity(positions.len());
        for (key, row) in self.rows.iter_shared() {
            if positions.contains_key(&key) {
                rows.set(&key, rings.len() as i64);
                rings.push(std::mem::take(&mut self.rings[row.to::<i64>() as usize]));
            }
        }
        self.rows = rows;
        self.rings = rings;
    }
}

/// `feet` on the wire's grid: the grid itself when it is known, else the game's `snap`.
fn snapped(this: &Gd<GSSimHullView>, feet: Vector3, snap: &Callable) -> Vector3 {
    let grid = this.bind().grid;
    if let Some((min, max, bits)) = grid {
        let on = |v: f32| snap_range(f64::from(v), min, max, bits) as f32;
        return Vector3::new(on(feet.x), on(feet.y), on(feet.z));
    }
    if !snap.is_valid() {
        return feet;
    }
    snap.call(&[feet.to_variant()])
        .try_to::<Vector3>()
        .unwrap_or(feet)
}

/// Stands one hull at `feet`, unless it is there already or out of the mover's reach.
fn stand(this: &mut Gd<GSSimHullView>, rid: Rid, feet: Vector3, ask: &Ask) {
    let mut server = PhysicsServer3D::singleton();
    let now = body_transform(&server, rid);
    if vec3(feet).is_equal_approx(vec3(now.origin)) {
        return;
    }
    if let Some((mover, reach)) = ask.near
        && far(mover, feet, reach)
        && far(mover, now.origin, reach)
    {
        return;
    }
    this.bind_mut().held.push((rid, now));
    let moved = Transform3D::new(now.basis, feet);
    server.body_set_state(rid, BodyState::TRANSFORM, &moved.to_variant());
}

/// The mover's feet and its reach, when both were given.
fn near(mover_feet: &Variant, reach: f64) -> Option<(Vector3, f64)> {
    let feet = mover_feet.try_to::<Vector3>().ok()?;
    (reach > 0.0).then_some((feet, reach))
}

/// Stands every hull but `mover`'s where `answer` says. `[0, answered, missed, teleported]`.
fn stand_all(
    this: &mut Gd<GSSimHullView>,
    mover: &Variant,
    bodies: AnyDictionary,
    snap: &Callable,
    ask: &Ask,
    answer: impl Fn(&Gd<GSSimHullView>, &Variant) -> Answer,
) -> [i64; 4] {
    let mut counts = [0i64; 4];
    for (key, body) in crate::any_dict::read(bodies).iter_shared() {
        if key == *mover {
            continue;
        }
        let Ok(body) = body.try_to::<Gd<CollisionObject3D>>() else {
            continue;
        };
        match answer(this, &key) {
            Answer::Miss => counts[2] += 1,
            Answer::Teleport => counts[3] += 1,
            Answer::Feet(v) => {
                counts[1] += 1;
                let feet = snapped(this, Vector3::new(v.x, v.y, v.z), snap);
                stand(this, body.get_rid(), feet, ask);
            }
        }
    }
    counts
}

#[godot_api]
impl GSSimHullView {
    /// Snaps to a range-quantised grid instead of asking the game: [param min]..[param max] per axis in [param bits] bits
    /// (gs-net's `VECTOR3_POSITION`). False, and the game's snap stays in use, when that is no valid range.
    #[func]
    fn set_grid(&mut self, min: f64, max: f64, bits: i64) -> bool {
        crate::calls::hit("GSSimHullView.set_grid");
        self.grid = (max > min && (1..=62).contains(&bits)).then_some((min, max, bits));
        self.grid.is_some()
    }

    /// Records every player's feet at [param tick], snapped. [param positions] is `{key: Vector3}`; a player absent from it
    /// is forgotten.
    #[func(gd_self)]
    pub(crate) fn record(
        mut this: Gd<Self>,
        tick: i64,
        positions: AnyDictionary,
        capacity: i64,
        snap: Callable,
    ) {
        crate::calls::hit("GSSimHullView.record");
        let positions = crate::any_dict::read(positions);
        for (key, at) in positions.iter_shared() {
            let Ok(at) = at.try_to::<Vector3>() else {
                continue;
            };
            let feet = vec3(snapped(&this, at, &snap));
            let mut me = this.bind_mut();
            let row = me.rows.get(&key).and_then(|r| r.try_to::<i64>().ok());
            let row = row.unwrap_or_else(|| {
                let next = me.rings.len() as i64;
                me.rows.set(&key, next);
                me.rings.push(Ring::default());
                next
            });
            me.rings[row as usize].record(tick, feet, capacity);
        }
        if this.bind().rings.len() > positions.len() {
            this.bind_mut().forget_absent(&positions);
        }
    }

    /// Feet of [param key] at exactly [param tick], or null.
    #[func]
    fn ring_at(&self, key: Variant, tick: i64) -> Variant {
        crate::calls::hit("GSSimHullView.ring_at");
        match self.ring(&key).and_then(|r| r.at(tick)) {
            Some(v) => Vector3::new(v.x, v.y, v.z).to_variant(),
            None => Variant::nil(),
        }
    }

    /// Stands every hull in [param bodies] (`{key: CollisionObject3D}`) but [param mover]'s where it was at
    /// [param render], between the ticks [param older] and [param older] + [param span] ([param older] -1: the two around
    /// it). [param mover_feet], when a Vector3, and [param reach] above 0 leave far hulls alone.
    /// Returns `[moved, answered, missed, teleported]`; empty when hulls are still rewound.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // one call per mover, a flat row of plain values
    pub(crate) fn rewind(
        mut this: Gd<Self>,
        mover: Variant,
        bodies: AnyDictionary,
        render: f64,
        older: i64,
        span: i64,
        teleport_cut: f64,
        snap: Callable,
        reach: f64,
        mover_feet: Variant,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimHullView.rewind");
        if !this.bind().held.is_empty() {
            return PackedInt64Array::new();
        }
        let ask = Ask {
            view: View {
                render,
                older,
                span,
            },
            teleport_cut,
            near: near(&mover_feet, reach),
        };
        let mut counts = stand_all(&mut this, &mover, bodies, &snap, &ask, |view, key| {
            view.bind()
                .ring(key)
                .map_or(Answer::Miss, |r| r.drawn(&ask.view, ask.teleport_cut))
        });
        counts[0] = this.bind().held.len() as i64;
        PackedInt64Array::from(counts)
    }

    /// [method rewind] on a client: each hull stands where [param drawn], `(other, older, span, render) -> Vector3 or
    /// null`, says the game drew that player. No teleports are counted; the game's own answer already leaves them out.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // one call per mover, a flat row of plain values
    fn rewind_drawn(
        mut this: Gd<Self>,
        mover: Variant,
        bodies: AnyDictionary,
        render: f64,
        older: i64,
        span: i64,
        drawn: Callable,
        snap: Callable,
        reach: f64,
        mover_feet: Variant,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimHullView.rewind_drawn");
        if !drawn.is_valid() {
            return PackedInt64Array::new();
        }
        let view = View {
            render,
            older,
            span,
        };
        let near = near(&mover_feet, reach);
        let (older, span, render) = (older.to_variant(), span.to_variant(), render.to_variant());
        stand_drawn(&mut this, &mover, bodies, &snap, view, near, |key| {
            drawn.call(&[key.clone(), older.clone(), span.clone(), render.clone()])
        })
    }

    /// How many players in [param bodies] other than [param mover] have a live hull.
    #[func]
    pub(crate) fn others(&self, mover: Variant, bodies: AnyDictionary) -> i64 {
        crate::calls::hit("GSSimHullView.others");
        let bodies = crate::any_dict::read(bodies);
        let live = |body: &Variant| body.try_to::<Gd<CollisionObject3D>>().is_ok();
        bodies
            .iter_shared()
            .filter(|(key, body)| *key != mover && live(body))
            .count() as i64
    }

    /// Puts every rewound hull back; returns how many.
    #[func]
    pub(crate) fn restore(&mut self) -> i64 {
        crate::calls::hit("GSSimHullView.restore");
        let mut server = PhysicsServer3D::singleton();
        let held = std::mem::take(&mut self.held);
        for (rid, was) in &held {
            server.body_set_state(*rid, BodyState::TRANSFORM, &was.to_variant());
        }
        held.len() as i64
    }

    /// How many hulls stand in the past.
    #[func]
    fn rewound(&self) -> i64 {
        crate::calls::hit("GSSimHullView.rewound");
        self.held.len() as i64
    }
}

/// Stands every hull but `mover`'s where `drawn` says the client drew that player; a non-Vector3 is a miss.
fn stand_drawn(
    this: &mut Gd<GSSimHullView>,
    mover: &Variant,
    bodies: AnyDictionary,
    snap: &Callable,
    view: View,
    near: Option<(Vector3, f64)>,
    drawn: impl Fn(&Variant) -> Variant,
) -> PackedInt64Array {
    if !this.bind().held.is_empty() {
        return PackedInt64Array::new();
    }
    let ask = Ask {
        view,
        teleport_cut: 0.0,
        near,
    };
    let mut counts = stand_all(this, mover, bodies, snap, &ask, |_, key| {
        drawn(key)
            .try_to::<Vector3>()
            .map_or(Answer::Miss, |feet| Answer::Feet(vec3(feet)))
    });
    counts[0] = this.bind().held.len() as i64;
    PackedInt64Array::from(counts)
}

/// The client's hulls off the interpolator itself, for a view this library knows and no `client_fn` of its own; None asks
/// that `client_fn`.
#[allow(unused_variables)] // a build without the game's module answers None
fn drawn_natively(
    this: &mut Gd<GSSimHullView>,
    owner: &Gd<RefCounted>,
    mover: &Variant,
    bodies: &AnyDictionary,
    snap: &Callable,
    view: View,
    near: Option<(Vector3, f64)>,
) -> Option<PackedInt64Array> {
    #[cfg(all(feature = "airdrift", feature = "net_core"))]
    if crate::airdrift_port::hulls::ours(owner) {
        let (older, span, render) = (view.older, view.span, view.render);
        let seats = crate::airdrift_port::hulls::Seats::of(owner);
        return Some(stand_drawn(
            this,
            mover,
            bodies.clone(),
            snap,
            view,
            near,
            |key| seats.drawn(key, older, span, render),
        ));
    }
    #[cfg(feature = "net_bits")]
    if !owner
        .get("client_fn")
        .try_to::<Callable>()
        .is_ok_and(|asks| asks.is_valid())
        && let Some((hull, own)) = crate::gs_net::hull_samples::wired(owner)
    {
        let (older, span, render) = (view.older, view.span, view.render);
        return Some(stand_drawn(
            this,
            mover,
            bodies.clone(),
            snap,
            view,
            near,
            |key| crate::gs_net::hull_samples::wired_drawn(&hull, own, key, older, span, render),
        ));
    }
    None
}

/// `[lag_q, command_tick, back, span]` of `mover`'s last command: the game's `view_fn`, else read off the behaviour of a
/// game this library knows.
fn sent_view(owner: &Gd<RefCounted>, keys: &Owner, mover: &Variant) -> Option<[i64; 4]> {
    #[cfg(all(feature = "airdrift", feature = "net_core"))]
    if crate::airdrift_port::hulls::ours(owner) {
        return crate::airdrift_port::hulls::sent(owner, mover);
    }
    let asks = callable(owner, &keys.view_fn);
    #[cfg(feature = "net_bits")]
    let row = match asks {
        Some(asks) => asks.call(std::slice::from_ref(mover)),
        None => {
            let (mut hull, own) = crate::gs_net::hull_samples::wired(owner)?;
            crate::gs_net::hull_samples::wired_sent(&mut hull, own, mover)
        }
    };
    #[cfg(not(feature = "net_bits"))]
    let row = asks?.call(std::slice::from_ref(mover));
    let row = row.try_to::<AnyArray>().ok()?;
    let row = crate::any_dict::array(row);
    (row.len() >= 4).then(|| [0, 1, 2, 3].map(|i| int(&row.at(i))))
}

/// Adds `by` to one of the script's counts.
fn bump(counts: &mut VarDictionary, key: &StringName, by: i64) -> i64 {
    let key = key.to_string();
    let was = counts
        .get(key.as_str())
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or(0);
    counts.set(key.as_str(), was + by);
    was
}

/// Counts `missed` ticks the ring did not hold on `owner`, which warns once every [`WARN_EVERY`].
fn count_missed(this: &Gd<GSSimHullView>, owner: &mut Gd<RefCounted>, missed: i64) {
    if missed <= 0 {
        return;
    }
    let keys = this.bind().keys.clone();
    let mut counts = crate::names::read::<VarDictionary>(owner, &keys.counts);
    let was = bump(&mut counts, &keys.miss, missed);
    if (was + WARN_EVERY - 1) / WARN_EVERY != (was + missed + WARN_EVERY - 1) / WARN_EVERY {
        owner.call(&keys.warn_miss, &[]);
    }
}

/// A valid callable property of `owner`.
fn callable(owner: &Gd<RefCounted>, name: &StringName) -> Option<Callable> {
    owner
        .get(name)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}

/// `int(v)` for a view field.
fn int(v: &Variant) -> i64 {
    v.try_to::<i64>()
        .or_else(|_| v.try_to::<f64>().map(|f| f as i64))
        .unwrap_or(0)
}

/// `GSPlayerHullView.resolve`: the render tick and the bracket's older tick (-1 for none).
fn bracket(lag_q: i64, command_tick: i64, back: i64, span: i64, tick: i64) -> (f64, i64) {
    let render = tick as f64 - lag_q as f64 * 0.25;
    let mut older = -1;
    if back >= 0 && command_tick >= 0 {
        older = command_tick - back;
        if span > 0 && render > (older + span) as f64 {
            older += ((render - older as f64) / span as f64) as i64 * span;
            if older as f64 > render {
                older -= span;
            }
        }
    }
    (render, older)
}

#[godot_api(secondary)]
impl GSSimHullView {
    /// Stands the hulls where `mover`'s last command said, read off the script `owner` (a `GSPlayerHullView`), and
    /// keeps its counts.
    #[func(gd_self)]
    pub(crate) fn rewind_view(
        mut this: Gd<Self>,
        mut owner: Gd<RefCounted>,
        mover: Variant,
        bodies: AnyDictionary,
        tick: i64,
        mover_feet: Variant,
    ) {
        crate::calls::hit("GSSimHullView.rewind_view");
        this.bind_mut().restore();
        let keys = this.bind().keys.clone();
        let sent = sent_view(&owner, &keys, &mover).filter(|row| row[0] >= 0);
        let mut counts = crate::names::read::<VarDictionary>(&owner, &keys.counts);
        let Some([lag_q, command_tick, back, span]) = sent else {
            let others = this.bind().others(mover, bodies);
            bump(&mut counts, &keys.none, others);
            return;
        };
        let snap = callable(&owner, &keys.snap_fn).unwrap_or_else(Callable::invalid);
        let grid_snap = callable(&owner, &keys.grid_snap_fn);
        if grid_snap.is_some_and(|g| g != snap) {
            crate::names::write(&mut owner, &keys.grid_snap_fn, Callable::invalid());
            this.bind_mut().grid = None;
        }
        let (render, older) = bracket(lag_q, command_tick, back, span, tick);
        let is_server = crate::names::read::<bool>(&owner, &keys.is_server);
        let reach = crate::names::read::<f64>(&owner, &keys.reach);
        let tally = if is_server {
            let cut = crate::names::read::<f64>(&owner, &keys.teleport_cut);
            Self::rewind(
                this.clone(),
                mover,
                bodies,
                render,
                older,
                span,
                cut,
                snap,
                reach,
                mover_feet,
            )
        } else if let Some(tally) = drawn_natively(
            &mut this,
            &owner,
            &mover,
            &bodies,
            &snap,
            View {
                render,
                older,
                span,
            },
            near(&mover_feet, reach),
        ) {
            tally
        } else {
            let drawn = callable(&owner, &keys.client_fn).unwrap_or_else(Callable::invalid);
            Self::rewind_drawn(
                this.clone(),
                mover,
                bodies,
                render,
                older,
                span,
                drawn,
                snap,
                reach,
                mover_feet,
            )
        };
        let tally = tally.as_slice();
        if tally.len() >= 4 {
            let moved = crate::names::read::<i64>(&owner, &keys.moved_total);
            crate::names::write(&mut owner, &keys.moved_total, moved + tally[0]);
            let kind = if is_server { &keys.ring } else { &keys.interp };
            bump(&mut counts, kind, tally[1]);
            bump(&mut counts, &keys.teleport, tally[3]);
        }
        let missed = tally.get(2).copied().unwrap_or(0);
        count_missed(&this, &mut owner, missed);
    }

    /// Counts `missed` ticks the ring did not hold on `owner`.
    #[func(gd_self)]
    pub(crate) fn count_miss(this: Gd<Self>, mut owner: Gd<RefCounted>, missed: i64) {
        crate::calls::hit("GSSimHullView.count_miss");
        count_missed(&this, &mut owner, missed);
    }

    /// Feet of `key` blended between the ticks `older` and `newer` at `render`, counted on `owner`; null when
    /// either is not held or they are a teleport apart.
    #[func(gd_self)]
    fn ring_between(
        this: Gd<Self>,
        mut owner: Gd<RefCounted>,
        key: Variant,
        older: i64,
        newer: i64,
        render: f64,
    ) -> Variant {
        crate::calls::hit("GSSimHullView.ring_between");
        let ends = {
            let me = this.bind();
            me.ring(&key).and_then(|r| r.at(older).zip(r.at(newer)))
        };
        let Some((a, b)) = ends else {
            count_missed(&this, &mut owner, 1);
            return Variant::nil();
        };
        let keys = this.bind().keys.clone();
        let mut counts = crate::names::read::<VarDictionary>(&owner, &keys.counts);
        let cut = crate::names::read::<f64>(&owner, &keys.teleport_cut);
        let (a, b) = (Vector3::new(a.x, a.y, a.z), Vector3::new(b.x, b.y, b.z));
        if f64::from(a.distance_to(b)) > cut {
            bump(&mut counts, &keys.teleport, 1);
            return Variant::nil();
        }
        let alpha = if newer <= older {
            0.0
        } else {
            ((render - older as f64) / (newer - older) as f64).clamp(0.0, 1.0)
        };
        bump(&mut counts, &keys.ring, 1);
        a.lerp(b, alpha as real).to_variant()
    }
}
