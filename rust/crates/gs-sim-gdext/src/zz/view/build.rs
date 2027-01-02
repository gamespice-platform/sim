//! Appearance, measured rest poses and binding a visible zombie to its native
//! animation state. Scene, clip and material caches belong to the view class.
use super::GSSimZombieView;
use crate::{
    game_frame::{float, num, obj},
    net_glue::flag,
    stock::Stock,
};
use godot::builtin::AnyArray;
use godot::builtin::math::ApproxEq;
use godot::classes::{
    AnimationLibrary, AnimationPlayer, BoneAttachment3D, CapsuleMesh, MeshInstance3D, Node, Node3D,
    PackedScene, ResourceLoader, Script, Skeleton3D, StandardMaterial3D,
};
use godot::prelude::*;

type Obj = Gd<Object>;
mod material;
mod mesh;
mod wear;
static VIEW: Stock = Stock::new(
    "zz_zombie_view.gd",
    &["build", "_index_bones", "_capsule", "_wear"],
);
static LOD: Stock = Stock::new("gs_game_crowd_lod.gd", &["draw_range"]);

fn constant(view: &Gd<Script>, name: &str) -> Variant {
    let mut class = Some(view.clone());
    while let Some(script) = class {
        if let Some(value) = script.get_script_constant_map().get(name) {
            return value;
        }
        class = script.get_base_script();
    }
    Variant::nil()
}

fn table(view: &Gd<Script>, name: &str) -> VarDictionary {
    view.get(name).try_to().unwrap_or_default()
}

fn choice(values: Variant, index: usize) -> Variant {
    let Ok(values) = values.try_to::<AnyArray>() else {
        return Variant::nil();
    };
    if values.is_empty() {
        return Variant::nil();
    }
    values.at(index % values.len())
}

fn look(view: &Gd<Script>, kind: &StringName, variant: i64) -> VarDictionary {
    let name = table(view, "aliases")
        .get(kind)
        .unwrap_or_else(|| kind.to_variant());
    let looks = table(view, "LOOKS");
    let mut look = looks
        .get(&name)
        .or_else(|| looks.get(&StringName::from("common")))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default()
        .duplicate_shallow();
    if !look.get("body").is_some_and(|v| v.stringify().is_empty()) {
        return look;
    }
    let v = (variant & 0xffff) as usize;
    let body = choice(constant(view, "COMMON_BODIES"), v);
    look.set("body", &body);
    look.set("skin", &choice(constant(view, "SKINS"), v >> 3));
    let clothes = choice(constant(view, "CLOTHES"), v >> 6);
    if let Ok(clothes) = clothes.try_to::<AnyArray>()
        && clothes.len() >= 2
    {
        look.set("top", &clothes.at(0));
        look.set("bottom", &clothes.at(1));
        look.set("belt", &clothes.at(1));
    }
    look.set(
        "hair",
        ["1e1a16", "4a3626", "6e5a3e", "2a2a2a"][(v >> 10) & 3],
    );
    let height = look.get("height").map_or(1.75, |n| float(&n));
    let lerp =
        |a: f64, b: f64, part: usize, steps: usize| a + (b - a) * (part as f64 / steps as f64);
    look.set("height", height * lerp(0.9, 1.07, (v >> 12) & 15, 15));
    look.set("girth", lerp(0.92, 1.12, (v >> 4) & 3, 3));
    look.set("blood", lerp(0.5, 0.72, (v >> 2) & 7, 7));
    look.set("dirt", lerp(0.3, 0.8, (v >> 9) & 7, 7));
    if table(view, "NORMALS").contains_key(&body) {
        if body.stringify() == "city" {
            let count = constant(view, "CITY_LOOKS")
                .try_to_relaxed::<i64>()
                .unwrap_or(6)
                .max(1) as usize;
            look.set("tex", ((v >> 3) % count) as i64);
        }
        look.set("blood", 2.);
        look.set("dirt", 0.);
    }
    look
}

fn pose(skeleton: &Gd<Skeleton3D>, shapes: &VarDictionary, dead: bool) -> VarDictionary {
    let mut out = VarDictionary::new();
    if shapes.is_empty() {
        return out;
    }
    let mut wanted = vec![Vector3::ONE; skeleton.get_bone_count() as usize];
    for (name, raw) in shapes.iter_shared() {
        let name = name.to_string();
        if dead && name.starts_with("Tongue") {
            continue;
        }
        let whole = name.ends_with('*');
        let index = skeleton.find_bone(&GString::from(name.trim_end_matches('*')));
        if index < 0 {
            continue;
        }
        let size = raw
            .try_to::<Vector3>()
            .unwrap_or_else(|_| Vector3::ONE * float(&raw) as f32);
        wanted[index as usize] = size;
        if whole {
            let mut todo = vec![index];
            while let Some(parent) = todo.pop() {
                for child in skeleton.get_bone_children(parent).as_slice() {
                    wanted[*child as usize] = size;
                    todo.push(*child);
                }
            }
        }
    }
    for (i, own) in wanted.iter().enumerate() {
        let parent = skeleton.get_bone_parent(i as i32);
        let above = if parent >= 0 {
            wanted[parent as usize]
        } else {
            Vector3::ONE
        };
        let scale = *own / above;
        if !scale.approx_eq(&Vector3::ONE) {
            out.set(i as i64, scale)
        }
    }
    out
}

fn index(owner: &mut Gd<Node3D>, skeleton: &Gd<Skeleton3D>, look: &VarDictionary) {
    let mut bones = VarDictionary::new();
    for name in [
        "Abdomen",
        "Torso",
        "Neck",
        "Head",
        "Hips",
        "Tongue1",
        "Tongue2",
        "Tongue3",
        "BottomMouth",
    ] {
        bones.set(&StringName::from(name), skeleton.find_bone(name));
    }
    let mut limbs = VarDictionary::new();
    for name in [
        "UpperArm", "LowerArm", "UpperLeg", "LowerLeg", "Foot", "Shoe",
    ] {
        for side in [".L", ".R"] {
            let key = GString::from(format!("{name}{side}").as_str());
            limbs.set(&key, skeleton.find_bone(&key));
        }
    }
    owner.set("_bones", &bones.to_variant());
    owner.set("_limbs", &limbs.to_variant());
    let shapes = look
        .get("bones")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    owner.set("_shape_bones", &pose(skeleton, &shapes, false).to_variant());
    owner.set("_dead_bones", &pose(skeleton, &shapes, true).to_variant());
}

fn chain(skeleton: &Gd<Skeleton3D>, model: &Gd<Node3D>) -> Transform3D {
    let mut chain = Transform3D::IDENTITY;
    let mut current = Some(skeleton.clone().upcast::<Node>());
    while let Some(node) = current {
        if node.instance_id() == model.instance_id() {
            break;
        }
        if let Ok(part) = node.clone().try_cast::<Node3D>() {
            chain = part.get_transform() * chain
        }
        current = node.get_parent();
    }
    chain
}

fn height(skeleton: &Gd<Skeleton3D>, chain: Transform3D, head_top: f64) -> f64 {
    let mut low = 0f64;
    let mut high = f64::NEG_INFINITY;
    for i in 0..skeleton.get_bone_count() {
        let y = f64::from((chain * skeleton.get_bone_global_rest(i)).origin.y);
        low = low.min(y);
        high = high.max(y);
    }
    let head = skeleton.find_bone("Head");
    if head >= 0 {
        high =
            high.max(f64::from((chain * skeleton.get_bone_global_rest(head)).origin.y) * head_top);
    }
    high - low
}

fn fit(
    view: &Gd<Script>,
    look: &VarDictionary,
    skeleton: &Gd<Skeleton3D>,
    model: &Gd<Node3D>,
) -> (Basis, f64) {
    let top = constant(view, "HEAD_TOP")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|table| table.get(&look.at("body")))
        .map_or(1.22, |value| float(&value));
    let raw = height(skeleton, chain(skeleton, model), top);
    let scale = float(&look.at("height")) / raw.max(0.01);
    let girth = float(&look.at("girth"));
    let wide = (scale * girth) as f32;
    let basis = Basis::from_axis_angle(Vector3::UP, std::f32::consts::PI).scaled(Vector3::new(
        wide,
        scale as f32,
        wide,
    ));
    (basis, scale)
}

fn scene(view: &mut Gd<Script>, look: &VarDictionary) -> Option<Gd<PackedScene>> {
    let path = table(view, "BODIES").get(&look.at("body"))?.stringify();
    if path.is_empty() {
        return None;
    }
    let mut scenes = table(view, "_scenes");
    if let Some(scene) = scenes.get(&path) {
        return scene.try_to().ok();
    }
    let loaded = if ResourceLoader::singleton().exists(&path) {
        godot::tools::try_load::<PackedScene>(&path).ok()
    } else {
        None
    };
    if let Some(scene) = loaded {
        scenes.set(&path, &scene);
        return Some(scene);
    }
    view.call("_scene", vslice![path]).try_to().ok()
}

fn child<T: GodotClass + Inherits<Node>>(root: &Gd<Node3D>, class: &str) -> Option<Gd<T>> {
    root.find_children_ex("*")
        .type_(class)
        .owned(false)
        .done()
        .get(0)?
        .try_cast()
        .ok()
}

fn capsule(height: f64) -> Gd<Node3D> {
    let mut mesh = MeshInstance3D::new_alloc();
    let mut shape = CapsuleMesh::new_gd();
    shape.set_radius(0.32);
    shape.set_height(height as f32);
    mesh.set_mesh(&shape);
    mesh.set_position(Vector3::UP * shape.get_height() * 0.5);
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(Color::from_rgb(0.5, 0.6, 0.5));
    mesh.set_material_override(&material);
    mesh.upcast()
}

fn clips(
    view: &mut Gd<Script>,
    body: &StringName,
    kind: &StringName,
    skeleton: &Gd<Skeleton3D>,
    look: &VarDictionary,
) -> Option<Gd<AnimationLibrary>> {
    let key = StringName::from(format!("ual:{body}").as_str());
    let mut own = table(view, "_libraries").get(&key);
    if own.is_none() {
        let library = view.call("_library_for", vslice![*body, *skeleton]);
        own = Some(view.call("_with_ual", vslice![*body, *skeleton, library]));
    }
    let library = own?.try_to::<Gd<AnimationLibrary>>().ok()?;
    let turns = look
        .get("clip_turns")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    if turns.is_empty() {
        return Some(library);
    }
    let mut script = constant(view, "ZzClipTurns").try_to::<Obj>().ok()?;
    Some(mesh::baked(&mut script, kind, library, turns))
}

pub(crate) fn build(owner: &mut Gd<Node3D>, kind: &StringName, variant: i64) {
    if !VIEW.extends(owner) || VIEW.own(owner) & 1 != 0 {
        owner.call("build", vslice![*kind, variant]);
        return;
    }
    stock(owner, kind, variant)
}

fn stock(owner: &mut Gd<Node3D>, kind: &StringName, variant: i64) {
    let Some(mut view) = owner.get_script() else {
        return;
    };
    let Ok(mut core) = owner.get("_core").try_to::<Gd<GSSimZombieView>>() else {
        return;
    };
    let old = owner.get("_model").try_to::<Gd<Node3D>>().ok();
    if old.is_some()
        && owner.get("kind") == kind.to_variant()
        && owner.get("variant") == variant.to_variant()
    {
        return;
    }
    if let Some(mut old) = old {
        old.queue_free();
        owner.set("_model", &Variant::nil());
    }
    owner.set("kind", &kind.to_variant());
    owner.set("variant", &variant.to_variant());
    let look = look(&view, kind, variant);
    let Some(body) = look
        .get("body")
        .and_then(|v| v.try_to_relaxed::<StringName>().ok())
    else {
        return;
    };
    owner.set("_look", &look.to_variant());
    owner.set("body_id", &body.to_variant());
    let Some(model) = scene(&mut view, &look)
        .and_then(|scene| scene.instantiate())
        .and_then(|node| node.try_cast::<Node3D>().ok())
    else {
        let model = if VIEW.own(owner) & 4 != 0 {
            owner.call("_capsule", &[]).to::<Gd<Node3D>>()
        } else {
            capsule(float(&look.at("height")))
        };
        owner.set("_model", &model.to_variant());
        owner.add_child(&model);
        core.bind_mut().unbind_model();
        return;
    };
    let mut model = model;
    owner.set("_model", &model.to_variant());
    owner.add_child(&model);
    let (Some(skeleton), Some(mut mesh)) = (
        child::<Skeleton3D>(&model, "Skeleton3D"),
        child::<MeshInstance3D>(&model, "MeshInstance3D"),
    ) else {
        core.bind_mut().unbind_model();
        return;
    };
    let mut animation = model
        .find_child_ex("AnimationPlayer")
        .owned(false)
        .done()
        .and_then(|node| node.try_cast::<AnimationPlayer>().ok())
        .unwrap_or_else(|| {
            let mut animation = AnimationPlayer::new_alloc();
            animation.set_name("AnimationPlayer");
            model.add_child(&animation);
            animation
        });
    owner.set("_skeleton", &skeleton.to_variant());
    owner.set("_mesh", &mesh.to_variant());
    owner.set("_anim", &animation.to_variant());
    if let Some(library) = clips(&mut view, &body, kind, &skeleton, &look)
        && !animation.has_animation_library("zz")
    {
        let _ = animation.add_animation_library("zz", &library);
    }
    animation.set("callback_mode_process", &2i64.to_variant());
    let (basis, scale) = fit(&view, &look, &skeleton, &model);
    owner.set("_scale", &scale.to_variant());
    model.set_basis(basis);
    if VIEW.own(owner) & 2 != 0 {
        owner.call("_index_bones", &[]);
    } else {
        index(owner, &skeleton, &look)
    }
    if let Some(cut) = look
        .get("cut")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .filter(|a| !a.is_empty())
        && let Some(mut script) = constant(&view, "ZzMeshCut").try_to::<Obj>().ok()
    {
        if let (Some(source), Some(skin)) = (
            mesh.get_mesh()
                .and_then(|m| m.try_cast::<godot::classes::ArrayMesh>().ok()),
            mesh.get_skin(),
        ) {
            let cut = mesh::cut(&mut script, source, &skin, &skeleton, &cut);
            mesh.set_mesh(&cut);
        }
    }
    let material = material::make(&mut view, &look).to_variant();
    mesh.set("material_override", &material);
    owner.set("_material", &material);
    let range = if let Some(mut lod) = obj(&owner.clone().upcast(), "lod") {
        if LOD.extends(&lod) && LOD.own(&lod) == 0 {
            if flag(&lod, "enabled") {
                num(&lod, "draw_until")
            } else {
                0.
            }
        } else {
            lod.call("draw_range", &[]).to::<f64>()
        }
    } else {
        120.
    };
    mesh.set_visibility_range_end(range as f32);
    mesh.set_lod_bias(0.4);
    mesh.set_visibility_range_end_margin(10.);
    owner.set("_shield", &Variant::nil());
    if let Some(items) = look.get("wear").and_then(|v| v.try_to::<AnyArray>().ok()) {
        for item in items.iter_shared() {
            if VIEW.own(owner) & 8 != 0 {
                owner.call("_wear", vslice![item]);
            } else {
                wear::attach(owner, &skeleton, &view, &item.stringify())
            }
        }
    }
    let mut native = core.bind_mut();
    native.bind_model(
        owner.clone(),
        skeleton,
        animation,
        Some(mesh),
        look.clone().upcast_any_dictionary(),
        kind.clone(),
        variant,
        scale,
        owner.get("_shape_bones").to(),
        owner.get("_dead_bones").to(),
    );
    if let Ok(shield) = owner.get("_shield").try_to::<Gd<BoneAttachment3D>>() {
        native.set_shield(
            shield,
            Vector3::new(0., float(&look.at("height")) as f32 * 0.5, -0.52),
        );
    }
    native.set_attack_anim(view.get("attack_anim").try_to().unwrap_or_default());
}

#[cfg(feature = "npc_limbs")]
pub(crate) fn rest(view: &mut Gd<Script>, kind: &StringName, variant: i64) -> GString {
    let look = look(view, kind, variant);
    let Some(scene) = scene(view, &look) else {
        return GString::new();
    };
    let key = GString::from(
        format!(
            "zz-rest:{}:{:.3}:{:.3}",
            look.at("body"),
            float(&look.at("height")),
            float(&look.at("girth"))
        )
        .as_str(),
    );
    let Ok(script) =
        godot::tools::try_load::<Script>("res://addons/gs_npc/runtime/gs_npc_limbs.gd")
    else {
        return GString::new();
    };
    let mut cache = table(&script, "_rest_cache");
    if cache
        .get(&key)
        .is_some_and(|v| v.try_to::<VarDictionary>().is_ok_and(|row| !row.is_empty()))
    {
        return key;
    }
    let Some(model) = scene
        .instantiate()
        .and_then(|node| node.try_cast::<Node3D>().ok())
    else {
        return GString::new();
    };
    let mut filed = VarDictionary::new();
    if let Some(skeleton) = child::<Skeleton3D>(&model, "Skeleton3D") {
        let chain = chain(&skeleton, &model);
        let (drawn, _) = fit(view, &look, &skeleton, &model);
        for i in 0..skeleton.get_bone_count() {
            let bone = skeleton.get_bone_name(i);
            filed.set(
                &bone,
                drawn * (chain * skeleton.get_bone_global_rest(i)).origin,
            );
            let parent = skeleton.get_bone_parent(i);
            if parent >= 0 {
                filed.set(format!("@{bone}"), &skeleton.get_bone_name(parent));
            }
        }
    }
    model.free();
    cache.set(&key, &filed);
    key
}

#[godot_api(secondary)]
impl GSSimZombieView {
    #[func]
    fn build_model(mut owner: Gd<Node3D>, kind: StringName, variant: i64) {
        stock(&mut owner, &kind, variant)
    }
    #[func]
    fn look_for(view: Gd<Script>, kind: StringName, variant: i64) -> VarDictionary {
        look(&view, &kind, variant)
    }
    #[func]
    fn shape_scales(skeleton: Option<Gd<Skeleton3D>>, shapes: VarDictionary) -> VarDictionary {
        skeleton.map_or_else(VarDictionary::new, |s| pose(&s, &shapes, false))
    }
    #[func]
    fn measure(skeleton: Option<Gd<Skeleton3D>>, model: Gd<Node3D>, head_top: f64) -> f64 {
        skeleton.map_or(1.75, |s| height(&s, chain(&s, &model), head_top))
    }
    #[cfg(feature = "npc_limbs")]
    #[func]
    fn rest_points(mut view: Gd<Script>, kind: StringName, variant: i64) -> GString {
        rest(&mut view, &kind, variant)
    }
}
