//! `GSSimShotFrame`: a shooter's spent cases once thrown: flown each frame, put away at the end of their life, and let out
//! of a moving port behind the skeleton's own update.

use godot::classes::{MeshInstance3D, Node};
use godot::prelude::*;

use crate::game_frame::{num, obj};
use crate::shot_frame::GSSimShotFrame;

type Obj = Gd<Object>;

/// `AwShotFx.SHELL_SHRINK_FROM` and `SHELL_SHRINK_TO`: the seconds over which a case drawn large shrinks to life size.
const SHRINK_FROM: f64 = 0.12;
const SHRINK_TO: f64 = 0.4;
/// `AwShotFx.PART`: marks a thrown part, whose mesh is its own and never kept for the next case.
const PART: &str = "aw_thrown_part";

/// Ages, throws and draws every case of `fx` by `delta`; one past its life is put away.
pub(crate) fn fly(fx: &mut Obj, delta: f64) {
    let Some(mut native) = obj(fx, "_native_shells") else {
        return;
    };
    let life = num(fx, "shell_life");
    #[cfg(feature = "present")]
    let ended = if let Ok(mut cases) = native.clone().try_cast::<crate::shells::GSSimShells>() {
        cases
            .bind_mut()
            .advance(delta, life, SHRINK_FROM, SHRINK_TO)
    } else {
        native
            .call("advance", &vslice![delta, life, SHRINK_FROM, SHRINK_TO])
            .try_to()
            .unwrap_or_default()
    };
    #[cfg(not(feature = "present"))]
    let ended = native
        .call("advance", &vslice![delta, life, SHRINK_FROM, SHRINK_TO])
        .try_to::<PackedInt32Array>()
        .unwrap_or_default();
    if ended.is_empty() {
        return;
    }
    let Ok(mut shells) = fx.get("_shells").try_to::<Array<VarDictionary>>() else {
        return;
    };
    for (gone, &index) in ended.as_slice().iter().enumerate() {
        let at = (index as usize).saturating_sub(gone);
        if at >= shells.len() {
            break;
        }
        let node = shells.remove(at).get("node").unwrap_or_default();
        if let Ok(Some(node)) = node.try_to::<Option<Gd<Node>>>() {
            retire(fx, node);
        }
    }
}

/// A case whose life is over: hidden and kept for the next, or given back to the shared quads.
pub(crate) fn retire(fx: &Obj, node: Gd<Node>) {
    let Ok(mut node) = node.try_cast::<MeshInstance3D>() else {
        return;
    };
    node.set_visible(false);
    if node.has_meta(PART) {
        node.queue_free();
    } else if fx.get("_pools_shared").booleanize() {
        let parent = node.get_parent().map(|p| p.instance_id());
        match obj(fx, "_meshes").filter(|m| Some(m.instance_id()) == parent) {
            Some(mut meshes) => {
                crate::gs_weapon::cases::release(&mut meshes, node);
            }
            None => node.queue_free(),
        }
    } else if let Ok(mut pool) = fx.get("_shell_pool").try_to::<Array<Gd<MeshInstance3D>>>() {
        pool.push(&node);
    }
}

fn shooter(id: i64) -> Option<Obj> {
    Gd::try_from_instance_id(InstanceId::try_from_i64(id)?).ok()
}

/// Queues one placing of the cases still in `fx`'s gun, twice deferred. A carried gun is posed and kicked by its
/// skeleton, whose update is deferred: a case placed in the frame itself is drawn a kick behind the barrel, and a shot
/// fired between frames queues this before the skeleton is marked for its update.
pub(crate) fn queue(frame: &Gd<GSSimShotFrame>, fx: &mut Obj) {
    if fx.get("_reseat_queued").booleanize() {
        return;
    }
    fx.set("_reseat_queued", &true.to_variant());
    let id = fx.instance_id().to_i64().to_variant();
    let mut frame = frame.clone().upcast::<Object>();
    frame.call_deferred("reseat_later", &[id]);
}

#[godot_api(secondary)]
impl GSSimShotFrame {
    /// Flies the spent cases of [param fx] by [param delta] seconds, and nothing else of it: for a suite.
    #[func(gd_self)]
    fn fly_shells(_this: Gd<Self>, mut fx: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimShotFrame.fly_shells");
        fly(&mut fx, delta);
    }

    #[func(gd_self)]
    fn reseat_later(this: Gd<Self>, fx: i64) {
        crate::calls::hit("GSSimShotFrame.reseat_later");
        let mut frame = this.upcast::<Object>();
        frame.call_deferred("reseat", &[fx.to_variant()]);
    }

    /// Every due case leaves the port where the gun is now. The shooter may have gone since it was queued.
    #[func(gd_self)]
    fn reseat(_this: Gd<Self>, fx: i64) {
        crate::calls::hit("GSSimShotFrame.reseat");
        let Some(mut fx) = shooter(fx) else {
            return;
        };
        if crate::gs_weapon::view_hooks::GSSimWeaponViewHooks::launch_waiting(fx.clone()) {
            fly(&mut fx, 0.0);
        }
        // Cleared last, so the placing above does not queue another.
        fx.set("_reseat_queued", &false.to_variant());
    }
}
