//! Headless renderer: shared 4x4 textures for the same glove fit with less resident decoded data.
use super::{GSSimRigHooks, MeshInstance3D, PackedScene, boxes, class};
use godot::classes::{ImageTexture, Material, Texture2D, image::Interpolation};
use godot::global::Error;
use godot::prelude::*;
fn surface(mut material: Gd<Material>, small: &mut VarDictionary) {
    for row in material.get_property_list().iter_shared() {
        if row.at("type").to::<i64>() != VariantType::OBJECT.ord() as i64 {
            continue;
        }
        let name = StringName::from(&row.at("name").stringify());
        let Ok(texture) = material.get(&name).try_to::<Gd<Texture2D>>() else {
            continue;
        };
        if texture.get_width() <= 4 && texture.get_height() <= 4 {
            continue;
        }
        let key = texture.instance_id().to_i64();
        if !small.contains_key(key) {
            let mut result = texture.to_variant();
            if let Some(mut image) = texture.get_image()
                && !image.is_empty()
                && (!image.is_compressed() || image.decompress() == Error::OK)
            {
                image
                    .resize_ex(4, 4)
                    .interpolation(Interpolation::BILINEAR)
                    .done();
                if let Some(tiny) = ImageTexture::create_from_image(&image) {
                    result = tiny.to_variant();
                }
            }
            small.set(key, &result);
        }
        material.set(&name, &small.at(key));
    }
}
pub(super) fn shrink(scene: &Gd<PackedScene>, path: &GString) {
    let Some(root) = scene.instantiate() else {
        return;
    };
    let mut nodes = vec![root.clone()];
    let mut small = VarDictionary::new();
    while let Some(node) = nodes.pop() {
        nodes.extend(node.get_children().iter_shared());
        let Ok(mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let mut materials = vec![
            mesh.get_material_override(),
            mesh.get("material_overlay").try_to().ok(),
        ];
        for i in 0..mesh.get_surface_override_material_count() {
            materials.push(mesh.get_surface_override_material(i));
        }
        if let Some(resource) = mesh.get_mesh() {
            for i in 0..resource.get_surface_count() {
                materials.push(resource.surface_get_material(i));
            }
        }
        for mut material in materials.into_iter().flatten() {
            loop {
                surface(material.clone(), &mut small);
                let Ok(next) = material.get("next_pass").try_to::<Gd<Material>>() else {
                    break;
                };
                material = next;
            }
        }
    }
    if let Some(cache) = class(false)
        && let Ok(model) = root.clone().try_cast::<Node3D>()
    {
        let mut bounds = cache.get("_bounds").to::<VarDictionary>();
        if !bounds.contains_key(path) {
            let own = boxes(&model, false)
                .into_iter()
                .map(|(xf, mesh)| xf * mesh.get_aabb())
                .reduce(|a, b| a.merge(b))
                .unwrap_or_default();
            bounds.set(path, own);
        }
    }
    root.free();
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn weapon_shrink(scene: Gd<PackedScene>, path: GString) {
        shrink(&scene, &path);
    }
}
