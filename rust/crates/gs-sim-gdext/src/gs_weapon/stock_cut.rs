//! Separate the stock from the gun so it can fade as the eye approaches the sights.
use super::{cut::clip, rig_hooks::GSSimRigHooks};
use godot::classes::{
    ArrayMesh, Mesh, MeshInstance3D, Script,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;
mod cap;
type Model = Gd<Node3D>;
type Surface = Gd<MeshInstance3D>;
type Resource = Gd<Mesh>;
const PATH: &str = "res://addons/fc_weapons/view/aw_ads_stock.gd";
const NAME: &str = "ads_stock";
struct Plane {
    z: f32,
    clip: bool,
    grip: Vector2,
    tube: bool,
    drop: f32,
}
impl Plane {
    fn new(cut: &VarDictionary) -> Self {
        let grip = cut
            .get("grip")
            .map(|row| crate::any_dict::array(row.to()))
            .unwrap_or_default();
        Self {
            z: cut
                .get("z")
                .map_or(0.0, |v| crate::game_frame::float(&v) as f32),
            clip: cut.get("clip").is_some_and(|v| v.booleanize()),
            grip: Vector2::new(
                grip.get(0)
                    .map_or(f32::NEG_INFINITY, |v| crate::game_frame::float(&v) as f32),
                grip.get(1)
                    .map_or(f32::NEG_INFINITY, |v| crate::game_frame::float(&v) as f32),
            ),
            tube: cut.get("tube").is_some_and(|v| v.booleanize()),
            drop: cut
                .get("drop")
                .map_or(f32::NEG_INFINITY, |v| crate::game_frame::float(&v) as f32),
        }
    }
    fn behind(&self, centre: Vector3) -> bool {
        let held = centre.y < self.grip.x && centre.z < self.grip.y;
        centre.z > self.z && !held || centre.y < self.drop
    }
}
fn slice(plane: &Plane, points: [Vector3; 3], rim: &mut PackedVector2Array) -> Vec<Vec<Vector3>> {
    let mut ahead = Vec::new();
    let mut behind = Vec::new();
    let mut edge = Vec::new();
    let mut before = false;
    for k in 0..3 {
        let next = (k + 1) % 3;
        let a = points[k].z - plane.z;
        let b = points[next].z - plane.z;
        let w = clip::UNIT[k];
        before |= a < 0.0;
        if a == 0.0 {
            edge.push(Vector2::new(points[k].x, points[k].y));
        }
        if a <= 0.0 {
            ahead.push(w);
        }
        if a >= 0.0 {
            behind.push(w);
        }
        if a * b < 0.0 {
            let t = a / (a - b);
            let corner = w.lerp(clip::UNIT[next], t);
            ahead.push(corner);
            behind.push(corner);
            let p = points[k].lerp(points[next], t);
            edge.push(Vector2::new(p.x, p.y));
        }
    }
    if before && edge.len() == 2 {
        rim.push(edge[0]);
        rim.push(edge[1]);
    }
    vec![ahead, behind]
}
fn add(
    mesh: &mut Gd<ArrayMesh>,
    source: &Resource,
    surface: i32,
    arrays: &VarArray,
    index: PackedInt32Array,
) {
    let mut data = arrays.duplicate_shallow();
    let index = if index.is_empty() {
        PackedInt32Array::from(&[0, 0, 0][..])
    } else {
        index
    };
    data.set(ArrayType::INDEX.ord() as usize, &index.to_variant());
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &data);
    if let Some(mat) = source.surface_get_material(surface) {
        let material = mesh.get_surface_count() - 1;
        mesh.surface_set_material(material, &mat);
    }
}
fn deal(source: &Resource, plane: &Plane) -> VarArray {
    let mut front = ArrayMesh::new_gd();
    let mut back = ArrayMesh::new_gd();
    let mut rim = PackedVector2Array::new();
    let mut any = false;
    for i in 0..source.get_surface_count() {
        let mut arrays = source.surface_get_arrays(i);
        let vertices = arrays
            .at(ArrayType::VERTEX.ord() as usize)
            .to::<PackedVector3Array>();
        let index = arrays
            .at(ArrayType::INDEX.ord() as usize)
            .try_to::<PackedInt32Array>()
            .unwrap_or_default();
        let count = if index.is_empty() {
            vertices.len()
        } else {
            index.len()
        };
        let id = |k: usize| {
            if index.is_empty() {
                k
            } else {
                index[k] as usize
            }
        };
        let mut keep = PackedInt32Array::new();
        let mut cut = PackedInt32Array::new();
        let mut corners = Vec::new();
        for t in (0..count / 3).map(|t| t * 3) {
            let ids = [id(t), id(t + 1), id(t + 2)];
            if ids.iter().any(|&k| k >= vertices.len()) {
                continue;
            }
            let points = ids.map(|k| vertices[k]);
            if plane.clip {
                for part in slice(plane, points, &mut rim) {
                    for k in 1..part.len().saturating_sub(1) {
                        let weights = [part[0], part[k], part[k + 1]];
                        let centre = clip::at(points, (weights[0] + weights[1] + weights[2]) / 3.0);
                        let dest = if plane.behind(centre) {
                            &mut cut
                        } else {
                            &mut keep
                        };
                        for w in weights {
                            dest.push(corners.len() as i32);
                            corners.push((ids, w));
                        }
                    }
                }
            } else {
                let centre = (points[0] + points[1] + points[2]) / 3.0;
                let dest = if plane.behind(centre) {
                    &mut cut
                } else {
                    &mut keep
                };
                for id in ids {
                    dest.push(id as i32);
                }
            }
        }
        if plane.clip {
            arrays = clip::blend(&arrays, &corners);
        }
        any |= !cut.is_empty();
        add(&mut front, source, i, &arrays, keep);
        add(&mut back, source, i, &arrays, cut);
    }
    if any && !rim.is_empty() {
        cap::add(&mut front, &rim, plane.z, plane.grip.x, plane.tube);
    }
    varray![&front, &any.then_some(back).to_variant()]
}
fn part(
    root: &Gd<Node>,
    name: &GString,
    plane: &Plane,
    mut cache: VarDictionary,
) -> Option<Surface> {
    let mut src = root
        .find_child_ex(name)
        .owned(false)
        .done()?
        .try_cast::<MeshInstance3D>()
        .ok()?;
    let source = src.get_mesh()?;
    let key = GString::from(
        format!(
            "{}:{}:{}:{}:{}:{}",
            source.instance_id().to_i64(),
            plane.z,
            plane.clip,
            plane.grip,
            plane.tube,
            plane.drop
        )
        .as_str(),
    );
    let pair = if let Some(row) = cache.get(&key) {
        row.to::<VarArray>()
    } else {
        let pair = deal(&source, plane);
        cache.set(&key, &pair);
        pair
    };
    let stock = pair.at(1).try_to::<Resource>().ok()?;
    let mut part = MeshInstance3D::new_alloc();
    part.set_name(NAME);
    part.set_mesh(&stock);
    part.set_layer_mask(src.get_layer_mask());
    part.set_cast_shadows_setting(src.get_cast_shadows_setting());
    part.set_material_override(src.get_material_override().as_ref());
    for i in 0..source.get_surface_count().min(stock.get_surface_count()) {
        if let Some(mat) = src.get_surface_override_material(i) {
            part.set_surface_override_material(i, &mat);
        }
    }
    src.set_mesh(&pair.at(0).to::<Resource>());
    src.add_child(&part);
    Some(part)
}
fn under(root: &Gd<Node>, node: &Model) -> Transform3D {
    let mut result = node.get_transform();
    let mut parent = node.get_parent();
    while let Some(up) = parent {
        if up == *root {
            break;
        }
        parent = up.get_parent();
        if let Ok(part) = up.try_cast::<Node3D>() {
            result = part.get_transform() * result;
        }
    }
    result
}
pub(super) fn split(root: &Gd<Node>, cut: &VarDictionary) -> Option<Surface> {
    if cut.is_empty() {
        return None;
    }
    if let Some(existing) = root.find_child_ex(NAME).owned(false).done() {
        return existing.try_cast().ok();
    }
    let script = godot::tools::try_load::<Script>(PATH).ok()?;
    let cache = script.get("_cache").to::<VarDictionary>();
    let name = cut
        .get("node")
        .map_or_else(|| GString::from("body"), |v| v.stringify());
    let plane = Plane::new(cut);
    let mut stock = part(root, &name, &plane, cache.clone())?;
    let inv = under(root, &stock.clone().upcast()).affine_inverse();
    if let Some(others) = cut.get("also") {
        for name in crate::any_dict::array(others.to()).iter_shared() {
            let name = name.stringify();
            let Some(mut extra) = part(root, &name, &plane, cache.clone()) else {
                continue;
            };
            let Some(mut src) = extra
                .get_parent()
                .and_then(|n| n.try_cast::<MeshInstance3D>().ok())
            else {
                continue;
            };
            let xf = inv * under(root, &src.clone().upcast());
            src.remove_child(&extra);
            extra.set_name(&format!("{NAME}_{name}"));
            stock.add_child(&extra);
            extra.set_transform(xf);
            extra.set_visible(src.is_visible());
            let source = src.clone();
            let sync = Callable::from_fn("stock_visibility", move |_| {
                if extra.is_instance_valid() {
                    extra.set_visible(source.is_visible());
                }
            });
            src.connect("visibility_changed", &sync);
        }
    }
    if let Some(mut socket) = root
        .find_child_ex("socket_stock")
        .owned(false)
        .done()
        .and_then(|node| node.try_cast::<Node3D>().ok())
        && let Some(mut parent) = socket.get_parent()
    {
        let xf = inv * under(root, &socket);
        parent.remove_child(&socket);
        stock.add_child(&socket);
        socket.set_transform(xf);
    }
    Some(stock)
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn split_stock(root: Option<Gd<Node>>, cut: VarDictionary) -> Option<Surface> {
        split(&root?, &cut)
    }
    #[func]
    fn stock_mesh(
        source: Resource,
        z: f64,
        clip: bool,
        grip: Vector2,
        tube: bool,
        drop: f64,
    ) -> VarArray {
        deal(
            &source,
            &Plane {
                z: z as f32,
                clip,
                grip,
                tube,
                drop: drop as f32,
            },
        )
    }
    #[func]
    fn stock_end(mut mesh: Gd<ArrayMesh>, rim: PackedVector2Array, z: f64, least_y: f64) {
        cap::add(&mut mesh, &rim, z as f32, least_y as f32, false)
    }
    #[func]
    fn stock_outlines(rim: PackedVector2Array, least_y: f64) -> Array<PackedVector2Array> {
        cap::outlines(&rim, least_y as f32)
    }
    #[func]
    fn stock_room(outline: PackedVector2Array) -> Vector2 {
        cap::room(&outline)
    }
}
