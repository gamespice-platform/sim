//! First-person arms reserve a stage per frame while warm, or finish immediately on a live swap.
use super::GSSimViewArms;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Node, Node3D, Script, Skeleton3D};
use godot::prelude::*;
type Rig = Gd<Node3D>;
type Obj = Gd<Object>;
static ARMS: Stock = Stock::new(
    "gs_player_view_arms.gd",
    &[
        "build",
        "build_begin",
        "build_step",
        "_clear",
        "_build_figure",
    ],
);
const LOOK: &str = "res://addons/gs_player_char/core/gs_humanoid_look.gd";
const FIGURE: &str = "res://addons/gs_player_char/nodes/gs_humanoid_figure.gd";
const ASSETS: &str = "res://addons/gs_player_char/nodes/gs_humanoid_assets.gd";

fn clear(rig: &mut Rig) {
    rig.set("_build_stage", &0i64.to_variant());
    if let Ok(mut old) = rig.get("_arms").try_to::<Gd<Node>>() {
        rig.remove_child(&old);
        old.queue_free();
        rig.set("_arms", &Variant::nil());
    }
    let mut hands = rig.get("_hands").to::<AnyArray>();
    for hand in hands.iter_shared() {
        if let Ok(mut hand) = hand.try_to::<Gd<Node>>()
            && hand.is_instance_valid()
        {
            rig.remove_child(&hand);
            hand.queue_free();
        }
    }
    hands.clear();
    for key in ["_pass_moved", "_detail_on"] {
        rig.set(key, &false.to_variant());
    }
    for key in ["_two_arm_mesh", "_one_arm_mesh", "_arm_skeleton"] {
        rig.set(key, &Variant::nil());
    }
    for key in ["_bones", "_fingers"] {
        rig.get(key).to::<AnyArray>().clear();
    }
    rig.set("_palm_x", &0.0.to_variant());
    rig.set(
        "_depth_sent",
        &Vector4::new(f32::NAN, 0., 0., 0.).to_variant(),
    );
}

fn first(rig: &mut Rig, look: Option<Obj>, height: f64) {
    let Ok(mut class) = try_load::<Script>(LOOK) else {
        return;
    };
    let Some(own) = look.or_else(|| class.call("stock", &vslice![0i64]).try_to::<Obj>().ok())
    else {
        return;
    };
    let look = rig
        .get("_override")
        .try_to::<Obj>()
        .unwrap_or_else(|_| own.clone());
    rig.set("own_look", &own.to_variant());
    rig.set("look", &look.to_variant());
    let mut drawn = look.clone();
    let sleeve = rig.get("sleeve_colour").to::<Color>();
    if rig.get("long_sleeves").booleanize()
        && sleeve.a > 0.0
        && !class
            .get("registered")
            .to::<VarDictionary>()
            .contains_key(&look.get("body"))
        && let Ok(mut copy) = class.call("new", &[]).try_to::<Obj>()
    {
        for name in ["body", "skin", "hair", "bottom"] {
            copy.set(name, &look.get(name));
        }
        copy.set("top", &sleeve.to_variant());
        drawn = copy;
    }
    rig.set("drawn_look", &drawn.to_variant());
    rig.set("height", &height.to_variant());
    if ARMS.own(rig) & 8 != 0 {
        rig.call("_clear", &[]);
    } else {
        clear(rig);
    }
    rig.set("_build_stage", &5i64.to_variant());
    rig.set("_clips_asked", &false.to_variant());
    let Ok(factory) = rig.get("arms_factory").try_to::<Callable>() else {
        return;
    };
    if !factory.is_valid() {
        return;
    }
    let Ok(mut figure) = factory.callv(&varray![look, height]).try_to::<Rig>() else {
        return;
    };
    static FIG: Stock = Stock::new("gs_humanoid_figure.gd", &[]);
    if FIG.extends(&figure) {
        figure.set("floor_mask", &0i64.to_variant());
        figure.set("at_eye", &true.to_variant());
    }
    rig.set("_arms", &figure.to_variant());
    rig.add_child(&figure);
    rig.set("_build_stage", &4i64.to_variant());
}

fn figure(rig: &mut Rig) {
    let Ok(mut class) = try_load::<Script>(FIGURE) else {
        return;
    };
    let Ok(mut figure) = class.call("new", &[]).try_to::<Rig>() else {
        return;
    };
    figure.set_name("Arms");
    figure.set("floor_mask", &0i64.to_variant());
    figure.set("at_eye", &true.to_variant());
    rig.add_child(&figure);
    figure.call("build", &vslice![rig.get("drawn_look"), rig.get("height")]);
    rig.set("_arms", &figure.to_variant());
    let Ok(sk) = figure.get("_skeleton").try_to::<Gd<Skeleton3D>>() else {
        return;
    };
    rig.set("_head", &sk.find_bone("Head").to_variant());
    let mut hidden = rig.get("_bones").to::<Array<i64>>();
    for name in ["Head", "Neck", "UpperLeg.L", "UpperLeg.R"] {
        let index = sk.find_bone(name);
        if index >= 0 {
            hidden.push(i64::from(index));
        }
    }
    let mut fingers = rig.get("_fingers").to::<Array<i64>>();
    for finger in ["Pinky1", "Middle1", "Index1", "Thumb1"] {
        for side in [".L", ".R"] {
            let index = sk.find_bone(&format!("{finger}{side}"));
            if index >= 0 {
                fingers.push(i64::from(index));
            }
        }
    }
}

fn next(rig: &mut Rig) -> bool {
    let stage = rig.get("_build_stage").to::<i64>();
    let next = match stage {
        5 => {
            let Ok(mut assets) = try_load::<Script>(ASSETS) else {
                return true;
            };
            if !rig.get("_clips_asked").booleanize() {
                rig.set("_clips_asked", &true.to_variant());
                let body = rig
                    .get("drawn_look")
                    .to::<Obj>()
                    .get("body")
                    .to::<StringName>();
                let mut bodies = Array::<StringName>::new();
                bodies.push(&body);
                assets.call("prepare_libraries", &vslice![bodies]);
            }
            if !assets.call("poll_libraries", &[]).booleanize() {
                return false;
            }
            1
        }
        1 => {
            if ARMS.own(rig) & 16 != 0 {
                rig.call("_build_figure", &[]);
            } else {
                figure(rig);
            }
            2
        }
        2 => {
            if !rig.get("_strip_begun").booleanize() {
                rig.call("_strip_begin", &vslice![rig.get("_arms")]);
                rig.set("_strip_begun", &true.to_variant());
            }
            if !rig.call("_strip_phase", &[]).booleanize() {
                return false;
            }
            rig.set("_strip_begun", &false.to_variant());
            rig.call("_build_dress", &vslice![rig.get("_arms")]);
            3
        }
        3 => {
            if rig.get("real_hands").booleanize()
                && let Ok(figure) = rig.get("_arms").try_to::<Obj>()
                && !figure.get("_skeleton").is_nil()
                && !figure.get("_mesh").is_nil()
            {
                rig.call("_make_hands", &vslice![figure]);
            }
            4
        }
        4 => {
            rig.set("_build_stage", &0i64.to_variant());
            rig.set("_fitted", &false.to_variant());
            rig.set("_ticks", &0i64.to_variant());
            super::mode(rig);
            return true;
        }
        _ => return true,
    };
    rig.set("_build_stage", &next.to_variant());
    false
}

pub(crate) fn step(rig: &mut Rig) -> bool {
    if !ARMS.extends(rig) || ARMS.own(rig) & 4 != 0 {
        return rig.call("build_step", &[]).booleanize();
    }
    next(rig)
}

pub(crate) fn begin(rig: &mut Rig, look: Option<Obj>, height: f64) {
    if !ARMS.extends(rig) || ARMS.own(rig) & 2 != 0 {
        rig.call("build_begin", &vslice![look, height]);
    } else {
        first(rig, look, height);
    }
}

pub(crate) fn build(rig: &mut Rig, look: Option<Obj>, height: f64) {
    if !ARMS.extends(rig) || ARMS.own(rig) & 1 != 0 {
        rig.call("build", &vslice![look, height]);
        return;
    }
    begin(rig, look, height);
    if rig.get("_build_stage").to::<i64>() == 5 {
        rig.set("_build_stage", &1i64.to_variant());
    }
    while !step(rig) {}
}

#[godot_api(secondary)]
impl GSSimViewArms {
    #[func]
    fn build_rig(mut rig: Rig, look: Option<Obj>, height: f64) {
        build(&mut rig, look, height);
    }
    #[func]
    fn begin_rig(mut rig: Rig, look: Option<Obj>, height: f64) {
        first(&mut rig, look, height);
    }
    #[func]
    fn step_rig(mut rig: Rig) -> bool {
        next(&mut rig)
    }
}
