use godot::classes::{Mesh, SurfaceTool, mesh::PrimitiveType};
use godot::prelude::*;
use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_2, TAU};

thread_local! {
    static GLOVES: RefCell<[Option<Gd<Mesh>>; 2]> = const { RefCell::new([None,None]) };
}

fn capsule(tool: &mut Gd<SurfaceTool>, a: Vector3, b: Vector3, radius: f32) {
    let d = b - a;
    let y = if d.length() > 0.0001 {
        d.normalized()
    } else {
        Vector3::UP
    };
    let axis = if y.x.abs() < 0.9 {
        Vector3::RIGHT
    } else {
        Vector3::FORWARD
    };
    let x = axis.cross(y).normalized();
    let z = x.cross(y);
    let mut rings = [(Vector3::ZERO, 0.0); 10];
    for i in 0..5 {
        let (s, c) = (i as f32 * FRAC_PI_2 / 4.0).sin_cos();
        rings[i] = (a - y * radius * c, radius * s);
        rings[i + 5] = (b + y * radius * s, radius * c);
    }
    let vertex = |(center, r): (Vector3, f32), j: usize| {
        let (s, c) = (TAU * j as f32 / 10.0).sin_cos();
        center + (x * c + z * s) * r
    };
    for pair in rings.windows(2) {
        for j in 0..10 {
            let p00 = vertex(pair[0], j);
            let p01 = vertex(pair[0], j + 1);
            let p10 = vertex(pair[1], j);
            let p11 = vertex(pair[1], j + 1);
            for p in [p00, p11, p10, p00, p01, p11] {
                tool.add_vertex(p);
            }
        }
    }
}

fn build(left: bool) -> Option<Gd<Mesh>> {
    let mut tool = SurfaceTool::new_gd();
    tool.begin(PrimitiveType::TRIANGLES);
    let side = if left { -1.0 } else { 1.0 };
    let at = |angle: f32, y: f32, r: f32| {
        let (s, c) = angle.to_radians().sin_cos();
        Vector3::new(s * r * side, y, c * r)
    };
    for (y, r, rc) in [
        (0.029, 0.0092, 0.025),
        (0.009, 0.0095, 0.0255),
        (-0.011, 0.009, 0.025),
        (-0.029, 0.008, 0.0235),
    ] {
        let points = [
            at(95., y, rc + 0.004),
            at(170., y, rc),
            at(245., y, rc),
            at(305., y * 0.97, rc - 0.002),
        ];
        for (i, pair) in points.windows(2).enumerate() {
            capsule(&mut tool, pair[0], pair[1], r * (1.0 - 0.08 * i as f32));
        }
    }
    let back = |y| Vector3::new(0.022 * side, y, 0.);
    let wrist = |y| Vector3::new(0.012 * side, y, 0.075 - 0.012);
    capsule(&mut tool, back(0.026), back(-0.026), 0.012);
    for i in 0..5 {
        let y = 0.026 - 0.052 * i as f32 / 4.;
        capsule(&mut tool, back(y), wrist(y * 0.6), 0.0125);
    }
    capsule(
        &mut tool,
        Vector3::new(-0.004 * side, 0.018, 0.028),
        Vector3::new(-0.004 * side, -0.024, 0.03),
        0.013,
    );
    capsule(
        &mut tool,
        wrist(0.),
        Vector3::new(-0.004 * side, 0., 0.03),
        0.02,
    );
    let thumb = [
        Vector3::new(-0.010 * side, 0.026, 0.045),
        at(275., 0.036, 0.03),
        at(225., 0.04, 0.031),
        at(185., 0.037, 0.03),
    ];
    for (pair, r) in thumb.windows(2).zip([0.0115, 0.0105, 0.0095]) {
        capsule(&mut tool, pair[0], pair[1], r);
    }
    tool.generate_normals();
    tool.commit().map(|mesh| mesh.upcast())
}

pub(super) fn fist(left: bool) -> Option<Gd<Mesh>> {
    let index = usize::from(left);
    if let Some(mesh) = GLOVES.with_borrow(|cache| cache[index].clone()) {
        return Some(mesh);
    }
    let mesh = build(left)?;
    GLOVES.with_borrow_mut(|cache| cache[index] = Some(mesh.clone()));
    Some(mesh)
}
