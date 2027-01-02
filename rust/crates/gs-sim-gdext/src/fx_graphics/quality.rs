use super::*;
use crate::game_frame::float;
use crate::stock::Stock;
use godot::classes::{
    BaseMaterial3D, GeometryInstance3D, MeshInstance3D, RenderingServer, WeakRef,
    base_material_3d::TextureFilter,
};
type Obj = Gd<Object>;
const META: &str = "gs_fx_graphics_orig";
static GRAPHICS: Stock = Stock::new(
    "gs_fx_graphics.gd",
    &[
        "apply",
        "_apply_camera",
        "_apply_env",
        "_apply_node",
        "prop_distance",
        "_track",
        "_capture",
        "is_prop",
        "_sweep",
        "_flush",
        "_queue",
        "describe",
        "_particle_ratio",
    ],
);
fn limit(own: f64, cap: f64) -> f64 {
    if cap > 0. { own.min(cap) } else { own }
}
fn value(row: &VarDictionary, key: &str, default: f64) -> f64 {
    row.get(key).map_or(default, |v| float(&v))
}
fn environment(node: &mut Gd<Node>, mut env: Obj, hooks: u32) {
    if !env.has_meta(META) {
        let ssao = vdict!{"ssao" => &env.get("ssao_enabled"),"glow" => &env.get("glow_enabled"),"ssr" => &env.get("ssr_enabled")}.to_variant();
        env.set_meta(META, &ssao);
    }
    if hooks & 4 != 0 {
        node.call("_apply_env", vslice![env]);
        return;
    }
    let base = env.get_meta(META).to::<VarDictionary>();
    let method = RenderingServer::singleton()
        .call("get_current_rendering_method", &[])
        .stringify();
    let ao = setting(node, "ambient_occlusion") as i64;
    if method != "mobile" {
        env.set(
            "ssao_enabled",
            &(ao == 2 || ao == 1 && base.get_or_nil("ssao").booleanize()).to_variant(),
        );
    }
    let glow = node
        .get("values")
        .to::<VarDictionary>()
        .get_or_nil(&StringName::from("glow"))
        .booleanize();
    env.set(
        "glow_enabled",
        &(glow && base.get_or_nil("glow").booleanize()).to_variant(),
    );
    if method == "forward_plus" {
        let quality = setting(node, "reflection_quality") as i64;
        env.set(
            "ssr_enabled",
            &(quality == 3 || quality == 2 && base.get_or_nil("ssr").booleanize()).to_variant(),
        );
    }
}
pub(super) fn camera(node: &mut Gd<Node>, vp: &Gd<Viewport>) {
    let hooks = GRAPHICS.own(node);
    if hooks & 2 != 0 {
        node.call("_apply_camera", vslice![*vp]);
        return;
    }
    let cam = vp.get_camera_3d();
    node.set("_camera", &cam.to_variant());
    let Some(mut cam) = cam else {
        return;
    };
    if !cam.has_meta(META) {
        let far_now = vdict! {"far" => cam.get_far()}.to_variant();
        cam.set_meta(META, &far_now);
    }
    let far = cam
        .get_meta(META)
        .to::<VarDictionary>()
        .at("far")
        .to::<f64>();
    cam.set_far(limit(far, setting(node, "view_distance")) as f32);
    if let Some(env) = cam.get_environment() {
        environment(node, env.upcast(), hooks);
    }
    if let Some(env) = vp.get_world_3d().and_then(|w| w.get_environment()) {
        environment(node, env.upcast(), hooks);
    }
}
fn distance(node: &mut Gd<Node>, hooks: u32) -> f64 {
    if hooks & 16 != 0 {
        return node.call("prop_distance", &[]).to();
    }
    setting(node, "prop_distance").max(0.)
        * setting(node, "lod_bias").clamp(0.25, 4.)
        * float(&node.get("dyn_prop_share"))
}
fn update(node: &mut Gd<Node>, mut target: Obj, hooks: u32) {
    if hooks & 8 != 0 {
        node.call("_apply_node", vslice![target]);
        return;
    }
    let original = target
        .get_meta(META)
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    if target.is_class("Light3D") {
        let enabled = original.get("shadow").is_none_or(|v| v.booleanize())
            && setting(node, "shadow_quality") > 0.;
        target.set("shadow_enabled", &enabled.to_variant());
        if target.is_class("DirectionalLight3D") {
            let own = value(
                &original,
                "max_distance",
                float(&target.get("directional_shadow_max_distance")),
            );
            target.set(
                "directional_shadow_max_distance",
                &limit(own, setting(node, "shadow_distance")).to_variant(),
            );
        }
    } else if target.is_class("ReflectionProbe") {
        let enabled = original.get("visible").is_none_or(|v| v.booleanize())
            && setting(node, "reflection_quality") > 0.;
        target.set("visible", &enabled.to_variant());
    } else if target.is_class("GPUParticles3D")
        || target.is_class("GPUParticles2D")
        || target.is_class("CPUParticles3D")
    {
        let ratio = if hooks & 4096 != 0 {
            node.call("_particle_ratio", &[]).to::<f64>()
        } else {
            (setting(node, "particle_quality").clamp(0., 3.) + 1.) * 0.25
        };
        if target.is_class("CPUParticles3D") {
            let count = (value(&original, "amount", float(&target.get("amount"))) * ratio)
                .round()
                .max(1.) as i64;
            if target.get("amount").to::<i64>() != count {
                target.set("amount", &count.to_variant());
            }
        } else {
            target.set(
                "amount_ratio",
                &(value(&original, "ratio", 1.) * ratio).to_variant(),
            );
        }
    } else if target.is_class("MultiMeshInstance3D")
        && original.get_or_nil("detail").booleanize()
        && let Ok(mut mesh) = target
            .get("multimesh")
            .try_to::<Gd<godot::classes::MultiMesh>>()
    {
        let density = setting(node, "detail_density").clamp(0., 1.);
        let count = if density >= 0.999 {
            -1
        } else {
            (mesh.get_instance_count() as f64 * density) as i32
        };
        mesh.set_visible_instance_count(count);
    }
    if original.get_or_nil("prop").booleanize() && target.is_class("GeometryInstance3D") {
        let own = value(&original, "range_end", 0.);
        let cap = distance(node, hooks);
        let end = if cap > 0. && own <= 0. {
            cap
        } else {
            limit(own, cap)
        };
        target.set("visibility_range_end", &end.to_variant());
    }
    if target.is_class("WorldEnvironment")
        && let Ok(env) = target.get("environment").try_to::<Obj>()
    {
        environment(node, env, hooks);
    }
}
fn prop(node: &mut Gd<Node>, mesh: &Gd<GeometryInstance3D>, hooks: u32) -> bool {
    if hooks & 128 != 0 {
        return node.call("is_prop", vslice![*mesh]).booleanize();
    }
    if mesh.is_in_group("gs_no_cull")
        || mesh.is_class("MultiMeshInstance3D")
        || mesh.is_class("GPUParticles3D")
        || mesh.is_class("CPUParticles3D")
    {
        return false;
    }
    let mut parent = mesh.get_parent();
    while let Some(p) = parent {
        if p.is_class("CharacterBody3D") || p.is_class("Camera3D") || p.is_in_group("gs_no_cull") {
            return false;
        }
        parent = p.get_parent();
    }
    let size = mesh.get_aabb().size * mesh.get_global_basis().get_scale().abs();
    let longest = size.x.max(size.y).max(size.z);
    longest > 0. && longest < node.get("prop_max_size").to::<f32>()
}
fn anisotropic(value: Variant) {
    let Ok(mut mat) = value.try_to::<Gd<BaseMaterial3D>>() else {
        return;
    };
    if mat.has_meta(META) {
        return;
    }
    mat.set_meta(META, &true.to_variant());
    let filter = match mat.get_texture_filter() {
        TextureFilter::LINEAR_WITH_MIPMAPS => TextureFilter::LINEAR_WITH_MIPMAPS_ANISOTROPIC,
        TextureFilter::NEAREST_WITH_MIPMAPS => TextureFilter::NEAREST_WITH_MIPMAPS_ANISOTROPIC,
        _ => return,
    };
    mat.set_texture_filter(filter);
}
fn capture(node: &mut Gd<Node>, target: &Gd<Node>, hooks: u32) -> VarDictionary {
    if hooks & 64 != 0 {
        return node.call("_capture", vslice![*target]).to();
    }
    let mut row = VarDictionary::new();
    if target.is_class("Light3D") {
        row.set("shadow", &target.get("shadow_enabled"));
        if target.is_class("DirectionalLight3D") {
            row.set(
                "max_distance",
                &target.get("directional_shadow_max_distance"),
            );
        }
    } else if target.is_class("ReflectionProbe") {
        row.set("visible", &target.get("visible"));
    } else if target.is_class("GPUParticles3D") || target.is_class("GPUParticles2D") {
        row.set("ratio", &target.get("amount_ratio"));
    } else if target.is_class("CPUParticles3D") {
        row.set("amount", &target.get("amount"));
    } else if target.is_class("MultiMeshInstance3D") {
        let matched = target.is_in_group("gs_detail")
            || node
                .get("_regex")
                .try_to::<Obj>()
                .is_ok_and(|mut regex| !regex.call("search", vslice![target.get_name()]).is_nil());
        row.set("detail", !target.get("multimesh").is_nil() && matched);
    }
    if let Ok(mesh) = target.clone().try_cast::<GeometryInstance3D>() {
        anisotropic(mesh.get_material_override().to_variant());
        if let Ok(part) = mesh.clone().try_cast::<MeshInstance3D>()
            && let Some(source) = part.get_mesh()
        {
            for index in 0..source.get_surface_count() {
                anisotropic(part.get_surface_override_material(index).to_variant());
                anisotropic(source.surface_get_material(index).to_variant());
            }
        }
        row.set("prop", prop(node, &mesh, hooks));
        row.set("range_end", mesh.get_visibility_range_end());
    }
    row
}
fn reference(value: &Variant) -> Option<Obj> {
    value
        .try_to::<Gd<WeakRef>>()
        .ok()?
        .get_ref()
        .try_to::<Obj>()
        .ok()
        .filter(Gd::is_instance_valid)
}
fn track(node: &mut Gd<Node>, mut target: Gd<Node>, hooks: u32) {
    if hooks & 32 != 0 {
        node.call("_track", vslice![target]);
        return;
    }
    if target.has_meta(META) {
        return;
    }
    let original = capture(node, &target, hooks);
    target.set_meta(META, &original.to_variant());
    let mut list = node.get("_tracked").to::<VarArray>();
    if list.len() as i64 >= node.get("_sweep_at").to::<i64>() {
        if hooks & 256 != 0 {
            node.call("_sweep", &[]);
            list = node.get("_tracked").to();
        } else {
            let mut kept = VarArray::new();
            for value in list.iter_shared() {
                if reference(&value).is_some() {
                    kept.push(&value);
                }
            }
            list = kept;
            node.set("_tracked", &list.to_variant());
            node.set(
                "_sweep_at",
                &((list.len() * 2).max(256) as i64).to_variant(),
            );
        }
    }
    list.push(&godot::global::weakref(&target.to_variant()));
    update(node, target.upcast(), hooks);
}
fn flush(node: &mut Gd<Node>) {
    let hooks = GRAPHICS.own(node);
    let pending = node.get("_pending").to::<VarArray>();
    node.set("_pending", &VarArray::new().to_variant());
    for weak in pending.iter_shared() {
        if let Some(target) = reference(&weak)
            .and_then(|n| n.try_cast::<Node>().ok())
            .filter(|n| n.is_inside_tree())
        {
            track(node, target, hooks);
        }
    }
}
pub(super) fn refresh(node: &mut Gd<Node>) {
    let hooks = GRAPHICS.own(node);
    if hooks & 1 != 0 {
        node.call("apply", &[]);
        return;
    }
    let Some(vp) = viewport_of(node) else {
        return;
    };
    let mut list = node.get("_tracked").to::<VarArray>();
    for i in (0..list.len()).rev() {
        if let Some(target) = reference(&list.at(i)) {
            update(node, target, hooks);
        } else {
            list.remove(i);
        }
    }
    camera(node, &vp);
    let state = if hooks & 2048 != 0 {
        node.call("describe", &[]).to::<VarDictionary>()
    } else {
        let mut state = node.get("_state").to::<VarDictionary>();
        let values = node.get("values").to::<VarDictionary>();
        for (key, value) in values.iter_shared() {
            state.set(&key.stringify(), &value);
        }
        state.set("prop_distance_effective", distance(node, hooks));
        state.set("dyn_scale", &node.get("dyn_scale"));
        state.set("tracked", list.len() as i64);
        for key in [
            "mesh_lod_threshold",
            "texture_mipmap_bias",
            "positional_shadow_atlas_size",
            "scaling_3d_scale",
        ] {
            state.set(key, &vp.get(key));
        }
        state
    };
    node.emit_signal("applied", vslice![state]);
}
pub(crate) fn queue(owner: Obj, target: &Gd<Node>) -> bool {
    if !GRAPHICS.extends(&owner) || GRAPHICS.own(&owner) & 1024 != 0 {
        return false;
    }
    let Ok(mut node) = owner.try_cast::<Node>() else {
        return false;
    };
    enqueue(&mut node, target);
    true
}
fn enqueue(node: &mut Gd<Node>, target: &Gd<Node>) {
    let mut pending = node.get("_pending").to::<VarArray>();
    if pending.is_empty() {
        node.call_deferred("_flush", &[]);
    }
    pending.push(&godot::global::weakref(&target.to_variant()));
}
#[godot_api(secondary)]
impl GSSimFxGraphicsNode {
    #[func(gd_self)]
    fn _queue(this: Gd<Self>, target: Gd<Node>) {
        enqueue(&mut this.upcast(), &target);
    }
    #[func(gd_self)]
    fn _flush(this: Gd<Self>) {
        flush(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _track(this: Gd<Self>, target: Gd<Node>) {
        let _entered = crate::stock::entered(&this, "_track");
        let mut node = this.upcast::<Node>();
        let hooks = GRAPHICS.own(&node);
        track(&mut node, target, hooks);
    }
    #[func(gd_self)]
    fn _apply_camera(this: Gd<Self>, vp: Gd<Viewport>) {
        let _entered = crate::stock::entered(&this, "_apply_camera");
        camera(&mut this.upcast(), &vp);
    }
    #[func(gd_self)]
    fn _apply_node(this: Gd<Self>, target: Obj) {
        let _entered = crate::stock::entered(&this, "_apply_node");
        let mut node = this.upcast::<Node>();
        let hooks = GRAPHICS.own(&node);
        update(&mut node, target, hooks);
    }
}
