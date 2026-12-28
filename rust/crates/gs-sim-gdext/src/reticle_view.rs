//! `GSSimReticle`: the ray through an aimed scope's or optic's reticle, once a drawn frame. A child of fc-weapons'
//! `AwScopeOverlay`: it writes the view model's `reticle_ray` (camera space, zero when the shot goes along the camera) for
//! the game to fire along, and turns the lens camera down it so the glass shows what a bullet reaches.

use godot::builtin::AnyDictionary;
use godot::classes::{Camera3D, INode, Node, Node3D};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = Node)]
pub struct GSSimReticle {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimReticle {
    fn init(base: Base<Node>) -> Self {
        Self { base }
    }

    fn ready(&mut self) {
        // After whoever follows the overlay this frame.
        self.base_mut().set_process_priority(1000);
    }

    fn process(&mut self, _delta: f64) {
        self.solve();
    }
}

#[godot_api]
impl GSSimReticle {
    /// The frame's work at once, for a script that follows the overlay with no frame between (a suite).
    #[func]
    fn aim(&mut self) {
        crate::calls::hit("GSSimReticle.aim");
        self.solve();
    }
}

impl GSSimReticle {
    fn solve(&mut self) {
        let Some(overlay) = self.base().get_parent() else {
            return;
        };
        let id = overlay.get("_down_view").try_to::<i64>().unwrap_or(0);
        if id == 0 {
            return;
        }
        let Ok(mut view) = Gd::<Node3D>::try_from_instance_id(InstanceId::from_i64(id)) else {
            return;
        };
        let camera = view
            .get_parent()
            .and_then(|p| p.try_cast::<Camera3D>().ok())
            .filter(|c| c.is_inside_tree());
        let ray = camera.map_or(Vector3::ZERO, |c| ray_of(&overlay, &mut view, &c));
        view.set("reticle_ray", &ray.to_variant());
        if ray != Vector3::ZERO {
            turn_lens(&overlay, ray);
        }
    }
}

fn float(of: &Gd<impl Inherits<Object>>, name: &str) -> f64 {
    of.clone()
        .upcast::<Object>()
        .get(name)
        .try_to()
        .unwrap_or(0.0)
}

/// The reticle's direction in the camera's space: a scope body's eyepiece, a flat lens's centre on screen, or a fitted
/// optic's front sight. Zero on the way in, at the hip and on iron sights.
fn ray_of(overlay: &Gd<Node>, view: &mut Gd<Node3D>, camera: &Gd<Camera3D>) -> Vector3 {
    if float(view, "_aim_fraction") < 0.9 {
        return Vector3::ZERO;
    }
    if !view.call("has_scope", &[]).booleanize() {
        let dressed = view
            .get("_dressed")
            .try_to::<AnyDictionary>()
            .unwrap_or_default();
        if !dressed.contains_key("line") {
            return Vector3::ZERO;
        }
        let points = view
            .call("sight_points", &[])
            .try_to::<AnyDictionary>()
            .unwrap_or_default();
        return points
            .get("front")
            .and_then(|v| v.try_to::<Vector3>().ok())
            .map_or(Vector3::ZERO, |front| {
                (view.get_transform() * front).normalized_or_zero()
            });
    }
    let size = overlay
        .get("size")
        .try_to::<Vector2>()
        .unwrap_or(Vector2::ZERO);
    if float(overlay, "fraction") <= 0.0 || size.x <= 0.0 || size.y <= 0.0 {
        return Vector3::ZERO;
    }
    if let Ok(mut body) = overlay.get("_body_view").try_to::<Gd<Object>>() {
        let points = body
            .call("scope_ocular_points", &[])
            .try_to::<AnyDictionary>()
            .unwrap_or_default();
        if let Some(centre) = points
            .get("centre")
            .and_then(|v| v.try_to::<Vector3>().ok())
        {
            return (camera.get_global_transform().affine_inverse() * centre).normalized_or_zero();
        }
    }
    let lens = float(overlay, "mode") as i64 == 1;
    let circle = float(overlay, if lens { "lens_circle" } else { "circle" });
    let motion = overlay
        .get("motion")
        .try_to::<Vector2>()
        .unwrap_or(Vector2::ZERO);
    let centre = size * 0.5
        + motion
            * (f64::from(size.x.min(size.y)) * 0.5 * float(overlay, "lens_scale") * circle) as f32;
    let Some(viewport) = camera.get_viewport() else {
        return Vector3::ZERO;
    };
    camera.project_local_ray_normal(centre / size * viewport.get_visible_rect().size)
}

/// The lens camera looks down the reticle's ray instead of down the eye's axis.
fn turn_lens(overlay: &Gd<Node>, ray: Vector3) {
    let (Ok(source), Ok(mut lens)) = (
        overlay.get("_source").try_to::<Gd<Camera3D>>(),
        overlay.get("_cam").try_to::<Gd<Camera3D>>(),
    ) else {
        return;
    };
    let axis = Vector3::FORWARD.cross(ray);
    let turn = if axis.length_squared() > 1e-12 {
        Basis::from_axis_angle(axis.normalized(), Vector3::FORWARD.angle_to(ray))
    } else {
        Basis::IDENTITY
    };
    lens.set_global_transform(
        source.get_global_transform() * Transform3D::new(turn, Vector3::ZERO),
    );
}
