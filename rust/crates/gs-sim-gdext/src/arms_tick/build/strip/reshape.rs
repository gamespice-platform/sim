//! Apply the sleeve fit, taper and girth to the bind-space arm segments.
use super::{Rig, Skel, SkinRef, at, bind};
use godot::classes::mesh::ArrayType;
use godot::prelude::*;

#[derive(Clone, Copy)]
struct Arm {
    side: usize,
    fore: bool,
    start: Vector3,
    axis: Vector3,
}

impl Arm {
    fn fraction(self, point: Vector3) -> f32 {
        (point - self.start).dot(self.axis) / self.axis.length_squared()
    }
    fn project(self, point: Vector3, t: f32, factor: f32) -> Vector3 {
        let on = self.start + self.axis * t;
        on + (point - on) * factor
    }
}

fn smooth(t: f32, high: f32) -> f32 {
    let t = ((t - 0.1) / (high - 0.1)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn arm(sk: &Skel, skin: &SkinRef, i: i32) -> Option<Arm> {
    let bone = bind(sk, skin, i);
    if bone < 0 || bone >= sk.get_bone_count() {
        return None;
    }
    let name = sk.get_bone_name(bone).to_string();
    let fore = name.starts_with("LowerArm.");
    if !fore && !name.starts_with("UpperArm.") {
        return None;
    }
    let side = usize::from(name.ends_with(".R"));
    let suffix = if side == 1 { ".R" } else { ".L" };
    let next = if fore { "Middle1" } else { "LowerArm" };
    let start = skin.get_bind_pose(i).affine_inverse().origin;
    let axis = at(sk, skin, &format!("{next}{suffix}"))? - start;
    (axis.length_squared() >= 0.00000001).then_some(Arm {
        side,
        fore,
        start,
        axis,
    })
}

pub(super) fn arms(
    rig: &Rig,
    arrays: &mut VarArray,
    vertices: &mut PackedVector3Array,
    sk: &Skel,
    skin: &SkinRef,
    dominant: &[i32],
) {
    let fit = rig.get("sleeve_fit").booleanize() && rig.get("real_hands").booleanize();
    let taper = rig.get("forearm_taper").to::<f32>().clamp(0.3, 1.5);
    let girth = rig.get("arm_girth").to::<f32>().clamp(0.5, 2.5);
    if !fit && taper == 1.0 && girth == 1.0 {
        return;
    }
    let bones = (0..skin.get_bind_count())
        .map(|i| arm(sk, skin, i))
        .collect::<Vec<_>>();
    let mut rings = [[(0.0f32, 0usize); 2]; 2];
    let mut points = Vec::new();
    let mut colours = PackedColorArray::new();
    if fit {
        colours.resize(vertices.len());
        colours.as_mut_slice().fill(Color::WHITE);
    }
    for (i, &bone) in dominant.iter().enumerate() {
        let Some(arm) = bones.get(bone as usize).copied().flatten() else {
            continue;
        };
        let point = vertices[i];
        let t = arm.fraction(point);
        points.push((i, arm, t));
        if fit && arm.fore {
            colours[i] = Color::from_rgba(1., 0., 0., t.clamp(0., 1.));
            if t < 0.4 || (t > 0.55 && t < 0.7) {
                let ring = &mut rings[arm.side][usize::from(t >= 0.4)];
                ring.0 += (point - arm.start - arm.axis * t).length();
                ring.1 += 1;
            }
        }
    }
    for (i, arm, t) in points {
        let mut point = vertices[i];
        let [(elbow, n), (wrist, m)] = rings[arm.side];
        if fit && n > 0 && m > 0 {
            let elbow = (0.055 / (elbow / n as f32).max(0.001)).clamp(0.2, 1.5);
            let wrist = (0.034 / (wrist / m as f32).max(0.001)).clamp(0.2, 1.5);
            let scale = if arm.fore {
                elbow + (wrist - elbow) * smooth(t, 0.55)
            } else {
                elbow
            };
            point = arm.project(point, t.clamp(0., 1.), scale);
        }
        if arm.fore && taper != 1.0 {
            let t = arm.fraction(point);
            point = arm.project(point, t, 1. + (taper - 1.) * smooth(t, 0.8));
        }
        if girth != 1.0 {
            point = arm.project(point, arm.fraction(point).clamp(0., 1.), girth);
        }
        vertices[i] = point;
    }
    if fit {
        arrays.set(ArrayType::COLOR.ord() as usize, &colours.to_variant());
    }
}
