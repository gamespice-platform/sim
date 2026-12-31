//! `GSSimCarryState`: one gun carry's eases (`GSHumanoidCarryPose.step`, `fired`, `resume`).
//!
//! The kernel is `gs_sim_figure::carry_state`. This side owns the numbers; the script tells it when a
//! flag, the style or an ease is set, mirrors the four eases a step returns, and hands it to
//! `GSSimFigurePose.carry_state` so a frame's draw carries only its own arguments.
//! `GSSimFigureBatch.mind_carry` steps a whole crowd's in one call. Drawing only.

use godot::builtin::AnyDictionary;
pub(crate) mod pose;
use godot::classes::Object;
use godot::prelude::*;

use crate::carry_words::GSSimCarryWords;
use gs_sim_figure::CarryFrame;
use gs_sim_figure::carry_state::{CarryDraw, CarryFlags, CarryKick, CarryState};

use crate::finger_ease::GSSimFingerEase;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCarryState {
    state: CarryState,
    ease: Option<Gd<GSSimFingerEase>>,
    /// What the swing adds to a skeleton-space elbow pole, set as the arms are drawn.
    pole_by: Vector3,
}

impl GSSimCarryState {
    /// Steps the carry and its finger ease; `None` when the script must give it a style first.
    pub(crate) fn run(&mut self, delta: f64, active: bool) -> Option<[f64; 4]> {
        if !self.state.can_step(active) {
            return None;
        }
        self.state.step(delta, active);
        if let Some(ease) = self.ease.as_mut() {
            ease.bind_mut().step(delta, self.state.is_out());
        }
        Some(self.state.eases.to_array())
    }

    pub(crate) fn eases(&self) -> [f64; 4] {
        self.state.eases.to_array()
    }

    /// How far this frame's stride swings the elbows.
    pub(crate) fn swing(&self) -> f64 {
        self.state.swing
    }

    pub(crate) fn set_swing(&mut self, swing: f64) {
        self.state.swing = swing;
        if swing == 0.0 {
            self.pole_by = Vector3::ZERO;
        }
    }

    /// Turns the swing into the skeleton's space for the poles a script made.
    pub(crate) fn swing_in(&mut self, to_figure: &Transform3D) {
        self.pole_by = if self.state.swing == 0.0 {
            Vector3::ZERO
        } else {
            to_figure.basis.inverse() * Vector3::new(0.0, 0.0, self.state.swing as f32)
        };
    }

    pub(crate) fn pole_by(&self) -> Vector3 {
        self.pole_by
    }

    pub(crate) fn frame(&self, draw: CarryDraw) -> CarryFrame {
        self.state.frame(draw)
    }
}

#[godot_api]
impl GSSimCarryState {
    #[constant]
    const API: i64 = 1;

    /// Raised 1, reloading 2, switching 4, has a style 8, the style was chosen 16.
    #[func]
    fn flags(&mut self, bits: i64) {
        crate::calls::hit("GSSimCarryState.flags");
        self.state.flags = CarryFlags::from_bits(bits);
    }

    /// A shot; [param bolt] seconds of bolt work, 0 for none.
    #[func]
    fn fired(&mut self, bolt: f64) {
        crate::calls::hit("GSSimCarryState.fired");
        self.state.fired(bolt);
    }

    /// A gun bash that takes [param seconds]; the gun and both hands go with it.
    #[func]
    fn bashed(&mut self, seconds: f64) {
        crate::calls::hit("GSSimCarryState.bashed");
        self.state.bashed(seconds);
    }

    /// How the gun in hand kicks from now on: a multiplier on the style's kick and climb, degrees of roll at its top and
    /// the seconds it takes to go. Told when the gun changes; 1, 0 and 0.18 is the style's own kick.
    #[func]
    fn set_kick(&mut self, strength: f64, roll: f64, seconds: f64) {
        crate::calls::hit("GSSimCarryState.set_kick");
        self.state.kick_of = CarryKick {
            strength,
            roll,
            seconds,
        };
    }

    /// How much of the aim stance a shot not down the sights brings: 1 all of it (as made), 0 stays at the ready. Told when
    /// the style changes.
    #[func]
    pub(crate) fn set_shot_raise(&mut self, raise: f64) {
        crate::calls::hit("GSSimCarryState.set_shot_raise");
        self.state.shot_low = 1.0 - raise.clamp(0.0, 1.0);
    }

    /// Drawn again after a gap. Leaves the finger ease to the script.
    #[func]
    fn resume(&mut self) {
        crate::calls::hit("GSSimCarryState.resume");
        self.state.resume();
    }

    /// The metres a wall ahead takes from the gun's reach (`wall_pull`), 0 for none.
    #[func]
    fn wall(&mut self, pull: f64) {
        crate::calls::hit("GSSimCarryState.wall");
        self.state.wall = pull;
    }

    /// The script set an ease itself: weight, aim, reload, swap.
    #[func]
    fn put(&mut self, weight: f64, aim: f64, reload: f64, swap: f64) {
        crate::calls::hit("GSSimCarryState.put");
        let e = &mut self.state.eases;
        (e.weight, e.aim, e.reload, e.swap) = (weight, aim, reload, swap);
    }

    /// The finger ease to step with the carry; null for none.
    #[func]
    fn set_ease(&mut self, ease: Option<Gd<GSSimFingerEase>>) {
        crate::calls::hit("GSSimCarryState.set_ease");
        self.ease = ease;
    }

    /// The kick, the bolt work left, the breathing clock and the seconds reloading, for a frame the
    /// script draws (a wall ahead).
    #[func]
    fn clocks(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimCarryState.clocks");
        PackedFloat64Array::from(self.state.clocks().to_vec())
    }

    /// One carry's step; returns weight, aim, reload, swap, or nothing when the script must give the
    /// carry its default style first.
    #[func]
    fn step(&mut self, delta: f64, active: bool) -> PackedFloat64Array {
        crate::calls::hit("GSSimCarryState.step");
        match self.run(delta, active) {
            Some(eases) => PackedFloat64Array::from(eases.to_vec()),
            None => PackedFloat64Array::new(),
        }
    }
}

#[godot_api(secondary)]
impl GSSimCarryWords {
    /// `GSHumanoidCarryPose.step` for `pose`: an arm carrying with no style picked takes the rifle's (`carries` is
    /// `GSHumanoidCarry`), then its eases step and are written back.
    #[func]
    fn step_pose(&self, mut pose: Gd<Object>, delta: f64, active: bool, _carries: Gd<Object>) {
        crate::calls::hit("GSSimCarryWords.step_pose");
        if active && pose.get("style").is_nil() && !pose.get("explicit").booleanize() {
            let rifle = StringName::from("rifle");
            let mut style = pose
                .get("class_styles")
                .try_to::<AnyDictionary>()
                .ok()
                .and_then(|styles| styles.get(&rifle))
                .unwrap_or_default();
            if style.is_nil() {
                style = pose::stock_style(&rifle).to_variant();
            }
            if let Ok(mut native) = pose.clone().try_cast::<pose::GSSimCarryPose>() {
                native.bind_mut().style(style.try_to().ok());
            } else {
                pose.call("_set_style", &[style]);
            }
        }
        let kept = pose.get("_state");
        let Ok(mut state) = kept.try_to::<Gd<GSSimCarryState>>() else {
            return;
        };
        let Some(eases) = state.bind_mut().run(delta, active) else {
            return;
        };
        // Not told back to the state they came from.
        pose.set("_state", &Variant::nil());
        for (name, ease) in ["weight", "aim", "reload", "swap"].into_iter().zip(eases) {
            pose.set(name, &ease.to_variant());
        }
        pose.set("_state", &kept);
    }
}
