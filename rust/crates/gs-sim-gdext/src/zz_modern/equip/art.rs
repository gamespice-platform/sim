//! Model-space numbers in the modern pack. The baked rows are valid only
//! for the exact model they were measured from. Preserve custom pack data.
pub(in crate::zz_modern) mod cut;
pub(in crate::zz_modern) mod glass;
pub(in crate::zz_modern) mod models;
use super::View;
use godot::classes::{
    ArrayMesh, MeshInstance3D, Script,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;

const ART: &str = "res://addons/zz_modern_weapons/zz_weapon_art.gd";
const ARMS: &str = "res://addons/zz_modern_weapons/view/zz_view_arms.gd";

fn field(dict: &VarDictionary, key: &str) -> VarDictionary {
    dict.get(key)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn rows(script: &Gd<Script>, name: &str) -> VarDictionary {
    field(&script.get_script_constant_map(), name)
}

pub(in crate::zz_modern) fn row(script: &Gd<Script>, id: &StringName) -> VarDictionary {
    rows(script, "TABLE")
        .get(id)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn style(entry: &VarDictionary) -> GString {
    entry
        .get("style")
        .map_or_else(|| GString::from("rifle"), |v| v.stringify())
}

pub(in crate::zz_modern) fn motion(entry: &VarDictionary) -> StringName {
    match style(entry).to_string().as_str() {
        "melee" => "melee".into(),
        "throw" => "throw".into(),
        _ => "gun".into(),
    }
}

pub(in crate::zz_modern) fn kind(entry: &VarDictionary, id: &StringName) -> StringName {
    let Ok(arms) = godot::tools::try_load::<Script>(ARMS) else {
        return "rifle".into();
    };
    rows(&arms, "KIND_OF_WEAPON")
        .get(id)
        .or_else(|| rows(&arms, "KIND_OF_STYLE").get(&style(entry)))
        .map_or_else(|| "rifle".into(), |v| v.to())
}

pub(in crate::zz_modern) fn reload_class(script: &mut Gd<Script>, id: &StringName) -> StringName {
    script
        .get("_reload_classes")
        .to::<VarDictionary>()
        .get(id)
        .map_or_else(
            || script.call("reload_class_of", &vslice![id]).to(),
            |v| v.to(),
        )
}

fn measured(script: &mut Gd<Script>, id: &StringName, entry: &VarDictionary) -> VarDictionary {
    let mut cached = script.get("_measured").to::<VarDictionary>();
    if let Some(row) = cached.get(id) {
        return row.to();
    }
    let name = entry
        .get("model")
        .map_or_else(GString::new, |v| v.stringify());
    if name.is_empty() {
        return VarDictionary::new();
    }
    let baked = script
        .get_script_constant_map()
        .get("BAKED")
        .and_then(|v| v.try_to::<Gd<Script>>().ok())
        .and_then(|s| rows(&s, "MEASURES").get(id))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .filter(|row| row.get("model").is_some_and(|v| v.stringify() == name));
    let row = baked.unwrap_or_else(|| script.call("measure", &vslice![id]).to());
    cached.set(id, &row);
    row
}

pub(in crate::zz_modern) fn muzzle(script: &mut Gd<Script>, id: &StringName) -> Vector3 {
    let entry = row(script, id);
    let distance = entry
        .get("muzzle")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default();
    measured(script, id, &entry)
        .get("tip")
        .and_then(|v| v.try_to().ok())
        .unwrap_or(Vector3::new(0., 0.03, -distance as f32))
}

pub(in crate::zz_modern) fn sockets(script: &mut Gd<Script>, id: &StringName) -> VarDictionary {
    let mut cached = script.get("_sockets").to::<VarDictionary>();
    if let Some(row) = cached.get(id) {
        return row.to();
    }
    let entry = row(script, id);
    let measured = measured(script, id, &entry);
    let mut points = field(&measured, "sockets").duplicate_shallow();
    if !measured.is_empty() {
        points.set("muzzle", muzzle(script, id));
    }
    for (name, point) in field(&entry, "sockets").iter_shared() {
        points.set(&name, &point);
    }
    cached.set(id, &points);
    points
}

pub(in crate::zz_modern) fn profile(script: &mut Gd<Script>, id: &StringName) -> VarDictionary {
    let entry = row(script, id);
    let styles = rows(script, "STYLES");
    let mut profile = styles
        .get(&style(&entry))
        .or_else(|| styles.get("rifle"))
        .map_or_else(VarDictionary::new, |v| {
            v.to::<VarDictionary>().duplicate_shallow()
        });
    if motion(&entry) == StringName::from("gun")
        && entry
            .get("model")
            .is_some_and(|v| !v.stringify().is_empty())
    {
        let sights = rows(script, "SIGHTS");
        let mut aims = script.get("_aims").to::<VarDictionary>();
        let aim = aims.get(id).map_or_else(
            || {
                let sight = measured(script, id, &entry)
                    .get("sight")
                    .map_or(Vector3::ZERO, |v| v.to());
                let point = sights
                    .get(id)
                    .map_or(Vector2::new(sight.x, sight.y), |v| v.to());
                let aim = Vector3::new(-point.x, -point.y, -0.22 - sight.z);
                aims.set(id, aim);
                aim
            },
            |v| v.to(),
        );
        profile.set("aim", aim);
        if let Some(sight) = sights.get(id) {
            profile.set("sight_at", &sight);
        }
    }
    for (key, value) in field(&entry, "view").iter_shared() {
        profile.set(&key, &value);
    }
    profile
}

pub(in crate::zz_modern) fn magazine(script: &mut Gd<Script>, id: &StringName) -> VarDictionary {
    let entry = row(script, id);
    if entry.is_empty()
        || matches!(
            reload_class(script, id).to_string().as_str(),
            "revolver" | "tube" | "bolt" | "breech"
        )
    {
        return VarDictionary::new();
    }
    let foot = sockets(script, id)
        .get("magazine")
        .map_or(Vector3::ZERO, |v| v.to());
    if foot == Vector3::ZERO {
        return VarDictionary::new();
    }
    let spec = field(&entry, "magazine");
    if let Some(box_) = spec.get("box").and_then(|v| v.try_to::<Aabb>().ok()) {
        let well = Vector3::new(0., box_.position.y + box_.size.y, box_.center().z);
        return vdict! {"well"=>well, "size"=>box_.size};
    }
    let large =
        motion(&entry) == StringName::from("gun") && style(&entry) != GString::from("pistol");
    let size = spec.get("size").map_or_else(
        || {
            if large {
                Vector3::new(0.026, 0.11, 0.04)
            } else {
                Vector3::new(0.022, 0.08, 0.03)
            }
        },
        |v| v.to(),
    );
    let rake = spec
        .get("rake")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default();
    let base = spec.get("foot").map_or(foot, |v| v.to());
    let well = base
        + Basis::from_axis_angle(Vector3::RIGHT, -(rake as f32).to_radians())
            * Vector3::UP
            * size.y;
    vdict! {"well"=>well, "size"=>size}
}

pub(in crate::zz_modern) fn slide(entry: &VarDictionary) -> f64 {
    field(entry, "slide")
        .get("travel")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default()
}

fn first_mesh(root: &View) -> Option<Gd<MeshInstance3D>> {
    let mut stack = vec![root.clone().upcast::<Node>()];
    while let Some(node) = stack.pop() {
        if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>() {
            return Some(mesh);
        }
        let children = node.get_children();
        for i in (0..children.len()).rev() {
            stack.push(children.at(i));
        }
    }
    None
}

fn local(model: &View, mesh: &Gd<MeshInstance3D>) -> Basis {
    let mut next = Some(mesh.clone().upcast::<Node>());
    let mut basis = Basis::IDENTITY;
    while let Some(node) = next {
        if let Ok(part) = node.clone().try_cast::<Node3D>() {
            basis = part.get_basis() * basis;
        }
        if node.instance_id() == model.instance_id() {
            break;
        }
        next = node.get_parent();
    }
    basis.inverse()
}

fn slide_mesh(
    mut arrays: VarArray,
    indices: PackedInt32Array,
    material: Option<Gd<godot::classes::Material>>,
) -> Option<Gd<ArrayMesh>> {
    arrays.set(ArrayType::INDEX.ord() as usize, &indices.to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    if mesh.get_surface_count() != 1 {
        return None;
    }
    if let Some(material) = material {
        mesh.surface_set_material(0, &material);
    }
    Some(mesh)
}

pub(in crate::zz_modern) fn parts(model: &View, entry: &VarDictionary) -> VarDictionary {
    split(model, entry).unwrap_or_default()
}

fn split(model: &View, entry: &VarDictionary) -> Option<VarDictionary> {
    if !entry.contains_key("slide") {
        return None;
    }
    let mut inst = first_mesh(model)?;
    let mesh = inst.get_mesh()?;
    if mesh.get_surface_count() != 1 {
        return None;
    }
    let arrays = mesh.surface_get_arrays(0);
    let points = arrays
        .get(ArrayType::VERTEX.ord() as usize)?
        .try_to::<PackedVector3Array>()
        .ok()?;
    let indices = arrays
        .get(ArrayType::INDEX.ord() as usize)?
        .try_to::<PackedInt32Array>()
        .ok()?;
    let above = field(entry, "slide")
        .get("above")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default() as f32;
    let mut top = PackedInt32Array::new();
    let mut rest = PackedInt32Array::new();
    for triangle in indices.as_slice().chunks_exact(3) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|n| n as usize);
        if a >= points.len() || b >= points.len() || c >= points.len() {
            return None;
        }
        let y = (points[a].y + points[b].y + points[c].y) / 3.;
        let into = if y > above { &mut top } else { &mut rest };
        for index in triangle {
            into.push(*index);
        }
    }
    if top.is_empty() || rest.is_empty() {
        return None;
    }
    let material = mesh.surface_get_material(0);
    let frame = slide_mesh(arrays.duplicate_shallow(), rest, material.clone())?;
    let slide = slide_mesh(arrays, top, material)?;
    let mut parent = inst.get_parent()?;
    inst.set_mesh(&frame);
    let mut node = MeshInstance3D::new_alloc();
    node.set_name("Slide");
    node.set_mesh(&slide);
    node.set_transform(inst.get_transform());
    parent.add_child(&node);
    let mut parts = VarDictionary::new();
    parts.set(
        &StringName::from("slide"),
        &varray![&node, node.get_position(), local(model, &inst)],
    );
    Some(parts)
}

pub(in crate::zz_modern) fn source() -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(ART).ok()
}
