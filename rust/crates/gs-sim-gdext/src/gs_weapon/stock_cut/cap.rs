//! Reconstruct the cut outline in millimetres, then fit a panel and screw heads.
use godot::classes::{
    ArrayMesh, Geometry2D, StandardMaterial3D,
    geometry_2d::PolyJoinType,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;
use std::collections::HashMap;
type Loop = PackedVector2Array;
const MM: f32 = 1000.0;
fn key(p: Vector2) -> [i32; 2] {
    [(p.x * 100.0).round() as i32, (p.y * 100.0).round() as i32]
}
fn loops(edges: &Loop) -> Vec<Loop> {
    let mut points = Vec::new();
    let mut ends = HashMap::<[i32; 2], Vec<usize>>::new();
    for edge in edges.as_slice().as_chunks::<2>().0 {
        let a = edge[0] * MM;
        let b = edge[1] * MM;
        if a.distance_squared_to(b) < 1e-8 {
            continue;
        }
        for p in [a, b] {
            ends.entry(key(p)).or_default().push(points.len());
            points.push(p);
        }
    }
    let mut used = vec![false; points.len() / 2];
    let mut out = Vec::new();
    for first in 0..used.len() {
        if used[first] {
            continue;
        }
        used[first] = true;
        let start = points[2 * first];
        let mut tip = points[2 * first + 1];
        let mut outline = Loop::new();
        outline.push(start);
        while start.distance_to(tip) > 0.01 {
            outline.push(tip);
            let next = ends
                .get(&key(tip))
                .and_then(|indices| indices.iter().copied().find(|i| !used[i / 2]))
                .or_else(|| {
                    let mut best = None;
                    let mut near = 0.5;
                    for (i, p) in points.iter().enumerate() {
                        if used[i / 2] {
                            continue;
                        }
                        let length = tip.distance_to(*p);
                        if length < near {
                            near = length;
                            best = Some(i);
                        }
                    }
                    best
                });
            let Some(next) = next else { break };
            used[next / 2] = true;
            tip = points[next ^ 1];
        }
        if outline.len() > 2 && start.distance_to(tip) <= 0.5 {
            out.push(outline);
        }
    }
    out
}
fn area(points: &Loop) -> f32 {
    let mut sum = 0.0;
    for i in 0..points.len() {
        sum += points[i].cross(points[(i + 1) % points.len()]);
    }
    sum.abs() * 0.5
}
pub(super) fn outlines(edges: &Loop, least_y: f32) -> Array<Loop> {
    let mut geo = Geometry2D::singleton();
    let mut out = Array::<Loop>::new();
    for outline in loops(edges) {
        let kept = if least_y > -1.0 {
            let y = least_y * MM;
            let bound = Loop::from(
                &[
                    Vector2::new(-10000., y),
                    Vector2::new(10000., y),
                    Vector2::new(10000., 10000.),
                    Vector2::new(-10000., 10000.),
                ][..],
            );
            geo.intersect_polygons(&outline, &bound)
        } else {
            let mut a = Array::new();
            a.push(&outline);
            a
        };
        for mut part in kept.iter_shared() {
            if area(&part) < 6.0 {
                continue;
            }
            if geo.is_polygon_clockwise(&part) {
                part.reverse();
            }
            let mut index = 0;
            while index < out.len() {
                let merged = geo.merge_polygons(&out.at(index), &part);
                let mut outer = merged
                    .iter_shared()
                    .filter(|points| !geo.is_polygon_clockwise(points));
                if let Some(one) = outer.next()
                    && outer.next().is_none()
                {
                    part = one;
                    out.remove(index);
                    index = 0;
                } else {
                    index += 1;
                }
            }
            out.push(&part);
        }
    }
    out
}
pub(super) fn room(outline: &Loop) -> Vector2 {
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    for p in outline.as_slice() {
        low = low.min(p.y);
        high = high.max(p.y);
    }
    let mut best = Vector2::ZERO;
    let geo = Geometry2D::singleton();
    for k in 1..40 {
        let p = Vector2::new(0.0, low + (high - low) * k as f32 / 40.);
        if !geo.is_point_in_polygon(p, outline) {
            continue;
        }
        let mut clear = f32::INFINITY;
        for i in 0..outline.len() {
            let at =
                geo.get_closest_point_to_segment(p, outline[i], outline[(i + 1) % outline.len()]);
            clear = clear.min(p.distance_to(at));
        }
        if clear > best.y - 0.2 {
            best = Vector2::new(p.y, clear.max(best.y));
        }
    }
    best
}
fn round(middle: Vector2, r: f32) -> Loop {
    (0..24)
        .map(|i| {
            let angle = std::f32::consts::TAU * i as f32 / 24.;
            middle + Vector2::new(angle.cos(), angle.sin()) * r
        })
        .collect()
}
fn even(panel: &Loop) -> Loop {
    let mirror = panel
        .as_slice()
        .iter()
        .rev()
        .map(|p| Vector2::new(-p.x, p.y))
        .collect::<Loop>();
    let mut geo = Geometry2D::singleton();
    let mut best = Loop::new();
    for part in geo.intersect_polygons(panel, &mirror).iter_shared() {
        if !geo.is_polygon_clockwise(&part) && area(&part) > area(&best) {
            best = part;
        }
    }
    if best.len() < 3 {
        return Loop::new();
    }
    let step = (0..best.len())
        .map(|i| best[i].distance_to(best[(i + 1) % best.len()]))
        .sum::<f32>()
        / 48.;
    let mut out = Loop::new();
    let mut due = 0.0;
    for i in 0..best.len() {
        let a = best[i];
        let b = best[(i + 1) % best.len()];
        let len = a.distance_to(b);
        while due < len && out.len() < 48 {
            out.push(a.lerp(b, due / len));
            due += step;
        }
        due -= len;
    }
    out
}
#[derive(Default)]
struct End {
    points: PackedVector3Array,
    normals: PackedVector3Array,
    colours: PackedColorArray,
    index: PackedInt32Array,
}
impl End {
    fn point(&mut self, p: Vector2, z: f32, normal: Vector3, tone: Color) {
        self.points.push(Vector3::new(p.x, p.y, z) / MM);
        self.normals.push(normal);
        self.colours.push(tone);
    }
    fn face(&mut self, outline: &Loop, z: f32, tone: Color) {
        let base = self.points.len() as i32;
        for &p in outline.as_slice() {
            self.point(p, z, Vector3::BACK, tone);
        }
        for t in Geometry2D::singleton()
            .triangulate_polygon(outline)
            .as_slice()
            .as_chunks::<3>()
            .0
        {
            let a = outline[t[0] as usize];
            let positive = (outline[t[1] as usize] - a).cross(outline[t[2] as usize] - a) > 0.0;
            for i in if positive { [0, 2, 1] } else { [0, 1, 2] } {
                self.index.push(base + t[i]);
            }
        }
    }
    fn join(&mut self, base: i32, count: i32) {
        for k in 0..count {
            let a = base + k;
            let b = base + (k + 1) % count;
            for i in [a, a + count, b, b, a + count, b + count] {
                self.index.push(i);
            }
        }
    }
    fn bevel(
        &mut self,
        outline: &Loop,
        z: f32,
        unit: f32,
        steps: &[(f32, f32, f32)],
        tone: Color,
    ) -> Loop {
        let count = outline.len();
        let mut last = Loop::new();
        for (s, &(inset, height, lean)) in steps.iter().enumerate() {
            let mut moved = Loop::new();
            let angle = lean.to_radians();
            for k in 0..count {
                let along = (outline[(k + 1) % count] - outline[(k + count - 1) % count])
                    .normalized_or_zero();
                let out = Vector2::new(along.y, -along.x);
                let p = outline[k] - out * inset * unit;
                moved.push(p);
                self.point(
                    p,
                    z + height,
                    Vector3::new(out.x * angle.sin(), out.y * angle.sin(), angle.cos()),
                    tone,
                );
            }
            if s > 0 {
                self.join((self.points.len() - count * 2) as i32, count as i32);
            }
            last = moved;
        }
        last
    }
    fn details(&mut self, panel: &Loop, middle: Vector2, clear: f32, z: f32) {
        let ring = Color::from_rgb(0.26, 0.26, 0.265);
        let well = Color::from_rgb(0.16, 0.16, 0.167);
        let r = clear * 0.52;
        let rim = self.bevel(
            &round(middle, r),
            z,
            r,
            &[(0., 0., 60.), (0.16, 1.4, 30.)],
            ring,
        );
        let rim = self.bevel(&rim, z + 1.4, r, &[(0., 0., 0.), (0.2, 0., 0.)], ring);
        let rim = self.bevel(&rim, z + 1.4, r, &[(0., 0., -55.), (0.1, -1.2, -55.)], well);
        self.face(&rim, z + 0.2, well);
        let screw = clear * 0.16;
        let geo = Geometry2D::singleton();
        for side in [-1., 1.] {
            let at = middle + Vector2::new(0., side * (r + screw * 2.4));
            if round(at, screw * 1.6)
                .as_slice()
                .iter()
                .all(|p| geo.is_point_in_polygon(*p, panel))
            {
                let head = self.bevel(
                    &round(at, screw),
                    z,
                    screw,
                    &[(0., 0., 60.), (0.3, 0.8, 30.)],
                    ring,
                );
                self.face(&head, z + 0.8, Color::from_rgb(0.25, 0.25, 0.258));
            }
        }
    }
    fn close(&mut self, outline: &Loop, z: f32) {
        self.face(outline, z, Color::from_rgb(0.17, 0.17, 0.178));
        let spot = room(outline);
        if spot.y < 6.0 {
            return;
        }
        let middle = Vector2::new(0., spot.x);
        let mut geo = Geometry2D::singleton();
        for reduced in geo
            .offset_polygon_ex(outline, -0.6 * spot.y)
            .join_type(PolyJoinType::ROUND)
            .done()
            .iter_shared()
        {
            for panel in geo
                .offset_polygon_ex(&reduced, 0.5 * spot.y)
                .join_type(PolyJoinType::ROUND)
                .done()
                .iter_shared()
            {
                if geo.is_polygon_clockwise(&panel) {
                    continue;
                }
                let panel = even(&panel);
                if panel.len() < 3 {
                    continue;
                }
                let top = self.bevel(
                    &panel,
                    z,
                    spot.y,
                    &[(0., 0., 65.), (0.12, 1.6, 50.), (0.42, 2.6, 22.)],
                    Color::from_rgb(0.25, 0.25, 0.258),
                );
                self.face(&top, z + 2.6, Color::from_rgb(0.205, 0.205, 0.213));
                if geo.is_point_in_polygon(middle, &top) {
                    self.details(&top, middle, spot.y, z + 2.6);
                }
            }
        }
    }
    fn tube(&mut self, rim: &Loop, z: f32) {
        let hull = Geometry2D::singleton().convex_hull(rim);
        let sides = hull.len().saturating_sub(1);
        if sides < 3 {
            return;
        }
        let mut middle = Vector2::ZERO;
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for p in &hull.as_slice()[..sides] {
            middle += *p / sides as f32;
            low = low.min(p.x);
            high = high.max(p.x);
        }
        let half = if low < 0.0 && high > 0.0 {
            (-low).min(high)
        } else {
            f32::INFINITY
        };
        for (r, (share, depth, tone)) in [
            (1., 0., Color::from_rgb(0.42, 0.42, 0.43)),
            (0.86, 0., Color::from_rgb(0.42, 0.42, 0.43)),
            (0.84, 0.0333, Color::from_rgb(0.3, 0.3, 0.31)),
            (0.8, 1., Color::from_rgb(0.07, 0.07, 0.075)),
        ]
        .into_iter()
        .enumerate()
        {
            for &corner in &hull.as_slice()[..sides] {
                let mut p = middle.lerp(corner, share);
                if depth > 0.0 {
                    p.x = p.x.clamp(-half * share, half * share);
                }
                self.point(p * MM, (z - depth * 0.12) * MM, Vector3::BACK, tone);
            }
            if r > 0 {
                self.join(((r - 1) * sides) as i32, sides as i32);
            }
        }
        let floor = 3 * sides as i32;
        for k in 1..sides as i32 - 1 {
            for index in [floor, floor + k + 1, floor + k] {
                self.index.push(index);
            }
        }
    }
}
pub(super) fn add(mesh: &mut Gd<ArrayMesh>, rim: &Loop, z: f32, least_y: f32, tube: bool) {
    let mut end = End::default();
    if tube {
        end.tube(rim, z);
    } else {
        for part in outlines(rim, least_y).iter_shared() {
            end.close(&part, z * MM);
        }
    }
    if end.index.is_empty() {
        return;
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    for (key, value) in [
        (ArrayType::VERTEX, end.points.to_variant()),
        (ArrayType::NORMAL, end.normals.to_variant()),
        (ArrayType::COLOR, end.colours.to_variant()),
        (ArrayType::INDEX, end.index.to_variant()),
    ] {
        arrays.set(key.ord() as usize, &value);
    }
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    let mut mat = StandardMaterial3D::new_gd();
    mat.set("vertex_color_use_as_albedo", &true.to_variant());
    mat.set("vertex_color_is_srgb", &true.to_variant());
    mat.set("cull_mode", &2i64.to_variant());
    mat.set(
        "roughness",
        &(if tube { 0.8f64 } else { 0.62 }).to_variant(),
    );
    mat.set(
        "metallic_specular",
        &(if tube { 0.2f64 } else { 0.4 }).to_variant(),
    );
    if !tube {
        mat.set("metallic", &0.15f64.to_variant());
        mat.set("resource_name", &"metal".to_variant());
        let mut base = mat.clone().upcast();
        super::super::finish::grain(&mut base, 0.35, 18.0, false);
        super::super::finish::detail(&mut base, 0.35, 9.0, false);
    }
    mat.set("resource_name", &"ads_cap".to_variant());
    let material = mesh.get_surface_count() - 1;
    mesh.surface_set_material(material, &mat);
}
