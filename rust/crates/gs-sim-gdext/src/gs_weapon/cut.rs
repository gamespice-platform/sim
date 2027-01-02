//! Cut a sight aperture and retain the removed surfaces for the hip view.
use super::{aw_dress, rig_hooks::GSSimRigHooks};
use godot::classes::{
    ArrayMesh, Mesh, MeshInstance3D, Script,
    mesh::{ArrayFormat, ArrayType, PrimitiveType},
};
use godot::prelude::*;
type Model = Gd<Node3D>;
type Surface = Gd<MeshInstance3D>;
type Resource = Gd<Mesh>;
const AW: &str = "res://addons/fc_weapons/view/aw_sight_cut.gd";
const ZEE: &str = "res://addons/zee_weapons/view/zee_sight_cut.gd";
const SOURCE: &str = "aw_cut_source";
const PLUG: &str = "sight_plug";
pub(super) mod clip;
fn script(zee: bool) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(if zee { ZEE } else { AW }).ok()
}
pub(super) fn cone(
    aim: Transform3D,
    degrees: f64,
    front: Option<Vector3>,
    zee: bool,
) -> VarDictionary {
    if degrees <= 0.0 {
        return VarDictionary::new();
    }
    let inverse = aim.affine_inverse();
    let eye = inverse.origin;
    let axis = (inverse.basis * Vector3::FORWARD).normalized_or_zero();
    let stop = front.map_or(f64::INFINITY, |point| {
        f64::from((point - eye).dot(axis)) * 0.97
    });
    let mut cut = vdict! {"eye"=>eye,"axis"=>axis,"tan"=>degrees.to_radians().tan(),"stop"=>stop};
    if !zee {
        cut.set("start", 0.0f64);
    }
    cut
}
struct Cone {
    eye: Vector3,
    axis: Vector3,
    planes: Vec<(Vector3, f32)>,
}
impl Cone {
    fn new(cut: &VarDictionary) -> Self {
        let eye = cut.at("eye").to::<Vector3>();
        let axis = cut.at("axis").to::<Vector3>();
        let up = if axis.y.abs() < 0.9 {
            Vector3::UP
        } else {
            Vector3::RIGHT
        };
        let u = axis.cross(up).normalized_or_zero();
        let v = axis.cross(u);
        let t = cut.at("tan").to::<f64>() as f32 / (std::f32::consts::PI / 16.).cos();
        let mut planes = Vec::with_capacity(18);
        for i in 0..16 {
            let angle = std::f32::consts::TAU * i as f32 / 16.;
            let n = u * angle.cos() + v * angle.sin() - axis * t;
            planes.push((n, n.dot(eye)));
        }
        let start = cut.get("start").map_or(0.0f64, |v| v.to()) as f32;
        planes.push((-axis, -axis.dot(eye) - start));
        let stop = cut.at("stop").to::<f64>() as f32;
        if stop.is_finite() {
            planes.push((axis, axis.dot(eye) + stop));
        }
        Self { eye, axis, planes }
    }
    fn depth(&self, p: Vector3) -> f32 {
        (p - self.eye).dot(self.axis)
    }
    fn outside(&self, p: Vector3) -> u32 {
        let mut bits = 0;
        for (i, (n, d)) in self.planes.iter().enumerate() {
            if n.dot(p) > *d {
                bits |= 1 << i;
            }
        }
        bits
    }
}
fn meshes(root: &Gd<Node>, cut: bool, zee: bool) -> Vec<Surface> {
    let mut pending = vec![root.clone()];
    let mut out = Vec::new();
    while let Some(node) = pending.pop() {
        pending.extend(node.get_children().iter_shared());
        let Ok(mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        if cut {
            if !(resource.is_class("ArrayMesh") || resource.is_class("PrimitiveMesh")) {
                continue;
            }
            if !zee {
                let name = mesh.get_name().to_string();
                if name == PLUG || name.ends_with("_glass") || name.starts_with("reticle") {
                    continue;
                }
            }
        }
        out.push(mesh);
    }
    out
}
fn original(mesh: &Resource) -> Resource {
    if mesh.has_meta(SOURCE)
        && let Ok(source) = mesh.get_meta(SOURCE).try_to()
    {
        return source;
    }
    mesh.clone()
}
fn wear(mesh: &mut Surface, source: &Resource) {
    if mesh.get_mesh().as_ref() == Some(source) {
        return;
    }
    let overrides = (0..mesh.get_surface_override_material_count())
        .map(|i| mesh.get_surface_override_material(i))
        .collect::<Vec<_>>();
    mesh.set_mesh(source);
    for (i, material) in overrides
        .into_iter()
        .take(source.get_surface_count() as usize)
        .enumerate()
    {
        mesh.set_surface_override_material(i as i32, material.as_ref());
    }
}
fn plug(mesh: &mut Surface, source: Option<Resource>) {
    let prior = mesh.try_get_node_as::<MeshInstance3D>(PLUG);
    let Some(source) = source else {
        if let Some(mut prior) = prior {
            mesh.remove_child(&prior);
            prior.queue_free();
        }
        return;
    };
    let mut plug = prior.unwrap_or_else(|| {
        let mut plug = MeshInstance3D::new_alloc();
        plug.set_name(PLUG);
        mesh.add_child(&plug);
        plug
    });
    plug.set_mesh(&source);
    plug.set_layer_mask(mesh.get_layer_mask());
    plug.set_cast_shadows_setting(mesh.get_cast_shadows_setting());
    plug.set_material_override(mesh.get_material_override().as_ref());
    plug.set("material_overlay", &mesh.get("material_overlay"));
    for i in 0..mesh
        .get_surface_override_material_count()
        .min(source.get_surface_count())
    {
        plug.set_surface_override_material(i, mesh.get_surface_override_material(i).as_ref());
    }
}
pub(super) fn roots(weapon: Option<Model>, dressed: &VarDictionary, zee: bool) -> VarArray {
    let mut roots = VarArray::new();
    if !zee && dressed.get("scoped").is_some_and(|v| v.booleanize()) {
        if let Some(weapon) = weapon {
            for mut mesh in meshes(&weapon.clone().upcast(), false, false) {
                if let Some(resource) = mesh.get_mesh() {
                    wear(&mut mesh, &original(&resource));
                }
            }
        }
        return roots;
    }
    roots.push(&weapon.to_variant());
    if let Some(parts) = dressed.get("parts") {
        for part in crate::any_dict::array(parts.to()).iter_shared() {
            roots.push(&part);
        }
    }
    roots
}
pub(super) fn plugs(roots: &VarArray) -> Array<Surface> {
    let mut out = Array::new();
    for root in roots.iter_shared() {
        let Ok(root) = root.try_to::<Gd<Node>>() else {
            continue;
        };
        for child in root
            .find_children_ex(PLUG)
            .type_("MeshInstance3D")
            .owned(false)
            .done()
            .iter_shared()
        {
            if let Ok(mesh) = child.try_cast::<MeshInstance3D>() {
                out.push(&mesh);
            }
        }
    }
    out
}
pub(super) fn front(
    mut cut: VarDictionary,
    node: &Gd<Node>,
    holder: &Model,
    from: f64,
) -> VarDictionary {
    if cut.is_empty() || cut.at("stop").to::<f64>().is_finite() {
        return cut;
    }
    let cone = Cone::new(&cut);
    let mut parts = Vec::new();
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    for model in meshes(node, false, false) {
        let Some(mesh) = model.get_mesh() else {
            continue;
        };
        let mesh = original(&mesh);
        let xf = aw_dress::relative(&model.clone().upcast(), holder);
        if xf.basis.determinant().abs() <= 1e-12 {
            continue;
        }
        let corners = mesh.get_faces();
        for &point in corners.as_slice() {
            let depth = cone.depth(xf * point);
            low = low.min(depth);
            high = high.max(depth);
        }
        if !corners.is_empty() {
            parts.push((mesh, xf, corners));
        }
    }
    if parts.is_empty() {
        return cut;
    }
    let start = (low + (high - low) * from as f32).max(0.);
    let a = cone.eye + cone.axis * start;
    let b = cone.eye + cone.axis * (high + 1.);
    let mut nearest = f32::INFINITY;
    for (mesh, xf, corners) in parts {
        let inv = xf.affine_inverse();
        if let Some(tree) = mesh.generate_triangle_mesh() {
            let hit = tree.intersect_segment(inv * a, inv * b);
            if let Some(position) = hit.get("position") {
                nearest = nearest.min(cone.depth(xf * position.to::<Vector3>()));
            }
        }
        for &p in corners.as_slice() {
            let point = xf * p;
            let depth = cone.depth(point);
            if depth >= start && depth < nearest && cone.outside(point) == 0 {
                nearest = depth;
            }
        }
    }
    if nearest.is_finite() {
        cut = cut.duplicate_shallow();
        cut.set("stop", nearest * 0.97);
    }
    cut
}
fn remade(script: &Gd<Script>, key: &GString, source: &Resource) -> Option<VarDictionary> {
    let mut cache = script.get("geometry").to::<VarDictionary>();
    let row = cache.remove(key)?.to::<VarArray>();
    cache.set(key, &row);
    let removed = row.at(1).to::<i64>();
    if removed == 0 {
        return Some(
            vdict! {"mesh"=>source,"plug"=>&Variant::nil(),"removed"=>0i64,"near"=>0.0f64,"far"=>0.0f64},
        );
    }
    let mut mesh = ArrayMesh::new_gd();
    let mut plug = ArrayMesh::new_gd();
    for (i, surface) in row.at(0).to::<VarArray>().iter_shared().enumerate() {
        let surface = surface.to::<VarArray>();
        let primitive = PrimitiveType::from_ord(surface.at(0).to::<i64>() as i32);
        mesh.add_surface_from_arrays_ex(primitive, &surface.at(1).to::<VarArray>())
            .flags(ArrayFormat::from_ord(surface.at(2).to::<i64>() as u64))
            .done();
        plug.add_surface_from_arrays(PrimitiveType::TRIANGLES, &surface.at(3).to::<VarArray>());
        if let Some(material) = source.surface_get_material(i as i32) {
            mesh.surface_set_material(i as i32, &material);
            plug.surface_set_material(i as i32, &material);
        }
    }
    mesh.set_meta(SOURCE, &source.to_variant());
    Some(
        vdict! {"mesh"=>&mesh,"plug"=>&plug,"removed"=>removed,"near"=>&row.at(2),"far"=>&row.at(3)},
    )
}
fn remember(mut cache: VarDictionary, key: &GString, value: Variant, limit: i64) {
    cache.remove(key);
    cache.set(key, &value);
    while limit > 0 && cache.len() > limit as usize {
        cache.remove(&cache.keys_array().at(0));
    }
}
fn register(script: &Gd<Script>, key: &GString, source: &Resource, row: &VarDictionary) {
    if source.get_path().is_empty() {
        return;
    }
    let mut surfaces = VarArray::new();
    if row.at("removed").to::<i64>() > 0 {
        let mesh = row.at("mesh").to::<Gd<ArrayMesh>>();
        let plug = row.at("plug").to::<Gd<ArrayMesh>>();
        for i in 0..mesh.get_surface_count() {
            let entry = varray![
                mesh.surface_get_primitive_type(i).ord(),
                &mesh.surface_get_arrays(i),
                mesh.surface_get_format(i).ord() as i64,
                &plug.surface_get_arrays(i)
            ];
            surfaces.push(&entry.to_variant());
        }
    }
    let value = varray![
        &surfaces,
        &row.at("removed"),
        &row.at("near"),
        &row.at("far")
    ];
    remember(
        script.get("geometry").to(),
        key,
        value.to_variant(),
        script.get("geometry_limit").to(),
    );
}
pub(super) fn apply(
    roots: &VarArray,
    holder: &Model,
    cut: &VarDictionary,
    zee: bool,
) -> VarDictionary {
    let mut out = vdict! {"removed"=>0i64,"near"=>0.0f64,"far"=>0.0f64};
    let Some(script) = script(zee) else {
        return out;
    };
    let cache = script
        .get(if zee { "_cache" } else { "cache" })
        .to::<VarDictionary>();
    let cone = (!cut.is_empty()).then(|| Cone::new(cut));
    if zee && cone.is_none() {
        out.set("near", f64::INFINITY);
        return out;
    }
    let mut count = 0i64;
    let mut near = f64::INFINITY;
    let mut far = 0.0f64;
    for root in roots.iter_shared() {
        let Ok(root) = root.try_to::<Gd<Node>>() else {
            continue;
        };
        for mut mesh in meshes(&root, true, zee) {
            let Some(resource) = mesh.get_mesh() else {
                continue;
            };
            let source = if zee { resource } else { original(&resource) };
            let Some(cone) = cone.as_ref() else {
                if !zee {
                    wear(&mut mesh, &source);
                    plug(&mut mesh, None);
                }
                continue;
            };
            let xf = aw_dress::relative(&mesh.clone().upcast(), holder);
            if xf.basis.determinant().abs() <= 1e-12 {
                continue;
            }
            let suffix = format!(
                "|{xf}|{}|{}|{}|{}",
                cut.at("eye").stringify(),
                cut.at("axis").stringify(),
                cut.at("tan").stringify(),
                cut.at("stop").stringify()
            );
            let suffix = if zee {
                suffix
            } else {
                format!("{suffix}|{}", cut.get("start").map_or(0.0f64, |v| v.to()))
            };
            let id = source.instance_id().to_i64();
            let key = GString::from(format!("{id}{suffix}").as_str());
            let row = if let Some(row) = cache.get(&key) {
                row.to::<VarDictionary>()
            } else {
                let geometry = GString::from(format!("{}{suffix}", source.get_path()).as_str());
                if !zee
                    && !source.get_path().is_empty()
                    && let Some(row) = remade(&script, &geometry, &source)
                {
                    row
                } else {
                    let row = clip::cut(&source, xf, cone, zee);
                    if !zee {
                        register(&script, &geometry, &source, &row);
                    }
                    row
                }
            };
            remember(
                cache.clone(),
                &key,
                row.to_variant(),
                if zee {
                    0
                } else {
                    script.get("cache_limit").to()
                },
            );
            wear(&mut mesh, &row.at("mesh").to());
            if !zee {
                plug(&mut mesh, row.at("plug").try_to().ok());
            }
            let removed = row.at("removed").to::<i64>();
            if removed <= 0 {
                continue;
            }
            count += removed;
            near = near.min(row.at("near").to());
            far = far.max(row.at("far").to());
        }
    }
    out.set("removed", count);
    out.set("near", if count > 0 { near } else { 0. });
    out.set("far", far);
    out
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn sight_cone(aim: Transform3D, degrees: f64, front: Variant, zee: bool) -> VarDictionary {
        cone(aim, degrees, front.try_to().ok(), zee)
    }
    #[func]
    fn sight_roots(weapon: Option<Model>, dressed: VarDictionary) -> VarArray {
        roots(weapon, &dressed, false)
    }
    #[func]
    fn sight_plugs(roots: VarArray) -> Array<Surface> {
        plugs(&roots)
    }
    #[func]
    fn sight_front(cut: VarDictionary, node: Gd<Node>, space: Model, from: f64) -> VarDictionary {
        front(cut, &node, &space, from)
    }
    #[func]
    fn sight_apply(roots: VarArray, space: Model, cut: VarDictionary, zee: bool) -> VarDictionary {
        apply(&roots, &space, &cut, zee)
    }
}
