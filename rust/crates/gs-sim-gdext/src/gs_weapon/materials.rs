//! First-person draw settings and shared copies of imported materials.
use super::rig_hooks::GSSimRigHooks;
use crate::stock::Stock;
use godot::classes::{
    BaseMaterial3D, Material, MeshInstance3D, Script, ShaderMaterial, StandardMaterial3D,
};
use godot::prelude::*;
type Obj = Gd<Object>;
type Mat = Gd<Material>;
const AW: &str = "res://addons/fc_weapons/view/aw_view_model_materials.gd";
const ZEE: &str = "res://addons/zee_weapons/view/zee_view_model_materials.gd";
const TIERS: &str = "res://addons/fc_weapons/art/aw_texture_tiers.gd";
static FIRST: Stock = Stock::new(
    "aw_view_model_materials.gd",
    &[
        "_set_on_top",
        "_view_material",
        "_add_reveal_pass",
        "_set_reveal",
        "_set_view_tints",
        "_part_material",
        "_reveal_caps",
    ],
);
static SECOND: Stock = Stock::new(
    "zee_view_model_materials.gd",
    &["_set_on_top", "_view_material"],
);
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}

pub(super) fn tints(view: &mut Obj, art: &Obj) {
    if FIRST.own(view) & 16 != 0 {
        view.call("_set_view_tints", vslice![*art]);
        return;
    }
    for (field, key) in [
        ("_view_tints", "view_tints"),
        ("_view_regions", "view_regions"),
        ("_view_parts", "view_parts"),
    ] {
        let values = view.get(field);
        values.call("clear", &[]);
        for (name, value) in crate::any_dict::element(&art.get(key)).iter_shared() {
            values.call("set", vslice![name.stringify(), value]);
        }
    }
}

fn value(view: &Obj, field: &str, name: &GString) -> Option<Variant> {
    view.get(field)
        .try_to::<godot::builtin::AnyDictionary>()
        .ok()?
        .get(name)
}

fn finish(
    view: &mut Obj,
    material: &mut Gd<BaseMaterial3D>,
    tint: Color,
    regions: Variant,
    zee: bool,
) {
    material.set("disable_receive_shadows", &true.to_variant());
    let filter = material.get("texture_filter").to::<i64>();
    if filter == 2 || filter == 3 {
        material.set("texture_filter", &(filter + 2).to_variant());
    }
    if view.get("finish_materials").booleanize() {
        let fields = [
            "finish_metal",
            "finish_metal_roughness",
            "finish_polymer_roughness",
            "finish_wood_roughness",
            "finish_lift",
        ];
        let [metal, rough, polymer, wood, lift] = fields.map(|name| view.get(name).to::<f64>());
        super::finish::apply(material, metal, rough, polymer, wood, lift, zee);
        super::finish::grain(
            material,
            view.get("finish_grain").to(),
            view.get("finish_grain_scale").to(),
            zee,
        );
        super::finish::detail(
            material,
            view.get("finish_detail").to(),
            view.get("finish_detail_scale").to(),
            zee,
        );
    }
    if !zee {
        if tint.a > 0.0 {
            super::finish::tint(material, tint);
        }
        if let Ok(rows) = regions.try_to::<AnyArray>() {
            super::finish::paint::regions(material, crate::any_dict::array(rows));
        }
        if let Some(mut tiers) = script(TIERS) {
            tiers.call("register", vslice![*material]);
        }
        if view.get("_reveal").booleanize() && material.get("next_pass").is_nil() {
            add_reveal(view, material);
        }
    }
}

fn add_reveal(view: &mut Obj, base: &mut Gd<BaseMaterial3D>) {
    if FIRST.own(view) & 4 != 0 {
        view.call("_add_reveal_pass", vslice![*base]);
        return;
    }
    let Some(script) = script(AW) else { return };
    base.set("render_priority", &127i64.to_variant());
    base.set("stencil_mode", &3i64.to_variant());
    base.set("stencil_reference", &1i64.to_variant());
    base.set("stencil_compare", &0i64.to_variant());
    base.set("stencil_flags", &2i64.to_variant());
    let Some(mut hidden) = base
        .duplicate_resource_ex()
        .done_or_null()
        .and_then(|v| v.try_cast::<BaseMaterial3D>().ok())
    else {
        return;
    };
    hidden.set("render_priority", &0i64.to_variant());
    hidden.set("no_depth_test", &true.to_variant());
    hidden.set("stencil_flags", &1i64.to_variant());
    hidden.set("stencil_compare", &5i64.to_variant());
    script
        .get("_reveal_passes")
        .to::<VarDictionary>()
        .set(&*base, &hidden);
    base.set(
        "next_pass",
        &if script.get("_reveal_on").booleanize() {
            hidden.to_variant()
        } else {
            Variant::nil()
        },
    );
}
pub(super) fn reveal_caps(view: &mut Obj, root: Gd<Node>) {
    if FIRST.own(view) & 64 != 0 {
        view.call("_reveal_caps", vslice![root]);
        return;
    }
    let Some(script) = script(AW) else { return };
    let seen = script.get("_reveal_passes").to::<VarDictionary>();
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
        let Some(source) = mesh.get_mesh() else {
            continue;
        };
        for i in 0..source.get_surface_count() {
            let Some(mut cap) = source
                .surface_get_material(i)
                .and_then(|v| v.try_cast::<BaseMaterial3D>().ok())
            else {
                continue;
            };
            if cap.get("resource_name").stringify() != "ads_cap"
                || mesh.get_surface_override_material(i).is_some()
            {
                continue;
            }
            if !seen.contains_key(&cap) {
                add_reveal(view, &mut cap);
            }
            mesh.set_surface_override_material(i, &cap);
        }
    }
}
fn material(view: &mut Obj, source: Option<Mat>, zee: bool) -> Option<Mat> {
    let hooks = if zee { &SECOND } else { &FIRST };
    if hooks.own(view) & 2 != 0 {
        return view.call("_view_material", vslice![source]).try_to().ok();
    }
    let script = script(if zee { ZEE } else { AW })?;
    let mut cache = script.get("_view_materials").to::<VarDictionary>();
    let kept = if zee {
        Variant::nil()
    } else {
        script.get("_view_made")
    };
    if !zee
        && source
            .as_ref()
            .is_some_and(|source| kept.call("has", vslice![*source]).booleanize())
    {
        return source;
    }
    let name = source
        .as_ref()
        .map_or_else(GString::new, |mat| mat.get("resource_name").to());
    let tint = if zee {
        None
    } else {
        value(view, "_view_tints", &name)
    }
    .map_or(Color::from_rgba(0., 0., 0., 0.), |v| v.to::<Color>());
    let regions = if zee {
        None
    } else {
        value(view, "_view_regions", &name)
    }
    .unwrap_or_else(|| VarArray::new().to_variant());
    let id = source.as_ref().map_or(0, |mat| mat.instance_id().to_i64());
    let mut key = id.to_string();
    for field in [
        "finish_materials",
        "finish_metal",
        "finish_metal_roughness",
        "finish_polymer_roughness",
        "finish_wood_roughness",
        "finish_lift",
    ] {
        key.push('|');
        key.push_str(&view.get(field).stringify().to_string());
    }
    if !zee {
        key.push('|');
        key.push_str(&view.get("_reveal").stringify().to_string());
        key.push('|');
        key.push_str(
            &tint
                .to_variant()
                .call("to_html", &[])
                .stringify()
                .to_string(),
        );
        key.push('|');
        key.push_str(&regions.stringify().to_string());
    }
    for field in [
        "finish_grain",
        "finish_grain_scale",
        "finish_detail",
        "finish_detail_scale",
    ] {
        key.push('|');
        key.push_str(&view.get(field).stringify().to_string());
    }
    if let Some(hit) = cache.get(key.as_str()) {
        return hit.try_to().ok();
    }
    let mut copy = if !zee
        && source
            .as_ref()
            .is_some_and(|mat| mat.is_class("ShaderMaterial"))
    {
        let mut material = source.clone()?;
        if view.get("_reveal").booleanize()
            && let Ok(shader) = material.clone().try_cast::<ShaderMaterial>()
            && super::optic::is_window(&shader)
        {
            material = super::optic::reveal(&shader)?.upcast();
            let hidden = material.get_meta("hidden_pass");
            script
                .get("_reveal_passes")
                .to::<VarDictionary>()
                .set(&material, &hidden);
            material.set(
                "next_pass",
                &if script.get("_reveal_on").booleanize() {
                    hidden
                } else {
                    Variant::nil()
                },
            );
        }
        material
    } else {
        source
            .as_ref()
            .filter(|src| src.is_class("StandardMaterial3D"))
            .and_then(|src| src.duplicate_resource_ex().done_or_null())
            .and_then(|r| r.try_cast::<Material>().ok())
            .unwrap_or_else(|| StandardMaterial3D::new_gd().upcast())
    };
    if let Ok(mut base) = copy.clone().try_cast::<BaseMaterial3D>() {
        finish(view, &mut base, tint, regions, zee);
    }
    cache.set(key.as_str(), &copy);
    if !zee {
        kept.call("set", vslice![copy, true]);
    }
    script.get("_view_sources").call("append", vslice![source]);
    Some(copy)
}

fn part(base: &Mat, colour: Color, grain: f64) -> Option<Mat> {
    let script = script(AW)?;
    let mut parts = script.get("_part_materials").to::<VarDictionary>();
    let key = GString::from(
        format!(
            "{}|{}|{}",
            base.instance_id().to_i64(),
            colour.to_html(),
            grain
        )
        .as_str(),
    );
    if let Some(cached) = parts.get(&key) {
        return cached.try_to().ok();
    }
    let Some(mut own) = base
        .duplicate_resource_ex()
        .done_or_null()
        .and_then(|v| v.try_cast::<BaseMaterial3D>().ok())
    else {
        return Some(base.clone());
    };
    own.set("albedo_texture", &Variant::nil());
    own.set_albedo(colour);
    if grain > 0.0 && super::finish::noise::is_wood(colour) {
        super::finish::noise::wood(&mut own, grain);
    }
    let mut passes = script.get("_reveal_passes").to::<VarDictionary>();
    if let Some(hidden) = passes
        .get(base)
        .and_then(|v| v.try_to::<Gd<BaseMaterial3D>>().ok())
        && let Some(mut hidden) = hidden
            .duplicate_resource_ex()
            .done_or_null()
            .and_then(|v| v.try_cast::<BaseMaterial3D>().ok())
    {
        hidden.set("albedo_texture", &Variant::nil());
        hidden.set_albedo(colour);
        passes.set(&own, &hidden);
        own.set(
            "next_pass",
            &if script.get("_reveal_on").booleanize() {
                hidden.to_variant()
            } else {
                Variant::nil()
            },
        );
    }
    parts.set(&key, &own);
    script.get("_view_made").call("set", vslice![own, true]);
    Some(own.upcast())
}
pub(super) fn zclip(root: &Gd<Node>) {
    let mut pending = vec![root.clone()];
    while let Some(node) = pending.pop() {
        pending.extend(node.get_children().iter_shared());
        let Ok(mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(source) = mesh.get_mesh() else {
            continue;
        };
        for i in 0..source.get_surface_count() {
            let mut current = mesh.get_active_material(i);
            while let Some(mut mat) = current.and_then(|m| m.try_cast::<BaseMaterial3D>().ok()) {
                mat.set("use_z_clip_scale", &true.to_variant());
                mat.set("z_clip_scale", &0.1f64.to_variant());
                current = mat.get("next_pass").try_to().ok();
            }
        }
    }
}
fn top(view: &mut Obj, root: Gd<Node>, zee: bool) {
    let layer = view.get("view_layer").to::<i64>();
    let mut pending = vec![root.clone()];
    while let Some(node) = pending.pop() {
        pending.extend(node.get_children().iter_shared());
        let Ok(mut mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        mesh.set("sorting_offset", &100.0f64.to_variant());
        mesh.set("lod_bias", &128.0f64.to_variant());
        mesh.set("cast_shadow", &0i64.to_variant());
        if let Some(mut base) = mesh
            .get_material_override()
            .and_then(|mat| mat.try_cast::<BaseMaterial3D>().ok())
        {
            base.set("disable_receive_shadows", &true.to_variant());
        } else if mesh.get_material_override().is_none()
            && let Some(resource) = mesh.get_mesh()
        {
            let finish = if zee {
                None
            } else {
                value(view, "_view_parts", &GString::from(&mesh.get_name()))
            }
            .and_then(|v| v.try_to::<Color>().ok())
            .filter(|colour| colour.a > 0.0);
            for i in 0..resource.get_surface_count() {
                let mut copy = material(view, mesh.get_active_material(i), zee);
                if let Some(colour) = finish
                    && let Some(base) = copy.as_ref()
                {
                    let grain = if view.get("finish_materials").booleanize() {
                        view.get("finish_wood_grain").to::<f64>()
                    } else {
                        0.0
                    };
                    copy = if FIRST.own(view) & 32 != 0 {
                        view.call("_part_material", vslice![*base, colour, grain])
                            .try_to()
                            .ok()
                    } else {
                        part(base, colour, grain)
                    };
                }
                mesh.set_surface_override_material(i, copy.as_ref());
            }
        }
        if (1..=32).contains(&layer) {
            mesh.set_layer_mask(1 << (layer - 1));
        }
    }
    if zee && view.get("_zclip").booleanize() {
        zclip(&root);
    }
}

pub(super) fn on_top(view: &mut Obj, root: Gd<Node>, zee: bool) {
    let hooks = if zee { &SECOND } else { &FIRST };
    if !hooks.extends(view) || hooks.own(view) & 1 != 0 {
        view.call("_set_on_top", vslice![root]);
        return;
    }
    top(view, root, zee)
}

pub(crate) fn reveal(view: &mut Model, on: bool) {
    if !FIRST.extends(view) || FIRST.own(view) & 8 != 0 {
        view.call("_set_reveal", vslice![on]);
        return;
    }
    let Some(mut script) = script(AW) else { return };
    if script.get("_reveal_on").booleanize() == on {
        return;
    }
    script.set("_reveal_on", &on.to_variant());
    for (material, behind) in crate::any_dict::element(&script.get("_reveal_passes")).iter_shared()
    {
        if let Ok(mut material) = material.try_to::<Mat>() {
            material.set("next_pass", &if on { behind } else { Variant::nil() });
        }
    }
}

type Model = Gd<Node3D>;
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn reveal_material(mut view: Obj, mut base: Gd<BaseMaterial3D>) {
        let _entered = crate::stock::entered(&view, "_add_reveal_pass");
        add_reveal(&mut view, &mut base)
    }
    #[func]
    fn reveal_caps(mut view: Obj, root: Gd<Node>) {
        let _entered = crate::stock::entered(&view, "_reveal_caps");
        reveal_caps(&mut view, root)
    }
    #[func]
    fn material_part(base: Mat, colour: Color, grain: f64) -> Option<Mat> {
        part(&base, colour, grain)
    }
    #[func]
    fn zee_zclip(root: Gd<Node>) {
        zclip(&root)
    }
    #[func]
    fn model_material(mut view: Obj, source: Option<Mat>, zee: bool) -> Option<Mat> {
        let _entered = crate::stock::entered(&view, "_view_material");
        material(&mut view, source, zee)
    }
    #[func]
    fn model_top(mut view: Obj, root: Gd<Node>, zee: bool) {
        top(&mut view, root, zee)
    }
    #[func]
    fn aw_tints(mut view: Obj, art: Obj) {
        let _entered = crate::stock::entered(&view, "_set_view_tints");
        tints(&mut view, &art)
    }
}
