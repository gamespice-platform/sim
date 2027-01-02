//! Keep the first-person body and its two hand rigs on the same atlas.
use super::{
    ASSETS, LOOK, Obj, Rig,
    strip::{self, Instance, Skel},
};
use crate::any_dict::AnyPush as _;
use godot::classes::{
    GeometryInstance3D, Material, MeshInstance3D, PackedScene, Script, ShaderMaterial,
    mesh::ArrayType,
};
use godot::prelude::*;
const MATERIAL: &str = "res://addons/gs_player_char/nodes/gs_view_arms_material.gd";
const HAND: &str = "res://addons/gs_player_char/nodes/gs_view_hand.gd";

pub(super) fn dress(rig: &mut Rig) {
    let Ok(figure) = rig.get("_arms").try_to::<Gd<Node>>() else {
        return;
    };
    let body = figure.get("_mesh");
    for child in figure
        .find_children_ex("*")
        .type_("GeometryInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        if child.to_variant() != body
            && let Ok(mut node) = child.try_cast::<GeometryInstance3D>()
        {
            node.set_visible(false);
        }
    }
    let Ok(mut mesh) = body.try_to::<Instance>() else {
        return;
    };
    if let Ok(sk) = figure.get("_skeleton").try_to::<Skel>()
        && let Some(skin) = mesh.get_skin()
    {
        let palm = match (
            strip::at(&sk, &skin, "LowerArm.R"),
            strip::at(&sk, &skin, "Middle1.R"),
        ) {
            (Some(elbow), Some(root)) => {
                if strip::at(&sk, &skin, "Index1.R")
                    .is_some_and(|index| index.distance_to(root) < 0.01)
                {
                    root.x.abs()
                } else {
                    elbow.lerp(root, 0.53).x.abs()
                }
            }
            _ => 0.0,
        };
        rig.set("_palm_x", &palm.to_variant());
    }
    mesh.set("cast_shadow", &0i64.to_variant());
    if rig.get("detailed").booleanize()
        && let Ok(mut mat) = try_load::<Script>(MATERIAL)
    {
        let value = mat.call(
            "for_look",
            vslice![
                rig.get("drawn_look"),
                rig.get("long_sleeves"),
                rig.get("glove_colour"),
                rig.get("sleeve_colour")
            ],
        );
        mesh.set("material_override", &value);
        rig.set("_detail_on", &true.to_variant());
    }
}

fn scan(mesh: &Instance, sk: &Skel, side: &str) -> Vector2 {
    let Some(source) = mesh.get_mesh() else {
        return Vector2::ZERO;
    };
    let skin = mesh.get_skin();
    for index in 0..source.get_surface_count() {
        let arrays = source.surface_get_arrays(index);
        let Ok(uv) = arrays
            .at(ArrayType::TEX_UV.ord() as usize)
            .try_to::<PackedVector2Array>()
        else {
            continue;
        };
        let Ok(bones) = arrays
            .at(ArrayType::BONES.ord() as usize)
            .try_to::<PackedInt32Array>()
        else {
            continue;
        };
        let Ok(weights) = arrays
            .at(ArrayType::WEIGHTS.ord() as usize)
            .try_to::<PackedFloat32Array>()
        else {
            continue;
        };
        let per = bones.len() / uv.len().max(1);
        if per == 0 || weights.len() < uv.len() * per {
            continue;
        }
        for v in 0..uv.len() {
            let start = v * per;
            let mut best = start;
            for i in start + 1..start + per {
                if weights[i] > weights[best] {
                    best = i;
                }
            }
            if weights[best] < 0.9 {
                continue;
            }
            let bone = skin
                .as_ref()
                .map_or(bones[best], |skin| strip::bind(sk, skin, bones[best]));
            if bone >= 0
                && matches!(
                    sk.get_bone_name(bone).to_string().strip_suffix(side),
                    Some("Pinky1" | "Index1" | "Middle1" | "Thumb1")
                )
            {
                return uv[v];
            }
        }
    }
    Vector2::ZERO
}

fn stock(cache: &mut VarDictionary) -> Vector2 {
    let key = StringName::from("stock");
    if let Some(value) = cache.get(&key) {
        return value.to();
    }
    let mut found = Vector2::ZERO;
    if let Ok(mut assets) = try_load::<Script>(ASSETS) {
        let path = assets.call("body_path", vslice![StringName::from("matt")]);
        if let Ok(scene) = assets.call("scene", &[path]).try_to::<Gd<PackedScene>>()
            && let Some(model) = scene.instantiate()
        {
            let skeletons = model
                .find_children_ex("*")
                .type_("Skeleton3D")
                .owned(false)
                .done();
            let meshes = model
                .find_children_ex("*")
                .type_("MeshInstance3D")
                .owned(false)
                .done();
            if let (Some(sk), Some(mesh)) = (skeletons.get(0), meshes.get(0)) {
                found = scan(&mesh.cast::<MeshInstance3D>(), &sk.cast(), ".R");
            }
            model.free();
        }
    }
    cache.set(&key, found);
    found
}

fn atlas(cache: &mut VarDictionary, mesh: &Instance, sk: &Skel, side: &str) -> Vector2 {
    let Some(source) = mesh.get_mesh() else {
        return Vector2::ZERO;
    };
    let key = varray![source.instance_id().to_i64(), &GString::from(side)];
    if let Some(value) = cache.get(&key)
        && let Ok(pair) = value.try_to::<VarArray>()
        && pair.len() == 2
        && pair.at(0) == source.to_variant()
    {
        return pair.at(1).to();
    }
    let uv = scan(mesh, sk, side);
    cache.set(&key, &varray![&source, uv]);
    uv
}

pub(super) fn hands(rig: &mut Rig, figure: &Obj) {
    let Ok(mesh) = figure.get("_mesh").try_to::<Instance>() else {
        return;
    };
    let Ok(sk) = figure.get("_skeleton").try_to::<Skel>() else {
        return;
    };
    let Ok(mut class) = try_load::<Script>(HAND) else {
        return;
    };
    let mut cache = try_load::<Script>(strip::BASE)
        .ok()
        .and_then(|s| s.get("_hand_uv_cache").try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let material = mesh
        .get_material_override()
        .or_else(|| mesh.get_active_material(0));
    let registered = material
        .as_ref()
        .is_some_and(|m| m.clone().try_cast::<ShaderMaterial>().is_ok())
        && try_load::<Script>(LOOK).is_ok_and(|look| {
            look.get("registered")
                .to::<VarDictionary>()
                .contains_key(&rig.get("look").to::<Obj>().get("body"))
        });
    let mut hands = rig.get("_hands").to::<godot::builtin::AnyArray>();
    for right in [true, false] {
        let Ok(mut hand) = class.call("new", &[]).try_to::<Rig>() else {
            continue;
        };
        hand.set_name(if right { "HandR" } else { "HandL" });
        hand.set("right", &right.to_variant());
        let uv = if registered {
            stock(&mut cache)
        } else {
            atlas(&mut cache, &mesh, &sk, if right { ".R" } else { ".L" })
        };
        hand.set("skin_uv", &uv.to_variant());
        let mat = if registered {
            try_load::<Script>(MATERIAL).ok().and_then(|mut m| {
                m.call(
                    "for_hands",
                    vslice![
                        rig.get("drawn_look"),
                        rig.get("long_sleeves"),
                        rig.get("glove_colour")
                    ],
                )
                .try_to::<Gd<Material>>()
                .ok()
            })
        } else {
            material.clone()
        };
        hand.set("material", &mat.to_variant());
        crate::view_hand::build::build(&mut hand);
        hand.set_visible(false);
        rig.add_child(&hand);
        hands.push(&hand.to_variant());
    }
}
