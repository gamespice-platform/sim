//! An illumination round's flare: a warm light and its bright core, sinking under its chute, then gone.

use godot::classes::base_material_3d::ShadingMode;
use godot::classes::{DisplayServer, MeshInstance3D, OmniLight3D, SphereMesh, StandardMaterial3D};
use godot::prelude::*;

use crate::flights::GSSimFlights;

#[godot_api(secondary)]
impl GSSimFlights {
    /// Lights a flare under `parent`, `height` over `at`, which sinks to `end_height` over `seconds` and frees itself.
    /// Nothing on a headless process.
    #[func]
    pub(crate) fn flare(
        &self,
        mut parent: Gd<Node>,
        at: Vector3,
        height: f32,
        end_height: f32,
        seconds: f64,
    ) {
        crate::calls::hit("GSSimFlights.flare");
        if DisplayServer::singleton().get_name() == "headless" {
            return;
        }
        let mut light = OmniLight3D::new_alloc();
        light.set_color(Color::from_rgb(1.0, 0.86, 0.62));
        light.set_param(godot::classes::light_3d::Param::ENERGY, 6.0);
        light.set_param(godot::classes::light_3d::Param::RANGE, 60.0);
        light.set_param(godot::classes::light_3d::Param::ATTENUATION, 0.6);
        let mut glow = StandardMaterial3D::new_gd();
        glow.set_shading_mode(ShadingMode::UNSHADED);
        glow.set_albedo(Color::from_rgb(1.0, 0.95, 0.8));
        let mut ball = SphereMesh::new_gd();
        ball.set_radius(0.2);
        ball.set_height(0.4);
        ball.set_material(&glow);
        let mut core = MeshInstance3D::new_alloc();
        core.set_mesh(&ball);
        light.add_child(&core);
        parent.add_child(&light);
        light.set_global_position(at + Vector3::UP * height);
        let mut fall = light.create_tween();
        let end = (at + Vector3::UP * end_height).to_variant();
        fall.tween_property(&light, "global_position", &end, seconds);
        fall.tween_callback(&light.callable("queue_free"));
    }
}
