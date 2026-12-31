//! Carve a detachable magazine out of a welded gun mesh.
use super::{aw_dress, hand_model, materials, reload_begin, rig_hooks::GSSimRigHooks};
use crate::stock::Stock;
use godot::classes::{
    ArrayMesh, Mesh, MeshInstance3D, Script,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;
use std::collections::{HashMap, HashSet};
type Model = Gd<Node3D>;
type Obj = Gd<Object>;
type Corner = [i32; 3];
const SCRIPT: &str = "res://addons/fc_weapons/view/aw_mag_carve.gd";
static VIEW: Stock = Stock::new("aw_view_model.gd", &["_carve_magazine", "_carve_at"]);
fn number(row: &VarArray, i: usize) -> f32 {
    crate::game_frame::float(&row.at(i)) as f32
}
fn area(value: &Variant) -> Option<Aabb> {
    let row = crate::any_dict::array(value.try_to::<AnyArray>().ok()?);
    if row.len() != 6 {
        return None;
    }
    let low = Vector3::new(number(&row, 0), number(&row, 1), number(&row, 2));
    let high = Vector3::new(number(&row, 3), number(&row, 4), number(&row, 5));
    Some(Aabb::new(low, high - low))
}
fn authored(path: &GString) -> Variant {
    let name = path.to_string();
    let file = name.rsplit('/').next().unwrap_or_default();
    crate::any_dict::element(&hand_model::constant(SCRIPT, "BOXES"))
        .get(file)
        .unwrap_or_default()
}
fn key(path: &GString, area: Aabb, whole: bool) -> GString {
    GString::from(format!("{path}|{}|{whole}", area.to_variant().stringify()).as_str())
}
fn centre(
    view: &Obj,
    art: &Obj,
    weapon: &Model,
    holder: &Model,
    style: &StringName,
    rows: &VarDictionary,
) -> Aabb {
    let aim = holder.get_transform();
    let model = aim * weapon.get_transform();
    let well = if view.get("_has_well").booleanize() && rows.is_empty() {
        view.get("_well")
    } else {
        Variant::nil()
    };
    let overrides = rows
        .get("anchors")
        .map_or_else(VarDictionary::new, |v| crate::any_dict::element(&v));
    let points = reload_begin::anchors(
        view.get("_grip_at").to(),
        view.get("_fore_at").to(),
        model * view.get("_muzzle").to::<Vector3>(),
        well,
        overrides,
        aim,
        false,
    );
    let length = points.at(&StringName::from("length")).to::<f64>();
    let actual = crate::any_dict::element(&hand_model::constant(
        "res://addons/fc_weapons/view/aw_reload_sequence.gd",
        "REAL_LENGTH",
    ))
    .get(style)
    .map_or(0.8f64, |v| v.to());
    let scale = if rows.get("prop_real").is_some_and(|v| v.booleanize()) {
        model.basis.get_scale().x
    } else {
        (length / actual).clamp(0.3, 3.0) as f32
    };
    let scale = scale
        * rows
            .get("prop_scale")
            .map_or(1.0f32, |v| crate::game_frame::float(&v) as f32);
    let w = points.at(&StringName::from("well")).to::<Vector3>();
    Aabb::new(
        w - Vector3::new(0.03, 0.17, 0.045) * scale,
        Vector3::new(0.06, 0.18, 0.09) * scale,
    )
}
pub(super) fn held(view: &mut Obj, art: &Obj) {
    if VIEW.own(view) & 1 != 0 {
        view.call("_carve_magazine", &vslice![art]);
        return;
    }
    stock(view, art, false);
}
fn stock(view: &mut Obj, art: &Obj, box_only: bool) -> Option<Aabb> {
    view.set("_carved", &Variant::nil());
    if !art.get("hide_during_reload").to::<StringName>().is_empty()
        || !art.get("magazine_path").to::<GString>().is_empty()
        || !art.get("magazine_part").to::<StringName>().is_empty()
    {
        return None;
    }
    let weapon = view.get("_weapon").try_to::<Model>().ok()?;
    let holder = view.get("_holder").try_to::<Model>().ok()?;
    let rules = view.get("feel_rules").try_to::<Obj>().ok()?;
    if rules.get("reload_detail").to::<f64>() <= 0.0 {
        return None;
    }
    let style = reload_begin::style(art, false);
    if !matches!(
        style.to_string().as_str(),
        "magazine" | "pistol" | "cell" | "belt"
    ) {
        return None;
    }
    let path = art.get("model_path").to::<GString>();
    let rows = crate::any_dict::element(&art.get("reload"));
    let saved = authored(&path);
    let given = rows.get("mag_box").unwrap_or_default();
    if saved.try_to::<AnyArray>().is_ok_and(|row| row.is_empty())
        || style == "belt" && saved.is_nil() && given.is_nil()
    {
        return None;
    }
    let whole = !saved.is_nil() && given.is_nil();
    let box_ = if whole {
        area(&saved)?
    } else {
        holder.get_transform().affine_inverse()
            * area(&given).unwrap_or_else(|| centre(view, art, &weapon, &holder, &style, &rows))
    };
    let script = godot::tools::try_load::<Script>(SCRIPT).ok()?;
    script.get("_boxes").call("set", &vslice![path, box_]);
    script.get("_whole").call("set", &vslice![path, whole]);
    if !box_only {
        if VIEW.own(view) & 2 != 0 {
            view.call("_carve_at", &vslice![art, box_]);
        } else if let Some(mag) = carve(
            &weapon,
            &holder,
            Transform3D::IDENTITY,
            box_,
            key(&path, box_, whole),
            whole,
        ) {
            view.set("_carved", &mag.to_variant());
            materials::on_top(view, mag.upcast(), false);
        }
    }
    Some(box_)
}
pub(super) fn watched(weapon: &Model, holder: &Model, art: &Obj) -> Option<Model> {
    let script = godot::tools::try_load::<Script>(SCRIPT).ok()?;
    let path = art.get("model_path").to::<GString>();
    let rows = crate::any_dict::element(&art.get("reload"));
    let box_ = script
        .get("_boxes")
        .call("get", &vslice![path])
        .try_to::<Aabb>()
        .ok()
        .or_else(|| {
            let row = rows.get("mag_box").unwrap_or_else(|| authored(&path));
            area(&row)
        })?;
    if box_.size == Vector3::ZERO {
        return None;
    }
    let whole = script
        .get("_whole")
        .call("get", &vslice![path])
        .booleanize();
    carve(
        weapon,
        holder,
        Transform3D::IDENTITY,
        box_,
        key(&path, box_, whole),
        whole,
    )
}
fn meshes(weapon: &Model) -> Vec<Gd<MeshInstance3D>> {
    let mut pending = vec![weapon.clone().upcast::<Node>()];
    let mut meshes = Vec::new();
    while let Some(node) = pending.pop() {
        let children = node.get_children();
        for index in (0..children.len()).rev() {
            pending.push(children.at(index));
        }
        if let Ok(mesh) = node.try_cast::<MeshInstance3D>()
            && mesh.get_mesh().is_some()
            && !mesh
                .get_meta_ex("carved")
                .default(&false.to_variant())
                .done()
                .booleanize()
        {
            meshes.push(mesh);
        }
    }
    meshes
}
fn carve(
    weapon: &Model,
    holder: &Model,
    space: Transform3D,
    box_: Aabb,
    key: GString,
    whole: bool,
) -> Option<Model> {
    let cache = godot::tools::try_load::<Script>(SCRIPT).ok()?.get("_cache");
    let meshes = meshes(weapon);
    let entry = if let Ok(entry) = cache.call("get", &vslice![key]).try_to::<VarDictionary>() {
        entry
    } else {
        let mut entry = VarDictionary::new();
        for mesh in &meshes {
            let xf = space * aw_dress::relative(mesh.upcast_ref(), holder);
            if let Some(pair) = split(&mesh.get_mesh()?, xf, box_, whole) {
                let name = weapon.get_path_to(mesh).to_string();
                entry.set(name.as_str(), &pair);
            }
        }
        cache.call("set", &vslice![key, entry]);
        entry
    };
    let mut best = None;
    let mut count = 0;
    for mesh in meshes {
        let name = weapon.get_path_to(&mesh).to_string();
        let Some(row) = entry.get(name.as_str()) else {
            continue;
        };
        let pair = row.to::<VarArray>();
        let size = pair.at(2).to::<i64>();
        if size > count {
            best = Some((mesh, pair));
            count = size;
        }
    }
    if count < 12 {
        return None;
    }
    let (mut source, pair) = best?;
    let mut parent = source.get_parent()?;
    let selected = pair.at(1).to::<Gd<Mesh>>();
    let mut part = MeshInstance3D::new_alloc();
    part.set_name("Magazine");
    part.set_mesh(&selected);
    part.set_transform(source.get_transform());
    part.set_meta("carved", &true.to_variant());
    part.set_meta("source", &source.to_variant());
    part.set_meta("whole", &source.get_mesh().to_variant());
    part.set_material_override(source.get_material_override().as_ref());
    part.set_layer_mask(source.get_layer_mask());
    part.set_cast_shadows_setting(source.get_cast_shadows_setting());
    source.set_mesh(&pair.at(0).to::<Gd<Mesh>>());
    parent.add_child(&part);
    for i in 0..selected
        .get_surface_count()
        .min(source.get_surface_override_material_count())
    {
        if let Some(mat) = source.get_surface_override_material(i) {
            part.set_surface_override_material(i, &mat);
        }
    }
    Some(part.upcast())
}
fn weld(p: Vector3, scale: f32) -> Corner {
    [p.x, p.y, p.z].map(|n| (n * scale).round() as i32)
}
fn root(up: &[usize], mut id: usize) -> usize {
    while up[id] != id {
        id = up[id];
    }
    id
}
struct Surface {
    arrays: VarArray,
    points: PackedVector3Array,
    indices: Vec<usize>,
    uv: PackedVector2Array,
}
fn surface(mesh: &Gd<Mesh>, index: i32) -> Option<Surface> {
    let arrays = mesh.surface_get_arrays(index);
    let points = arrays
        .at(ArrayType::VERTEX.ord() as usize)
        .try_to::<PackedVector3Array>()
        .ok()?;
    let idx = arrays
        .at(ArrayType::INDEX.ord() as usize)
        .try_to::<PackedInt32Array>()
        .unwrap_or_default();
    let indices = if idx.is_empty() {
        (0..points.len()).collect()
    } else {
        idx.as_slice().iter().map(|n| *n as usize).collect()
    };
    let uv = arrays
        .at(ArrayType::TEX_UV.ord() as usize)
        .try_to::<PackedVector2Array>()
        .unwrap_or_default();
    Some(Surface {
        arrays,
        points,
        indices,
        uv,
    })
}
fn parts(surfaces: &[Surface], xf: Transform3D, box_: Aabb) -> Vec<Vec<bool>> {
    let mut ids = HashMap::new();
    let mut up = vec![0];
    let mut corners = Vec::new();
    for s in surfaces {
        let mut map = vec![0; s.points.len()];
        for (i, &p) in s.points.as_slice().iter().enumerate() {
            if !box_.contains_point(xf * p) {
                continue;
            }
            map[i] = *ids.entry(weld(p, 100000.)).or_insert_with(|| {
                let id = up.len();
                up.push(id);
                id
            });
        }
        for tri in s.indices.chunks_exact(3) {
            let a = map[tri[0]];
            for &b in &tri[1..] {
                let (a, b) = (root(&up, a), root(&up, map[b]));
                up[a.max(b)] = a.min(b);
            }
        }
        corners.push(map);
    }
    corners
        .into_iter()
        .map(|map| map.into_iter().map(|id| root(&up, id) > 0).collect())
        .collect()
}
fn pick<T: Copy>(data: &[T], order: &[usize], stride: usize) -> Vec<T> {
    let mut out = Vec::with_capacity(order.len() * stride);
    for &i in order {
        out.extend_from_slice(&data[i * stride..(i + 1) * stride]);
    }
    out
}
fn add(
    mesh: &mut Gd<ArrayMesh>,
    src: &Gd<Mesh>,
    index: i32,
    arrays: &VarArray,
    triangles: &[usize],
) {
    if triangles.is_empty() {
        return;
    }
    let mut remap = HashMap::new();
    let mut order = Vec::new();
    let mut indices = PackedInt32Array::new();
    for &vertex in triangles {
        let index = *remap.entry(vertex).or_insert_with(|| {
            order.push(vertex);
            (order.len() - 1) as i32
        });
        indices.push(index);
    }
    let mut out = arrays.duplicate_shallow();
    for i in 0..out.len() {
        let field = out.at(i);
        if i == ArrayType::INDEX.ord() as usize || field.is_nil() {
            continue;
        }
        let value = if (6..=9).contains(&i) {
            Variant::nil()
        } else if let Ok(data) = field.try_to::<PackedVector3Array>() {
            PackedVector3Array::from(pick(data.as_slice(), &order, 1).as_slice()).to_variant()
        } else if let Ok(data) = field.try_to::<PackedVector2Array>() {
            PackedVector2Array::from(pick(data.as_slice(), &order, 1).as_slice()).to_variant()
        } else if let Ok(data) = field.try_to::<PackedColorArray>() {
            PackedColorArray::from(pick(data.as_slice(), &order, 1).as_slice()).to_variant()
        } else if let Ok(data) = field.try_to::<PackedFloat32Array>() {
            let stride = if i == ArrayType::TANGENT.ord() as usize || data.len() % 4 == 0 {
                4
            } else {
                8
            };
            PackedFloat32Array::from(pick(data.as_slice(), &order, stride).as_slice()).to_variant()
        } else if let Ok(data) = field.try_to::<PackedInt32Array>() {
            let stride = if data.len() % 4 == 0 { 4 } else { 8 };
            PackedInt32Array::from(pick(data.as_slice(), &order, stride).as_slice()).to_variant()
        } else {
            field
        };
        out.set(i, &value);
    }
    out.set(ArrayType::INDEX.ord() as usize, &indices.to_variant());
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &out);
    let last = mesh.get_surface_count() - 1;
    if let Some(mat) = src.surface_get_material(index) {
        mesh.surface_set_material(last, &mat);
    }
}
fn cap(mesh: &mut Gd<ArrayMesh>, source: &Gd<Mesh>, index: i32, rim: &[(Vector3, Vector2)]) {
    let mut uses = HashMap::new();
    let mut edges = Vec::new();
    let mut uv = HashMap::new();
    for triangle in rim.chunks_exact(3) {
        for i in 0..3 {
            let a = weld(triangle[i].0, 10000.);
            let b = weld(triangle[(i + 1) % 3].0, 10000.);
            uv.insert(a, triangle[i].1);
            let edge = (a.min(b), a.max(b));
            let count = uses.entry(edge).or_insert(0);
            if *count == 0 {
                edges.push(edge);
            }
            *count += 1;
        }
    }
    let mut next: HashMap<Corner, Vec<Corner>> = HashMap::new();
    let mut starts = Vec::new();
    for (a, b) in edges {
        if uses[&(a, b)] != 1 {
            continue;
        }
        for (from, to) in [(a, b), (b, a)] {
            if !next.contains_key(&from) {
                starts.push(from);
            }
            next.entry(from).or_default().push(to);
        }
    }
    let mut seen = HashSet::new();
    let mut vertices = PackedVector3Array::new();
    let mut normals = PackedVector3Array::new();
    let mut tex = PackedVector2Array::new();
    let point = |key: Corner| Vector3::new(key[0] as f32, key[1] as f32, key[2] as f32) * 0.0001;
    for start in starts {
        let mut chain = Vec::new();
        let mut at = start;
        while seen.insert(at) {
            chain.push(at);
            let Some(&to) = next[&at].iter().find(|n| !seen.contains(*n)) else {
                break;
            };
            at = to;
        }
        if chain.len() < 3 {
            continue;
        }
        let mut middle = Vector3::ZERO;
        let mut centre = Vector2::ZERO;
        for &p in &chain {
            middle += point(p);
            centre += uv[&p];
        }
        middle /= chain.len() as f32;
        centre /= chain.len() as f32;
        for flip in [false, true] {
            for i in 0..chain.len() {
                let (mut a, mut b) = (chain[i], chain[(i + 1) % chain.len()]);
                if flip {
                    std::mem::swap(&mut a, &mut b);
                }
                let normal = (point(b) - middle)
                    .cross(point(a) - middle)
                    .normalized_or_zero();
                for (p, uv) in [(middle, centre), (point(a), uv[&a]), (point(b), uv[&b])] {
                    vertices.push(p);
                    normals.push(normal);
                    tex.push(uv);
                }
            }
        }
    }
    if vertices.is_empty() {
        return;
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &vertices.to_variant());
    arrays.set(ArrayType::NORMAL.ord() as usize, &normals.to_variant());
    arrays.set(ArrayType::TEX_UV.ord() as usize, &tex.to_variant());
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    let last = mesh.get_surface_count() - 1;
    if let Some(mat) = source.surface_get_material(index) {
        mesh.surface_set_material(last, &mat);
    }
}
fn split(source: &Gd<Mesh>, xf: Transform3D, box_: Aabb, whole: bool) -> Option<VarArray> {
    let surfaces = (0..source.get_surface_count())
        .map(|i| surface(source, i))
        .collect::<Option<Vec<_>>>()?;
    let flags = whole.then(|| parts(&surfaces, xf, box_));
    let mut rest = ArrayMesh::new_gd();
    let mut mag = ArrayMesh::new_gd();
    let mut total = 0;
    let mut rim = Vec::new();
    let (mut most, mut chosen) = (0, 0);
    for (index, s) in surfaces.iter().enumerate() {
        let mut keep = Vec::new();
        let mut take = Vec::new();
        for tri in s.indices.chunks_exact(3) {
            let inside = if let Some(flags) = &flags {
                flags[index][tri[0]]
            } else {
                let p = (s.points[tri[0]] + s.points[tri[1]] + s.points[tri[2]]) / 3.;
                box_.contains_point(xf * p)
            };
            if inside {
                take.extend_from_slice(tri);
            } else {
                keep.extend_from_slice(tri);
            }
        }
        total += take.len() / 3;
        if take.len() > most {
            most = take.len();
            chosen = index as i32;
        }
        add(&mut rest, source, index as i32, &s.arrays, &keep);
        add(&mut mag, source, index as i32, &s.arrays, &take);
        if !whole {
            for i in take {
                rim.push((s.points[i], s.uv.get(i).unwrap_or_default()));
            }
        }
    }
    if total == 0 {
        return None;
    }
    if !whole {
        cap(&mut mag, source, chosen, &rim);
    }
    Some(varray![&rest, &mag, total as i64])
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn carve_held(mut view: Obj, art: Obj, box_only: bool) -> Aabb {
        stock(&mut view, &art, box_only).unwrap_or_default()
    }
    #[func]
    fn carve_magazine(
        weapon: Model,
        holder: Model,
        space: Transform3D,
        area: Aabb,
        key: GString,
        whole: bool,
    ) -> Option<Model> {
        carve(&weapon, &holder, space, area, key, whole)
    }
}
