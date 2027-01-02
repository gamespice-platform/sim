//! Pack a model once with one merged mesh for each shadow and layer combination.
use super::{GSSimRigHooks, MeshInstance3D, Model, PackedScene, class, instance};
use godot::classes::{ArrayMesh, Material, SurfaceTool, mesh::PrimitiveType};
use godot::global::Error;
use godot::prelude::*;
type Part = Gd<MeshInstance3D>;
type Look = (i64, u32);
struct Surface {
    look: Look,
    material: Option<Gd<Material>>,
    tool: Gd<SurfaceTool>,
}
fn displayed(part: &Part, source: &Model) -> bool {
    let mut parent = Some(part.clone().upcast::<Node>());
    while let Some(node) = parent {
        if node.instance_id() == source.instance_id() {
            break;
        }
        if node
            .clone()
            .try_cast::<Node3D>()
            .is_ok_and(|node| !node.is_visible())
        {
            return false;
        }
        parent = node.get_parent();
    }
    true
}
fn separate(part: &Part) -> bool {
    let name = part.get_name().to_string();
    part.get_child_count() > 0
        || part.get_skin().is_some()
        || part
            .get_mesh()
            .and_then(|m| m.try_cast::<godot::classes::ArrayMesh>().ok())
            .is_some_and(|m| m.get_blend_shape_count() > 0)
        || name.ends_with("_glass")
        || name.starts_with("reticle")
        || name.starts_with("scope_")
}
fn keep(root: &mut Model, part: &Part, xf: Transform3D) {
    let Some(mut copy) = part
        .duplicate_node_ex()
        .done_or_null()
        .and_then(|v| v.try_cast::<MeshInstance3D>().ok())
    else {
        return;
    };
    copy.set_transform(xf);
    root.add_child(&copy);
    copy.set_owner(&*root);
    for mut child in copy.find_children_ex("*").owned(false).done().iter_shared() {
        child.set_owner(&*root);
    }
}
fn merge(source: &Model) -> Model {
    let mut root = Node3D::new_alloc();
    root.set_name(&source.get_name());
    root.set_transform(source.get_transform());
    let mut surfaces = Vec::<Surface>::new();
    let mut looks = Vec::<(Look, Part)>::new();
    for node in source
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(part) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(mesh) = part.get_mesh() else {
            continue;
        };
        if !displayed(&part, source) {
            continue;
        }
        let local = super::super::aw_dress::relative(&part.clone().upcast(), source);
        if separate(&part) {
            keep(&mut root, &part, local);
            continue;
        }
        let look = (part.get("cast_shadow").to::<i64>(), part.get_layer_mask());
        if let Some((_, last)) = looks.iter_mut().find(|(key, _)| *key == look) {
            *last = part.clone();
        } else {
            looks.push((look, part.clone()));
        }
        let array = mesh.clone().try_cast::<ArrayMesh>().ok();
        for index in 0..mesh.get_surface_count() {
            if array.as_ref().is_some_and(|array| {
                array.surface_get_primitive_type(index) != PrimitiveType::TRIANGLES
            }) {
                continue;
            }
            let material = part.get_active_material(index);
            let i = surfaces
                .iter()
                .position(|s| s.look == look && s.material == material)
                .unwrap_or_else(|| {
                    surfaces.push(Surface {
                        look,
                        material,
                        tool: SurfaceTool::new_gd(),
                    });
                    surfaces.len() - 1
                });
            surfaces[i].tool.append_from(&mesh, index, local);
        }
    }
    let mut count = 0;
    for (look, part) in looks {
        let mut mesh = ArrayMesh::new_gd();
        for surface in surfaces.iter_mut().filter(|surface| surface.look == look) {
            if surface.tool.commit_ex().existing(&mesh).done().is_none() {
                continue;
            }
            if let Some(material) = surface.material.as_ref() {
                let material_now = mesh.get_surface_count() - 1;
                mesh.surface_set_material(material_now, material);
            }
        }
        if mesh.get_surface_count() == 0 {
            continue;
        }
        let mut joined = MeshInstance3D::new_alloc();
        if count == 0 {
            joined.set_name("Merged");
        } else {
            joined.set_name(&format!("Merged{count}"));
        }
        joined.set_mesh(&mesh);
        joined.set_cast_shadows_setting(part.get_cast_shadows_setting());
        joined.set_layer_mask(part.get_layer_mask());
        joined.set("gi_mode", &part.get("gi_mode"));
        root.add_child(&joined);
        joined.set_owner(&root);
        count += 1;
    }
    root
}
pub(in crate::gs_weapon) fn cached(path: &Variant) -> Option<Model> {
    let mut cache = class(false)?.get("_merged").to::<VarDictionary>();
    let packed = if let Some(hit) = cache.get(path) {
        hit.try_to::<Gd<PackedScene>>().ok()?
    } else {
        let source = instance(path, false)?;
        let model = merge(&source);
        source.free();
        let mut packed = PackedScene::new_gd();
        let status = packed.pack(&model);
        model.free();
        if status != Error::OK {
            return instance(path, false);
        }
        cache.set(path, &packed);
        packed
    };
    packed.instantiate()?.try_cast().ok()
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn merge_weapon(source: Model) -> Model {
        merge(&source)
    }
    #[func]
    fn merged_weapon(path: GString) -> Option<Model> {
        cached(&path.to_variant())
    }
}
