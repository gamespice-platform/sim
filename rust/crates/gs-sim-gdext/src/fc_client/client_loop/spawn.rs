//! Release the death camera and restore the original head meshes when the local
//! body comes back, including ragdoll copies made during the death watch.
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Camera3D, MeshInstance3D, Skeleton3D};
use godot::prelude::*;

type Obj = Gd<Object>;

fn stop(eyes: &mut Obj) {
    static EYES: Stock = Stock::new("fc_death_eyes.gd", &["stop"]);
    if !EYES.extends(eyes) || EYES.own(eyes) != 0 {
        eyes.call("stop", &[]);
        return;
    }
    if let Some(mut camera) = obj(eyes, "_camera")
        .and_then(|c| c.try_cast::<Camera3D>().ok())
        .filter(|c| c.is_instance_valid())
    {
        camera.set_near(eyes.get("_near_was").to());
    }
    eyes.set("_anchor", &Variant::nil());
    if let Some(mut hider) = obj(eyes, "_hider")
        .and_then(|h| h.try_cast::<Node>().ok())
        .filter(|h| h.is_instance_valid())
    {
        if let Some(mut parent) = hider
            .get_parent()
            .and_then(|p| p.try_cast::<Skeleton3D>().ok())
        {
            parent.remove_child(&hider);
            let bone = hider.get("bone").to::<i32>();
            let scale = parent.get_bone_pose_scale(bone);
            parent.set_bone_pose_scale(bone, scale);
        }
        hider.queue_free();
    }
    eyes.set("_hider", &Variant::nil());
    let mut hidden = eyes.get("_hidden").to::<VarDictionary>();
    for (key, raw) in hidden.iter_shared() {
        if let Ok(mut mesh) = key.try_to::<Gd<MeshInstance3D>>()
            && mesh.is_instance_valid()
        {
            let fields = raw.to::<AnyArray>();
            mesh.set("visible", &fields.at(0));
            mesh.set("cast_shadow", &fields.at(1));
        }
    }
    let crest = eyes.get("_crest").to::<AnyArray>();
    let bodies = eyes.get("_bodies");
    if !crest.is_empty() {
        for raw in bodies.to::<AnyArray>().iter_shared() {
            let Ok(mut body) = raw.try_to::<Gd<Node>>() else {
                continue;
            };
            if !body.is_instance_valid() {
                continue;
            }
            let children = body
                .call("find_children", vslice!["*", "MeshInstance3D", true, false])
                .to::<AnyArray>();
            for child in children.iter_shared() {
                let Ok(mut mesh) = child.try_to::<Gd<MeshInstance3D>>() else {
                    continue;
                };
                if mesh.get("cast_shadow").to::<i64>() == 3
                    && crest.iter_shared().any(|m| m == mesh.get("mesh"))
                {
                    mesh.set("cast_shadow", &1i64.to_variant());
                }
            }
        }
    }
    bodies.call("clear", &[]);
    hidden.clear();
}

pub(super) fn local(client: &mut Obj, at: Transform3D) {
    static STATE: Stock = Stock::new("fc_client_state.gd", &["_stop_death_eyes"]);
    if STATE.own(client) != 0 {
        client.call("_stop_death_eyes", &[]);
    } else if let Some(mut eyes) = obj(client, "_death_eyes") {
        stop(&mut eyes);
        client.set("_death_eyes", &Variant::nil());
        if let Some(mut hud) = obj(client, "hud") {
            hud.set("blood_dead", &0.0.to_variant());
        }
    }
    if let Some(mut timeline) = obj(client, "FcLoadTimeline") {
        let seen = timeline.get("_first_seen").to::<VarDictionary>();
        if seen.contains_key("death") && !seen.contains_key("respawn") {
            timeline.call("first_use", vslice!["respawn"]);
        }
    }
    if let Some(mut sampler) = obj(client, "_sampler") {
        crate::script_answers::look_at(
            &mut sampler,
            f64::from(at.basis.get_euler().y).to_degrees(),
            0.0,
        );
    }
}
