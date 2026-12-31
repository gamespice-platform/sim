//! Release the death camera and restore the original head meshes when the local
//! body comes back, including ragdoll copies made during the death watch.
use crate::game_frame::obj;
use godot::prelude::*;

type Obj = Gd<Object>;

pub(super) fn local(client: &mut Obj, at: Transform3D) {
    crate::fc_client::spectator::stop_eyes(client);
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
