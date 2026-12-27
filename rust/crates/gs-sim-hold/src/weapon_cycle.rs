//! A shot's cycle on a drawn weapon (fc-weapons' `AwViewModel._advance_cycle`, `_set_bolt`, `_apply_cycle_cant`):
//! the bolt, pump or slide's stroke, the moved part, and the gun's turn toward the eye.

use gs_sim_math::{Vec3, Xform, clampf};

use crate::deg_to_rad;
use crate::reload_seq::smoothstep;

/// `CYCLE_SPLIT`, `PUMP_SPLIT`, `LIFT_SPLIT` and `SLIDE_SPLIT`.
const BOLT: [f64; 3] = [0.4, 0.5, 1.0];
const PUMP: [f64; 3] = [0.15, 0.85, 1.0];
const LIFT: [f64; 2] = [0.15, 0.85];
const SLIDE: f64 = 0.25;
/// `_BOLT_ON` and `_BOLT_DOWN_BY`.
const HAND_ON: f64 = 0.2;
const DOWN_BY: f64 = 0.7;

const CANT_DEG: f64 = 20.0;
const PUMP_YAW_DEG: f64 = -6.0;
const PRESENT: Vec3 = Vec3::new(-0.14, 0.07, 0.34);
const PUMP_PRESENT: Vec3 = Vec3::new(0.08, -0.07, 0.03);

/// Which part a shot works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Bolt,
    Pump,
    Slide,
    /// A bolt whose handle turns up first.
    Lifted,
}

impl Style {
    pub fn from_index(i: i64) -> Self {
        match i {
            1 => Self::Pump,
            2 => Self::Slide,
            3 => Self::Lifted,
            _ => Self::Bolt,
        }
    }
}

/// Where a cycle is: the part back, its lift (-1: `_set_bolt`'s own), the gun's cant, and the stroke's fraction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub back: f64,
    pub lift: f64,
    pub cant: f64,
    pub at: f64,
}

/// Which of a cycle's two sounds is due: 0 as it starts, 1 as the part starts home. A slide has none.
pub fn cue(style: Style, heard: i64, f: f64, at: f64) -> Option<i64> {
    let home = match style {
        Style::Slide => return None,
        Style::Pump => PUMP[1],
        Style::Bolt | Style::Lifted => BOLT[1],
    };
    match heard {
        0 if f >= 0.0 => Some(0),
        1 if at >= home => Some(1),
        _ => None,
    }
}

/// Drawn back by `split[0]`, held to `split[1]`, home by `split[2]`.
fn held(f: f64, split: [f64; 3]) -> f64 {
    if f <= 0.0 || f >= 1.0 {
        0.0
    } else if f < split[0] {
        smoothstep(0.0, split[0], f)
    } else if f < split[1] {
        1.0
    } else {
        1.0 - smoothstep(split[1], split[2], f)
    }
}

fn slide_back(f: f64) -> f64 {
    if f <= 0.0 || f >= 1.0 {
        0.0
    } else if f < SLIDE {
        (f / SLIDE * std::f64::consts::PI * 0.5).sin()
    } else {
        1.0 - smoothstep(SLIDE, 1.0, f)
    }
}

/// `lifted_stroke`: lift and back, rounded as its `Vector2` is.
fn lifted_stroke(f: f64) -> (f64, f64) {
    if f <= 0.0 || f >= 1.0 {
        return (0.0, 0.0);
    }
    let lift = smoothstep(0.0, LIFT[0], f) * (1.0 - smoothstep(LIFT[1], 1.0, f));
    let back = held((f - LIFT[0]) / (LIFT[1] - LIFT[0]), BOLT);
    (f64::from(lift as f32), f64::from(back as f32))
}

/// A cycle at `f`; `worked` when the firing hand works the handle, which waits for it.
pub fn stroke(style: Style, worked: bool, f: f64) -> Stroke {
    let at = if worked && f > 0.0 && f < 1.0 {
        clampf((f - HAND_ON) / (DOWN_BY - HAND_ON), 0.0, 1.0)
    } else {
        f
    };
    let (back, lift, cant) = match style {
        Style::Slide => (slide_back(f), 0.0, 0.0),
        Style::Lifted => {
            let (lift, back) = lifted_stroke(at);
            let cant = (std::f64::consts::PI * clampf(f, 0.0, 1.0)).sin();
            (back, lift, cant)
        }
        Style::Pump => {
            let back = held(f, PUMP);
            (back, -1.0, back)
        }
        Style::Bolt => (held(f, BOLT), -1.0, 0.0),
    };
    Stroke {
        back,
        lift,
        cant,
        at,
    }
}

/// A weapon's moving part: `AwWeaponVisual`'s `bolt_*` and `cycle_at`.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub rest: Xform,
    pub axis: Vec3,
    pub pivot: Vec3,
    pub hold: Vec3,
    pub travel: f64,
    pub lift_deg: f64,
}

/// `_set_bolt`'s clamped `back` and `lift`.
pub fn settled(back: f64, lift: f64) -> (f64, f64) {
    let back = clampf(back, 0.0, 1.0);
    let lift = if lift < 0.0 { back * 4.0 } else { lift };
    (back, clampf(lift, 0.0, 1.0))
}

impl Part {
    /// The part's transform `back` and `lift` of the way.
    pub fn moved(&self, back: f64, lift: f64) -> Xform {
        let mut out = self.rest;
        out.origin = out.origin + self.axis.scale(self.travel * back);
        if self.lift_deg == 0.0 || lift <= 0.0 {
            return out;
        }
        let angle = deg_to_rad(self.lift_deg * lift) as f32;
        let turn = Xform::from_axis_angle(self.axis.normalized(), angle);
        let pivot = Xform {
            origin: self.pivot,
            ..Xform::IDENTITY
        };
        pivot.mul(&turn).mul(&pivot.affine_inverse()).mul(&out)
    }

    /// How far a hand on the part goes with it, in the space the part's transform is in.
    pub fn shift(&self, moved: &Xform) -> Vec3 {
        moved.mul(&self.rest.affine_inverse()).xform(self.hold) - self.hold
    }
}

/// `_apply_cycle_cant`: the aim node turned about the grip and brought toward the eye.
pub fn canted(pump: bool, cant: f64, about: Vec3, aim: &Xform) -> Xform {
    let (axis, degrees, present) = if pump {
        (Vec3::new(0.0, 1.0, 0.0), PUMP_YAW_DEG, PUMP_PRESENT)
    } else {
        (Vec3::new(0.0, 0.0, 1.0), CANT_DEG, PRESENT)
    };
    let mut turn = Xform::from_axis_angle(axis, deg_to_rad(degrees * cant) as f32);
    turn.origin = about - turn.basis_xform(about) + present.scale(cant);
    turn.mul(aim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cycle_is_shut_at_both_ends_and_open_between() {
        for style in [Style::Bolt, Style::Pump, Style::Slide, Style::Lifted] {
            for f in [-0.5, 0.0, 1.0, 2.0] {
                assert_eq!(stroke(style, false, f).back, 0.0);
            }
            let open = (1..100)
                .map(|i| stroke(style, false, f64::from(i) / 100.0).back)
                .fold(0.0, f64::max);
            assert!(open > 0.99, "{style:?} {open}");
        }
    }

    #[test]
    fn a_worked_handle_waits_for_the_hand() {
        assert_eq!(stroke(Style::Lifted, true, 0.15).lift, 0.0);
        assert!(stroke(Style::Lifted, false, 0.15).lift > 0.9);
        assert_eq!(stroke(Style::Lifted, true, 1.2).at, 1.2);
    }

    #[test]
    fn the_part_slides_and_turns_about_its_pivot() {
        let part = Part {
            rest: Xform::IDENTITY,
            axis: Vec3::new(0.0, 0.0, 1.0),
            pivot: Vec3::default(),
            hold: Vec3::new(0.1, 0.0, 0.0),
            travel: 0.2,
            lift_deg: 90.0,
        };
        let slid = part.moved(1.0, 0.0);
        assert_eq!(part.shift(&slid), Vec3::new(0.0, 0.0, 0.2));
        let up = part.shift(&part.moved(0.0, 1.0));
        assert!((up - Vec3::new(-0.1, 0.1, 0.0)).length() < 1e-6, "{up:?}");
        assert_eq!(settled(0.5, -1.0), (0.5, 1.0));
    }

    #[test]
    fn no_cant_is_no_turn() {
        let about = Vec3::new(0.1, -0.2, -0.4);
        let out = canted(false, 0.0, about, &Xform::IDENTITY);
        assert!(out.origin.length() < 1e-6);
    }
}
