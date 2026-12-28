//! Walking in settled snow: a step in the open names `snow` underfoot and leaves a boot print. The footstep node's
//! `snow_depth` (0..1, set by the game when its weather changes) says how much lies; its `footprints` switches the
//! prints off. The prints are one `MultiMesh` ring under the node, the oldest overwritten.

use std::collections::HashMap;

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::multi_mesh::TransformFormat;
use godot::classes::{
    MultiMesh, MultiMeshInstance3D, PhysicsRayQueryParameters3D, QuadMesh, Shader, ShaderMaterial,
};
use godot::obj::{InstanceId, NewAlloc, NewGd};
use godot::prelude::*;

/// Lighter snow than this changes neither the sound nor the ground.
const MIN_DEPTH: f64 = 0.15;
const PRINTS: i32 = 384;
/// A quad that lies this far above the ground clears the snow drawn on it (`gs_snow_cover.gdshader`'s lift).
const LIFT: f32 = 0.06;
const SKY: f32 = 60.0;
const PRINT_SHADER: &str = "shader_type spatial;
render_mode blend_mix, depth_draw_never, cull_disabled;
float blob(vec2 p, vec2 c, vec2 r) {
	return 1.0 - smoothstep(0.75, 1.05, length((p - c) / r));
}
void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float sole = max(blob(p, vec2(0.0, -0.32), vec2(0.82, 0.56)), blob(p, vec2(0.0, 0.56), vec2(0.66, 0.36)));
	float tread = 0.8 + 0.2 * step(0.45, fract(UV.y * 9.0));
	float rim = max(blob(p, vec2(0.0, -0.32), vec2(0.98, 0.68)), blob(p, vec2(0.0, 0.56), vec2(0.84, 0.46)));
	ALBEDO = mix(vec3(0.86, 0.9, 0.96), vec3(0.42, 0.5, 0.62) * tread, sole);
	ROUGHNESS = 0.9;
	SPECULAR = 0.2;
	ALPHA = max(sole * 0.75, (rim - sole) * 0.3) * COLOR.a;
}
";

#[derive(Default)]
pub(crate) struct SnowSteps {
    prints: Option<Gd<MultiMeshInstance3D>>,
    ray: Option<Gd<PhysicsRayQueryParameters3D>>,
    next: i32,
    /// Where each body's last print is and whether it was the left boot.
    last: HashMap<InstanceId, (Vector3, bool)>,
}

/// What one tick knows about the snow, read off the footstep node.
#[derive(Clone, Copy)]
pub(crate) struct SnowNow {
    pub depth: f64,
    pub footprints: bool,
    pub mask: u32,
}

impl SnowSteps {
    /// What a step of `body` at `at` on `surface` lands on: `snow` when enough lies there in the open. A print is
    /// left on snow.
    pub(crate) fn surface(
        &mut self,
        owner: &mut Gd<Node>,
        now: SnowNow,
        body: &Gd<Node3D>,
        at: Vector3,
        surface: StringName,
    ) -> StringName {
        let snow_ground = surface == "snow";
        if !snow_ground && now.depth < MIN_DEPTH {
            return surface;
        }
        let Some(mut space) = body
            .get_world_3d()
            .and_then(|mut w| w.get_direct_space_state())
        else {
            return surface;
        };
        let rid = body
            .clone()
            .try_cast::<godot::classes::CollisionObject3D>()
            .ok()
            .map(|c| c.get_rid());
        let ray = self
            .ray
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
        ray.set_collision_mask(now.mask);
        ray.set_exclude(&rid.into_iter().collect::<Array<Rid>>());
        ray.set_from(at + Vector3::UP * 1.9);
        ray.set_to(at + Vector3::UP * SKY);
        if !snow_ground && !space.intersect_ray(&*ray).is_empty() {
            return surface;
        }
        if now.footprints {
            ray.set_from(at + Vector3::UP * 0.4);
            ray.set_to(at + Vector3::DOWN * 0.8);
            let hit = space.intersect_ray(&*ray);
            if let (Some(p), Some(n)) = (hit.get("position"), hit.get("normal")) {
                self.print(owner, body.instance_id(), p.to(), n.to());
            }
        }
        StringName::from("snow")
    }

    /// Whether `body` at `at` treads in a rain puddle: one lies there and nothing is overhead.
    pub(crate) fn puddle(&mut self, body: &Gd<Node3D>, at: Vector3, mask: u32) -> bool {
        if !crate::puddle::over(at.x, at.z) {
            return false;
        }
        let Some(mut space) = body
            .get_world_3d()
            .and_then(|mut w| w.get_direct_space_state())
        else {
            return false;
        };
        let rid = body
            .clone()
            .try_cast::<godot::classes::CollisionObject3D>()
            .ok()
            .map(|c| c.get_rid());
        let ray = self
            .ray
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
        ray.set_collision_mask(mask);
        ray.set_exclude(&rid.into_iter().collect::<Array<Rid>>());
        ray.set_from(at + Vector3::UP * 1.9);
        ray.set_to(at + Vector3::UP * 9.0);
        space.intersect_ray(&*ray).is_empty()
    }

    fn print(&mut self, owner: &mut Gd<Node>, who: InstanceId, at: Vector3, normal: Vector3) {
        let (before, left) = self.last.get(&who).copied().unwrap_or((at, false));
        self.last.insert(who, (at, !left));
        let mut ahead = at - before;
        ahead -= normal * ahead.dot(normal);
        // The first step, a teleport or a landing on the spot has no heading of its own.
        if normal.y < 0.6 || ahead.length_squared() < 0.04 || ahead.length_squared() > 25.0 {
            return;
        }
        let ahead = ahead.normalized();
        let side = ahead.cross(normal);
        let Some(mut multi) = self.ring(owner).get_multimesh() else {
            return;
        };
        let offset = if left { -0.11 } else { 0.11 };
        // The quad's own x is across the boot, its y (UV down is -y) runs heel to toe.
        let basis = Basis::from_cols(side * 0.13, ahead * 0.31, normal);
        let origin = at + side * offset + normal * LIFT;
        multi.set_instance_transform(self.next, Transform3D::new(basis, origin));
        multi.set_instance_color(self.next, Color::from_rgba(1.0, 1.0, 1.0, 1.0));
        self.next = (self.next + 1) % PRINTS;
        let shown = multi.get_visible_instance_count();
        if shown < PRINTS && shown < self.next {
            multi.set_visible_instance_count(self.next);
        } else if self.next == 0 {
            multi.set_visible_instance_count(PRINTS);
        }
    }

    fn ring(&mut self, owner: &mut Gd<Node>) -> Gd<MultiMeshInstance3D> {
        if let Some(prints) = self.prints.as_ref().filter(|p| p.is_instance_valid()) {
            return prints.clone();
        }
        let mut shader = Shader::new_gd();
        shader.set_code(PRINT_SHADER);
        let mut material = ShaderMaterial::new_gd();
        material.set_shader(&shader);
        let mut quad = QuadMesh::new_gd();
        quad.set_size(Vector2::ONE);
        quad.set_material(&material);
        let mut multi = MultiMesh::new_gd();
        multi.set_transform_format(TransformFormat::TRANSFORM_3D);
        multi.set_use_colors(true);
        multi.set_mesh(&quad);
        multi.set_instance_count(PRINTS);
        multi.set_visible_instance_count(0);
        let mut prints = MultiMeshInstance3D::new_alloc();
        prints.set_name("Footprints");
        prints.set_multimesh(&multi);
        prints.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        owner.add_child(&prints);
        self.next = 0;
        self.prints = Some(prints.clone());
        prints
    }
}
