//! FC's three batch hooks for the replay recorder. The same native objects serve stock and scripted hosts.
use super::GSSimFcKillcamLog;
mod fallback;
use crate::fc_tick::{global, weapon_names::GSSimFcWeaponNames};
use crate::killcam_poses::GSSimKillcamPoses;
use crate::killcam_rows::GSSimKillcamRows;
use godot::builtin::AnyArray;
use godot::classes::Engine;
use godot::prelude::*;

type Obj = Gd<Object>;

pub(crate) fn native(hook: &Callable, method: &str) -> Option<()> {
    (hook.method_name()? == method && hook.get_bound_arguments_count() == 0).then_some(())?;
    hook.object()?.try_cast::<GSSimFcKillcamLog>().ok()?;
    Some(())
}

#[godot_api(secondary)]
impl GSSimFcKillcamLog {
    #[func]
    fn capture_rows(
        &self,
        players: AnyArray,
        ids: VarArray,
        shot: VarDictionary,
    ) -> PackedInt32Array {
        rows(players, ids, shot)
    }
    #[func]
    fn capture_poses(
        &self,
        players: AnyArray,
        ids: VarArray,
        last: VarDictionary,
        held: VarDictionary,
    ) -> PackedInt32Array {
        poses(players, ids, last, held)
    }
    #[func]
    fn draw_bodies(
        &self,
        host: Obj,
        drawn: VarDictionary,
        cull: VarArray,
        left: VarDictionary,
    ) -> i64 {
        draw(host, drawn, cull, left)
    }
}

fn recorder() -> Option<Obj> {
    global("res://game/fc_killcam_native.gd").filter(|s| s.get("enabled").booleanize())
}

fn bodies() -> Option<Obj> {
    global("res://game/fc_killcam_bodies.gd")
}

pub(crate) fn rows(players: AnyArray, ids: VarArray, shot: VarDictionary) -> PackedInt32Array {
    if let Some(mut native) =
        recorder().and_then(|r| r.get("_rows").try_to::<Gd<GSSimKillcamRows>>().ok())
    {
        return native.bind_mut().record(players, ids, shot);
    }
    (0..players.len() as i32).collect()
}

pub(crate) fn poses(
    players: AnyArray,
    ids: VarArray,
    last: VarDictionary,
    held: VarDictionary,
) -> PackedInt32Array {
    let Some(mut bodies) = bodies() else {
        return PackedInt32Array::new();
    };
    let mut reads = bodies.get("_pose_read_at").to::<VarDictionary>();
    let keep = bodies.get("pose_lod").booleanize();
    let left = if let Some(mut native) =
        recorder().and_then(|r| r.get("_poses").try_to::<Gd<GSSimKillcamPoses>>().ok())
    {
        native
            .bind_mut()
            .record(players, ids, last, held, reads.clone(), keep)
    } else {
        let mut left = PackedInt32Array::new();
        left.push(0);
        for at in 0..players.len() {
            left.push(at as i32);
        }
        left
    };
    let previous = bodies.get("_pose_read_pruned").to::<i64>() as usize;
    if reads.len() > previous * 2 {
        let now = Engine::singleton().get_process_frames() as i64;
        for key in reads.keys_array().iter_shared() {
            if reads.get(&key).is_some_and(|at| now - at.to::<i64>() > 600) {
                reads.remove(&key);
            }
        }
        bodies.set(
            "_pose_read_pruned",
            &(reads.len().max(16) as i64).to_variant(),
        );
    }
    left
}

fn weapons() -> Option<VarDictionary> {
    let names = global("res://game/fc_kill_pov.gd")?
        .get("_names")
        .try_to::<Gd<GSSimFcWeaponNames>>()
        .ok()?;
    let roles = global("res://game/fc_weapon_roles.gd")?;
    let art = global("AwWeaponArtTable")?;
    let ids = names.bind().ids(roles, art);
    Some(ids)
}

pub(crate) fn draw(host: Obj, drawn: VarDictionary, cull: VarArray, left: VarDictionary) -> i64 {
    let Some(mut native) =
        recorder().and_then(|r| r.get("_poses").try_to::<Gd<GSSimKillcamPoses>>().ok())
    else {
        return -1;
    };
    let Some(bodies) = bodies() else { return -1 };
    let placed = bodies.get("_placed").to::<VarDictionary>();
    let sprites = global("res://game/fc_weapon_icons.gd")
        .and_then(|s| s.get("shared").try_to::<Obj>().ok())
        .is_some_and(|icons| icons.get("sprites").booleanize());
    let game = varray![&placed, &weapons().unwrap_or_default(), sprites];
    let culled = native.bind_mut().draw(host, drawn, cull, game, left);
    culled
}
