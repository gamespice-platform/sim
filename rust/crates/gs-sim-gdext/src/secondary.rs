//! `GSSimSecondary`: one figure's secondary motion (springs, filters and clock) owned here, for
//! gs-player-char's `GSHumanoidSecondary`. The script hands its tuned values over when one
//! changes and calls `step` and `apply` each drawn step; the maths is `gs_sim_figure::secondary`.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_figure::secondary::{Motion, Rig, Secondary};
use gs_sim_math::{Quat, Vec3, Xform};

use crate::carry_state::GSSimCarryState;
use crate::figure::{Skel, parents_of, xf};

/// The bones the stride is read from.
const THIGHS: [&str; 2] = ["UpperLeg.L", "UpperLeg.R"];

/// What is read off one skeleton once: its id and bone count, parents and thighs.
#[derive(Default)]
struct Body {
    seen: (i64, i32),
    parents: Vec<i32>,
    thighs: [i32; 2],
}

/// The pelvis (only when the legs hang from somewhere else) and the head's and chest's rests.
fn rig_of(skeleton: &Gd<Skeleton3D>, body: &Body) -> Rig {
    let rest = |name: &str| {
        let bone = skeleton.find_bone(name);
        if bone < 0 {
            return [0.0, 0.0, 0.0, 1.0];
        }
        let q = skeleton.get_bone_global_rest(bone).basis.get_quaternion();
        [q.x, q.y, q.z, q.w]
    };
    let mut hips = skeleton.find_bone("Hips");
    for &thigh in &body.thighs {
        let mut at = thigh;
        while at >= 0 {
            if at == hips {
                hips = -1;
                break;
            }
            at = body.parents.get(at as usize).copied().unwrap_or(-1);
        }
    }
    Rig {
        hips,
        head_rest: rest("Head"),
        chest_rest: rest("Torso"),
        arms: ["UpperArm.L", "UpperArm.R"].map(|name| skeleton.find_bone(name)),
        elbows: ["LowerArm.L", "LowerArm.R"].map(|name| skeleton.find_bone(name)),
    }
}

/// One figure's secondary motion.
#[derive(GodotClass)]
#[class(init, base=RefCounted)]
pub struct GSSimSecondary {
    state: Secondary,
    body: Body,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
    /// The carry whose elbows swing with the stride.
    carry: Option<Gd<GSSimCarryState>>,
}

impl GSSimSecondary {
    /// Tells the carry how far this frame's stride swings its elbows.
    fn tell_elbows(&mut self) {
        let swing = self.state.elbow_swing();
        if let Some(carry) = &mut self.carry {
            carry.bind_mut().set_swing(swing);
        }
    }
}

#[godot_api]
impl GSSimSecondary {
    /// The tuned values, in `gs_sim_figure::secondary`'s order.
    #[func]
    fn tune(&mut self, values: PackedFloat64Array) {
        crate::calls::hit("GSSimSecondary.tune");
        self.state.tune(values.as_slice());
    }

    /// The shaping values (variation, seed, pelvis, strafe, head, chest, overlap), in
    /// `gs_sim_figure::secondary`'s order.
    #[func]
    fn shape(&mut self, values: PackedFloat64Array) {
        crate::calls::hit("GSSimSecondary.shape");
        self.state.shape(values.as_slice());
    }

    /// Lean, side, lag, fold, shrug, twist, weight, clock, stride and strafe, by index.
    #[func]
    fn value(&self, index: i64) -> f64 {
        crate::calls::hit("GSSimSecondary.value");
        let state = self.state.state();
        usize::try_from(index)
            .ok()
            .and_then(|i| state.get(i).copied())
            .unwrap_or(0.0)
    }

    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &mut self,
        delta: f64,
        velocity: Vector3,
        facing: Basis,
        on_floor: bool,
        crouch: f64,
        pitch: f64,
        gun: bool,
        sprint: f64,
        active: bool,
    ) {
        crate::calls::hit("GSSimSecondary.step");
        let facing = xf(&Transform3D::new(facing, Vector3::ZERO));
        self.state.step(
            delta,
            &Motion {
                velocity: Vec3::new(velocity.x, velocity.y, velocity.z),
                facing,
                on_floor,
                crouch,
                pitch,
                gun,
                sprint,
                active,
            },
        );
        self.tell_elbows();
    }

    #[func]
    fn hit(&mut self, strength: f64) {
        crate::calls::hit("GSSimSecondary.hit");
        self.state.hit(strength);
    }

    /// Degrees each `hit` also snaps the head and neck back; 0 is off.
    #[func]
    fn head_snap(&mut self, deg: f64) {
        crate::calls::hit("GSSimSecondary.head_snap");
        self.state.head_snap(deg);
    }

    /// How much a standing figure lives, 0 (the start: a sine and equal breaths) to 1: weight that settles on one leg
    /// and then the other, breaths of their own depth and length, and looks aside of up to `glance_deg`.
    #[func]
    fn idle_life(&mut self, amount: f64, glance_deg: f64) {
        crate::calls::hit("GSSimSecondary.idle_life");
        self.state.idle_life(amount, glance_deg);
    }

    /// Degrees the arms of a standing figure without a gun come down from where the clip holds them out, never nearer
    /// the body than they hang; 0 (the start) is off.
    #[func]
    fn arm_rest(&mut self, deg: f64) {
        crate::calls::hit("GSSimSecondary.arm_rest");
        self.state.arm_rest(deg);
    }

    /// Degrees each `hit` throws the chest back and aside, differently every time and less within a burst; 0 is off.
    #[func]
    fn hit_jolt(&mut self, deg: f64) {
        crate::calls::hit("GSSimSecondary.hit_jolt");
        self.state.hit_jolt(deg);
    }

    /// Degrees a breath in lifts the shoulders at rest; 0 (the start) is off.
    #[func]
    fn breath_lift(&mut self, deg: f64) {
        crate::calls::hit("GSSimSecondary.breath_lift");
        self.state.breath_lift(deg);
    }

    /// Degrees a full stride swings the shoulders while a gun is held, and how far it swings the elbows' pull over
    /// their pull down, the gun staying where it is; 0 and 0 (the start) is off.
    #[func]
    fn arm_swing(&mut self, deg: f64, elbow: f64) {
        crate::calls::hit("GSSimSecondary.arm_swing");
        self.state.arm_swing(deg, elbow);
    }

    /// The carry whose elbows `arm_swing` moves; null for none.
    #[func]
    pub(crate) fn elbows_of(&mut self, carry: Option<Gd<GSSimCarryState>>) {
        crate::calls::hit("GSSimSecondary.elbows_of");
        if let Some(old) = &mut self.carry {
            old.bind_mut().set_swing(0.0);
        }
        self.carry = carry;
    }

    /// Degrees a hit raises the shoulders, seconds until they rise and seconds they stay up; 0 degrees (the start) is the single jolt.
    #[func]
    fn shrug_brace(&mut self, deg: f64, wait: f64, hold: f64) {
        crate::calls::hit("GSSimSecondary.shrug_brace");
        self.state.shrug_brace(deg, wait, hold);
    }

    #[func]
    pub(crate) fn forget(&mut self) {
        crate::calls::hit("GSSimSecondary.forget");
        self.state.forget();
    }

    /// Drops what was read off the skeleton, for a rebuilt body.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimSecondary.clear");
        self.body = Body::default();
    }

    /// Turns `bones` (the script's `BONES`, -1 unkeyed) on the skeleton; false when nothing drew.
    #[func]
    pub(crate) fn apply(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        bones: PackedInt32Array,
        to_figure: Transform3D,
        speed: f64,
        fade: f64,
    ) -> bool {
        crate::calls::hit("GSSimSecondary.apply");
        let Some(mut skeleton) = skeleton else {
            return false;
        };
        let Ok(bones) = <[i32; 6]>::try_from(bones.as_slice()) else {
            return false;
        };
        let seen = (skeleton.instance_id().to_i64(), skeleton.get_bone_count());
        if self.body.seen != seen {
            self.body = Body {
                seen,
                parents: parents_of(&skeleton),
                thighs: THIGHS.map(|name| skeleton.find_bone(name)),
            };
            self.state.set_rig(rig_of(&skeleton, &self.body));
        }
        let mut pose = Skel::new(
            &mut skeleton,
            &self.body.parents,
            &mut self.poses,
            &mut self.rots,
        );
        let into = xf(&to_figure);
        let drew = self
            .state
            .apply(&mut pose, &bones, self.body.thighs, &into, speed, fade);
        self.tell_elbows();
        drew
    }
}

pub(crate) fn hit(secondary: &mut Gd<Object>, strength: f64) {
    static SECONDARY: crate::stock::Stock =
        crate::stock::Stock::new("gs_humanoid_secondary.gd", &["hit", "_tune"]);
    if !SECONDARY.extends(secondary) || SECONDARY.own(secondary) != 0 {
        secondary.call("hit", vslice![strength]);
        return;
    }
    let Ok(mut native) = secondary.get("_native").try_to::<Gd<GSSimSecondary>>() else {
        return;
    };
    let mut sim = native.bind_mut();
    if !secondary.get("_tuned").booleanize() {
        secondary.set("_tuned", &true.to_variant());
        let value = |key: &str| {
            secondary
                .get(key)
                .try_to_relaxed::<f64>()
                .unwrap_or_default()
        };
        let fields = [
            "amount",
            "breath_seconds",
            "breath_deg",
            "shift_seconds",
            "shift_deg",
            "lean_per_accel",
            "lean_per_speed",
            "lean_max_deg",
            "side_per_accel",
            "turn_lag_deg",
            "turn_lag_max_deg",
            "head_lead",
            "land_per_mps",
            "land_max_deg",
            "crouch_fold_deg",
            "aim_twist_deg",
            "head_aim_share",
            "head_level",
            "stride_counter_deg",
            "stride_full_speed",
            "hit_shrug_deg",
        ];
        sim.state.tune(&fields.map(value));
        sim.state.head_snap(value("hit_head_deg"));
        sim.state.breath_lift(value("breath_lift_deg"));
        sim.state.shrug_brace(
            value("hit_brace_deg"),
            value("hit_brace_wait"),
            value("hit_brace_hold"),
        );
        let shaped = secondary.get("shaped").booleanize();
        let enabled = |key: &str| if shaped { value(key) } else { 0.0 };
        sim.state
            .arm_swing(enabled("arm_swing_deg"), enabled("elbow_swing"));
        sim.state
            .idle_life(enabled("idle_life"), value("idle_glance_deg"));
        sim.state.arm_rest(enabled("arm_rest_deg"));
        sim.state.hit_jolt(enabled("hit_jolt_deg"));
        if shaped {
            let shape = [
                "variation",
                "variation_seed",
                "hip_twist_deg",
                "hip_sway_m",
                "hip_roll_deg",
                "strafe_hip_deg",
                "strafe_lean_deg",
                "head_aim",
                "chest_steady",
                "overlap",
            ];
            sim.state.shape(&shape.map(value));
        }
    }
    sim.state.hit(strength);
}
