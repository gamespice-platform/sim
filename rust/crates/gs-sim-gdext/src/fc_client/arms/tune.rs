//! The live and recorded rigs use the same per-weapon wrist and finger profiles.
use super::GSSimFcArms;
use godot::prelude::*;
type Obj = Gd<Object>;

fn part(pose: &VarDictionary, key: &str) -> VarDictionary {
    pose.get(&StringName::from(key))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default()
        .duplicate_shallow()
}
fn adjusted(pose: &VarDictionary, key: &str, script: &Obj, profile: &str) -> VarDictionary {
    let mut out = part(pose, key);
    for (k, v) in script.get(profile).to::<VarDictionary>().iter_shared() {
        out.set(&k, &v);
    }
    out
}
fn combined(firing: VarDictionary, support: VarDictionary) -> VarDictionary {
    let mut out = VarDictionary::new();
    out.set(&StringName::from("firing"), &firing);
    out.set(&StringName::from("support"), &support);
    out
}
fn poses(script: &Obj, rig: &Obj) {
    let mut poses = rig.get("hand_poses").to::<VarDictionary>();
    let pistol = StringName::from("pistol");
    let launcher = StringName::from("launcher");
    let shotgun = StringName::from("shotgun");
    let rifle = StringName::from("rifle");
    let firing = StringName::from("firing");
    let support = StringName::from("support");
    if let Some(row) = poses.get(&pistol) {
        let mut pose = row.to::<VarDictionary>().duplicate_shallow();
        let palm = adjusted(&pose, "support", script, "sidearm_support");
        pose.set(&support, &palm);
        if let Some(tube) = poses.get(&launcher) {
            poses.set(
                &StringName::from("foregrip_sidearm"),
                &combined(part(&pose, "firing"), part(&tube.to(), "support")),
            );
        }
        let revolver = adjusted(&pose, "firing", script, "revolver_firing");
        poses.set(
            &StringName::from("revolver_sidearm"),
            &combined(revolver, palm.duplicate_shallow()),
        );
        poses.set(&pistol, &pose);
    }
    if let Some(row) = poses.get(&shotgun) {
        let mut pose = row.to::<VarDictionary>().duplicate_shallow();
        let pump = adjusted(&pose, "support", script, "shotgun_support");
        pose.set(&support, &pump);
        poses.set(&shotgun, &pose);
    }
    if let Some(row) = poses.get(&rifle) {
        let mut pose = row.to::<VarDictionary>().duplicate_shallow();
        let closed = adjusted(&pose, "firing", script, "rifle_firing");
        pose.set(&firing, &closed);
        poses.set(&StringName::from("rifle_grip"), &pose);
        if let Some(row) = poses.get(&shotgun) {
            row.to::<VarDictionary>()
                .set(&firing, &closed.duplicate_shallow());
        }
        if let Some(row) = poses.get(&launcher) {
            let mut tube = row.to::<VarDictionary>().duplicate_shallow();
            tube.set(&support, &part(&pose, "support"));
            tube.set(&firing, &closed.duplicate_shallow());
            poses.set(&StringName::from("launcher_tube"), &tube);
            poses.set(
                &StringName::from("foregrip_rifle"),
                &combined(closed.duplicate_shallow(), part(&row.to(), "support")),
            );
        }
    }
}
pub(crate) fn tune(script: &Obj, rig: &mut Obj) {
    for field in [
        "support_elbow_pole",
        "support_forearm_girth",
        "hand_min_depth",
        "arm_girth",
        "forearm_taper",
    ] {
        rig.set(field, &script.get(field));
    }
    rig.set("swap_ease", &0.15f64.to_variant());
    poses(script, rig);
    rig.set("reach_extend_max", &0.7f64.to_variant());
    rig.set("hand_max_life", &3.5f64.to_variant());
    let scale = rig.get("held_scale").to::<f64>() / script.get("hands_gun_ratio").to::<f64>();
    rig.set("held_scale", &scale.to_variant());
    rig.set("sleeve_smooth_levels", &2i64.to_variant());
}
#[godot_api(secondary)]
impl GSSimFcArms {
    #[func]
    fn tune_rig(script: Obj, mut rig: Obj) {
        tune(&script, &mut rig);
    }
}
