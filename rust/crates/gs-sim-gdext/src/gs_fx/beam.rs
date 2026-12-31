//! `GSSimFxBeam`: the glowing tube of a `GSFxBeam`. It sits under that node, places it between two points and ages by
//! itself; a zap fades and frees the node, a held one hides it when nobody has moved it for a moment.

use godot::classes::base_material_3d::{BlendMode, ShadingMode, Transparency};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{CylinderMesh, IMeshInstance3D, MeshInstance3D, Node3D, StandardMaterial3D};
use godot::prelude::*;

/// How long a held beam stays without being moved.
const HOLD_GRACE: f64 = 0.15;

#[derive(GodotClass)]
#[class(base = MeshInstance3D, init)]
pub struct GSSimFxBeam {
    #[var]
    #[init(val = Color::from_rgb(0.45, 0.8, 1.0))]
    colour: Color,
    #[var]
    #[init(val = 0.08)]
    width: f64,
    #[var]
    #[init(val = 0.25)]
    lifetime: f64,
    #[var]
    held: bool,
    age: f64,
    seed: f64,
    paint: Option<Gd<StandardMaterial3D>>,
    _base: Base<MeshInstance3D>,
}

impl GSSimFxBeam {
    fn holder(&self) -> Option<Gd<Node3D>> {
        self.base().get_parent()?.try_cast::<Node3D>().ok()
    }
}

#[godot_api]
impl IMeshInstance3D for GSSimFxBeam {
    fn ready(&mut self) {
        let mut paint = StandardMaterial3D::new_gd();
        paint.set_shading_mode(ShadingMode::UNSHADED);
        paint.set_transparency(Transparency::ALPHA);
        paint.set_blend_mode(BlendMode::ADD);
        paint.set_albedo(self.colour);
        let mut tube = CylinderMesh::new_gd();
        tube.set_top_radius(0.5);
        tube.set_bottom_radius(0.5);
        tube.set_height(1.0);
        tube.set_radial_segments(6);
        tube.set_rings(1);
        self.seed = godot::global::randf() * 10.0;
        let mut me = self.base_mut();
        me.set_mesh(&tube);
        me.set_material_override(&paint);
        me.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        drop(me);
        self.paint = Some(paint);
    }

    fn process(&mut self, delta: f64) {
        self.age += delta;
        let Some(mut holder) = self.holder() else {
            return;
        };
        if self.held {
            if self.age > HOLD_GRACE {
                holder.set_visible(false);
            }
            return;
        }
        let left = 1.0 - self.age / self.lifetime.max(0.01);
        if left <= 0.0 {
            holder.queue_free();
            return;
        }
        let flicker = 0.75 + 0.25 * ((self.age + self.seed) * 90.0).sin();
        #[allow(clippy::cast_possible_truncation)] // a colour
        let shown = Color {
            a: (left * flicker) as f32,
            ..self.colour
        };
        if let Some(paint) = &mut self.paint {
            paint.set_albedo(shown);
        }
    }
}

#[godot_api]
impl GSSimFxBeam {
    /// Lays the beam between two points in the world; hidden when they are one.
    #[func]
    pub(crate) fn set_ends(&mut self, from: Vector3, to: Vector3) {
        crate::calls::hit("GSSimFxBeam.set_ends");
        let Some(mut holder) = self.holder() else {
            return;
        };
        let d = to - from;
        let length = d.length();
        if f64::from(length) < 0.01 {
            holder.set_visible(false);
            return;
        }
        holder.set_visible(true);
        if self.held {
            self.age = 0.0;
        }
        let up = d / length;
        let other = if up.y.abs() < 0.95 {
            Vector3::UP
        } else {
            Vector3::RIGHT
        };
        let side = up.cross(other).normalized();
        holder.set_global_transform(Transform3D::new(
            Basis::from_cols(side, up, side.cross(up)),
            (from + to) * 0.5,
        ));
        #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
        let width = self.width as f32;
        self.base_mut()
            .set_scale(Vector3::new(width, length, width));
    }
}
