//! Draw static map props as material chunks or repeated meshes with their own LODs.
//! Keep the source traversal order, because it also decides the first material,
//! instance settings and the order in which a visibility pass sees the chunks.

use std::collections::HashMap;
use std::hash::Hash;

use godot::builtin::AnyArray;
use godot::classes::mesh::{ArrayCustomFormat, ArrayFormat, ArrayType, PrimitiveType};
use godot::classes::multi_mesh::TransformFormat;
use godot::classes::{
    AnimationPlayer, ArrayMesh, GeometryInstance3D, Material, Mesh, MeshInstance3D, MultiMesh,
    MultiMeshInstance3D, PrimitiveMesh,
};
use godot::obj::{EngineBitfield, EngineEnum, InstanceId};
use godot::prelude::*;

const VERTEX: usize = 0;
const NORMAL: usize = 1;
const TANGENT: usize = 2;
const COLOR: usize = 3;
const UV: usize = 4;
const UV2: usize = 5;
const POSITION: usize = 6;
const OBJECT_NORMAL: usize = 7;
const INDEX: usize = 12;
const ATTRIBUTES: u64 = (1 << 6) - 1;
const UNSUPPORTED: u64 = (1 << 6) | (1 << 7) | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 11);
const SURFACE_LIMIT: usize = 256;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapPropBatch {}

struct Part {
    mi: Gd<MeshInstance3D>,
    xf: Transform3D,
    root: Option<InstanceId>,
    baked: Option<VarDictionary>,
}

impl Part {
    fn from_row(row: Variant) -> Option<Self> {
        let row = row.try_to::<VarDictionary>().ok()?;
        Some(Self {
            root: None,
            mi: row.get("mi")?.try_to().ok()?,
            xf: row.get("xf")?.try_to().ok()?,
            baked: row.get("baked").and_then(|b| b.try_to().ok()),
        })
    }

    fn bounds(&self) -> Aabb {
        self.xf * self.mi.get_aabb()
    }

    fn relative(&self, centre: Vector3) -> Transform3D {
        Transform3D::new(Basis::IDENTITY, -centre) * self.xf
    }
}

fn parts(rows: AnyArray) -> Vec<Part> {
    rows.iter_shared().filter_map(Part::from_row).collect()
}

fn plain(node: &Gd<Node>) -> bool {
    if node.has_meta("gs_map_proxy") || node.get_script().is_some() || !node.get_groups().is_empty()
    {
        return false;
    }
    match node.get_class().to_string().as_str() {
        "MeshInstance3D" => {
            let Ok(mi) = node.clone().try_cast::<MeshInstance3D>() else {
                return false;
            };
            if mi.get_skin().is_some()
                || mi.get_mesh().is_none()
                || mi.get_visibility_range_begin() > 0.0
                || mi.get_visibility_parent() != NodePath::default()
            {
                return false;
            }
        }
        "AnimationPlayer" => {
            let Ok(player) = node.clone().try_cast::<AnimationPlayer>() else {
                return false;
            };
            return player.get_autoplay() == StringName::default()
                && !player.is_playing()
                && player.get_current_animation() == StringName::default();
        }
        "Node3D" => {}
        _ => return false,
    }
    node.get_children().iter_shared().all(|child| plain(&child))
}

fn collect(node: Gd<Node3D>, xf: Transform3D, out: &mut Vec<Part>) {
    if !node.is_visible() {
        return;
    }
    if let Ok(mi) = node.clone().try_cast::<MeshInstance3D>() {
        out.push(Part {
            mi,
            xf,
            root: None,
            baked: None,
        });
    }
    for child in node.get_children().iter_shared() {
        if let Ok(child) = child.try_cast::<Node3D>() {
            let local = xf * child.get_transform();
            collect(child, local, out);
        }
    }
}

fn triangles(mesh: &Gd<Mesh>) -> i64 {
    if let Ok(primitive) = mesh.clone().try_cast::<PrimitiveMesh>() {
        return primitive
            .get_mesh_arrays()
            .get(INDEX)
            .and_then(|v| v.try_to::<PackedInt32Array>().ok())
            .map_or(-1, |idx| (idx.len() / 3) as i64);
    }
    let Ok(array) = mesh.clone().try_cast::<ArrayMesh>() else {
        return -1;
    };
    if array.get_blend_shape_count() != 0 {
        return -1;
    }
    let mut total = 0;
    for s in 0..array.get_surface_count() {
        if array.surface_get_primitive_type(s) != PrimitiveType::TRIANGLES
            || array.surface_get_format(s).ord() & UNSUPPORTED != 0
        {
            return -1;
        }
        let count = array.surface_get_array_index_len(s);
        let n = if count > 0 {
            count
        } else {
            array.surface_get_array_len(s)
        };
        total += i64::from(n / 3);
    }
    total
}

fn arrays(mesh: &Gd<Mesh>, surface: i32) -> VarArray {
    if let Ok(primitive) = mesh.clone().try_cast::<PrimitiveMesh>() {
        return primitive.get_mesh_arrays();
    }
    mesh.surface_get_arrays(surface)
}

fn format(mesh: &Gd<Mesh>, surface: i32, arrays: &VarArray) -> u64 {
    if let Ok(array) = mesh.clone().try_cast::<ArrayMesh>() {
        return array.surface_get_format(surface).ord() & ATTRIBUTES;
    }
    let mut flags = 1;
    for slot in NORMAL..=UV2 {
        if arrays.get(slot).is_some_and(|v| !v.is_nil()) {
            flags |= 1 << slot;
        }
    }
    flags
}

fn material(mi: &Gd<MeshInstance3D>, surface: i32) -> Option<Gd<Material>> {
    mi.get_material_override()
        .or_else(|| mi.get_surface_override_material(surface))
        .or_else(|| mi.get_mesh()?.surface_get_material(surface))
}

fn fade_bucket(end: f64) -> i64 {
    if end <= 0.0 {
        0
    } else {
        1 + (end.log2() * 4.0).round() as i64
    }
}

fn fade(node: &mut GeometryInstance3D, parts: &[Part], centre: Vector3) {
    let mut reach = 0.0_f32;
    let mut margin = 0.0_f32;
    for part in parts {
        let end = part.mi.get_visibility_range_end();
        if end <= 0.0 {
            return;
        }
        let distance = part.bounds().center().distance_to(centre);
        reach = reach.max(end + distance);
        margin = margin.max(part.mi.get_visibility_range_end_margin());
    }
    node.set_visibility_range_end(reach);
    node.set_visibility_range_end_margin(margin);
}

fn style(node: &mut GeometryInstance3D, parts: &[Part], centre: Vector3) {
    let first = &parts[0].mi;
    node.set_position(centre);
    node.set_material_overlay(first.get_material_overlay().as_ref());
    node.set_cast_shadows_setting(first.get_cast_shadows_setting());
    node.set_layer_mask(first.get_layer_mask());
    node.set_gi_mode(first.get_gi_mode());
    node.set_transparency(first.get_transparency());
    node.set_visibility_range_fade_mode(first.get_visibility_range_fade_mode());
    fade(node, parts, centre);
}

fn centre(parts: &[Part]) -> Option<Vector3> {
    parts
        .iter()
        .map(Part::bounds)
        .reduce(Aabb::merge)
        .map(Aabb::center)
}

fn instances(parts: &[Part]) -> Option<Gd<MultiMeshInstance3D>> {
    let centre = centre(parts)?;
    let first = &parts[0].mi;
    let mut multi = MultiMesh::new_gd();
    multi.set_transform_format(TransformFormat::TRANSFORM_3D);
    multi.set_mesh(&first.get_mesh()?);
    multi.set_instance_count(parts.len() as i32);
    for (index, part) in parts.iter().enumerate() {
        multi.set_instance_transform(index as i32, part.relative(centre));
    }
    let mut node = MultiMeshInstance3D::new_alloc();
    node.set_name("Instances");
    node.set_multimesh(&multi);
    node.set_material_override(first.get_material_override().as_ref());
    node.set_lod_bias(first.get_lod_bias());
    style(node.upcast_mut(), parts, centre);
    Some(node)
}

fn flip(indices: &mut [i32]) {
    for tri in indices.as_chunks_mut::<3>().0 {
        tri.swap(1, 2);
    }
}

/// One material/format group. Keep the object's original positions and normals in the
/// custom channels of a static merge, while moving its ordinary vertex data.
#[derive(Default)]
struct Surface {
    vertices: PackedVector3Array,
    normals: PackedVector3Array,
    tangents: PackedFloat32Array,
    colors: PackedColorArray,
    uv: PackedVector2Array,
    uv2: PackedVector2Array,
    position: PackedFloat32Array,
    object_normal: PackedFloat32Array,
    indices: PackedInt32Array,
}

impl Surface {
    fn append(&mut self, arrays: &VarArray, xf: Transform3D) {
        let Some(vertices) = arrays
            .get(VERTEX)
            .and_then(|v| v.try_to::<PackedVector3Array>().ok())
        else {
            return;
        };
        let base = self.vertices.len() as i32;
        let mirrored = xf.basis.determinant() < 0.0;
        self.vertices
            .extend(vertices.as_slice().iter().map(|&p| xf * p));
        if let Some(normals) = arrays
            .get(NORMAL)
            .and_then(|v| v.try_to::<PackedVector3Array>().ok())
        {
            let normal = xf.basis.inverse().transposed();
            self.normals.extend(
                normals
                    .as_slice()
                    .iter()
                    .map(|&n| (normal * n).normalized_or_zero()),
            );
        }
        if let Some(mut tangents) = arrays
            .get(TANGENT)
            .and_then(|v| v.try_to::<PackedFloat32Array>().ok())
        {
            for row in tangents.as_mut_slice().as_chunks_mut::<4>().0 {
                let t = (xf.basis * Vector3::new(row[0], row[1], row[2])).normalized_or_zero();
                row[0] = t.x;
                row[1] = t.y;
                row[2] = t.z;
                if mirrored {
                    row[3] = -row[3];
                }
            }
            self.tangents.extend_array(&tangents);
        }
        let start = self.indices.len();
        if let Some(indices) = arrays
            .get(INDEX)
            .and_then(|v| v.try_to::<PackedInt32Array>().ok())
        {
            self.indices
                .extend(indices.as_slice().iter().map(|&i| base + i));
        } else {
            self.indices.extend(base..base + vertices.len() as i32);
        }
        if mirrored {
            flip(&mut self.indices.as_mut_slice()[start..]);
        }
        if let Some(colors) = arrays
            .get(COLOR)
            .and_then(|v| v.try_to::<PackedColorArray>().ok())
        {
            self.colors.extend_array(&colors);
        }
        for (slot, out) in [(UV, &mut self.uv), (UV2, &mut self.uv2)] {
            if let Some(uv) = arrays
                .get(slot)
                .and_then(|v| v.try_to::<PackedVector2Array>().ok())
            {
                out.extend_array(&uv);
            }
        }
        for (slot, out) in [
            (POSITION, &mut self.position),
            (OBJECT_NORMAL, &mut self.object_normal),
        ] {
            if let Some(data) = arrays
                .get(slot)
                .and_then(|v| v.try_to::<PackedFloat32Array>().ok())
            {
                out.extend_array(&data);
            }
        }
    }

    fn finish(self) -> VarArray {
        let mut out = VarArray::new();
        out.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        out.set(VERTEX, &self.vertices.to_variant());
        out.set(INDEX, &self.indices.to_variant());
        if !self.normals.is_empty() {
            out.set(NORMAL, &self.normals.to_variant());
        }
        if !self.tangents.is_empty() {
            out.set(TANGENT, &self.tangents.to_variant());
        }
        if !self.colors.is_empty() {
            out.set(COLOR, &self.colors.to_variant());
        }
        if !self.uv.is_empty() {
            out.set(UV, &self.uv.to_variant());
        }
        if !self.uv2.is_empty() {
            out.set(UV2, &self.uv2.to_variant());
        }
        if !self.position.is_empty() {
            out.set(POSITION, &self.position.to_variant());
        }
        if !self.object_normal.is_empty() {
            out.set(OBJECT_NORMAL, &self.object_normal.to_variant());
        }
        out
    }
}

/// Keep surface order stable, including object-space replacement materials.
fn chunk(parts: &[Part]) -> Option<Gd<MeshInstance3D>> {
    let centre = centre(parts)?;
    let mut surfaces = Vec::<(Option<Gd<Material>>, u64, Surface)>::new();
    let mut groups = HashMap::new();
    for part in parts {
        let mesh = part.mi.get_mesh()?;
        let xf = part.relative(centre);
        for i in 0..mesh.get_surface_count() {
            let baked = part
                .baked
                .as_ref()
                .and_then(|all| all.get(i))
                .and_then(|v| v.try_to::<VarArray>().ok());
            let (arrays, material, format) = if let Some(baked) = baked {
                (
                    baked.get(0)?.try_to::<VarArray>().ok()?,
                    baked.get(1)?.try_to::<Gd<Material>>().ok(),
                    baked.get(2)?.try_to::<i64>().ok()? as u64,
                )
            } else {
                let arrays = arrays(&mesh, i);
                let flags = format(&mesh, i, &arrays);
                (arrays, material(&part.mi, i), flags)
            };
            let key = (material.as_ref().map(|m| m.instance_id()), format);
            let slot = *groups.entry(key).or_insert_with(|| {
                let slot = surfaces.len();
                surfaces.push((material, format, Surface::default()));
                slot
            });
            surfaces[slot].2.append(&arrays, xf);
        }
    }
    // The engine cannot draw more than 256 surfaces on one mesh. Leave the
    // originals in place when a chunk would silently discard a material.
    if surfaces.len() > SURFACE_LIMIT {
        return None;
    }
    let mut mesh = ArrayMesh::new_gd();
    let rgb = ArrayCustomFormat::RGB_FLOAT.ord() as u64;
    let custom =
        (rgb << ArrayFormat::CUSTOM0_SHIFT.ord()) | (rgb << ArrayFormat::CUSTOM1_SHIFT.ord());
    for (material, format, surface) in surfaces {
        let arrays = surface.finish();
        let before = mesh.get_surface_count();
        mesh.add_surface_from_arrays_ex(PrimitiveType::TRIANGLES, &arrays)
            .flags(ArrayFormat::from_ord(format & custom))
            .done();
        if mesh.get_surface_count() == before {
            return None;
        }
        mesh.surface_set_material(before, material.as_ref());
    }
    if mesh.get_surface_count() == 0 {
        return None;
    }
    let mut node = MeshInstance3D::new_alloc();
    node.set_name("Batch");
    node.set_mesh(&mesh);
    style(node.upcast_mut(), parts, centre);
    Some(node)
}

#[derive(PartialEq, Eq, Hash)]
struct Cell {
    xyz: [i32; 3],
    shadow: i32,
    layers: u32,
    gi: i32,
    transparency: u32,
    overlay: Option<InstanceId>,
    fade: i32,
    reach: i64,
}

impl Cell {
    fn of(part: &Part, edge: f32) -> Self {
        let at = (part.bounds().center() / edge).floor();
        let mi = &part.mi;
        Self {
            xyz: [at.x as i32, at.y as i32, at.z as i32],
            shadow: mi.get_cast_shadows_setting().ord(),
            layers: mi.get_layer_mask(),
            gi: mi.get_gi_mode().ord(),
            transparency: mi.get_transparency().to_bits(),
            overlay: mi.get_material_overlay().map(|m| m.instance_id()),
            fade: mi.get_visibility_range_fade_mode().ord(),
            reach: fade_bucket(f64::from(mi.get_visibility_range_end())),
        }
    }
}

struct Groups<K> {
    slots: HashMap<K, usize>,
    lists: Vec<Vec<Part>>,
}

impl<K: Eq + Hash> Groups<K> {
    fn new() -> Self {
        Self {
            slots: HashMap::new(),
            lists: Vec::new(),
        }
    }
    fn add(&mut self, key: K, part: Part) {
        let lists = &mut self.lists;
        let index = *self.slots.entry(key).or_insert_with(|| {
            lists.push(Vec::new());
            lists.len() - 1
        });
        self.lists[index].push(part);
    }
}

fn remove(part: Part) {
    if let Some(mut parent) = part.mi.get_parent() {
        parent.remove_child(&part.mi);
        part.mi.free();
    }
}

fn overrides(mi: &Gd<MeshInstance3D>) -> bool {
    (0..mi.get_surface_override_material_count())
        .any(|i| mi.get_surface_override_material(i).is_some())
}

fn batch(mut props: Gd<Node3D>, edge: f32, most: i64, instance_edge: f32) -> [i64; 5] {
    let mut counts = [0; 5];
    let mut triangles_of = HashMap::new();
    let mut cells = Groups::<Cell>::new();
    let mut copies = Groups::<(InstanceId, Option<InstanceId>, Cell, u32)>::new();
    for child in props.get_children().iter_shared() {
        if !plain(&child) {
            continue;
        }
        let Ok(child) = child.try_cast::<Node3D>() else {
            continue;
        };
        let mut collected = Vec::new();
        let xf = child.get_transform();
        let instance = instance_edge > 0.0 && child.get_name() != "Batch";
        let root = child.instance_id();
        collect(child, xf, &mut collected);
        for mut part in collected {
            if part.mi.get_child_count() != 0 {
                continue;
            }
            let Some(mesh) = part.mi.get_mesh() else {
                continue;
            };
            let id = mesh.instance_id();
            let tris = *triangles_of.entry(id).or_insert_with(|| triangles(&mesh));
            if tris >= 0 && tris <= most {
                let cell = Cell::of(&part, edge);
                part.root = Some(root);
                cells.add(cell, part);
            } else if instance && !overrides(&part.mi) {
                let key = (
                    id,
                    part.mi.get_material_override().map(|m| m.instance_id()),
                    Cell::of(&part, instance_edge),
                    part.mi.get_lod_bias().to_bits(),
                );
                copies.add(key, part);
            }
        }
    }
    let mut folded = std::collections::HashSet::new();
    for list in cells.lists {
        let Some(node) = chunk(&list) else {
            continue;
        };
        props.add_child(&node);
        folded.extend(list.iter().filter_map(|part| part.root));
        counts[1] += list.len() as i64;
        counts[2] += 1;
        for part in list {
            remove(part);
        }
    }
    counts[0] = folded.len() as i64;
    for list in copies.lists {
        if list.len() < 2 {
            continue;
        }
        let Some(node) = instances(&list) else {
            continue;
        };
        props.add_child(&node);
        counts[3] += list.len() as i64;
        counts[4] += 1;
        for part in list {
            remove(part);
        }
    }
    counts
}

#[godot_api]
impl GSSimMapPropBatch {
    #[func]
    pub(crate) fn batch(&self, mut owner: Gd<Object>, props: Gd<Node3D>) -> i64 {
        crate::calls::hit("GSSimMapPropBatch.batch");
        let most = owner.get("max_tris").to::<i64>();
        let edge = owner.get("cell").to::<f64>() as f32;
        let instance = owner.get("instance_cell").to::<f64>() as f32;
        let counts = if most > 0 {
            batch(props, edge, most, instance)
        } else {
            [0; 5]
        };
        for (name, count) in [
            "batched_props",
            "batched_meshes",
            "chunks",
            "instanced_meshes",
            "multimeshes",
        ]
        .into_iter()
        .zip(counts)
        {
            owner.set(name, &count.to_variant());
        }
        counts[2]
    }

    /// Helpers used by static scene merges and the shadow proxy builder.
    #[func]
    fn plain(&self, node: Gd<Node>) -> bool {
        crate::calls::hit("GSSimMapPropBatch.plain");
        plain(&node)
    }

    #[func]
    fn collect(&self, node: Gd<Node3D>, xf: Transform3D) -> VarArray {
        crate::calls::hit("GSSimMapPropBatch.collect");
        let mut collected = Vec::new();
        collect(node, xf, &mut collected);
        collected
            .into_iter()
            .map(|part| vdict! {"mi" => &part.mi,"xf" => part.xf}.to_variant())
            .collect()
    }

    #[func]
    fn small(&self, mesh: Gd<Mesh>, mut known: VarDictionary, most: i64) -> bool {
        crate::calls::hit("GSSimMapPropBatch.small");
        let tris = known
            .get(&mesh)
            .and_then(|v| v.try_to::<i64>().ok())
            .unwrap_or_else(|| {
                let tris = triangles(&mesh);
                known.set(&mesh, tris);
                tris
            });
        tris >= 0 && tris <= most
    }

    #[func]
    fn material(&self, mi: Gd<MeshInstance3D>, surface: i32) -> Option<Gd<Material>> {
        crate::calls::hit("GSSimMapPropBatch.material");
        material(&mi, surface)
    }

    #[func]
    fn arrays(&self, mesh: Gd<Mesh>, surface: i32) -> VarArray {
        crate::calls::hit("GSSimMapPropBatch.arrays");
        arrays(&mesh, surface)
    }

    #[func]
    fn format(&self, mesh: Gd<Mesh>, surface: i32) -> i64 {
        crate::calls::hit("GSSimMapPropBatch.format");
        format(&mesh, surface, &arrays(&mesh, surface)) as i64
    }

    #[func]
    fn fade_bucket(&self, end: f64) -> i64 {
        crate::calls::hit("GSSimMapPropBatch.fade_bucket");
        fade_bucket(end)
    }

    #[func]
    fn fade_like(&self, mut node: Gd<GeometryInstance3D>, rows: AnyArray, centre: Vector3) {
        crate::calls::hit("GSSimMapPropBatch.fade_like");
        fade(node.upcast_mut(), &parts(rows), centre);
    }

    #[func]
    fn chunk(&self, rows: AnyArray) -> Option<Gd<MeshInstance3D>> {
        crate::calls::hit("GSSimMapPropBatch.chunk");
        chunk(&parts(rows))
    }

    #[func]
    fn instance_transforms(&self, rows: AnyArray, centre: Vector3) -> Array<Transform3D> {
        crate::calls::hit("GSSimMapPropBatch.instance_transforms");
        parts(rows)
            .into_iter()
            .map(|p| p.relative(centre))
            .collect()
    }

    #[func]
    fn flipped(&self, mut indices: PackedInt32Array) -> PackedInt32Array {
        crate::calls::hit("GSSimMapPropBatch.flipped");
        flip(indices.as_mut_slice());
        indices
    }
}
