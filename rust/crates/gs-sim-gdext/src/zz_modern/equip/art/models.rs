//! Load or build the modern model. A paint pass belongs to the material,
//! shared by all instances, and a failed read should leave the original intact.
use super::{View, field, row};
use godot::classes::{
    BoxMesh, CylinderMesh, ImageTexture, MeshInstance3D, PackedScene, Script, StandardMaterial3D,
    Texture2D,
};
use godot::global::Error;
use godot::prelude::*;

fn placeholder(script: &Gd<Script>, id: &StringName, entry: &VarDictionary) -> Option<View> {
    let parts = entry.get("parts")?.try_to::<VarArray>().ok()?;
    let tints = script
        .get_script_constant_map()
        .get("TINTS")?
        .try_to::<Array<Color>>()
        .ok()?;
    let mut root = Node3D::new_alloc();
    let name = id.to_string();
    root.set_name(&format!(
        "Placeholder_{}",
        name.strip_prefix("zz_").unwrap_or(&name)
    ));
    for (index, row) in parts.iter_shared().enumerate() {
        let part = row.to::<VarArray>();
        let mut instance = MeshInstance3D::new_alloc();
        instance.set_name(&format!("Part{index}"));
        let size = part.at(0).to::<Vector3>();
        if part.at(2).stringify().to_string() == "c" {
            let mut cylinder = CylinderMesh::new_gd();
            cylinder.set_top_radius(size.x * 0.5);
            cylinder.set_bottom_radius(size.x * 0.5);
            let upright = name == "zz_frag";
            cylinder.set_height(if upright { size.y } else { size.z });
            instance.set_mesh(&cylinder);
            if !upright {
                instance.set_rotation_degrees(Vector3::new(90., 0., 0.));
            }
        } else {
            let mut shape = BoxMesh::new_gd();
            shape.set_size(size);
            instance.set_mesh(&shape);
        }
        instance.set_position(part.at(1).to());
        let mut material = StandardMaterial3D::new_gd();
        material.set_albedo(tints.at(part.at(3).to::<i64>() as usize));
        material.set_roughness(0.6);
        instance.set_material_override(&material);
        root.add_child(&instance);
    }
    Some(root)
}

fn paint(texture: &Gd<Texture2D>, name: &GString, rows: &VarArray) -> Option<Gd<ImageTexture>> {
    let wanted: Vec<_> = rows
        .iter_shared()
        .filter_map(|v| v.try_to::<VarDictionary>().ok())
        .filter(|row| {
            row.get("on")
                .is_none_or(|target| target.stringify() == *name)
        })
        .collect();
    if wanted.is_empty() {
        return None;
    }
    let mut image = texture.get_image()?;
    if image.is_compressed() && image.decompress() != Error::OK {
        return None;
    }
    image.clear_mipmaps();
    let size = image.get_size();
    let pixels = Vector2::new(size.x as f32, size.y as f32);
    for row in wanted {
        let uv = row.get("uv")?.to::<Rect2>();
        let at = (uv.position * pixels).floor();
        let extent = (uv.size * pixels).ceil();
        let x = (at.x as i32).max(0);
        let y = (at.y as i32).max(0);
        let end_x = ((at.x + extent.x) as i32).min(size.x);
        let end_y = ((at.y + extent.y) as i32).min(size.y);
        if x >= end_x || y >= end_y {
            continue;
        }
        if let Some(fill) = row.get("fill") {
            image.fill_rect(
                Rect2i::new(Vector2i::new(x, y), Vector2i::new(end_x - x, end_y - y)),
                fill.to(),
            );
            continue;
        }
        let cap = row.get("cap")?.try_to_relaxed::<f64>().ok()?;
        for y in y..end_y {
            for x in x..end_x {
                let color = image.get_pixel(x, y);
                let brightness = color.luminance();
                if brightness > cap {
                    let k = (cap / brightness) as f32;
                    image.set_pixel(
                        x,
                        y,
                        Color::from_rgba(color.r * k, color.g * k, color.b * k, color.a),
                    );
                }
            }
        }
    }
    image.generate_mipmaps();
    ImageTexture::create_from_image(&image)
}

fn finish(model: &View, spec: &VarDictionary) {
    let normal = spec
        .get("normal_scale")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(1.);
    let tint = field(spec, "tint");
    let paint_rows = spec
        .get("paint")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    let mut pending = vec![model.clone().upcast::<Node>()];
    while let Some(node) = pending.pop() {
        pending.extend(node.get_children().iter_shared());
        let Some(mesh) = node
            .try_cast::<MeshInstance3D>()
            .ok()
            .and_then(|node| node.get_mesh())
        else {
            continue;
        };
        for index in 0..mesh.get_surface_count() {
            let Some(mut material) = mesh
                .surface_get_material(index)
                .filter(|mat| mat.is_class("BaseMaterial3D"))
            else {
                continue;
            };
            // BaseMaterial3D.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS_ANISOTROPIC.
            material.set("texture_filter", &5i64.to_variant());
            if material.get("normal_enabled").booleanize() {
                material.set("normal_scale", &normal.to_variant());
            }
            for (key, map) in [
                ("roughness", "roughness_texture"),
                ("metallic", "metallic_texture"),
            ] {
                if let Some(value) = spec.get(key) {
                    material.set(map, &Variant::nil());
                    material.set(key, &value);
                }
            }
            let name = material.get_name();
            if let Some(value) = tint.get(&name).and_then(|v| v.try_to_relaxed::<f64>().ok()) {
                let v = value as f32;
                material.set("albedo_color", &Color::from_rgb(v, v, v).to_variant());
            }
            if !paint_rows.is_empty()
                && !material.has_meta("zz_painted")
                && let Ok(texture) = material.get("albedo_texture").try_to::<Gd<Texture2D>>()
                && let Some(painted) = paint(&texture, &name, &paint_rows)
            {
                material.set("albedo_texture", &painted.to_variant());
                material.set_meta("zz_painted", &true.to_variant());
            }
        }
    }
}

pub(in crate::zz_modern) fn instantiate(script: &Gd<Script>, id: &StringName) -> Option<View> {
    let entry = row(script, id);
    if entry.is_empty() {
        return None;
    }
    let model = entry.get("model")?.stringify();
    if !model.is_empty() {
        let mut root = script.get("_asset_dir").stringify();
        if root.is_empty() {
            root = script
                .get_script_constant_map()
                .get("DEFAULT_ASSET_DIR")?
                .stringify();
        }
        let file = format!("{}/{}", root.to_string().trim_end_matches('/'), model);
        if let Ok(scene) = godot::tools::try_load::<PackedScene>(&file)
            && let Some(node) = scene.instantiate()
            && let Ok(model) = node.try_cast::<Node3D>()
        {
            finish(&model, &field(&entry, "finish"));
            return Some(model);
        }
        godot_warn!("could not load {file}, using a placeholder");
    }
    placeholder(script, id, &entry)
}
