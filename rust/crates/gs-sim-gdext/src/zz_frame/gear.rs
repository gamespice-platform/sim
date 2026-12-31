//! Weapon and ammunition events on the local rig and the server mirror.
use super::{GSSimZzFrame, Obj, floor, obj};
use crate::{
    gs_weapon::{carry, inventory},
    zz_asks::dict,
    zz_tick::{flag, int},
};
use godot::prelude::*;

fn gear(client: &mut Obj, id: &StringName, drop: bool) {
    let Some(mut player) = obj(client, "player") else {
        return;
    };
    let Some(game) = obj(client, "game") else {
        return;
    };
    let def = super::floor::script(client, "ZzWeapons").and_then(|mut weapons| {
        let mut defs = crate::zz_asks::dict(&weapons, "_by_id");
        if defs.is_empty() {
            weapons.call("all_defs", &[]);
            defs = crate::zz_asks::dict(&weapons, "_by_id");
        }
        defs.get(id).and_then(|v| v.try_to::<Obj>().ok())
    });
    if def.is_none() && !(drop && matches!(id.to_string().as_str(), "medkit" | "pills")) {
        return;
    }
    if let Some(bridge) = obj(client, "bridge").filter(|_| !flag(client, "_offline")) {
        let mut w = gs_sim_snapshot::Writer::new();
        crate::net_bits::stream::write_text(&mut w, &id.to_string(), 64);
        w.write_varint(i64::from(drop));
        bridge
            .clone()
            .call("_ask", vslice![5, PackedByteArray::from(w.bytes)]);
    } else {
        let Some(mut layer) = obj(&game, "weapon_layer") else {
            return;
        };
        #[cfg(feature = "hull_view")]
        if !crate::zz_roster::gear(&mut layer, &mut player, id, drop) {
            return;
        }
        #[cfg(not(feature = "hull_view"))]
        if !layer.call("gear", vslice![player, id, drop]).booleanize() {
            return;
        }
    }
    if !drop && let Some(def) = def {
        if let Some(mut items) = obj(client, "_items") {
            items.set("held", &StringName::new().to_variant());
        }
        client.set("_slot", &def.get("slot"));
    }
}

fn strip(client: &mut Obj) {
    client.set("_slot", &0i64.to_variant());
    if let Some(mut items) = obj(client, "_items") {
        items.set("held", &StringName::new().to_variant());
    }
    let Some(mut arsenal) = obj(client, "weapons").and_then(|rig| obj(&rig, "arsenal")) else {
        return;
    };
    inventory::clear(&mut arsenal);
    let Some(mut ammo) = obj(&arsenal, "_ammo") else {
        return;
    };
    if crate::zz_own::says_again(&ammo, &["clear", "_bump"]) {
        ammo.call("clear", &[]);
        return;
    }
    dict(&ammo, "_pools").clear();
    let mut revision = ammo.get("revision_box").to::<VarArray>();
    if !revision.is_empty() {
        let value = revision.at(0).to::<i64>() + 1;
        revision.set(0, value);
        if revision.len() > 1 {
            revision.set(1, -1i64);
        }
    }
}

pub(super) fn mirror(client: &Obj, game: &Obj, arsenal: &mut Obj) {
    let (Some(mut layer), Some(config)) = (obj(client, "_mirror"), obj(game, "config")) else {
        return;
    };
    layer.set("mirror", &true.to_variant());
    if !crate::zz_own::says_again(&layer, &["sync"])
        && let Ok(mut watch) = layer
            .get("watch")
            .try_to::<Gd<crate::zz_carry_watch::GSSimZzCarryWatch>>()
    {
        let effects = crate::any_dict::no_array();
        if watch.bind_mut().moved(config.clone(), effects.clone()) {
            crate::zz_carry_watch::sync(&watch.bind(), &mut layer, &config, &effects);
        }
    } else {
        layer.call("sync", vslice![config]);
    }
    arsenal.set("carry", &layer.get("carry"));
}

fn arm(client: &mut Obj, id: &StringName) {
    let (Some(mut player), Some(game)) = (obj(client, "player"), obj(client, "game")) else {
        return;
    };
    if obj(client, "weapons").is_none() {
        client.call("_make_local_rig", &[]);
    }
    let Some(mut rig) = obj(client, "weapons") else {
        return;
    };
    let Some(mut arsenal) = obj(&rig, "arsenal") else {
        return;
    };
    if !flag(client, "_prewarmed") {
        client.call("_prewarm_weapons", vslice![id]);
    }
    player.set("view_rig", &rig.to_variant());
    mirror(client, &game, &mut arsenal);
    if let Some(mut feel) = obj(&game, "combat_feel") {
        feel.call("attach", vslice![arsenal]);
    }
    if obj(&arsenal, "attachments").is_none() {
        crate::zz_client_fx::menus::inventory::fits::wear(client);
    }
    let def = inventory::definition(&arsenal, id);
    let wider = if def.as_ref().is_some_and(|def| int(def, "slot") == 5) {
        game.get("hands")
            .try_to::<Gd<crate::zz_hands::GSSimZzHands>>()
            .ok()
            .and_then(|hands| hands.bind().widen(&mut arsenal))
    } else {
        None
    };
    let answer = if crate::zz_own::says_again(&rig, &["give"]) || !flag(&rig, "_ready_for_use") {
        rig.call("give", vslice![id, true]).try_to::<Obj>().ok()
    } else {
        Some(inventory::give(&mut arsenal, id, true))
    };
    if let Some((mut rules, capacity)) = wider {
        rules.set("slot_capacity", &capacity.to_variant());
    }
    if !answer.is_some_and(|v| flag(&v, "ok")) {
        return;
    }
    if let Some(def) = def {
        let tags = def.get("tags").to::<Array<StringName>>();
        if int(client, "_slot") == 0
            || !(tags.contains(&StringName::from("melee"))
                || tags.contains(&StringName::from("thrown")))
        {
            client.set("_slot", &def.get("slot"));
        }
    }
    if let Ok(node) = player.try_cast::<godot::classes::Node3D>() {
        floor::sound(
            client,
            &StringName::from("weapon"),
            id,
            true,
            node.get_global_position(),
        );
    }
}

fn ammo(client: &mut Obj) {
    if let Some(mut arsenal) = obj(client, "weapons").and_then(|rig| obj(&rig, "arsenal"))
        && let Some(ammo) = obj(&arsenal, "_ammo")
    {
        let caps = dict(&ammo, "_caps");
        let mut pools = dict(&ammo, "_pools")
            .keys_array()
            .iter_shared()
            .map(|key| key.to::<StringName>())
            .collect::<Vec<_>>();
        pools.sort_by_key(|key| key.to_string());
        for pool in pools {
            let cap = caps.get(&pool).map_or(0, |v| v.to::<i64>()).max(1);
            carry::add_ammo(&mut arsenal, &pool, cap);
        }
    }
    if let Some(player) =
        obj(client, "player").and_then(|p| p.try_cast::<godot::classes::Node3D>().ok())
    {
        floor::sound(
            client,
            &StringName::from("ammo"),
            &StringName::new(),
            true,
            player.get_global_position(),
        );
    }
}

#[godot_api]
impl GSSimZzFrame {
    #[func]
    fn gear_requested(id: StringName, mut client: Obj, drop: bool) {
        gear(&mut client, &id, drop);
    }

    #[func]
    fn arm_received(session: i64, id: StringName, mut client: Obj) {
        if session != int(&client, "_watch_id") {
            return;
        }
        client.set("_armed_told", &true.to_variant());
        if id.is_empty() {
            strip(&mut client);
        } else {
            arm(&mut client, &id);
        }
    }
    #[func]
    fn ammo_received(id: i64, mut client: Obj) {
        if id == 0 {
            super::notices::play(&client, "healed");
        } else {
            ammo(&mut client);
        }
    }
    #[func]
    fn local_armed(id: StringName, weapon: StringName, client: Obj) {
        if id == "local" {
            Self::arm_received(int(&client, "_watch_id"), weapon, client);
            return;
        }
        let (Some(mut hands), Some(game)) = (obj(&client, "hands"), obj(&client, "game")) else {
            return;
        };
        let Some(player) = crate::zz_asks::player(&game, &id.to_variant()) else {
            return;
        };
        if !crate::zz_own::says_again(&hands, &["listen"])
            && let Ok(watch) = hands
                .get("_changes")
                .try_to::<Gd<crate::zz_client_fx::hands_watch::GSSimZzHandsWatch>>()
        {
            crate::zz_client_fx::hands_watch::GSSimZzHandsWatch::listen(watch, hands, player);
        } else {
            hands.call("listen", vslice![player]);
        }
    }
    #[func]
    fn local_disarmed(id: StringName, client: Obj) {
        if id == "local" {
            Self::arm_received(int(&client, "_watch_id"), StringName::new(), client);
        }
    }
    #[func]
    fn local_ammo(id: StringName, mut client: Obj) {
        if id == "local" {
            ammo(&mut client);
        }
    }
    #[func]
    fn strip_local(mut client: Obj) {
        strip(&mut client);
    }
}
