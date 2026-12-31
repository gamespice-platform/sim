//! Vertical sight and hand probes. A spatial grid keeps each ray's candidate triangles in mesh order.
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{ArrayMesh, Material, MeshInstance3D};
use godot::prelude::*;
type Model = Gd<Node3D>;

struct Face {
    vertices: [Vector3; 3],
    material: Option<Gd<Material>>,
    uv: Vector2,
}

fn gather(node: Gd<Node>, space: &Model) -> Vec<Face> {
    let mut pending = vec![node];
    let mut faces = Vec::new();
    while let Some(node) = pending.pop() {
        pending.extend(node.get_children().iter_shared());
        let Ok(model) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(mesh) = model.get_mesh() else {
            continue;
        };
        let xf = super::aw_dress::relative(model.upcast_ref(), space);
        let array = mesh.clone().try_cast::<ArrayMesh>().ok();
        for surface in 0..mesh.get_surface_count() {
            if array
                .as_ref()
                .is_some_and(|a| a.surface_get_primitive_type(surface) != PrimitiveType::TRIANGLES)
                || mesh.is_class("PointMesh")
            {
                continue;
            }
            let arrays = mesh.surface_get_arrays(surface);
            let field = |kind: ArrayType| arrays.get(kind.ord() as usize).unwrap_or_default();
            let Ok(points) = field(ArrayType::VERTEX).try_to::<PackedVector3Array>() else {
                continue;
            };
            let uv = field(ArrayType::TEX_UV)
                .try_to::<PackedVector2Array>()
                .unwrap_or_default();
            let indices = field(ArrayType::INDEX)
                .try_to::<PackedInt32Array>()
                .unwrap_or_default();
            let count = if indices.is_empty() {
                points.len()
            } else {
                indices.len()
            };
            let material = model.get_active_material(surface);
            let index = |i| {
                if indices.is_empty() {
                    i
                } else {
                    indices[i] as usize
                }
            };
            for i in (0..count / 3).map(|n| n * 3) {
                let idx = [index(i), index(i + 1), index(i + 2)];
                if idx.iter().any(|&n| n >= points.len()) {
                    continue;
                }
                let vertices = idx.map(|n| xf * points[n]);
                let uv = if uv.len() == points.len() {
                    (uv[idx[0]] + uv[idx[1]] + uv[idx[2]]) / 3.0
                } else {
                    Vector2::ZERO
                };
                faces.push(Face {
                    vertices,
                    material: material.clone(),
                    uv,
                });
            }
        }
    }
    faces
}

struct Grid {
    faces: Vec<Face>,
    cells: Vec<Vec<usize>>,
    x: f32,
    z: f32,
    width: usize,
    height: usize,
    size: f32,
    axis: Vector3,
    side: Vector3,
    lo: f32,
    length: f32,
    centre: f32,
    span: f32,
}

fn cell(pos: f32, origin: f32, size: f32, count: usize) -> usize {
    (((pos - origin) / size).floor() as usize).min(count - 1)
}

impl Grid {
    fn new(faces: Vec<Face>, forward: Vector3) -> Option<Self> {
        let axis = forward.normalized_or_zero();
        if axis == Vector3::ZERO || axis.y.abs() > 0.5 || faces.is_empty() {
            return None;
        }
        let side = Vector3::UP.cross(axis).normalized_or_zero();
        let mut lo = Vector3::INF;
        let mut hi = -Vector3::INF;
        let mut start = Vector2::INF;
        let mut end = -Vector2::INF;
        for face in &faces {
            for p in face.vertices {
                lo = lo.min(p);
                hi = hi.max(p);
                let along = Vector2::new(p.dot(axis), p.dot(side));
                start = start.min(along);
                end = end.max(along);
            }
        }
        let length = end.x - start.x;
        if length <= 0.0 || !length.is_finite() {
            return None;
        }
        let size = ((hi.x - lo.x).max(hi.z - lo.z) / 24.0).max(0.000001);
        let width = ((hi.x - lo.x) / size) as usize + 1;
        let height = ((hi.z - lo.z) / size) as usize + 1;
        let mut cells = vec![Vec::new(); width * height];
        for (i, face) in faces.iter().enumerate() {
            let [a, b, c] = face.vertices;
            let min = a.min(b).min(c);
            let max = a.max(b).max(c);
            let left = cell(min.x - 0.0001, lo.x, size, width);
            let right = cell(max.x + 0.0001, lo.x, size, width);
            let front = cell(min.z - 0.0001, lo.z, size, height);
            let back = cell(max.z + 0.0001, lo.z, size, height);
            for z in front..=back {
                for x in left..=right {
                    cells[z * width + x].push(i);
                }
            }
        }
        Some(Self {
            faces,
            cells,
            x: lo.x,
            z: lo.z,
            width,
            height,
            size,
            axis,
            side,
            lo: start.x,
            length,
            centre: (start.y + end.y) * 0.5,
            span: end.y - start.y,
        })
    }

    fn hits(&self, along: f32, lateral: f32) -> impl Iterator<Item = (usize, f32)> + '_ {
        let pos = self.axis * along + self.side * (self.centre + lateral * self.span);
        let x = cell(pos.x, self.x, self.size, self.width);
        let z = cell(pos.z, self.z, self.size, self.height);
        self.cells[z * self.width + x].iter().filter_map(move |&i| {
            let [a, b, c] = self.faces[i].vertices;
            let e = b - a;
            let f = c - a;
            let determinant = e.x * f.z - e.z * f.x;
            if determinant.abs() <= 0.00001 {
                return None;
            }
            let x = pos.x - a.x;
            let z = pos.z - a.z;
            let u = (x * f.z - z * f.x) / determinant;
            let v = (z * e.x - x * e.z) / determinant;
            if u < 0.0 || v < 0.0 || u + v > 1.0 {
                return None;
            }
            Some((i, a.y + u * e.y + v * f.y))
        })
    }

    fn top(&self, along: f32, lateral: f32) -> Option<(usize, f32)> {
        self.hits(along, lateral)
            .reduce(|a, b| if b.1 > a.1 { b } else { a })
    }

    fn station(&self, fraction: f32) -> Option<(f32, usize, f32)> {
        let start = self.lo + self.length * fraction;
        for lateral in [0.0, -0.12, 0.12, -0.25, 0.25] {
            for shift in [0., 1., -1., 2., -2., 3., -3., 4., -4.] {
                let along = start + self.length * 0.015 * shift;
                if let Some((index, y)) = self.top(along, lateral) {
                    return Some((along, index, y));
                }
            }
        }
        None
    }

    fn paint(&self, i: usize) -> VarDictionary {
        let face = &self.faces[i];
        vdict! {"material"=>&face.material,"uv"=>face.uv}
    }

    fn sight(&self) -> Option<VarDictionary> {
        if self.span <= 0.0 {
            return None;
        }
        let (rear, ri, ry) = self.station(0.35)?;
        let (front, fi, fy) = self.station(0.88)?;
        let mut top = ry.max(fy);
        for i in 0..25 {
            let at = rear + (front - rear) * (i as f32 / 24.0);
            for lateral in [-0.2, 0.0, 0.2] {
                if let Some((_, y)) = self.top(at, lateral) {
                    top = top.max(y);
                }
            }
        }
        let ring = (self.span * 0.4).clamp(0.03, 0.07);
        let point = |t: f32| {
            let mut point = self.axis * t + self.side * self.centre;
            point.y = top + ring * 0.9;
            point
        };
        Some(
            vdict! {"rear"=>point(rear),"front"=>point(front),"back"=>point(self.lo),"ring"=>ring,"top"=>top,
            "rear_top"=>ry,"front_top"=>fy,"width"=>self.span,"rear_paint"=>self.paint(ri),"front_paint"=>self.paint(fi)},
        )
    }

    fn span(&self, fraction: f32) -> VarDictionary {
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for shift in [0.0, -0.02, 0.02, -0.04, 0.04] {
            let along = self.lo + self.length * fraction + self.length * shift;
            for lateral in [0., -0.15, 0.15] {
                for (_, at) in self.hits(along, lateral) {
                    low = low.min(at);
                    high = high.max(at);
                }
            }
        }
        if low.is_finite() && high.is_finite() {
            vdict! {"low"=>low,"high"=>high,"length"=>self.length}
        } else {
            VarDictionary::new()
        }
    }
}

pub(super) fn line(weapon: &Model, space: &Model, forward: Vector3) -> VarDictionary {
    Grid::new(gather(weapon.clone().upcast(), space), forward)
        .and_then(|grid| grid.sight())
        .unwrap_or_default()
}

pub(super) fn back(weapon: &Model, space: &Model, axis: Vector3) -> f32 {
    gather(weapon.clone().upcast(), space)
        .into_iter()
        .flat_map(|face| face.vertices)
        .map(|point| point.dot(axis))
        .fold(f32::INFINITY, f32::min)
}

pub(super) fn marked(weapon: &Model, space: &Model, forward: Vector3) -> VarDictionary {
    let Some(rear) = super::zee::dress::child(weapon, "sight_rear") else {
        return VarDictionary::new();
    };
    let Some(front) = super::zee::dress::child(weapon, "sight_front") else {
        return VarDictionary::new();
    };
    let to = space.get_global_transform().affine_inverse();
    let rear = to * rear.get_global_position();
    let front = to * front.get_global_position();
    let axis = forward.normalized_or_zero();
    let mut back = rear.dot(axis);
    for face in gather(weapon.clone().upcast(), space) {
        for point in face.vertices {
            back = back.min(point.dot(axis));
        }
    }
    vdict! {"rear"=>rear,"front"=>front,"back"=>rear+axis*(back-rear.dot(axis)),"marked"=>true}
}

pub(super) fn ring(mut line: VarDictionary, radius: f64) -> VarDictionary {
    line = line.duplicate_shallow();
    let height = line.at("top").to::<f64>() + radius * 0.9;
    for key in ["rear", "front", "back"] {
        let mut point = line.at(key).to::<Vector3>();
        point.y = height as f32;
        line.set(key, point);
    }
    line.set("ring", radius);
    line
}

pub(super) fn points(weapon: &Model, space: &Model) -> PackedVector3Array {
    gather(weapon.clone().upcast(), space)
        .into_iter()
        .flat_map(|face| face.vertices)
        .collect()
}
pub(super) fn spans(
    points: &PackedVector3Array,
    forward: Vector3,
    fractions: VarArray,
) -> VarArray {
    let faces = points
        .as_slice()
        .chunks_exact(3)
        .map(|p| Face {
            vertices: [p[0], p[1], p[2]],
            material: None,
            uv: Vector2::ZERO,
        })
        .collect();
    let grid = Grid::new(faces, forward);
    let mut out = VarArray::new();
    for fraction in fractions.iter_shared() {
        let span = grid.as_ref().map_or_else(VarDictionary::new, |grid| {
            grid.span(crate::game_frame::float(&fraction) as f32)
        });
        out.push(&span.to_variant());
    }
    out
}
#[godot_api(secondary)]
impl super::rig_hooks::GSSimRigHooks {
    #[func]
    fn iron_measure(weapon: Gd<Node>, space: Model, forward: Vector3) -> VarDictionary {
        Grid::new(gather(weapon, &space), forward)
            .and_then(|grid| grid.sight())
            .unwrap_or_default()
    }
    #[func]
    fn iron_marks(weapon: Gd<Node>, space: Model, forward: Vector3) -> VarDictionary {
        weapon.try_cast::<Node3D>().map_or_else(
            |_| VarDictionary::new(),
            |weapon| marked(&weapon, &space, forward),
        )
    }
    #[func]
    fn iron_ring(value: VarDictionary, radius: f64) -> VarDictionary {
        ring(value, radius)
    }
    #[func]
    fn iron_faces(weapon: Gd<Node>, space: Model) -> PackedVector3Array {
        gather(weapon, &space)
            .into_iter()
            .flat_map(|face| face.vertices)
            .collect()
    }
    #[func]
    fn iron_spans(points: PackedVector3Array, forward: Vector3, fractions: VarArray) -> VarArray {
        spans(&points, forward, fractions)
    }
}
