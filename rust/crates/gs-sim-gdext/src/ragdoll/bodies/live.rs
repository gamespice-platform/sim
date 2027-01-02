//! Body cap, shot impulse and the handoff to the shared ragdoll tick.
use super::GSSimRagdollBodies;
use crate::any_dict::AnyPush as _;
use crate::ragdoll::{GSSimRagdollPose, crossing, drop::cap, yard::GSSimRagdollYard};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{
    BoxShape3D, CollisionShape3D, MeshInstance3D, Node, Node3D, PhysicsRayQueryParameters3D,
    RigidBody3D, Script,
};
use godot::prelude::*;
type Obj = Gd<Object>;
type Body = Gd<Node3D>;
static YARD: Stock = Stock::new("gs_player_ragdolls.gd", &["spawn", "live"]);
pub(super) const BODY: &str = "res://addons/gs_player_char/nodes/gs_player_ragdoll.gd";

pub(crate) fn stock(yard: &Obj) -> bool {
    YARD.extends(yard) && YARD.own(yard) == 0
}

pub(crate) fn spawn(yard: &mut Obj, figure: &Body, death: &Obj, velocity: Vector3) -> Variant {
    if stock(yard)
        && let Ok(native) = yard.get("_body_native").try_to::<Gd<GSSimRagdollBodies>>()
        && let Ok(parent) = yard.clone().try_cast::<Node3D>()
    {
        return GSSimRagdollBodies::spawn(
            native,
            parent,
            Some(figure.clone()),
            Some(death.clone()),
            velocity,
        )
        .to_variant();
    }
    yard.call("spawn", vslice![*figure, *death, velocity])
}

pub(crate) fn live(yard: &Obj) -> AnyArray {
    let mut bodies = yard.get("_live").to::<AnyArray>();
    for i in (0..bodies.len()).rev() {
        if !bodies
            .at(i)
            .try_to::<Gd<Node>>()
            .is_ok_and(|n| n.is_instance_valid() && !n.is_queued_for_deletion())
        {
            bodies.remove(i);
        }
    }
    bodies
}

fn parts(body: &Body) -> AnyArray {
    body.get("_parts").to()
}

pub(crate) fn nodes(body: &Obj) -> Array<Body> {
    let mut nodes = Array::new();
    for part in body.get("_parts").to::<AnyArray>().iter_shared() {
        if let Ok(part) = part.try_to::<Obj>()
            && let Ok(node) = part.get("body").try_to::<Body>()
        {
            nodes.push(&node);
        }
    }
    nodes
}

fn bounds(part: &Obj, node: &Body, skinned: bool) -> f32 {
    let mut low = f32::INFINITY;
    let pose = node.get_global_transform();
    for child in node.get_children().iter_shared() {
        if let Ok(shape) = child.try_cast::<CollisionShape3D>()
            && let Some(box_) = shape
                .get_shape()
                .and_then(|s| s.try_cast::<BoxShape3D>().ok())
        {
            let size = box_.get_size();
            low = low.min(
                (pose * Aabb::new(shape.get_position() - size * 0.5, size))
                    .position
                    .y,
            );
        }
    }
    if low.is_finite() {
        return low;
    }
    if skinned {
        let size = part.get("size").to::<Vector3>();
        return (pose * Aabb::new(part.get("local_centre").to::<Vector3>() - size * 0.5, size))
            .position
            .y;
    }
    for copy in part.get("copies").to::<AnyArray>().iter_shared() {
        if let Ok(mesh) = copy.try_to::<Gd<MeshInstance3D>>()
            && let Some(resource) = mesh.get_mesh()
        {
            low = low.min(
                (mesh.get_global_transform() * resource.get_aabb())
                    .position
                    .y,
            );
        }
    }
    low
}

pub(crate) fn expire(body: &mut Body, seconds: f64) {
    if body.get("expiring").booleanize() {
        return;
    }
    body.set("expiring", &true.to_variant());
    let fade_from = body.get("age");
    body.set("_fade_from", &fade_from);
    body.set("_fade_len", &seconds.to_variant());
    let skinned = !body.get("_skel").is_nil();
    let parts = parts(body);
    let mut pivot = Vector3::ZERO;
    let mut low = f32::INFINITY;
    for part in parts.iter_shared() {
        let part = part.to::<Obj>();
        let node = part.get("body").to::<Body>();
        pivot += node.get_global_transform() * part.get("local_centre").to::<Vector3>();
        low = low.min(bounds(&part, &node, skinned));
    }
    pivot /= parts.len().max(1) as f32;
    pivot.y = low;
    body.set("_fade_pivot", &pivot.to_variant());
}

fn wake(body: &mut Body) {
    if body.get("style").to::<i64>() == 2 {
        return;
    }
    for part in parts(body).iter_shared() {
        if let Ok(mut rb) = part.to::<Obj>().get("body").try_to::<Gd<RigidBody3D>>() {
            rb.set_freeze_enabled(false);
        }
    }
    body.set("settled", &false.to_variant());
    body.set("_still_for", &0.0.to_variant());
    if body.get("_armed").booleanize()
        && let Ok(mut pose) = body.get("_poser").try_to::<Gd<GSSimRagdollPose>>()
    {
        pose.bind_mut().stir();
    }
    let sim_from = body.get("age");
    body.set("_sim_from", &sim_from);
}

fn open(parent: &mut Body, script: Gd<Script>) -> Gd<Node> {
    let mut yard = GSSimRagdollYard::new_alloc();
    yard.set_name("RagdollYard");
    yard.bind_mut().open(
        script,
        try_load::<Script>("res://addons/gs_core/profile/gs_frame_cost.gd").ok(),
    );
    parent.call("add_child", vslice![yard, false, 2i64]);
    parent.set("_yard", &yard.to_variant());
    yard.upcast()
}

#[godot_api(secondary)]
impl GSSimRagdollBodies {
    #[func(gd_self)]
    fn spawn(
        this: Gd<Self>,
        mut yard: Body,
        figure: Option<Body>,
        death: Option<Obj>,
        velocity: Vector3,
    ) -> Option<Body> {
        let figure = figure?;
        let rules = yard.get("rules").try_to::<Obj>().ok()?;
        let bodies = live(&yard.clone().upcast());
        let limit = cap(&yard, &rules);
        if limit > 0 {
            let standing = bodies
                .iter_shared()
                .filter_map(|value| value.try_to::<Body>().ok())
                .filter(|body| !body.get("expiring").booleanize())
                .collect::<Vec<_>>();
            let count = standing.len().saturating_sub(limit - 1);
            for mut body in standing.into_iter().take(count) {
                expire(&mut body, 0.3);
            }
        }
        let mut reaction = Variant::nil();
        if let Some(death) = &death
            && let Ok(reactions) = yard.get("reactions").try_to::<Obj>()
        {
            let id = death.get("reaction");
            for item in reactions.get("_list").to::<AnyArray>().iter_shared() {
                if item.to::<Obj>().get("id") == id {
                    reaction = item;
                    break;
                }
            }
        }
        let script = try_load::<Script>(BODY).ok()?;
        let mut made = super::build::build(
            &script,
            figure,
            yard.clone().upcast(),
            rules,
            reaction.try_to().ok(),
            death,
            velocity,
        )?;
        made.connect("sound", &this.callable("sound").bindv(&varray![&yard]));
        let mut bodies = bodies;
        bodies.push(&made.to_variant());
        let mut tick = yard
            .get("_yard")
            .try_to::<Gd<Node>>()
            .unwrap_or_else(|_| open(&mut yard, script));
        tick.call_deferred("add", vslice![made]);
        yard.emit_signal("spawned", vslice![made]);
        Some(made)
    }

    #[func]
    fn sound(&self, id: StringName, at: Vector3, strength: f64, mut yard: Body) {
        yard.emit_signal("sound", vslice![id, at, strength]);
        let play = yard.get("sound_fn").to::<Callable>();
        if play.is_valid() {
            play.callv(&varray![&id, at, strength]);
        }
    }

    #[func]
    fn reap(yard: Body) {
        live(&yard.upcast());
    }

    #[func]
    fn wake(mut body: Body) {
        wake(&mut body);
    }

    #[func]
    fn expire(mut body: Body, seconds: f64) {
        expire(&mut body, seconds);
    }

    #[func]
    fn shoot(
        yard: Body,
        point: Vector3,
        direction: Vector3,
        impulse: f64,
        radius: f64,
        from: Vector3,
    ) -> bool {
        let Ok(rules) = yard.get("rules").try_to::<Obj>() else {
            return false;
        };
        if !rules.get("shootable").booleanize() || !impulse.is_finite() || !point.is_finite() {
            return false;
        }
        let mut space = if from != Vector3::INF && yard.is_inside_tree() {
            yard.get_world_3d().and_then(|w| w.get_direct_space_state())
        } else {
            None
        };
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collision_mask(rules.get("collision_mask").to::<i64>() as u32);
        let mut best = None;
        let mut near = radius as f32;
        for item in live(&yard.upcast()).iter_shared() {
            let body = item.to::<Body>();
            for part in parts(&body).iter_shared() {
                let Ok(rb) = part.to::<Obj>().get("body").try_to::<Gd<RigidBody3D>>() else {
                    continue;
                };
                let at = rb.get_global_position();
                let dist = at.distance_to(point);
                if dist >= near
                    || space
                        .as_mut()
                        .is_some_and(|s| crossing(s, &mut ray, from, at).is_some())
                {
                    continue;
                }
                best = Some((body.clone(), rb));
                near = dist;
            }
        }
        let Some((mut body, mut rb)) = best else {
            return false;
        };
        wake(&mut body);
        rb.set_freeze_enabled(false);
        let big = direction
            .x
            .abs()
            .max(direction.y.abs())
            .max(direction.z.abs());
        let unit = if direction.is_finite() && big >= 0.01 {
            (direction / big).normalized()
        } else {
            Vector3::ZERO
        };
        let push = unit * impulse as f32 * rules.get("force_scale").to::<f32>();
        let lever = point - rb.get_global_position();
        rb.apply_impulse_ex(if push.is_finite() {
            push
        } else {
            Vector3::ZERO
        })
        .position(if lever.is_finite() {
            lever
        } else {
            Vector3::ZERO
        })
        .done();
        true
    }
}
