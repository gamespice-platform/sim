//! Where a launcher missile's motor sits and how big it is, set once as `GSSimRoundView::bind` takes a new round: FC's
//! `fc_projectile_view.gd` makes the flame, light and smoke for its 0.44 m rocket.

use godot::classes::{CpuParticles3D, MeshInstance3D, Node, Node3D, OmniLight3D, cpu_particles_3d};
use godot::prelude::*;

/// Marks a pooled round's smoke as already sized.
const SIZED: &str = "gs_motor_sized";

/// [flame scale, smoke puff scale] for the missile model named [param part]: a guided missile's motor is bigger than a
/// rocket grenade's, and a recoilless rifle's shell only carries a tracer.
fn size_of(part: &str) -> (f32, f32) {
    let file = part.rsplit('/').next().unwrap_or(part);
    match file.strip_suffix(".glb").unwrap_or(file) {
        "heat84_round" => (0.45, 0.4),
        "m74_round" => (0.75, 0.8),
        "javelin_missile" => (1.6, 1.25),
        "stinger_missile" => (1.25, 1.2),
        _ => (1.0, 1.0),
    }
}

/// Moves the motor under [param node] to the tail of its `Missile` child (centred on its middle, nose toward -Z) and
/// sizes it. Answers the tail's distance behind the middle, or `None` when there is no missile to measure.
pub(crate) fn fit(node: &Gd<Node3D>, trail: Gd<Node3D>, least: f64) -> Option<f64> {
    let missile = node.try_get_node_as::<Node3D>("Missile")?;
    let found = crate::mesh_bounds::measure(
        &missile.clone().upcast::<Node>(),
        Transform3D::IDENTITY,
        Aabb::default(),
    );
    if !found.has_volume() {
        return None;
    }
    let tail = found.position.z + found.size.z;
    let part = missile
        .try_get_node_as::<Node>("Body")
        .filter(|b| b.has_meta("part"))
        .map_or_else(String::new, |b| b.get_meta("part").to_string());
    let (flame, puff) = size_of(&part);
    for child in node.get_children().iter_shared() {
        match child.try_cast::<OmniLight3D>() {
            Ok(mut light) => set_z(&mut light.clone().upcast::<Node3D>(), tail),
            Err(other) => {
                if let Ok(mesh) = other.try_cast::<MeshInstance3D>() {
                    let mut mesh = mesh.upcast::<Node3D>();
                    set_z(&mut mesh, tail);
                    mesh.set_scale(Vector3::splat(flame));
                }
            }
        }
    }
    set_z(&mut trail.clone(), tail + least as f32);
    if let Ok(mut smoke) = trail.try_cast::<CpuParticles3D>()
        && !smoke.has_meta(SIZED)
    {
        let which = cpu_particles_3d::Parameter::SCALE;
        let (from, to) = (smoke.get_param_min(which), smoke.get_param_max(which));
        smoke.set_param_max(which, to * puff);
        smoke.set_param_min(which, from * puff);
        smoke.set_meta(SIZED, &true.to_variant());
    }
    Some(f64::from(tail))
}

fn set_z(node: &mut Gd<Node3D>, z: f32) {
    let mut at = node.get_position();
    at.z = z;
    node.set_position(at);
}

#[cfg(test)]
mod tests {
    use super::size_of;

    #[test]
    fn a_missile_is_sized_by_its_model() {
        assert_eq!(size_of("res://a/models/javelin_missile.glb"), (1.6, 1.25));
        assert_eq!(size_of("res://a/models/pg7v_round.glb"), (1.0, 1.0));
        assert_eq!(size_of(""), (1.0, 1.0));
    }
}
