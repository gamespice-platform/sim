//! A death's figure, reaction and velocity become a posed body in the yard.
use super::{GSSimRagdollBodies, live::BODY, meshes, part, scan};
use crate::ragdoll::crossing;
use crate::stock::Stock;
use godot::classes::{
    AnimationPlayer, Node, Node3D, PhysicsRayQueryParameters3D, RandomNumberGenerator, Script,
    Skeleton3D,
};
use godot::prelude::*;
type Obj = Gd<Object>;
type Body = Gd<Node3D>;

fn create(path: &str) -> Option<Obj> {
    try_load::<Script>(path)
        .ok()?
        .call("new", &[])
        .try_to()
        .ok()
}

fn limp() -> Option<Obj> {
    let mut reaction = create("res://addons/gs_player_char/core/gs_player_death_reaction.gd")?;
    reaction.set("id", &StringName::from("limp").to_variant());
    reaction.set("display_name", &GString::from("Limp").to_variant());
    reaction.set("weight", &4.0.to_variant());
    reaction.set("land_sound", &StringName::from("ragdoll.thud").to_variant());
    reaction.set("clip", &StringName::from("ual_knockback").to_variant());
    Some(reaction)
}

fn flight(script: &Gd<Script>, body: &mut Body, rules: &Obj, feet: Vector3) {
    if !script.get("air_loose").booleanize() {
        return;
    }
    let reaction = body.get("reaction").to::<Obj>();
    let pose = reaction.get("pose").to::<i64>();
    let thrown = rules.get("exaggerate").booleanize()
        && pose == 3
        && reaction.get("launch_up").to::<f64>() > 0.0;
    let Some(mut space) = body.get_world_3d().and_then(|w| w.get_direct_space_state()) else {
        return;
    };
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_collision_mask(rules.get("collision_mask").to::<i64>() as u32);
    let floor = crossing(
        &mut space,
        &mut ray,
        feet + Vector3::UP * 0.4,
        feet + Vector3::DOWN * 20.0,
    );
    let drop = floor.map_or(20.0, |(p, _)| (feet.y - p.y).max(0.0));
    let falling = thrown || drop > 0.5;
    body.set("_air_drop", &drop.to_variant());
    body.set("_in_flight", &falling.to_variant());
    body.set(
        "_limb_weight",
        &if falling {
            script.get("air_weight")
        } else {
            1.0.to_variant()
        },
    );
    body.set("_air_plant", &(falling && pose == 1).to_variant());
    if falling
        && matches!(pose, 1 | 2)
        && let Some(limp) = limp()
    {
        body.set("reaction", &limp.to_variant());
    }
}

fn sample(
    sk: &mut Gd<Skeleton3D>,
    at: f64,
    length: f64,
    rate: f64,
    mut seek: impl FnMut(f64),
) -> PackedVector3Array {
    const STEP: f64 = 1.0 / 60.0;
    let count = sk.get_bone_count();
    let held = (0..count)
        .map(|bone| sk.get_bone_pose(bone))
        .collect::<Vec<_>>();
    let start = at.min(length - STEP).max(0.0);
    seek(start);
    let before = (0..count)
        .map(|bone| sk.get_bone_global_pose(bone).origin)
        .collect::<Vec<_>>();
    seek(start + STEP);
    let basis = sk.get_global_basis();
    let mut speeds = PackedVector3Array::new();
    for bone in 0..count {
        let moved = sk.get_bone_global_pose(bone).origin - before[bone as usize];
        speeds.push(basis * moved * (rate / STEP) as f32);
    }
    seek(at);
    for (bone, pose) in held.into_iter().enumerate() {
        sk.set_bone_pose(bone as i32, pose);
    }
    speeds
}

fn bone_speeds(figure: &Obj) -> PackedVector3Array {
    let Ok(mut sk) = figure.get("_skeleton").try_to::<Gd<Skeleton3D>>() else {
        return PackedVector3Array::new();
    };
    #[cfg(feature = "clips")]
    if let Ok(mut clips) = figure
        .get("_clips")
        .try_to::<Gd<crate::clips::GSSimClipPlayer>>()
    {
        let mut clips = clips.bind_mut();
        if clips.current_animation().is_empty() {
            return PackedVector3Array::new();
        }
        return sample(
            &mut sk,
            clips.current_animation_position(),
            clips.current_animation_length(),
            f64::from(clips.get_speed_scale()),
            |time| clips.seek(time, true),
        );
    }
    let Ok(mut anim) = figure.get("_anim").try_to::<Gd<AnimationPlayer>>() else {
        return PackedVector3Array::new();
    };
    if anim.get_current_animation().is_empty() {
        return PackedVector3Array::new();
    }
    sample(
        &mut sk,
        anim.get_current_animation_position(),
        anim.get_current_animation_length(),
        f64::from(anim.get_speed_scale()),
        |time| anim.seek_ex(time).update(true).done(),
    )
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn bone_speeds(figure: Obj) -> PackedVector3Array {
        bone_speeds(&figure)
    }
}

fn motion(script: &Gd<Script>, body: &mut Body, figure: &Body, mesh: &Gd<Node>) {
    let mut at = Some(mesh.clone());
    while let Some(mut node) = at {
        if node.has_method("bone_speeds") {
            static FIGURE: Stock = Stock::new(
                "gs_humanoid_figure_native.gd",
                &[
                    "bone_speeds",
                    "death_clip",
                    "_current_clip",
                    "_clip_length",
                    "_clip_rate",
                    "_clip_position",
                    "_seek_clip",
                ],
            );
            let native = FIGURE.extends(&node) && FIGURE.own(&node) == 0;
            let speeds = if native {
                bone_speeds(&node.clone().upcast()).to_variant()
            } else {
                node.call("bone_speeds", &[])
            };
            body.set("_bone_speeds", &speeds);
            let clip = body
                .get("reaction")
                .to::<Obj>()
                .get("clip")
                .to::<StringName>();
            if script.get("clip_drive").booleanize()
                && !clip.is_empty()
                && node.has_method("death_clip")
            {
                let value = if native {
                    node.get("_anim")
                        .try_to::<Gd<AnimationPlayer>>()
                        .ok()
                        .filter(|p| p.has_animation(&clip))
                        .and_then(|p| p.get_animation(&clip))
                        .to_variant()
                } else {
                    node.call("death_clip", vslice![clip])
                };
                body.set("_clip", &value);
            }
            break;
        }
        if node.instance_id() == figure.instance_id() {
            break;
        }
        at = node.get_parent();
    }
}

pub(super) fn build(
    script: &Gd<Script>,
    mut figure: Body,
    mut world: Gd<Node>,
    rules: Obj,
    reaction: Option<Obj>,
    death: Option<Obj>,
    velocity: Vector3,
) -> Option<Body> {
    if !figure.is_inside_tree() {
        return None;
    }
    let mut style = rules.get("style").to::<i64>();
    if style == 3 {
        figure.set_visible(false);
        return None;
    }
    if !rules.get("enabled").booleanize() {
        style = 2;
    }
    let root = figure.clone().upcast::<Node>();
    let mut visible = meshes(&root, false);
    if visible.is_empty() {
        visible = meshes(&root, true);
    }
    if visible.is_empty() {
        return None;
    }
    let reaction = reaction.or_else(limp)?;
    let mut death =
        death.or_else(|| create("res://addons/gs_player_char/core/gs_player_death.gd"))?;
    if !death.get("direction").to::<Vector3>().is_finite() {
        death.set("direction", &Vector3::ZERO.to_variant());
    }
    if !death.get("damage").to::<f64>().is_finite() {
        death.set("damage", &0.0.to_variant());
    }
    let mut made = script.clone().call("new", &[]).try_to::<Body>().ok()?;
    made.set_name("Ragdoll");
    made.set("rules", &rules.to_variant());
    made.set("reaction", &reaction.to_variant());
    made.set("death", &death.to_variant());
    made.get("_rng")
        .to::<Gd<RandomNumberGenerator>>()
        .set_seed(death.get("roll_seed").to::<i64>() as u64);
    let feet = figure.get_global_position();
    made.set("_anchor", &(feet + Vector3::UP * 0.9).to_variant());
    world.add_child(&made);
    if style == 0 {
        flight(script, &mut made, &rules, feet);
    }
    let skinned = scan::skinned(&visible);
    if !skinned.is_empty() {
        motion(script, &mut made, &figure, &skinned.at(0).upcast());
        super::skeleton::copy(&mut made, &skinned);
        for mesh in skinned.iter_shared() {
            if let Some(i) = visible.find(&mesh, None) {
                visible.remove(i);
            }
        }
    }
    let mut roles = made.get("_source_roles").to::<VarDictionary>();
    let mut torso = !made.get("_skel").is_nil();
    for mesh in visible.iter_shared() {
        let role = scan::role_of(&root, &mesh.clone().upcast());
        roles.set(&mesh, role);
        torso |= role == 0;
    }
    if style == 0 && !torso {
        style = 1;
    }
    made.set("style", &style.to_variant());
    let mut forward = -figure.get_global_transform().basis.col_c();
    forward.y = 0.0;
    let big = forward.x.abs().max(forward.z.abs());
    let forward = if forward.is_finite() && big >= 0.01 {
        (forward / big).normalized()
    } else {
        Vector3::FORWARD
    };
    let velocity = if velocity.is_finite() {
        velocity
    } else {
        Vector3::ZERO
    };
    let plant = style == 0 && made.get("reaction").to::<Obj>().get("pose").to::<i64>() == 1;
    if style == 0 && !plant {
        part::jointed(&mut made, &scan::groups(&root, &visible));
    } else {
        part::one(&mut made, &visible, &figure, style != 2);
        if plant {
            made.set("_jointed_on_land", &true.to_variant());
        }
    }
    if style == 2 {
        super::push::topple(&mut made, forward);
    } else {
        super::push::drive(&mut made, forward, velocity);
        if style == 0 && !plant {
            super::push::animation(&made);
            if !made.get("_in_flight").booleanize() {
                super::drive::clip(&mut made);
            }
        }
    }
    figure.set_visible(false);
    super::skeleton::pose(&mut made);
    let sound = made
        .get("reaction")
        .to::<Obj>()
        .get("start_sound")
        .to::<StringName>();
    if !sound.is_empty() {
        made.call_deferred(
            "emit_signal",
            vslice!["sound", sound, feet + Vector3::UP, 1.0],
        );
    }
    Some(made)
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func]
    fn build(
        figure: Option<Body>,
        world: Option<Gd<Node>>,
        rules: Option<Obj>,
        reaction: Option<Obj>,
        death: Option<Obj>,
        velocity: Vector3,
    ) -> Option<Body> {
        build(
            &try_load::<Script>(BODY).ok()?,
            figure?,
            world?,
            rules?,
            reaction,
            death,
            velocity,
        )
    }
}
