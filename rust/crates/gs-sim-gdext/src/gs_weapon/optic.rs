//! Fitted optic materials, baked glass and lamp emitters.
use super::{finish, hand_model, rig_hooks::GSSimRigHooks};
use godot::classes::{
    BaseMaterial3D, Image, Material, MeshInstance3D, RenderingServer, Script, Shader,
    ShaderMaterial, StandardMaterial3D, Texture2D,
    image::{Format, Interpolation},
};
use godot::prelude::*;
type Model = Gd<Node3D>;
type Mat = Gd<StandardMaterial3D>;
type Pane = Gd<ShaderMaterial>;
const DRESS: &str = "res://addons/fc_weapons/view/aw_attachment_dress.gd";
const OPTICS: &str = "res://addons/fc_weapons/view/aw_optic_materials.gd";
const FX: &str = "res://addons/fc_weapons/view/aw_shot_fx_flash.gd";
const TIERS: &str = "res://addons/fc_weapons/art/aw_texture_tiers.gd";
const RED: Color = Color::from_rgb(1.0, 0.11, 0.06);
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}
pub(super) fn rain() {
    let Some(mut optics) = script(OPTICS) else {
        return;
    };
    if optics.get("_rain_ready").booleanize() {
        return;
    }
    optics.set("_rain_ready", &true.to_variant());
    RenderingServer::singleton().call(
        "global_shader_parameter_add",
        vslice![StringName::from("aw_rain"), 13i64, 0.0f64],
    );
}
fn shader(extra: &GString) -> Option<Gd<Shader>> {
    let cache = script(OPTICS)?.get("_shaders");
    if let Ok(hit) = cache.call("get", vslice![*extra]).try_to() {
        return Some(hit);
    }
    rain();
    let source = ["_HEAD", "RAIN_CODE", "_BODY"]
        .map(|field| hand_model::constant(OPTICS, field).stringify());
    let mut shader = Shader::new_gd();
    shader.set_code(&GString::from(
        format!("{}{extra}{}{}", source[0], source[1], source[2]).as_str(),
    ));
    cache.call("set", vslice![*extra, shader]);
    Some(shader)
}
pub(super) fn window(
    box_: Aabb,
    shape: i64,
    density: f64,
    eye: Vector3,
    up: Vector3,
    one: bool,
) -> Option<Pane> {
    let cache = script(OPTICS)?.get("_windows");
    let quality = script(FX).map_or(3, |s| s.get("smoke_quality").to::<i64>());
    let key = format!(
        "{}|{shape}|{density:.6}|{eye}|{up}|{one}|{quality}",
        box_.to_variant().stringify()
    );
    if let Ok(hit) = cache.call("get", vslice![key]).try_to() {
        return Some(hit);
    }
    let mut mat = ShaderMaterial::new_gd();
    mat.set_shader(&shader(&GString::new())?);
    mat.set("resource_name", &GString::from("optic_glass").to_variant());
    let right = up.cross(eye).abs();
    let half = Vector2::new(box_.size.dot(right), box_.size.dot(up.abs())) * 0.5;
    for (key, value) in [
        ("centre", box_.center().to_variant()),
        ("half_size", half.to_variant()),
        ("to_eye", eye.to_variant()),
        ("up_axis", up.to_variant()),
        ("reticle", shape.to_variant()),
        ("reticle_colour", RED.to_variant()),
        ("density", density.to_variant()),
        ("quality", quality.to_variant()),
        ("one_sided", one.to_variant()),
    ] {
        mat.set_shader_parameter(key, &value);
    }
    mat.set_render_priority(if shape == 0 { 1 } else { 2 });
    cache.call("set", vslice![key, mat]);
    Some(mat)
}
fn pane(box_: Aabb, shape: i64, density: f64) -> Option<Pane> {
    window(box_, shape, density, Vector3::BACK, Vector3::UP, true)
}
pub(super) fn is_window(material: &Pane) -> bool {
    script(OPTICS).is_some_and(|s| {
        s.get("_shaders").call("get", vslice![""]) == material.get_shader().to_variant()
    })
}
pub(super) fn reveal(source: &Pane) -> Option<Pane> {
    let cache = script(OPTICS)?.get("_revealed");
    if let Ok(hit) = cache.call("get", vslice![*source]).try_to() {
        return Some(hit);
    }
    let mut seen = source
        .duplicate_resource_ex()
        .done_or_null()?
        .try_cast::<ShaderMaterial>()
        .ok()?;
    let mut hidden = source
        .duplicate_resource_ex()
        .done_or_null()?
        .try_cast::<ShaderMaterial>()
        .ok()?;
    seen.set_shader(&shader(&hand_model::constant(OPTICS, "_MARK").to())?);
    hidden.set_shader(&shader(&hand_model::constant(OPTICS, "_HIDDEN").to())?);
    seen.set_render_priority(127);
    hidden.set_render_priority(0);
    seen.set_meta("hidden_pass", &hidden.to_variant());
    cache.call("set", vslice![*source, seen]);
    Some(seen)
}
fn lit(source: &Gd<Material>, colour: Color, energy: f64) -> Mat {
    let mut mat = source
        .clone()
        .try_cast::<StandardMaterial3D>()
        .ok()
        .and_then(|m| m.duplicate_resource_ex().done_or_null()?.try_cast().ok())
        .unwrap_or_else(StandardMaterial3D::new_gd);
    mat.set("emission_enabled", &true.to_variant());
    mat.set("emission", &colour.to_variant());
    mat.set("emission_energy_multiplier", &energy.to_variant());
    mat.set("roughness", &0.08f64.to_variant());
    mat.set("metallic_specular", &0.8f64.to_variant());
    if !mat.get("albedo_texture").is_nil()
        && let Some(mut tiers) = script(TIERS)
    {
        tiers.call("register", vslice![mat]);
    }
    mat
}
fn reticle() -> Option<Mat> {
    let mut script = script(DRESS)?;
    if let Ok(hit) = script.get("_reticle").try_to() {
        return Some(hit);
    }
    let mut mat = StandardMaterial3D::new_gd();
    mat.set("resource_name", &GString::from("reticle_lit").to_variant());
    mat.set("shading_mode", &0i64.to_variant());
    mat.set_albedo(Color::from_rgb(1., 0.13, 0.08));
    mat.set("transparency", &1i64.to_variant());
    mat.set_render_priority(2);
    mat.set("cull_mode", &2i64.to_variant());
    mat.set("disable_receive_shadows", &true.to_variant());
    script.set("_reticle", &mat.to_variant());
    Some(mat)
}
fn marker(painted: &Mat) -> Option<Mat> {
    let cache = script(OPTICS)?.get("_markers");
    if let Ok(hit) = cache.call("get", vslice![*painted]).try_to() {
        return Some(hit);
    }
    let mut mat = painted
        .duplicate_resource_ex()
        .done_or_null()?
        .try_cast::<StandardMaterial3D>()
        .ok()?;
    let mut colour = mat.get("albedo_color").to::<Color>();
    colour.a = 0.;
    mat.set_albedo(colour);
    cache.call("set", vslice![*painted, mat]);
    Some(mat)
}
pub(super) fn restyle(root: &Model) {
    let Some(script) = script(OPTICS) else { return };
    let cache = script.get("_restyled");
    for node in root
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        for i in 0..resource.get_surface_count() {
            let Some(source) = mesh.get_active_material(i) else {
                continue;
            };
            let name = source.get("resource_name").to::<GString>();
            if !matches!(
                name.to_string().as_str(),
                "sight_bead" | "Glass" | "scope_glass"
            ) {
                continue;
            }
            let copy = if let Ok(hit) = cache.call("get", vslice![source]).try_to::<Gd<Material>>()
            {
                hit
            } else {
                let copy = if name == "sight_bead" {
                    if source.is_class("StandardMaterial3D") {
                        lit(&source, source.get("albedo_color").to(), 0.45).upcast()
                    } else {
                        source.clone()
                    }
                } else {
                    let Some(mut pane) = pane(Aabb::default(), 0, 0.14).and_then(|m| {
                        m.duplicate_resource_ex()
                            .done_or_null()?
                            .try_cast::<ShaderMaterial>()
                            .ok()
                    }) else {
                        continue;
                    };
                    pane.set("resource_name", &name.to_variant());
                    pane.set_shader_parameter("one_sided", &false.to_variant());
                    pane.upcast()
                };
                cache.call("set", vslice![source, copy]);
                copy
            };
            mesh.set_surface_override_material(i, &copy);
        }
    }
}
fn children(part: &Model) -> impl Iterator<Item = Gd<MeshInstance3D>> {
    part.get_children()
        .iter_shared()
        .filter_map(|node| node.try_cast::<MeshInstance3D>().ok())
        .collect::<Vec<_>>()
        .into_iter()
}
fn light(part: &Model) -> i64 {
    let Some(mat) = reticle() else { return 0 };
    let mut count = 0;
    for mut mesh in children(part) {
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        for i in 0..resource.get_surface_count() {
            if mesh.get_active_material(i).is_some_and(|m| {
                m.get("resource_name")
                    .stringify()
                    .to_string()
                    .to_lowercase()
                    .starts_with("reticle")
            }) {
                mesh.set_surface_override_material(i, &mat);
                count += 1;
            }
        }
    }
    count
}
fn glaze(
    part: &Model,
    name: &str,
    aim: &StringName,
    sighted: Option<&Gd<MeshInstance3D>>,
    painted: Option<&Mat>,
) -> i64 {
    let shape = if *aim == "glass" {
        crate::any_dict::element(&hand_model::constant(OPTICS, "RETICLES"))
            .get(name)
            .map_or(0, |v| v.to::<i64>())
    } else {
        0
    };
    let density = if *aim == "scoped" { 0.22 } else { 0.035 };
    let mut count = 0;
    for mut mesh in children(part) {
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        let own = mesh.get_name().to_string().ends_with("_glass");
        for i in 0..resource.get_surface_count() {
            if !mesh.get_active_material(i).is_some_and(|m| {
                m.get("resource_name")
                    .stringify()
                    .to_string()
                    .to_lowercase()
                    .contains("glass")
            }) {
                continue;
            }
            let bounds = if own {
                mesh.get_aabb()
            } else {
                Aabb::default()
            };
            let shape = if sighted == Some(&mesh) { shape } else { 0 };
            if let Some(mat) = pane(bounds, shape, density) {
                mesh.set_surface_override_material(i, &mat);
                count += 1;
            }
        }
    }
    if shape != 0
        && sighted.is_some()
        && let Some(painted) = painted
        && let Some(marker) = marker(painted)
    {
        for mut mesh in children(part) {
            let Some(resource) = mesh.get_mesh() else {
                continue;
            };
            for i in 0..resource.get_surface_count() {
                if mesh
                    .get_surface_override_material(i)
                    .is_some_and(|m| m.instance_id() == painted.instance_id())
                {
                    mesh.set_surface_override_material(i, &marker);
                }
            }
        }
    }
    count
}
fn lamps(part: &Model, name: &str) {
    for mut mesh in children(part) {
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        for i in 0..resource.get_surface_count() {
            let Some(source) = resource.surface_get_material(i) else {
                continue;
            };
            let label = source.get("resource_name").stringify();
            if label == "laser_glass" {
                mesh.set_surface_override_material(i, &lit(&source, RED, 1.6));
            } else if name == "flashlight"
                && label == "Material.002"
                && let Some(pane) = pane(Aabb::default(), 0, 0.08)
            {
                mesh.set_surface_override_material(i, &pane);
            } else if name == "flashlight" && label == "Material.006" {
                mesh.set_surface_override_material(
                    i,
                    &lit(&source, Color::from_rgb(1., 0.93, 0.78), 0.9),
                );
            }
        }
    }
}
fn paint(mat: &Gd<BaseMaterial3D>) -> f64 {
    let flat = mat.get("albedo_color").to::<Color>().luminance() as f64;
    let Ok(tex) = mat.get("albedo_texture").try_to::<Gd<Texture2D>>() else {
        return flat;
    };
    let Some(source) = tex.get_image() else {
        return flat;
    };
    let Some(mut image) = source
        .duplicate_resource_ex()
        .done_or_null()
        .and_then(|v| v.try_cast::<Image>().ok())
    else {
        return flat;
    };
    if image.is_empty() || image.is_compressed() && image.decompress() != godot::global::Error::OK {
        return flat;
    }
    image.clear_mipmaps();
    image.convert(Format::RGB8);
    image
        .resize_ex(16, 16)
        .interpolation(Interpolation::LANCZOS)
        .done();
    let bytes = image.get_data();
    if bytes.is_empty() {
        return flat;
    }
    flat * bytes.as_slice().iter().map(|n| *n as f64).sum::<f64>() / (255. * bytes.len() as f64)
}
fn toned(mat: &Mat) -> Option<Mat> {
    let cache = script(DRESS)?.get("_toned");
    let id = mat.instance_id().to_i64();
    if let Ok(hit) = cache.call("get", vslice![id]).try_to() {
        return Some(hit);
    }
    let mut copy = mat
        .duplicate_resource_ex()
        .done_or_null()?
        .try_cast::<StandardMaterial3D>()
        .ok()?;
    let kind = finish::kind(&copy.clone().upcast(), false);
    let kept = if matches!(kind, "" | "mapped") {
        let kept = (0.325 / paint(&copy.clone().upcast()).max(0.001)).clamp(0.5, 1.0);
        copy.set_meta("kept", &kept.to_variant());
        if copy.get("metallic_texture").is_nil() {
            for (key, value) in [
                ("metallic", 0.1f64),
                ("roughness", 0.55),
                ("metallic_specular", 0.25),
            ] {
                let old = copy.get(key).to::<f64>();
                copy.set(
                    key,
                    &(if key == "roughness" {
                        old.max(value)
                    } else {
                        old.min(value)
                    })
                    .to_variant(),
                );
            }
        }
        kept
    } else if kind == "metal" {
        copy.set("resource_name", &GString::from("polymer").to_variant());
        if copy.get("albedo_texture").is_nil() {
            0.5
        } else {
            0.35
        }
    } else {
        0.5
    };
    let c = copy.get("albedo_color").to::<Color>();
    let k = kept as f32;
    copy.set_albedo(Color::from_rgba(c.r * k, c.g * k, c.b * k, c.a));
    copy.set_meta("src", &mat.to_variant());
    cache.call("set", vslice![id, copy]);
    Some(copy)
}
fn tone(part: &Model) -> i64 {
    let mut count = 0;
    for mut mesh in children(part) {
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        for i in 0..resource.get_surface_count() {
            let Some(mat) = mesh
                .get_active_material(i)
                .and_then(|v| v.try_cast::<StandardMaterial3D>().ok())
            else {
                continue;
            };
            if mat.get("transparency").to::<i64>() != 0 {
                continue;
            }
            let name = mat
                .get("resource_name")
                .stringify()
                .to_string()
                .to_lowercase();
            if name.contains("glass")
                || ["lens", "reticle", "bore"]
                    .iter()
                    .any(|prefix| name.starts_with(*prefix))
            {
                continue;
            }
            if let Some(copy) = toned(&mat) {
                mesh.set_surface_override_material(i, &copy);
                count += 1;
            }
        }
    }
    count
}
pub(super) fn decorate(part: &Model, row: &VarDictionary) {
    let path = row.get("path").unwrap_or_default().stringify().to_string();
    let name = path.rsplit('/').next().unwrap_or_default();
    let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let aim = row.get("aim").map_or_else(StringName::default, |v| v.to());
    light(part);
    let glass = part
        .find_child_ex("*_glass")
        .owned(false)
        .done()
        .and_then(|node| node.try_cast::<MeshInstance3D>().ok());
    glaze(part, name, &aim, glass.as_ref(), reticle().as_ref());
    tone(part);
    lamps(part, name);
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn optic_restyle(root: Model) -> Model {
        restyle(&root);
        root
    }
    #[func]
    fn optic_reticle() -> Option<Mat> {
        reticle()
    }
    #[func]
    fn optic_light(part: Model) -> i64 {
        light(&part)
    }
    #[func]
    fn optic_tone(part: Model) -> i64 {
        tone(&part)
    }
    #[func]
    fn optic_lamps(part: Model, model: GString) {
        lamps(&part, &model.to_string())
    }
    #[func]
    fn optic_glaze(
        part: Model,
        model: GString,
        aim: StringName,
        glass: Option<Gd<MeshInstance3D>>,
        painted: Option<Mat>,
    ) -> i64 {
        glaze(
            &part,
            &model.to_string(),
            &aim,
            glass.as_ref(),
            painted.as_ref(),
        )
    }
    #[func]
    fn optic_window(
        box_: Aabb,
        shape: i64,
        density: f64,
        eye: Vector3,
        up: Vector3,
        one: bool,
    ) -> Option<Pane> {
        window(box_, shape, density, eye, up, one)
    }
    #[func]
    fn optic_reveal(source: Pane) -> Option<Pane> {
        reveal(&source)
    }
    #[func]
    fn optic_rain() {
        rain()
    }
    #[func]
    fn optic_paint(mat: Gd<BaseMaterial3D>) -> f64 {
        paint(&mat)
    }
}
