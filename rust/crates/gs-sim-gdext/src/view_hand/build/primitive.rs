//! Procedural hand for unmodelled gloves or missing assets.
use super::{CUFF, KNUCKLES, OFFSET, RADII, SIZE, Segment, Surface, smooth};
use godot::prelude::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
const AROUND: i32 = 12;
const PALM: [[f32; 3]; 11] = [
    [-0.064, 0.028, 0.023],
    [-0.056, 0.026, 0.021],
    [-0.047, 0.03, 0.025],
    [-0.0415, 0.029, 0.024],
    [-0.037, 0.027, 0.021],
    [-0.03, 0.034, 0.025],
    [0., 0.038, 0.024],
    [0.03, 0.048, 0.022],
    [0.065, 0.052, 0.019],
    [0.088, 0.05, 0.016],
    [0.097, 0.044, 0.013],
];

fn directions() -> impl Iterator<Item = (f32, f32)> {
    (0..AROUND).map(|i| {
        let angle = TAU * i as f32 / AROUND as f32;
        (angle.cos(), angle.sin())
    })
}

impl Surface {
    fn rigid(&mut self, p: Vector3, n: Vector3, bone: i32, color: Color, region: f32) -> i32 {
        self.vertex(p, n, [(bone, 1.), (0, 0.), (0, 0.), (0, 0.)], color, region)
    }
    fn rings(
        &mut self,
        first: i32,
        count: i32,
        poles: [(Vector3, Vector3); 2],
        bone: i32,
        region: f32,
    ) {
        for row in 0..count - 1 {
            let base = first + row * AROUND;
            for a in 0..AROUND {
                let p = base + a;
                let q = base + (a + 1) % AROUND;
                for i in [p, q, p + AROUND, q, q + AROUND, p + AROUND] {
                    self.indices.push(i);
                }
            }
        }
        for (i, (point, normal)) in poles.into_iter().enumerate() {
            let hub = self.rigid(point, normal, bone, Color::WHITE, region);
            let base = if i == 0 {
                first
            } else {
                first + (count - 1) * AROUND
            };
            for a in 0..AROUND {
                let p = base + a;
                let q = base + (a + 1) % AROUND;
                for v in if i == 0 { [q, p, hub] } else { [p, q, hub] } {
                    self.indices.push(v);
                }
            }
        }
    }
    fn palm(&mut self) {
        for [y, width, depth] in PALM {
            for (c, s) in directions() {
                let x = c.signum() * c.abs().powf(0.6) * width;
                let z = s.signum() * s.abs().powf(0.6) * depth;
                let cuff = if y < CUFF { 1. } else { 0. };
                let open = 1. - 0.3 * smooth(0.065, 0.097, y) * smooth(-0.2, 0.4, s);
                self.rigid(
                    Vector3::new(x, y, z),
                    Vector3::new(c / width, 0., s / depth),
                    0,
                    Color::from_rgba(open, smooth(-0.2, 0.3, s), cuff, 0.),
                    0.,
                );
            }
        }
        self.rings(
            0,
            PALM.len() as i32,
            [
                (Vector3::UP * (PALM[0][0] - 0.004), Vector3::DOWN),
                (Vector3::UP * (PALM[10][0] + 0.004), Vector3::UP),
            ],
            0,
            0.,
        );
    }
    fn bump(&mut self, center: Vector3, half: Vector3, bone: i32, frame: Transform3D) {
        let first = self.verts.len() as i32;
        for k in 1..5 {
            let lat = PI * (k as f32 / 5. - 0.5);
            for (x, z) in directions() {
                let unit = Vector3::new(x * lat.cos(), lat.sin(), z * lat.cos());
                let color = Color::from_rgba(1., 0., 0., (-unit.z * 2.).clamp(0., 1.));
                self.rigid(
                    frame * (center + unit * half),
                    frame.basis * (unit / half),
                    bone,
                    color,
                    0.,
                );
            }
        }
        self.rings(
            first,
            4,
            [
                (
                    frame * (center - Vector3::UP * half.y),
                    frame.basis * Vector3::DOWN,
                ),
                (
                    frame * (center + Vector3::UP * half.y),
                    frame.basis * Vector3::UP,
                ),
            ],
            bone,
            0.,
        );
    }
    fn capsule(&mut self, seg: &Segment, index: usize) {
        let first = self.verts.len() as i32;
        let bone = index as i32 + 1;
        let joint = index % 3;
        let sided = index >= 3;
        let region = if sided { 0. } else { 1. };
        let Segment {
            frame,
            length,
            r0,
            r1,
            ..
        } = *seg;
        let mut rings = Vec::with_capacity(9);
        for k in (1..=3).rev() {
            let t = k as f32 / 3. * FRAC_PI_2;
            rings.push((-t.sin() * r0 * 0.9, t.cos() * r0, -t.sin()));
        }
        rings.extend([
            (0., r0, 0.),
            (length * 0.5, (r0 + r1) * 0.535, 0.),
            (length, r1, 0.),
        ]);
        for k in 1..=3 {
            let t = k as f32 / 3. * FRAC_PI_2;
            rings.push((length + t.sin() * r1 * 0.9, t.cos().max(0.12) * r1, t.sin()));
        }
        for (y, r, tilt) in rings {
            for (x, z) in directions() {
                let p = Vector3::new(x * r * 0.96, y, z * r * 0.98);
                let normal =
                    Vector3::new(x, 0., z) * (1. - tilt * tilt).max(0.).sqrt() + Vector3::UP * tilt;
                let t = (y / length).clamp(0., 1.);
                let crease = if joint < 2 || t < 0.5 {
                    t.min(1. - t)
                } else {
                    0.5
                };
                let mut open = 1.
                    - 0.55 * smooth(0.3, 0., crease) * (0.6 + 0.4 * (z * 0.5 + 0.5).clamp(0., 1.));
                if sided && x.abs() > 0.5 {
                    open *= 1. - 0.5 * smooth(0.55, 0.95, x.abs());
                }
                let back = (-z * 2.5 - 1.2).clamp(0., 1.);
                let knuckle = if joint == 0 {
                    back * (1. - smooth(0.1, 0.6, t))
                } else {
                    0.
                };
                let pad = if joint > 0 || !sided {
                    back * smooth(0.12, 0.3, t) * smooth(0.88, 0.7, t)
                } else {
                    0.
                };
                self.rigid(
                    frame * p,
                    frame.basis * normal,
                    bone,
                    Color::from_rgba(open, smooth(-0.2, 0.3, z), 0., knuckle),
                    region + 0.4 * pad,
                );
            }
        }
        self.rings(
            first,
            9,
            [
                (
                    frame * (Vector3::DOWN * r0 * 0.9),
                    frame.basis * Vector3::DOWN,
                ),
                (
                    frame * (Vector3::UP * (length + r1 * 0.9)),
                    frame.basis * Vector3::UP,
                ),
            ],
            bone,
            region,
        );
        if joint < 2 {
            self.bump(
                Vector3::new(0., length, -r1 * 0.72),
                Vector3::new(0.62, 0.5, 0.34) * r1,
                bone,
                frame,
            );
        }
    }
}

pub(super) fn build(segments: &[Segment], right: bool) -> Surface {
    let mut surface = Surface::default();
    surface.palm();
    for f in 1..5 {
        let mut center = KNUCKLES[f] + OFFSET;
        if !right {
            center.x = -center.x;
        }
        surface.bump(
            center,
            SIZE * (RADII[f][0] / RADII[2][0]),
            0,
            Transform3D::IDENTITY,
        );
    }
    for (index, segment) in segments.iter().enumerate() {
        surface.capsule(segment, index);
    }
    surface
}
