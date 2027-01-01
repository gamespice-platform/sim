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

pub(crate) fn stock(net: &Gd<Object>, hook: u32) -> bool {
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
        && let Some(sync) = super::global("GSFpsNetSync")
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
    // The stock net has no script pull left: calling `pull` would come straight back here.
    if stock(net, 2) {
        godot_error!("FcPlayerNet.pull: a native part is missing; nothing was pulled");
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
        super::global("GSFpsNetSync"),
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

#[cfg(all(feature = "net_core", feature = "interp"))]
pub(crate) fn bind_mirror(net: &mut Gd<Object>) {
    net.set("_bind_queued", &false.to_variant());
    let Some(player) = object(net, "player")
        .and_then(|p| p.try_cast::<godot::classes::Node3D>().ok())
        .filter(Gd::is_instance_valid)
    else {
        return;
    };
    let Some(mut host) = path(net, &["bridge", "net", "interpolator"]) else {
        net.set("_no_mirror", &true.to_variant());
        return;
    };
    let mut chain = PackedStringArray::new();
    chain.push(&GString::from("controller"));
    chain.push(&GString::from("state"));
    let mut pairs = VarDictionary::new();
    for (from, to) in [
        ("net_position", "position"),
        ("net_yaw", "yaw"),
        ("net_pitch", "pitch"),
        ("net_crouch", "crouch_fraction"),
    ] {
        pairs.set(&StringName::from(from), &StringName::from(to));
    }
    let position = StringName::from("position");
    static INTERP: Stock = Stock::new("gs_net_interpolator.gd", &["bind_mirror"]);
    let bound = if INTERP.extends(&host) && INTERP.own(&host) == 0 {
        host.get("_native")
            .try_to::<Gd<crate::interp::GSSimInterpolator>>()
            .is_ok_and(|mut native| {
                native.bind_mut().bind_mirror(
                    net.clone(),
                    player,
                    chain,
                    pairs.upcast_any_dictionary(),
                    position,
                );
                true
            })
    } else {
        host.call("bind_mirror", vslice![*net, player, chain, pairs, position])
            .booleanize()
    };
    net.set("_no_mirror", &(!bound).to_variant());
}
#[cfg(all(feature = "net_core", feature = "snapshot_batch"))]
fn copies(player: &Gd<Object>, health: &Gd<Object>, unarmed: bool) -> VarArray {
    let mut rows = VarArray::new();
    for (source, target, offset, number) in [
        ("net_health", "health", 0, true),
        ("net_armour", "armour", 0, true),
        ("net_blind", "blinded", 0, false),
        ("net_challenge", "challenge", -1, false),
        ("net_challenge_value", "challenge_value", 0, false),
        ("net_app_points_on", "app_points_on", 0, false),
        ("net_app_points", "app_points", 0, false),
        ("net_chute", "chute_worn", 0, false),
        ("net_aiming", "mirror_aiming", 0, false),
        ("net_beacon", "beacon", 0, false),
        ("net_flashlight", "flashlight", 0, false),
        ("net_protected", "protected_view", 0, false),
        ("net_invulnerable", "invulnerable_view", 0, false),
    ] {
        let object = if number { health } else { player };
        rows.push(
            &varray![
                &StringName::from(source),
                object,
                &StringName::from(target),
                offset,
                number
            ]
            .to_variant(),
        );
    }
    if unarmed {
        for (source, target) in [
            ("net_fire_seq", "mirror_fire_seq"),
            ("net_fire_kind", "mirror_fire_kind"),
            ("net_switching", "mirror_switching"),
            ("net_reloading", "mirror_reloading"),
        ] {
            rows.push(
                &varray![
                    &StringName::from(source),
                    player,
                    &StringName::from(target),
                    0i64,
                    false
                ]
                .to_variant(),
            );
        }
    }
    rows
}
#[cfg(all(feature = "net_core", feature = "snapshot_batch"))]
pub(crate) fn bind_state(net: &mut Gd<Object>) {
    net.set("_state_bind_queued", &false.to_variant());
    let (Some(player), Some(identity), Some(sync)) = (
        object(net, "player").filter(Gd::is_instance_valid),
        object(net, "identity"),
        super::global("GSFpsNetSync"),
    ) else {
        return;
    };
    let Some(manager) = path(net, &["bridge", "net"]) else {
        return;
    };
    let Some(mut batch) = path(&manager, &["interpolator", "snapshot_batch"]) else {
        net.set("_no_state_mirror", &true.to_variant());
        return;
    };
    let (Some(state), Some(health), Some(hitboxes)) = (
        path(&player, &["controller", "state"]),
        object(&player, "health"),
        object(&player, "hitboxes"),
    ) else {
        return;
    };
    let Some(node) = player.clone().try_cast::<godot::classes::Node3D>().ok() else {
        return;
    };
    let guards = varray![
        &varray![&health, &StringName::from("alive"), true],
        &varray![&hitboxes, &StringName::from("enabled"), true],
        &varray![&*net, &StringName::from("_was_dead"), false]
    ];
    let scale = float(&sync.get("timer_scale"));
    let id = int(&identity.get("net_id"));
    let last = StringName::from("last_state_tick");
    let unarmed = object(&player, "arsenal")
        .is_none_or(|arsenal| crate::held_slot::current(&arsenal).is_nil());
    let enable =
        object(net, "FcNetStateMirror").is_some_and(|script| script.get("copies_on").booleanize());
    static BATCH: Stock = Stock::new(
        "gs_net_snapshot_batch.gd",
        &["bind_state_mirror", "bind_state_copies"],
    );
    let bound = if BATCH.extends(&batch) && BATCH.own(&batch) == 0 {
        batch
            .get("_native")
            .try_to::<Gd<crate::snapshot_batch::GSSimSnapshotBatch>>()
            .is_ok_and(|native| {
                let native = native.bind();
                let bound = native.bind_state_mirror(
                    id,
                    net.clone(),
                    state,
                    node,
                    last,
                    guards.upcast_any_array(),
                    scale,
                );
                if bound && enable {
                    native.bind_state_copies(
                        id,
                        net.clone(),
                        copies(&player, &health, unarmed).upcast_any_array(),
                    );
                }
                bound
            })
    } else {
        let bound = batch
            .call(
                "bind_state_mirror",
                vslice![*net, state, node, last, guards, scale],
            )
            .booleanize();
        if bound && enable {
            batch.call(
                "bind_state_copies",
                vslice![*net, copies(&player, &health, unarmed)],
            );
        }
        bound
    };
    net.set("_no_state_mirror", &(!bound).to_variant());
}
