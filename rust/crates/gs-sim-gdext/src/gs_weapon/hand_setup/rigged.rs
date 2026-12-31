//! Bind the skeleton once for the native IK and colour its two surfaces.
mod material;
mod slim;

use super::{GSSimRigHooks, Model};
use crate::stock::Stock;
use godot::classes::Skeleton3D;
use godot::prelude::*;

static AW: Stock = Stock::new(
    "aw_rigged_arm.gd",
    &["setup", "_measure_rest", "_material", "_paint", "_child_of"],
);
static ZEE: Stock = Stock::new("zee_rigged_arm.gd", &["setup", "_material", "_paint"]);
const FINGERS: [&str; 4] = ["index", "middle", "ring", "pinky"];

pub(super) fn setup(
    arm: &mut Model,
    model: Model,
    glove: Color,
    sleeve: Color,
    layer: i64,
    zee: bool,
) -> bool {
    let hooks = if zee { &ZEE } else { &AW };
    if !hooks.extends(arm) || hooks.own(arm) & 1 != 0 {
        return arm
            .call("setup", vslice![model, glove, sleeve, layer])
            .booleanize();
    }
    stock(arm, model, glove, sleeve, layer, zee)
}

fn stock(
    arm: &mut Model,
    mut model: Model,
    glove: Color,
    sleeve: Color,
    layer: i64,
    zee: bool,
) -> bool {
    let Some(sk) = model
        .find_children_ex("*")
        .type_("Skeleton3D")
        .owned(false)
        .done()
        .iter_shared()
        .find_map(|node| node.try_cast::<Skeleton3D>().ok())
    else {
        return false;
    };
    arm.set("skeleton", &sk.to_variant());
    arm.add_child(&model);
    model.set_transform(Transform3D::IDENTITY);
    if zee {
        let Ok(mut native) = arm
            .get("_native")
            .try_to::<Gd<crate::zee_weapons::arm::GSSimZeeArm>>()
        else {
            return false;
        };
        if !native.bind_mut().measure(sk) {
            return false;
        }
    } else if !bind(arm, sk, &model) {
        return false;
    }
    let hooks = if zee { ZEE.own(arm) << 1 } else { AW.own(arm) };
    for (field, colour, rough, weave) in [
        ("_glove_mat", glove, 0.8, 28.0),
        ("_sleeve_mat", sleeve, 0.95, if zee { 40.0 } else { 14.0 }),
    ] {
        let cloth = if !zee && field == "_sleeve_mat" {
            material::cloth()
        } else {
            None
        };
        let surface = if hooks & 4 != 0 {
            if zee {
                arm.call("_material", vslice![colour, rough, layer, weave])
            } else {
                arm.call("_material", vslice![colour, rough, layer, weave, cloth])
            }
        } else {
            material::make(arm, colour, rough, weave, zee, cloth).to_variant()
        };
        arm.set(field, &surface);
    }
    if hooks & 8 != 0 {
        arm.call("_paint", vslice![model, layer]);
    } else {
        material::paint(arm, &model.clone().upcast(), layer);
    }
    if !zee {
        arm.set("_ready_ok", &true.to_variant());
    }
    true
}

fn bind(arm: &mut Model, sk: Gd<Skeleton3D>, model: &Model) -> bool {
    let mut bones = Array::<i64>::new();
    for (field, name) in [
        ("_upper", "upper_arm"),
        ("_fore", "forearm"),
        ("_hand", "hand"),
    ] {
        let bone = i64::from(sk.find_bone(name));
        arm.set(field, &bone.to_variant());
        bones.push(bone);
    }
    let mut thumb = Array::<i64>::new();
    for joint in 1..=3 {
        let bone = i64::from(sk.find_bone(format!("thumb_{joint}").as_str()));
        thumb.push(bone);
        bones.push(bone);
    }
    arm.set("_thumb", &thumb.to_variant());
    let mut chains = VarDictionary::new();
    for finger in FINGERS {
        let mut chain = Array::<i64>::new();
        for joint in 1..=3 {
            let bone = i64::from(sk.find_bone(format!("f_{finger}_{joint}").as_str()));
            chain.push(bone);
            bones.push(bone);
        }
        chains.set(finger, &chain);
    }
    arm.set("_chains", &chains.to_variant());
    if bones.iter_shared().any(|bone| bone < 0) {
        return false;
    }
    slim::apply(&model.clone().upcast(), &sk, 1.0);
    if AW.own(arm) & 2 != 0 {
        arm.call("_measure_rest", &[]);
    } else if !measure(arm, &sk) {
        return false;
    }
    let Ok(mut native) = arm.clone().try_cast::<crate::aw_rig::GSSimAwRig>() else {
        return false;
    };
    native.bind_mut().bind_arm(
        sk,
        bones,
        arm.get("_dir_rest").to(),
        arm.get("_seg_len").to(),
        arm.get("_hand_frame").to(),
        arm.get("_palm_offset").to(),
    );
    true
}

fn measure(arm: &mut Model, sk: &Gd<Skeleton3D>) -> bool {
    let count = sk.get_bone_count();
    let hand = arm.get("_hand").to::<i64>() as i32;
    let middle = sk.find_bone("palm_middle");
    let index = sk.find_bone("palm_index");
    let pinky = sk.find_bone("palm_pinky");
    let tip = sk.find_bone("f_middle_3");
    if [hand, middle, index, pinky, tip]
        .iter()
        .any(|bone| *bone < 0)
    {
        return false;
    }
    let mut origins = Array::<Vector3>::new();
    let mut bases = Array::<Basis>::new();
    for bone in 0..count {
        let rest = sk.get_bone_global_rest(bone);
        origins.push(rest.origin);
        bases.push(rest.basis.orthonormalized());
    }
    let mut directions = Array::<Vector3>::new();
    let mut lengths = VarDictionary::new();
    let custom = AW.own(arm) & 16 != 0;
    for bone in 0..count {
        let next = if custom {
            arm.call("_child_of", vslice![i64::from(bone)]).to::<i64>() as i32
        } else if bone == hand {
            middle
        } else {
            sk.get_bone_children(bone)
                .as_slice()
                .first()
                .copied()
                .unwrap_or(-1)
        };
        let parent = sk.get_bone_parent(bone);
        let (dir, distance) = if next >= 0 {
            let axis = origins.at(next as usize) - origins.at(bone as usize);
            (axis.normalized_or_zero(), f64::from(axis.length()))
        } else {
            let dir = if parent < 0 {
                Vector3::UP
            } else {
                directions.at(parent as usize)
            };
            let length = lengths
                .get(i64::from(parent))
                .map_or(0.03, |length| length.to::<f64>());
            (dir, length * 0.8)
        };
        directions.push(dir);
        lengths.set(i64::from(bone), distance);
    }
    let upper = origins.at(arm.get("_upper").to::<i64>() as usize);
    let fore = origins.at(arm.get("_fore").to::<i64>() as usize);
    let wrist = origins.at(hand as usize);
    let d = (origins.at(tip as usize) - wrist).normalized_or_zero();
    let side = origins.at(pinky as usize) - origins.at(index as usize);
    let side = (side - d * side.dot(d)).normalized_or_zero();
    let frame = Basis::from_cols(d, d.cross(side).normalized_or_zero(), side);
    let offset = (origins.at(middle as usize) - wrist) * 0.5;
    arm.set("_rest_global", &bases.to_variant());
    arm.set("_rest_origin", &origins.to_variant());
    arm.set("_dir_rest", &directions.to_variant());
    arm.set("_seg_len", &lengths.to_variant());
    arm.set("_l_upper", &upper.distance_to(fore).to_variant());
    arm.set("_l_fore", &fore.distance_to(wrist).to_variant());
    arm.set("_hand_frame", &frame.to_variant());
    arm.set("_palm_offset", &offset.to_variant());
    true
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn rigged_setup(
        mut arm: Model,
        model: Model,
        glove: Color,
        sleeve: Color,
        layer: i64,
        zee: bool,
    ) -> bool {
        stock(&mut arm, model, glove, sleeve, layer, zee)
    }

    #[func]
    fn rigged_measure(mut arm: Model) {
        if let Ok(sk) = arm.get("skeleton").try_to::<Gd<Skeleton3D>>() {
            measure(&mut arm, &sk);
        }
    }
}
