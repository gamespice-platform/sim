//! `GSSimMapPlaces`: a map's volumes on one player that is not in a [`crate::batch::GSSimMotorBatch`]: a client's own,
//! or one the server ticks alone. The same rules as the batch's, one call a tick.

use crate::motor::GSSimFpsBody;
use crate::motor_places::{Ask, at, read_places};
use godot::prelude::*;
use gs_sim_motor::cols;
use gs_sim_motor::crouch;
use gs_sim_motor::ladder::LadderTun;
use gs_sim_motor::places::{Places, Visit};
use gs_sim_motor::tick::State;

/// [method visit]'s flags: the player changed, and it is under the map's floor.
const CHANGED: i64 = 1;
const FELL: i64 = 2;

/// One map's volumes; [method set_places] comes first.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapPlaces {
    places: Places,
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
        mut body: Gd<GSSimFpsBody>,
        meta: PackedInt64Array,
        hulls: VarArray,
        columns: PackedFloat64Array,
        tun: PackedFloat64Array,
        extra: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimMapPlaces.visit");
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
            .visit(&self.places, &mut s, v, t, &ask, &hulls);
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
