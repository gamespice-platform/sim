//! `GSSimConcussion`: the local player's shake from a blast close by, stepped once a frame while it lasts.

#[cfg(feature = "figure")]
use crate::fc_client::views::GSSimFcHurtSwayNode;
use godot::classes::World3D;
use godot::prelude::*;
use gs_sim_present::concussion::{self, Concussion};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimConcussion {
    state: Concussion,
}

#[godot_api]
impl GSSimConcussion {
    #[constant]
    const API: i64 = 1;

    /// A blast [param distance] metres off, felt within [param radius], behind a wall or not ([param covered]), a full one
    /// wearing off over [param seconds]. Answers how hard it hit, 0 to 1.
    #[func]
    fn blast(&mut self, distance: f64, radius: f64, covered: bool, seconds: f64) -> f64 {
        crate::calls::hit("GSSimConcussion.blast");
        let strength = concussion::severity(distance, radius, covered);
        self.state.hit(strength, seconds);
        strength
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimConcussion.clear");
        self.state.clear();
    }

    /// One frame: `[aim yaw step, aim pitch step (radians), mouse sensitivity factor, strength left, gun pitch, gun yaw,
    /// gun roll (degrees)]`.
    #[func]
    fn step(&mut self, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimConcussion.step");
        let s = self.state.step(delta);
        PackedFloat64Array::from(&[
            s.yaw, s.pitch, s.look, s.level, s.gun[0], s.gun[1], s.gun[2],
        ])
    }
}

pub(crate) fn clear_stun(stun: &mut Gd<Object>) {
    stun.set("_owed", &Vector2::ZERO.to_variant());
    if stun.get("level").to::<f64>() > 0.
        && let Ok(mut native) = stun.get("native").try_to::<Gd<GSSimConcussion>>()
    {
        native.bind_mut().clear();
    }
    stun.set("look", &1.0f64.to_variant());
    stun.set("level", &0.0f64.to_variant());
    stun.set("gun", &Vector3::ZERO.to_variant());
}

fn blast(
    stun: &mut Gd<Object>,
    at: Vector3,
    eye: Vector3,
    world: Option<Gd<World3D>>,
    rules: Option<Gd<Object>>,
    mask: i64,
) -> f64 {
    let Some(rules) = rules else { return 0. };
    let Ok(mut native) = stun.get("native").try_to::<Gd<GSSimConcussion>>() else {
        return 0.;
    };
    let force = rules.get("stun").to::<f64>();
    let radius = rules.get("stun_radius").to::<f64>();
    let duration = rules.get("stun_sec").to::<f64>();
    let distance = f64::from(eye.distance_to(at));
    if force <= 0. || radius <= 0. || duration <= 0. || distance >= radius {
        return 0.;
    }
    let covered = world
        .and_then(|w| w.get_direct_space_state())
        .is_some_and(|mut space| {
            let Some(mut ray) =
                godot::classes::PhysicsRayQueryParameters3D::create(at + Vector3::UP * 0.25, eye)
            else {
                return false;
            };
            ray.set_collision_mask(mask as u32);
            !space.intersect_ray(&ray).is_empty()
        });
    let strength = native
        .bind_mut()
        .blast(distance, radius, covered, duration * force);
    let level = stun.get("level").to::<f64>().max(strength);
    stun.set("level", &level.to_variant());
    strength
}

#[godot_api(secondary)]
impl GSSimConcussion {
    #[func]
    fn blast_at(
        mut stun: Gd<Object>,
        at: Vector3,
        eye: Vector3,
        world: Option<Gd<World3D>>,
        rules: Option<Gd<Object>>,
        mask: i64,
    ) -> f64 {
        crate::calls::hit("GSSimConcussion.blast_at");
        blast(&mut stun, at, eye, world, rules, mask)
    }
    #[func]
    fn clear_stun(mut stun: Gd<Object>) {
        crate::calls::hit("GSSimConcussion.clear_stun");
        clear_stun(&mut stun);
    }
}
#[cfg(feature = "figure")]
#[godot_api(secondary)]
impl GSSimFcHurtSwayNode {
    #[func(gd_self)]
    fn concuss(this: Gd<Self>, at: Vector3, mask: i64) -> f64 {
        let mut node = this.upcast::<Node>();
        let Some(mut player) = crate::hurt_sway::local(&node.clone().upcast()) else {
            return 0.;
        };
        if !crate::fc_tick::who::living(&mut player) {
            return 0.;
        }
        let Ok(camera) = player.get("camera").try_to::<Gd<Node3D>>() else {
            return 0.;
        };
        let Ok(mut stun) = node.get("stun").try_to::<Gd<Object>>() else {
            return 0.;
        };
        let strength = blast(
            &mut stun,
            at,
            camera.get_global_position(),
            camera.get_world_3d(),
            node.get("rules").try_to().ok(),
            mask,
        );
        if strength > 0. {
            node.set_process(true);
        }
        strength
    }
}
