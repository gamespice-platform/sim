//! The stock FcPlayerNet hooks, shared by individual pulls, the roster and the snapshot
//! reader. A subclass that supplies a hook owns that operation, including its super call.

use godot::prelude::*;

use super::{float, int, object, path};
use crate::stock::Stock;

static PLAYER: Stock = Stock::new(
    "fc_player_net.gd",
    &[
        "_predict",
        "pull",
        "_net_state_applied",
        "_net_interpolated",
    ],
);

fn stock(net: &Gd<Object>, hook: u32) -> bool {
    PLAYER.extends(net) && PLAYER.own(net) & hook == 0
}

/// Only a pack change needs the script's scan. The native table is shared by the
/// sender and the receiver and retains the append-only order of the stock ids.
pub(super) fn wire_ids(roles: &mut Gd<Object>) -> Array<StringName> {
    let stale = object(roles, "Packs").is_some_and(|packs| packs.get("stale").booleanize());
    if stale || !roles.get("_scanned").booleanize() {
        roles.call("ensure", &[]);
    }
    let (Ok(mut table), Ok(packs), Ok(all)) = (
        roles
            .get("_native")
            .try_to::<Gd<super::roles::GSSimFcRoles>>(),
        roles.get("pack_ids").try_to::<Array<StringName>>(),
        roles.get("_all_ids").try_to::<Array<StringName>>(),
    ) else {
        return Array::new();
    };
    table.bind_mut().wire_ids(packs, all)
}

pub(crate) fn predict(net: &mut Gd<Object>, tick: i64, delta: f64) {
    #[cfg(feature = "players")]
    if stock(net, 1)
        && let Some(driver) = path(net, &["FcOwnTick", "native"])
            .and_then(|n| n.try_cast::<crate::own_tick::GSSimOwnTick>().ok())
    {
        driver.bind().predict(net.clone(), tick, delta);
        return;
    }
    net.call("_predict", &[tick.to_variant(), delta.to_variant()]);
}

pub(crate) fn pull(net: &mut Gd<Object>) {
    #[cfg(all(
        feature = "players",
        feature = "events",
        feature = "net_pack",
        feature = "net_core",
        feature = "weapon_net"
    ))]
    if stock(net, 2)
        && let Some(mut native) = path(net, &["FcNetPullOwn", "native"])
            .and_then(|n| n.try_cast::<crate::own_pull::GSSimOwnPull>().ok())
        && let Some(mut roles) = object(net, "FcWeaponRoles")
        && let Some(sync) = object(net, "GSFpsNetSync")
    {
        net.set("_batched_tick", &(-1_i64).to_variant());
        if object(net, "player").is_some() {
            let ids = wire_ids(&mut roles);
            let hold = net.get("hold_subquantum").booleanize();
            native
                .bind_mut()
                .run(net.clone(), ids, hold, float(&sync.get("timer_scale")));
        }
        return;
    }
    net.call("pull", &[]);
}

#[cfg(feature = "present")]
pub(crate) fn applied(net: &mut Gd<Object>, tick: &Variant) -> bool {
    if !stock(net, 4) {
        return false;
    }
    let (Some(mut roles), Some(sync), Some(mirror), Ok(mut native)) = (
        object(net, "FcWeaponRoles"),
        object(net, "GSFpsNetSync"),
        object(net, "FcNetStateMirror"),
        net.get("_apply")
            .try_to::<Gd<crate::fatal_contact::net_apply::GSSimFcNetApply>>(),
    ) else {
        return false;
    };
    let skipped = native.bind_mut().run(
        net.clone(),
        int(tick),
        net.get("native_snapshot").booleanize(),
        mirror.get("enabled").booleanize(),
        wire_ids(&mut roles),
        float(&sync.get("timer_scale")),
    );
    if skipped != 0 {
        let total = int(&net.get("group_skips")) + skipped;
        net.set("group_skips", &total.to_variant());
    }
    true
}

pub(crate) fn interpolated(net: &mut Gd<Object>) -> bool {
    if !stock(net, 8) {
        return false;
    }
    // The interpolator is still bound. Defer registration, once, until it has released
    // its borrow. All subsequent frames use its native mirror.
    if object(net, "player").is_some()
        && !net.get("_no_mirror").booleanize()
        && !net.get("_bind_queued").booleanize()
    {
        net.set("_bind_queued", &true.to_variant());
        net.call_deferred("_bind_mirror", &[]);
    }
    true
}
