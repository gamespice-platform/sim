//! `GSSimInterpolator`'s answer to a shot: which targets a firing command names, over lists the script made or over a
//! `GSSimViewRoster`, the client's remote players kept here and written when one joins, leaves, dies or comes back.

use godot::prelude::*;
use gs_sim_interp::Shot;

use crate::interp::GSSimInterpolator;

/// One remote player a shot may name.
struct Remote {
    net_id: i64,
    /// Where it stands.
    body: InstanceId,
    /// The behaviour whose state says where its feet are, for one the last frame did not draw.
    state: InstanceId,
    living: bool,
}

/// The remote players of a client, in the order they were added.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewRoster {
    rows: Vec<Remote>,
}

#[godot_api]
impl GSSimViewRoster {
    #[constant]
    const API: i64 = 1;

    /// Adds a remote player, or replaces the one with this id where it stands in the order.
    #[func]
    fn put(&mut self, net_id: i64, body: Gd<Node3D>, state: Gd<Object>, living: bool) {
        crate::calls::hit("GSSimViewRoster.put");
        let row = Remote {
            net_id,
            body: body.instance_id(),
            state: state.instance_id(),
            living,
        };
        match self.rows.iter_mut().find(|r| r.net_id == net_id) {
            Some(held) => *held = row,
            None => self.rows.push(row),
        }
    }

    /// A player died or came back. The id is last, so a signal that says only `living` can be bound to it.
    #[func]
    fn set_living(&mut self, living: bool, net_id: i64) {
        crate::calls::hit("GSSimViewRoster.set_living");
        if let Some(row) = self.rows.iter_mut().find(|r| r.net_id == net_id) {
            row.living = living;
        }
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimViewRoster.clear");
        self.rows.clear();
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimViewRoster.count");
        self.rows.len() as i64
    }
}

/// The ten numbers of `view_targets`: the command's tick and the shot.
fn shot_of(eye: Vector3, aim: Vector3, numbers: &[f64]) -> Option<(i64, Shot)> {
    let &[
        tick,
        cone,
        render,
        newest,
        fresh,
        room_a,
        room_b,
        slack,
        max_ticks,
        per_m,
    ] = numbers
    else {
        godot_error!("GSSimInterpolator.view_targets: shot must be ten numbers");
        return None;
    };
    let shot = Shot {
        eye: [eye.x, eye.y, eye.z],
        aim: [aim.x, aim.y, aim.z],
        cone,
        render,
        newest: newest as i64,
        fresh: fresh != 0.0,
        room: (room_a as i64, room_b as i64),
        slack,
        max_ticks,
        per_m,
    };
    Some((tick as i64, shot))
}

impl GSSimInterpolator {
    /// Appends what the command says of `net_id`, if anything.
    fn name_target(
        &self,
        out: &mut VarArray,
        net_id: i64,
        key: Option<u32>,
        body: Vector3,
        feet: impl FnOnce() -> Vector3,
        (tick, shot): &(i64, Shot),
    ) {
        let frame = self.frame;
        let target = self.interp.view_target(
            net_id,
            key,
            |plan| plan.last.as_ref().filter(|_| plan.frame == frame),
            [body.x, body.y, body.z],
            || {
                let f = feet();
                [f.x, f.y, f.z]
            },
            shot,
        );
        let Some(t) = target else {
            return;
        };
        let mut entry = varray![net_id, tick - t.older, t.newer - t.older];
        if t.ease != [0; 3] {
            for e in t.ease {
                entry.push(&(e as i64).to_variant());
            }
        }
        out.push(&entry.to_variant());
    }
}

#[godot_api(secondary)]
impl GSSimInterpolator {
    /// A firing command's own targets (Fatal Contact's `_view_targets`), in `net_ids` order: an
    /// array `[id, tick - older, newer - older]` for each entity in the cone whose drawn sample
    /// pair the command's shared one does not already say, with the ease `x, y, z` appended when
    /// the last draw sat off its line. `bodies` is where each stands and `feet` where its state
    /// says it does, for one the last frame did not draw. `shot` is ten numbers: the command's
    /// tick, the cone's cosine, the render tick, the newest sample tick on screen, whether that
    /// frame is fresh (1 or 0), the shared pair's older and newer tick (-1 for none), the clamp
    /// slack and the extrapolation cap in ticks, and ease units per metre. Needs `set_lean`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn view_targets(
        &self,
        net_ids: PackedInt64Array,
        bodies: PackedVector3Array,
        feet: PackedVector3Array,
        property: StringName,
        eye: Vector3,
        aim: Vector3,
        shot: PackedFloat64Array,
    ) -> VarArray {
        crate::calls::hit("GSSimInterpolator.view_targets");
        let mut out = VarArray::new();
        let Some(shot) = shot_of(eye, aim, shot.as_slice()) else {
            return out;
        };
        let key = self.keys.get(&property).copied();
        let rows = net_ids.as_slice().iter().zip(bodies.as_slice());
        for ((&id, &body), &feet) in rows.zip(feet.as_slice()) {
            self.name_target(&mut out, id, key, body, || feet, &shot);
        }
        out
    }

    /// `view_targets` over a roster's living players, in its order. A body's place is read from its node, and its
    /// `property` from the behaviour only when the last frame did not draw it. One whose node is gone is passed over.
    #[func]
    pub(crate) fn view_roster_targets(
        &self,
        roster: Gd<GSSimViewRoster>,
        property: StringName,
        eye: Vector3,
        aim: Vector3,
        shot: PackedFloat64Array,
    ) -> VarArray {
        crate::calls::hit("GSSimInterpolator.view_roster_targets");
        let mut out = VarArray::new();
        let Some(shot) = shot_of(eye, aim, shot.as_slice()) else {
            return out;
        };
        let key = self.keys.get(&property).copied();
        for row in roster.bind().rows.iter().filter(|r| r.living) {
            let Ok(body) = Gd::<Node3D>::try_from_instance_id(row.body) else {
                continue;
            };
            let at = body.get_global_position();
            let feet = || {
                Gd::<Object>::try_from_instance_id(row.state)
                    .ok()
                    .and_then(|state| state.get(&property).try_to().ok())
                    .unwrap_or(at)
            };
            self.name_target(&mut out, row.net_id, key, at, feet, &shot);
        }
        out
    }
}
