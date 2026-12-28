//! `GSSimHullView`: gs-player-controller's lag-compensated hulls (`GSPlayerHullView`), one call per mover. The server
//! answers from its own ring ([`gs_sim_hull_view`]), a client from the feet its interpolator drew.

use godot::builtin::{AnyDictionary, VarDictionary};
use godot::classes::physics_server_3d::BodyState;
use godot::classes::{CollisionObject3D, PhysicsServer3D};
use godot::prelude::*;
use gs_sim_hull_view::{Answer, Ring, View};
use gs_sim_math::Vec3;
use gs_sim_motor::net_pack::snap_range;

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
}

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
    fn record(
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
        if !drawn.is_valid() || !this.bind().held.is_empty() {
            return PackedInt64Array::new();
        }
        let ask = Ask {
            view: View {
                render,
                older,
                span,
            },
            teleport_cut: 0.0,
            near: near(&mover_feet, reach),
        };
        let (older, span, render) = (older.to_variant(), span.to_variant(), render.to_variant());
        let mut counts = stand_all(&mut this, &mover, bodies, &snap, &ask, |_, key| {
            drawn
                .call(&[key.clone(), older.clone(), span.clone(), render.clone()])
                .try_to::<Vector3>()
                .map_or(Answer::Miss, |feet| Answer::Feet(vec3(feet)))
        });
        counts[0] = this.bind().held.len() as i64;
        PackedInt64Array::from(counts)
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
