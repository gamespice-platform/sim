//! `GSSimViewArms.aim_hands`, `seat_hands` and `sway`: the view arms' hands either side of the reach.
//! The maths is gs-sim-arms' `hands`.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_arms::hands::{
    Guard, Hold, NOWHERE, Stride, free_left, kept_deep, mitt_wrist, scale_y, seat, support_size,
    sway, wrist,
};
use gs_sim_figure::global_pose;

use crate::arms::{GSSimViewArms, pxf, v3};
use crate::arms_pass::{engine_v, engine_xf};

/// `aim_hands`' flags: real hands, the grip takes two, both fists up, the left target is asked for.
const REAL: i64 = 1;
const TWO: i64 = 2;
const UNARMED: i64 = 4;
const FREE: i64 = 8;

pub(crate) fn hold(at: &[Vector3]) -> Hold {
    Hold {
        forward: v3(at[0]),
        up: v3(at[1]),
        palm: v3(at[2]),
        fingers: v3(at[3]),
    }
}

#[godot_api(secondary)]
impl GSSimViewArms {
    /// Where the wrists go this frame (`GSPlayerViewArms._wrist_targets`, `_unarmed_right`,
    /// `_free_left_target`), `view` the arms node's world transform.
    ///
    /// `points`: grip, support (world), then for each hand forward, up (world), palm, fingers and
    /// centre (its pose row's; a mitt's palm offset is the first centre), the sway, the fists' rest
    /// (not finite on a new grip), their pump, and `run_left` with its pump. `numbers`: a hand's life
    /// size, both rows' sizes, `hand_min_depth`, `unarmed_follow_rate`, delta, run, run phase. `flags`:
    /// 1 real hands, 2 two-hand grip, 4 unarmed, 8 the free left target too.
    ///
    /// Returns `[right wrist, left wrist, right target, free left, rest]`, INF for what there is not.
    #[func]
    pub(crate) fn aim_hands(
        &self,
        view: Transform3D,
        points: PackedVector3Array,
        numbers: PackedFloat64Array,
        flags: i64,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimViewArms.aim_hands");
        let (Ok(p), Ok(n)) = (
            <&[Vector3; 17]>::try_from(points.as_slice()),
            <[f64; 8]>::try_from(numbers.as_slice()),
        ) else {
            godot_error!("GSSimViewArms.aim_hands: 17 points and 8 numbers");
            return PackedVector3Array::new();
        };
        let [life, size0, size1, min_depth, follow, delta, run, phase] = n;
        let view = pxf(&view);
        let two = flags & TWO != 0;
        let mut wrists = [NOWHERE; 2];
        if flags & REAL != 0 {
            let s = life * scale_y(&view);
            wrists[0] = wrist(v3(p[0]), &hold(&p[2..6]), v3(p[6]), s, size0, false);
            if two {
                wrists[1] = wrist(v3(p[1]), &hold(&p[7..11]), v3(p[11]), s, size1, true);
            }
        } else {
            wrists[0] = mitt_wrist(v3(p[0]), &view, v3(p[6]), false);
            if two {
                wrists[1] = mitt_wrist(v3(p[1]), &view, v3(p[6]), true);
            }
        }
        kept_deep(&mut wrists, &view, min_depth);
        let stride = Stride { run, phase };
        let (mut right, mut left, mut rest) = (wrists[0], NOWHERE, v3(p[13]));
        if flags & UNARMED != 0 {
            let mut guard = Guard {
                rest,
                follow,
                delta,
                pump: v3(p[14]),
                sway: v3(p[12]),
            };
            [right, left] = guard.fists(&view, right, stride);
            rest = guard.rest;
        } else if flags & FREE != 0 {
            left = free_left(&view, v3(p[15]), v3(p[16]), stride);
        }
        PackedVector3Array::from([wrists[0], wrists[1], right, left, rest].map(engine_v))
    }

    /// Seats the hands on the solved wrists (`GSPlayerViewArms._place_hands`' `_seat`): each one's
    /// frame, size and place, drawn smaller when it is over `hand_max_life` at the eye.
    ///
    /// `wrists`: the bones, right and left. `points`: forward, up (world), palm and fingers of each.
    /// `numbers`: a hand's life size, both rows' sizes, the left's fold, `cycle_grip`,
    /// `hand_max_life`. Returns the largest life size a hand was shrunk from, 0 when none was.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn seat_hands(
        &mut self,
        mut skeleton: Gd<Skeleton3D>,
        right: Option<Gd<Node3D>>,
        left: Option<Gd<Node3D>>,
        view: Transform3D,
        wrists: Vector2i,
        points: PackedVector3Array,
        numbers: PackedFloat64Array,
    ) -> f64 {
        crate::calls::hit("GSSimViewArms.seat_hands");
        let (Ok(p), Ok([life, size0, size1, fold, cycle, max_life])) = (
            <&[Vector3; 8]>::try_from(points.as_slice()),
            <[f64; 6]>::try_from(numbers.as_slice()),
        ) else {
            godot_error!("GSSimViewArms.seat_hands: 8 points and 6 numbers");
            return 0.0;
        };
        let view = pxf(&view);
        let world = pxf(&skeleton.get_global_transform());
        let skel = self.rig.on(&mut skeleton);
        let s = life * scale_y(&view);
        let mut over = 0.0;
        for (node, bone, row, size) in [
            (right, wrists.x, &p[..4], s * size0),
            (
                left,
                wrists.y,
                &p[4..],
                support_size(s, fold, cycle) * size1,
            ),
        ] {
            let Some(mut node) = node else { continue };
            let at = world.xform(global_pose(&skel, bone).origin);
            let (placed, big) = seat(&hold(row), at, size, max_life, &view);
            node.set_global_transform(engine_xf(&placed));
            over = f64::max(over, big);
        }
        over
    }

    /// The walk sway's offset (`GSPlayerViewArms._advance_sway`) at `phase`, `run` 0 to 1.
    #[func]
    pub(crate) fn sway(phase: f64, run: f64, breath: f64, bob: f64) -> Vector3 {
        crate::calls::hit("GSSimViewArms.sway");
        engine_v(sway(phase, run, breath, bob))
    }
}
