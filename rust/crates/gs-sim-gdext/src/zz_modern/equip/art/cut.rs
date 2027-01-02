//! Detach a magazine without destroying the original model if the cut is
//! empty or implausible. Weld the seam vertices before finding components.
use super::{View, field, first_mesh, magazine, models, row, sockets, source};
use godot::classes::{
    ArrayMesh, Material, Mesh, MeshInstance3D, SurfaceTool,
    mesh::{ArrayFormat, ArrayType, PrimitiveType},
};
use godot::prelude::*;
use std::collections::HashMap;

mod pistol;
type Clip = Gd<MeshInstance3D>;
type Shape = Gd<ArrayMesh>;

fn local(model: &View, part: &Clip) -> Transform3D {
    let mut node = Some(part.clone().upcast::<Node>());
    let mut xf = Transform3D::IDENTITY;
    while let Some(current) = node {
        if let Ok(part) = current.clone().try_cast::<Node3D>() {
            xf = part.get_transform() * xf;
        }
        if current.instance_id() == model.instance_id() {
            break;
        }
        node = current.get_parent();
    }
    xf
}

fn root(p: &mut [usize], mut index: usize) -> usize {
    while p[index] != index {
        p[index] = p[p[index]];
        index = p[index];
    }
    index
}

fn merge(p: &mut [usize], a: usize, b: usize) {
    let a = root(p, a);
    let b = root(p, b);
    p[a.max(b)] = a.min(b);
}

fn extend(bounds: &mut Option<Aabb>, point: Vector3) {
    *bounds = Some(bounds.map_or(Aabb::new(point, Vector3::ZERO), |box_| box_.expand(point)));
}

struct Surface {
    arrays: VarArray,
    material: Option<Gd<Material>>,
    format: u64,
    points: Vec<Vector3>,
    triangles: Vec<[usize; 3]>,
    picks: Vec<bool>,
}

impl Surface {
    fn read(mesh: &Gd<ArrayMesh>, index: i32, xf: Transform3D) -> Option<Self> {
        let arrays = mesh.surface_get_arrays(index);
        let vertices = arrays
            .get(ArrayType::VERTEX.ord() as usize)?
            .try_to::<PackedVector3Array>()
            .ok()?;
        let indices = arrays
            .get(ArrayType::INDEX.ord() as usize)?
            .try_to::<PackedInt32Array>()
            .ok()?;
        let triangles: Vec<_> = indices
            .as_slice()
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
            .collect();
        if triangles.iter().flatten().any(|i| *i >= vertices.len()) {
            return None;
        }
        let points = vertices
            .as_slice()
            .iter()
            .map(|point| xf * *point)
            .collect();
        let picks = vec![false; triangles.len()];
        Some(Self {
            arrays,
            material: mesh.surface_get_material(index),
            format: mesh.surface_get_format(index).ord(),
            points,
            triangles,
            picks,
        })
    }

    fn boxes(&self) -> Vec<Aabb> {
        let points = self
            .arrays
            .at(ArrayType::VERTEX.ord() as usize)
            .to::<PackedVector3Array>();
        let mut roots: Vec<usize> = (0..points.len()).collect();
        let mut welded = HashMap::new();
        for (i, p) in points.as_slice().iter().enumerate() {
            let key = [p.x, p.y, p.z].map(|v| (v * 20000.).round() as i32);
            if let Some(&j) = welded.get(&key) {
                merge(&mut roots, i, j);
            } else {
                welded.insert(key, i);
            }
        }
        for &[a, b, c] in &self.triangles {
            merge(&mut roots, a, b);
            merge(&mut roots, a, c);
        }
        let mut bounds = vec![None; points.len()];
        for (i, point) in self.points.iter().enumerate() {
            let key = root(&mut roots, i);
            extend(&mut bounds[key], *point);
        }
        self.triangles
            .iter()
            .map(|t| bounds[roots[t[0]]].unwrap_or_default())
            .collect()
    }

    fn choose(&mut self, foot: Vector3, size: Vector3, box_: Option<Aabb>) {
        let limit = size * Vector3::new(2.5, 2.5, 3.);
        let mut tall = false;
        let boxes = self.boxes();
        for (pick, part) in self.picks.iter_mut().zip(boxes) {
            if let Some(region) = box_ {
                *pick = region.encloses(part);
            } else if within(part.size, limit) && inside(part.center(), foot, size) {
                *pick = true;
                tall |= part.size.y >= size.y * 0.4;
            }
        }
        if box_.is_none() && !tall {
            self.picks.fill(false);
        }
    }

    fn triangles(&mut self, foot: Vector3, size: Vector3) {
        for (pick, &[a, b, c]) in self.picks.iter_mut().zip(&self.triangles) {
            let centre = (self.points[a] + self.points[b] + self.points[c]) / 3.;
            *pick = inside(centre, foot, size);
        }
    }

    fn separate(&self, body: &mut Shape, mag: &mut Shape) -> Option<()> {
        let mut kept = PackedInt32Array::new();
        let mut taken = PackedInt32Array::new();
        for (triangle, &pick) in self.triangles.iter().zip(&self.picks) {
            let indices = if pick { &mut taken } else { &mut kept };
            for index in triangle {
                indices.push(*index as i32);
            }
        }
        // Four custom channels, three bits a channel, plus 8-bone weights.
        let flags = self.format & ((0xfffu64 << ArrayFormat::CUSTOM0_SHIFT.ord()) | (1 << 27));
        for (mesh, indices) in [(body, kept), (mag, taken)] {
            if indices.is_empty() {
                continue;
            }
            let mut arrays = self.arrays.duplicate_shallow();
            arrays.set(ArrayType::INDEX.ord() as usize, &indices.to_variant());
            let first = mesh.get_surface_count();
            mesh.add_surface_from_arrays_ex(PrimitiveType::TRIANGLES, &arrays)
                .flags(ArrayFormat::from_ord(flags))
                .done();
            if first == mesh.get_surface_count() {
                return None;
            }
            mesh.surface_set_material(first, self.material.as_ref());
        }
        Some(())
    }
}

fn within(size: Vector3, limit: Vector3) -> bool {
    size.x <= limit.x && size.y <= limit.y && size.z <= limit.z
}

fn inside(point: Vector3, foot: Vector3, size: Vector3) -> bool {
    let rel = point - foot;
    rel.y < size.y * 0.9 && rel.z.abs() < size.z * 1.2 && rel.x.abs() < size.x * 1.5
}

fn choose(
    surfaces: &mut [Surface],
    spec: &VarDictionary,
    foot: Vector3,
    size: Vector3,
) -> Option<()> {
    let box_ = spec.get("box").and_then(|v| v.try_to::<Aabb>().ok());
    for surface in surfaces.iter_mut() {
        surface.choose(foot, size, box_);
    }
    if !surfaces.iter().any(|s| s.picks.contains(&true)) {
        if box_.is_some() {
            return None;
        }
        for surface in surfaces.iter_mut() {
            surface.triangles(foot, size);
        }
    }
    let mut bounds = None;
    for surface in surfaces {
        for (triangle, pick) in surface.triangles.iter().zip(&surface.picks) {
            if *pick {
                for index in triangle {
                    extend(&mut bounds, surface.points[*index]);
                }
            }
        }
    }
    within(bounds?.size, size * Vector3::new(3., 2.5, 4.)).then_some(())
}

pub(in crate::zz_modern) fn split(model: &View, id: &StringName) -> Option<Clip> {
    let mut source = source()?;
    let size = magazine(&mut source, id).get("size")?.to::<Vector3>();
    let mut instance = first_mesh(model)?;
    let mesh = instance.get_mesh()?.try_cast::<ArrayMesh>().ok()?;
    let xf = local(model, &instance);
    let mut surfaces = (0..mesh.get_surface_count())
        .map(|index| Surface::read(&mesh, index, xf))
        .collect::<Option<Vec<_>>>()?;
    let spec = field(&row(&source, id), "magazine");
    let special = !spec.is_empty() && !spec.contains_key("box");
    if special {
        pistol::choose(&mut surfaces, &spec);
    } else {
        let foot = sockets(&mut source, id).get("magazine")?.to::<Vector3>();
        choose(&mut surfaces, &spec, foot, size)?;
    }
    let mut body = ArrayMesh::new_gd();
    let mut clip = ArrayMesh::new_gd();
    for surface in surfaces {
        surface.separate(&mut body, &mut clip)?;
    }
    if special && !spec.contains_key("surface") {
        pistol::build(&mut clip, xf.affine_inverse(), &spec)?;
    }
    if body.get_surface_count() == 0 || clip.get_surface_count() == 0 {
        return None;
    }
    let mut parent = instance.get_parent()?;
    instance.set_mesh(&body);
    let mut node = MeshInstance3D::new_alloc();
    node.set_name("Magazine");
    node.set_mesh(&clip);
    node.set_transform(instance.get_transform());
    parent.add_child(&node);
    Some(node)
}

fn centred(mesh: &Gd<Mesh>, xf: Transform3D) -> Option<Shape> {
    let mut surfaces = Vec::new();
    let mut bounds = None;
    for index in 0..mesh.get_surface_count() {
        let mut source = mesh.surface_get_arrays(index);
        for channel in [
            ArrayType::CUSTOM0,
            ArrayType::CUSTOM1,
            ArrayType::CUSTOM2,
            ArrayType::CUSTOM3,
        ] {
            source.set(channel.ord() as usize, &Variant::nil());
        }
        let mut tool = SurfaceTool::new_gd();
        tool.call("create_from_arrays", vslice![source]);
        tool.call("deindex", &[]);
        tool.call("index", &[]);
        let mut arrays = tool.call("commit_to_arrays", &[]).to::<VarArray>();
        let mut vertices = arrays
            .at(ArrayType::VERTEX.ord() as usize)
            .to::<PackedVector3Array>();
        if vertices.is_empty() {
            continue;
        }
        for point in vertices.as_mut_slice() {
            *point = xf * *point;
            extend(&mut bounds, *point);
        }
        let normals = ArrayType::NORMAL.ord() as usize;
        if let Ok(mut points) = arrays.at(normals).try_to::<PackedVector3Array>() {
            let turn = xf.basis.inverse().transposed();
            for normal in points.as_mut_slice() {
                *normal = (turn * *normal).normalized_or_zero();
            }
            arrays.set(normals, &points.to_variant());
        }
        let tangents = ArrayType::TANGENT.ord() as usize;
        if let Ok(mut values) = arrays.at(tangents).try_to::<PackedFloat32Array>() {
            for row in values.as_mut_slice().as_chunks_mut::<4>().0 {
                let vector = Vector3::new(row[0], row[1], row[2]);
                let turn = (xf.basis * vector).normalized_or_zero();
                row[..3].copy_from_slice(&[turn.x, turn.y, turn.z]);
            }
            arrays.set(tangents, &values.to_variant());
        }
        surfaces.push((arrays, vertices, mesh.surface_get_material(index)));
    }
    let centre = bounds?.center();
    let mut out = ArrayMesh::new_gd();
    for (mut arrays, mut points, material) in surfaces {
        for vertex in points.as_mut_slice() {
            *vertex -= centre;
        }
        arrays.set(ArrayType::VERTEX.ord() as usize, &points.to_variant());
        let index = out.get_surface_count();
        out.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
        if out.get_surface_count() == index {
            return None;
        }
        out.surface_set_material(index, material.as_ref());
    }
    Some(out)
}

pub(in crate::zz_modern) fn loose(id: &StringName) -> Option<Gd<Mesh>> {
    let class = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/zz_modern_weapons/zz_magazine_cut.gd",
    )
    .ok()?;
    let mut cache = class.get("_loose_mags").to::<VarDictionary>();
    if let Some(mesh) = cache.get(id) {
        return mesh.try_to().ok();
    }
    let model = models::instantiate(&source()?, id)?;
    let mesh = split(&model, id)
        .and_then(|node| centred(&node.get_mesh()?, local(&model, &node)))
        .map(Gd::upcast::<Mesh>);
    model.free();
    cache.set(id, &mesh.to_variant());
    mesh
}
