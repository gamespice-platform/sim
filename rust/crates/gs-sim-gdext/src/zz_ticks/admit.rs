//! A peer let into the match: who holds which seat, and everything the world holds told once.
use super::items::{drop_body, drops, loot_label, npc_net_id};
use super::signals::{codec, peer, session, tell};
use super::wire;
use super::{GSSimZzNetworkNode, Obj, at, flag, int, num, obj, real};
use crate::zz_asks::{dict, now};
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_snapshot::Writer;

/// `field` of the dictionary `row`, nil when it has none.
fn of(row: &Variant, field: &str) -> Variant {
    at(row, &field.to_variant()).unwrap_or_default()
}

fn said(row: &Variant, field: &str) -> String {
    let value = of(row, field);
    if value.is_nil() {
        String::new()
    } else {
        value.stringify().to_string()
    }
}

fn number(row: &Variant, field: &str) -> f64 {
    let value = of(row, field);
    if value.is_nil() { 0.0 } else { real(&value) }
}

fn spot(row: &Variant, field: &str) -> Vector3 {
    of(row, field).try_to().unwrap_or_default()
}

pub(super) fn player_key(session: i64) -> StringName {
    StringName::from(format!("u{session}").as_str())
}

/// The seat a peer holds, 0 for none.
pub(super) fn seat(bridge: &Obj, peer_id: i64) -> i64 {
    at(&bridge.get("_player_of_peer"), &peer_id.to_variant()).map_or(0, |v| real(&v) as i64)
}

pub(super) fn behaviour(bridge: &Obj, session_id: i64) -> Option<Obj> {
    at(&bridge.get("_behaviours"), &session_id.to_variant()).and_then(|v| v.try_to().ok())
}

fn join_body(bridge: &Obj, session_id: i64) -> PackedByteArray {
    let parts = behaviour(bridge, session_id)
        .and_then(|b| Some((obj(&b, "identity")?, obj(&b, "player")?)));
    let (Some((identity, player)), Some(mut game)) = (parts, obj(bridge, "game")) else {
        return PackedByteArray::new();
    };
    let team = game.call("team_of", &[player.get("player_id")]);
    wire::join_body(
        session_id,
        int(&identity, "net_id"),
        &player.get("display_name").stringify().to_string(),
        real(&team) as i64,
        &player.get("avatar"),
    )
}

/// Every zombie, everything on the ground, every pool, who is held, what is done, which gates are open.
fn tell_the_world(bridge: &mut Obj, peer_id: i64) {
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let clock = now(&game);
    for (_, net) in dict(bridge, "_zombie_nets").iter_shared() {
        let Ok(net) = net.try_to::<Obj>() else {
            continue;
        };
        let (Some(identity), Some(npc), Some(body)) =
            (obj(&net, "identity"), obj(&net, "npc"), obj(&net, "body"))
        else {
            continue;
        };
        if !flag(&npc, "alive") {
            continue;
        }
        let kind =
            obj(&npc, "def").map_or(String::new(), |def| def.get("id").stringify().to_string());
        let place = body
            .clone()
            .try_cast::<Node3D>()
            .map_or(Vector3::ZERO, |body| body.get_global_position());
        let told = wire::npc_body(
            int(&identity, "net_id"),
            &kind,
            int(&body, "variant"),
            place,
        );
        tell(bridge, peer_id, 13, &told);
    }

    if let Some(mut loot) = obj(&game, "loot") {
        for (id, entry) in dict(&loot, "entries").iter_shared() {
            let kind = said(&entry, "kind");
            // An unopened box's type stays here: `shown` is what the game may tell.
            let shown = loot_label(
                &mut loot,
                &StringName::from(kind.as_str()),
                &StringName::from(said(&entry, "item").as_str()),
            );
            let told = wire::loot_body(
                real(&id) as i64,
                &kind,
                &shown.stringify().to_string(),
                spot(&entry, "at"),
                number(&entry, "price") as i64,
            );
            tell(bridge, peer_id, 20, &told);
        }
    }

    if let Some(mut lying) = drops(&game) {
        for entry in super::super::list(lying.call("snapshot", &[])) {
            let state = of(&entry, "state")
                .try_to::<VarDictionary>()
                .unwrap_or_default();
            let told = drop_body(
                number(&entry, "id") as i64,
                &state,
                of(&entry, "at").try_to().unwrap_or_default(),
                Vector3::ZERO,
                number(&entry, "life"),
                of(&entry, "rest").booleanize(),
            );
            tell(bridge, peer_id, 53, &told);
        }
    }

    #[cfg(feature = "weapon")]
    if let Some(mut knives) = obj(&game, "weapon_layer").and_then(|layer| obj(&layer, "knives")) {
        for knife in super::super::list(knives.call("entries", &[])) {
            let Ok(knife) = knife.try_to::<Obj>() else {
                continue;
            };
            let phase = int(&knife, "phase");
            let vector = |field: &str| knife.get(field).try_to::<Vector3>().unwrap_or_default();
            let motion = vector(if phase == 0 { "velocity" } else { "facing" });
            let mut w = Writer::new();
            crate::knives::wire::write(
                &mut w,
                int(&knife, "id"),
                int(&knife, "owner"),
                phase,
                int(&knife, "victim"),
                vector("at"),
                motion,
                false,
                Vector3::ZERO,
            );
            tell(bridge, peer_id, 57, &wire::bytes(w));
        }
    }

    if let Some(hazards) = obj(&game, "hazards") {
        for (id, area) in dict(&hazards, "areas").iter_shared() {
            let told = wire::hazard_body(
                real(&id) as i64,
                &said(&area, "kind"),
                spot(&area, "at"),
                number(&area, "radius"),
                (number(&area, "until") - clock).max(0.0),
                number(&area, "height"),
            );
            tell(bridge, peer_id, 23, &told);
        }
    }

    if let Some(turrets) = obj(&game, "turrets") {
        for (id, turret) in dict(&turrets, "turrets").iter_shared() {
            let Ok(mut sentry) = of(&turret, "sentry").try_to::<Obj>() else {
                continue;
            };
            let left = real(&sentry.call("seconds_left", &[clock.to_variant()])).max(0.0);
            let place = sentry.get("position").try_to().unwrap_or_default();
            let told = wire::turret_body(real(&id) as i64, place, num(&sentry, "yaw"), left);
            tell(bridge, peer_id, 38, &told);
        }
    }

    if let Some(pins) = obj(&game, "pins") {
        for (victim, held) in dict(&pins, "pins").iter_shared() {
            let who = StringName::from(victim.stringify().to_string().as_str());
            let npc = npc_net_id(bridge, number(&held, "entity") as i64);
            tell(
                bridge,
                peer_id,
                18,
                &wire::pin_body(session(&who), npc, &said(&held, "kind")),
            );
        }
    }

    for (index, state) in super::super::list(game.get("objective_states"))
        .iter()
        .enumerate()
    {
        let state = state.stringify().to_string();
        if state != "waiting" {
            let told = wire::objective_body(index as i64, super::objective_code(&state));
            tell(bridge, peer_id, 29, &told);
        }
    }

    if let Some(horde) = obj(&game, "horde") {
        let gates: PackedStringArray = horde.get("open_gates").try_to().unwrap_or_default();
        for gate in gates.as_slice() {
            tell(bridge, peer_id, 30, &wire::gate_body(&gate.to_string()));
        }
    }

    if let Some(map) = obj(&game, "map") {
        for support in super::super::list(map.get("supports")) {
            let Ok(mut support) = support.try_to::<Obj>() else {
                continue;
            };
            if support.call("is_broken", &[]).booleanize() {
                tell(bridge, peer_id, 51, &wire::id_body(int(&support, "index")));
            }
        }
        if let Some(mut mechanics) = obj(&map, "mechanics") {
            if let Some(codec) = codec(bridge) {
                let told_indices: PackedInt32Array = mechanics
                    .call("told_indices", &[])
                    .try_to()
                    .unwrap_or_default();
                for &index in told_indices.as_slice() {
                    let index = i64::from(index);
                    let state = mechanics.call("snapshot", &[index.to_variant()]);
                    let Ok(state) = state.try_to::<godot::builtin::AnyArray>() else {
                        continue;
                    };
                    let told = codec.bind().write_mover(state, index);
                    tell(bridge, peer_id, 41, &told);
                }
            }
            for copy in super::super::list(mechanics.call("copies", &[])) {
                let told = wire::copy_body(
                    number(&copy, "id") as i64,
                    number(&copy, "model") as i64,
                    spot(&copy, "offset"),
                    true,
                    number(&copy, "mover") as i64,
                );
                tell(bridge, peer_id, 46, &told);
            }
        }
    }

    for (key, kept) in dict(bridge, "_sound_last").iter_shared() {
        let key = real(&key) as i64;
        let kept = super::super::list(kept);
        let (Some(on), Some(end)) = (kept.first(), kept.get(1)) else {
            continue;
        };
        let end = real(end) * if key % 4 == 1 { 1.0 } else { 200.0 };
        let told = wire::map_fx_body(key % 4, key / 4, on.booleanize(), 0.0, end, end);
        tell(bridge, peer_id, 47, &told);
    }

    for (id, barricade) in dict(&game, "barricades").iter_shared() {
        let (health, max) = (number(&barricade, "health"), number(&barricade, "max"));
        let intact = of(&barricade, "intact").booleanize();
        if health < max || !intact {
            let told = wire::barricade_body(&id.stringify().to_string(), health / max, intact);
            tell(bridge, peer_id, 36, &told);
        }
    }

    let held = super::survival_state(&game);
    if !super::super::empty(&held) {
        tell(bridge, peer_id, 35, &super::survival_body(&held));
    }

    if let Some(mut boxes) = obj(&game, "boxes") {
        let summary = crate::zz_rules_box::summary::summary(&mut boxes);
        tell(
            bridge,
            peer_id,
            31,
            &wire::effects_body(summary.iter_shared()),
        );
    }
}

fn shop_body(shop: &mut Obj) -> PackedByteArray {
    #[cfg(all(feature = "survivors", feature = "volumes", feature = "weapon"))]
    {
        let text = crate::zz::loot::shop::state(shop).to_string();
        let mut w = Writer::new();
        w.write_bytes(&text.as_bytes()[..text.len().min(32768)]);
        wire::bytes(w)
    }
    #[cfg(not(all(feature = "survivors", feature = "volumes", feature = "weapon")))]
    super::people::json(shop, &[], 32768)
}

fn carry_body(carry: &mut Obj, who: &Obj) -> PackedByteArray {
    #[cfg(all(feature = "weapon", feature = "survivors"))]
    {
        let text = crate::zz_carry_watch::wire::state_json(carry, who).to_string();
        let mut w = Writer::new();
        w.write_bytes(&text.as_bytes()[..text.len().min(2048)]);
        wire::bytes(w)
    }
    #[cfg(not(all(feature = "weapon", feature = "survivors")))]
    super::people::json(carry, &[who.to_variant()], 2048)
}

fn admit(bridge: &mut Obj, peer_id: i64) {
    if peer_id <= 0 {
        return;
    }
    if at(&bridge.get("_player_of_peer"), &peer_id.to_variant()).is_none() {
        dict_set(bridge, "_ready_unseated", peer_id);
        return;
    }
    dict_set(bridge, "_ready_peers", peer_id);
    let (Some(mut net), Some(game)) = (obj(bridge, "net"), obj(bridge, "game")) else {
        return;
    };
    let id = peer_id.to_variant();
    if !net
        .call("peers", &[])
        .call("has", std::slice::from_ref(&id))
        .booleanize()
    {
        net.call("add_peer", std::slice::from_ref(&id));
    }

    let caps = obj(bridge, "ZzCaps").map_or(String::new(), |mut caps| {
        caps.call("advertise", &[]).stringify().to_string()
    });
    let config = obj(&game, "config");
    let rule = |name: &str| config.as_ref().map_or(0, |config| int(config, name));
    let told = wire::hello_body(
        seat(bridge, peer_id),
        int(&game, "tick_rate"),
        obj(&net, "clock").map_or(0, |clock| int(&clock, "tick")),
        rule("difficulty"),
        rule("max_incaps"),
        &caps,
    );
    tell(bridge, peer_id, 0, &told);
    if let Some(mut link) = obj(bridge, "profile_link") {
        link.call("peer_joined", std::slice::from_ref(&id));
    }

    // The map, before anything that stands on it, then its toys by net id in toy order.
    let body = |bridge: &Obj, field: &str| -> PackedByteArray {
        bridge.get(field).try_to().unwrap_or_default()
    };
    let map = body(bridge, "_map_body");
    tell(bridge, peer_id, 1, &map);
    for part in super::super::list(bridge.get("_map_parts")) {
        tell(bridge, peer_id, 50, &part.try_to().unwrap_or_default());
    }
    let toys = body(bridge, "_toys_body");
    tell(bridge, peer_id, 37, &toys);

    for other in super::super::keys(&bridge.get("_behaviours")) {
        let told = join_body(bridge, real(&other) as i64);
        tell(bridge, peer_id, 2, &told);
    }
    tell_the_world(bridge, peer_id);
    tell(bridge, peer_id, 7, &wire::phase_body(int(&game, "phase")));
    let players = game.get("players");
    for (who, player) in dict(&game, "players").iter_shared() {
        let Ok(player) = player.try_to::<Obj>() else {
            continue;
        };
        let class = player.get("class_id").stringify().to_string();
        if !class.is_empty() {
            let who = StringName::from(who.stringify().to_string().as_str());
            let skin = player.get("class_skin").stringify().to_string();
            tell(
                bridge,
                peer_id,
                52,
                &wire::classed_body(session(&who), &class, &skin),
            );
        }
    }
    if let Some(mut shop) = obj(&game, "shop") {
        tell(bridge, peer_id, 44, &shop_body(&mut shop));
    }
    for (owner, held_by) in dict(bridge, "_peer_of_player").iter_shared() {
        if real(&held_by) as i64 != peer_id {
            continue;
        }
        let owner = real(&owner) as i64;
        let Some(mine) =
            at(&players, &player_key(owner).to_variant()).and_then(|v| v.try_to::<Obj>().ok())
        else {
            continue;
        };
        if let Some(mut carry) = obj(&game, "carry") {
            tell(bridge, peer_id, 49, &carry_body(&mut carry, &mine));
        }
        // The seat was armed before this READY, so that ARMED reached nobody; the client's load gate waits on it.
        let held = obj(&mine, "weapons")
            .and_then(|mut weapons| weapons.call("current_def", &[]).try_to::<Obj>().ok())
            .map_or(String::new(), |def| def.get("id").stringify().to_string());
        tell(bridge, peer_id, 9, &wire::armed_body(owner, &held));
    }
    let clock = super::clock_body(bridge);
    tell(bridge, peer_id, 5, &clock);
    let nav = int(bridge, "_nav_sent");
    if nav >= 0 {
        let told = GSSimZzNetworkNode::write_nav(nav);
        tell(bridge, peer_id, 45, &told);
    }
    bridge.emit_signal("peer_admitted", &[id]);
}

fn dict_set(bridge: &Obj, field: &str, peer_id: i64) {
    let _ = bridge
        .get(field)
        .try_to::<VarDictionary>()
        .map(|mut held| held.set(peer_id, true));
}

#[godot_api(secondary)]
impl GSSimZzNetworkNode {
    /// The peer a seat belongs to, 0 for none.
    #[func(gd_self)]
    fn peer_for_player(this: Gd<Self>, session_id: i64) -> i64 {
        peer(&this.upcast(), session_id)
    }

    #[func(gd_self)]
    fn player_for_peer(this: Gd<Self>, peer_id: i64) -> i64 {
        seat(&this.upcast(), peer_id)
    }

    /// The seat number in a survivor's id.
    #[func]
    fn session_of(id: Variant) -> i64 {
        session(&StringName::from(id.stringify().to_string().as_str()))
    }

    #[func(gd_self)]
    fn _join_body(this: Gd<Self>, session_id: i64) -> PackedByteArray {
        join_body(&this.upcast(), session_id)
    }

    #[func(gd_self)]
    pub(super) fn _release_entity(this: Gd<Self>, session_id: i64) {
        let bridge: Obj = this.clone().upcast();
        let held = behaviour(&bridge, session_id);
        bridge
            .get("_behaviours")
            .call("erase", &[session_id.to_variant()]);
        let identity = held.and_then(|held| obj(&held, "identity"));
        if let (Some(identity), Some(_)) = (identity, obj(&bridge, "net")) {
            Self::_unregister(this, int(&identity, "net_id"));
        }
    }

    #[func(gd_self)]
    fn _spectate_step(this: Gd<Self>, peer_id: i64, direction: i64) {
        let mut bridge: Obj = this.upcast();
        let session_id = seat(&bridge, peer_id);
        let Some(mut spectate) = obj(&bridge, "game").and_then(|game| obj(&game, "spectate"))
        else {
            return;
        };
        if session_id == 0 {
            return;
        }
        let who = player_key(session_id).to_variant();
        let moved = spectate.call("step", &[who, direction.to_variant()]);
        if !crate::net_glue::prop(&moved, "ok").booleanize() {
            let error = crate::net_glue::prop(&moved, "error");
            let message = crate::net_glue::prop(&error, "message").stringify();
            bridge.call("notice", &[peer_id.to_variant(), message.to_variant()]);
        }
    }

    /// Lets a READY peer in; one with no seat yet is kept until it has one.
    #[func(gd_self)]
    fn _admit(this: Gd<Self>, peer_id: i64) {
        admit(&mut this.upcast(), peer_id);
    }
}
