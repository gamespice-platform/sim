//! Server equipment changes and the handover of a weapon picked up on the floor.
use super::{
    GSSimPlaylotNet, Obj, broadcast,
    events::session,
    flag, obj,
    players::drop_toy,
    tools::{charge, notice},
};
use crate::{gs_net::arena_join as join, net_bits::stream::write_text, stock::Stock};
use godot::prelude::*;
use gs_sim_snapshot::Writer;
static ASK: Stock = Stock::new("playlot_net_bridge_ask.gd", &["_give_weapon"]);
static MID: Stock = Stock::new(
    "playlot_net_bridge_mid.gd",
    &["_select_tool", "_sync_multi"],
);
static BASE: Stock = Stock::new("playlot_net_bridge_base.gd", &["_restore_tool_mode"]);
pub(super) const MODES: [&str; 6] = ["phys", "grav", "impulse", "spawn", "remover", "toolgun"];
fn sync(bridge: &mut Obj, game: &Obj, id: i64, player_id: &Variant) {
    if MID.own(bridge) & 2 != 0 {
        bridge.call("_sync_multi", vslice![id, *player_id]);
        return;
    }
    let Some(mut player) = join::player(game, player_id) else {
        return;
    };
    let held = bridge
        .get("_tool_of")
        .to::<VarDictionary>()
        .get(id)
        .unwrap_or_default()
        .stringify()
        .to_string();
    let mode = MODES
        .iter()
        .position(|m| *m == held)
        .map_or(-1, |i| i as i64);
    player.set("multi_mode", &mode.to_variant());
}
fn announce(bridge: &Obj, id: i64, weapon: &StringName) {
    let mut writer = Writer::new();
    writer.write_varint(id);
    write_text(&mut writer, &weapon.to_string(), 64);
    broadcast(bridge, 7, &PackedByteArray::from(writer.bytes));
}
fn release(game: &Obj, player: &Obj) {
    game.clone().call("phys_gun_release", vslice![*player]);
    if let Some(mut gun) = obj(player, "grav_gun") {
        gun.call("drop", &[]);
    }
}
fn disarm(player: &mut Obj) {
    if let Some(mut rig) = obj(player, "zee_rig").and_then(|rig| rig.try_cast::<Node>().ok()) {
        if let Some(mut parent) = rig.get_parent() {
            parent.remove_child(&rig);
        }
        rig.queue_free();
    }
    player.set("zee_rig", &Variant::nil());
}
fn draw(bridge: &Obj, game: &Obj, player: &Obj, def: &Obj) -> Option<Obj> {
    let mut zee = obj(bridge, "PlaylotZee")?;
    let tick = game.clone().call("current_tick", &[]);
    zee.call(
        "arm",
        vslice![
            *player,
            *def,
            2i64,
            true,
            game.get("tick_rate"),
            tick,
            Variant::nil(),
            game.get("ads_rules")
        ],
    )
    .try_to()
    .ok()
}
fn restore(bridge: &mut Obj, id: i64, mut toy: Obj) {
    if BASE.own(bridge) != 0 {
        bridge.call("_restore_tool_mode", vslice![id, toy]);
        return;
    }
    let Some(saved) = bridge
        .get("_tool_settings_of")
        .to::<VarDictionary>()
        .get(id)
        .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
    else {
        return;
    };
    if saved.len() >= 2 && toy.has_method("set_mode") {
        toy.call("set_mode", &[saved.at(0), saved.at(1)]);
    }
}
pub(super) fn select(
    bridge: &mut Obj,
    game: &Obj,
    id: i64,
    player_id: &Variant,
    tool: &StringName,
) {
    if MID.own(bridge) & 1 != 0 {
        bridge.call("_select_tool", vslice![id, *player_id, *tool]);
        return;
    }
    if !matches!(tool.to_string().as_str(), "phys" | "grav") {
        return;
    }
    let Some(mut player) = join::player(game, player_id) else {
        return;
    };
    release(game, &player);
    disarm(&mut player);
    drop_toy(bridge, id);
    bridge.get("_tool_of").to::<VarDictionary>().set(id, tool);
    sync(bridge, game, id, player_id);
    announce(bridge, id, tool);
}
pub(super) fn give(
    bridge: &mut Obj,
    game: &Obj,
    id: i64,
    player_id: &Variant,
    weapon: &StringName,
) {
    if ASK.own(bridge) != 0 {
        bridge.call("_give_weapon", vslice![id, *player_id, *weapon]);
        return;
    }
    let Some(mut player) = join::player(game, player_id) else {
        return;
    };
    let Ok(def) = game
        .clone()
        .call("weapon_def", vslice![*weapon])
        .try_to::<Obj>()
    else {
        return;
    };
    if let Err(reason) = charge(bridge, player_id, weapon, false) {
        notice(bridge, id, &reason);
        return;
    }
    let is_zee = def.get("meta").call("has", vslice!["zee"]).booleanize();
    let mut equipped = bridge.get("_tool_of").to::<VarDictionary>();
    if is_zee
        && equipped.get(id) == Some(weapon.to_variant())
        && let Some(rig) = obj(&player, "zee_rig")
        && let Some(mut zee) = obj(bridge, "PlaylotZee")
        && zee.call("is_rig", vslice![rig]).booleanize()
    {
        if zee.call("refill", vslice![rig]).booleanize() {
            notice(bridge, id, "Ammunition refilled.");
        }
        return;
    }
    drop_toy(bridge, id);
    if is_zee {
        release(game, &player);
        if draw(bridge, game, &player, &def).is_some() {
            equipped.set(id, weapon);
        }
    } else {
        disarm(&mut player);
        if let Some(mut factory) = obj(bridge, "PlaylotWeapons")
            && let Ok(mut toy) = factory.call("make", vslice![def]).try_to::<Obj>()
        {
            release(game, &player);
            toy.call("equip", vslice![*game, def]);
            toy.set("wielder", player_id);
            let armed = bridge
                .get("_armed_of")
                .to::<VarDictionary>()
                .get(id)
                .unwrap_or_else(|| StringName::default().to_variant());
            toy.set("armed", &armed);
            if !toy.get("place_build").is_nil() {
                bridge.call("_rig_spawn_toy", vslice![id, toy]);
            }
            restore(bridge, id, toy.clone());
            bridge.get("_toy_of").to::<VarDictionary>().set(id, &toy);
            equipped.set(id, weapon);
        }
    }
    sync(bridge, game, id, player_id);
    announce(bridge, id, weapon);
}
pub(super) fn picked(bridge: &mut Obj, player_id: StringName, state: VarDictionary) {
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let Some(player) = join::player(&game, &player_id.to_variant()) else {
        return;
    };
    let weapon = StringName::from(format!("zee_{}", state.at("id").stringify()).as_str());
    let Ok(def) = game
        .clone()
        .call("weapon_def", vslice![weapon])
        .try_to::<Obj>()
    else {
        return;
    };
    let id = session(&player_id);
    drop_toy(bridge, id);
    release(&game, &player);
    let Some(rig) = draw(bridge, &game, &player, &def) else {
        return;
    };
    if let Some(mut arsenal) = obj(&rig, "arsenal") {
        arsenal.call("apply_dropped", vslice![state]);
    }
    bridge
        .get("_tool_of")
        .to::<VarDictionary>()
        .set(id, &weapon);
    announce(bridge, id, &weapon);
}
#[godot_api(secondary)]
impl GSSimPlaylotNet {
    #[func(gd_self)]
    fn _select_tool(this: Gd<Self>, session_id: i64, id: StringName, tool_id: StringName) {
        let _entered = crate::stock::entered(&this, "_select_tool");
        let mut bridge = this.upcast();
        if let Some(game) = obj(&bridge, "game") {
            select(&mut bridge, &game, session_id, &id.to_variant(), &tool_id);
        }
    }
    #[func(gd_self)]
    fn _give_weapon(this: Gd<Self>, session_id: i64, id: StringName, weapon_id: StringName) {
        let _entered = crate::stock::entered(&this, "_give_weapon");
        let mut bridge = this.upcast();
        if let Some(game) = obj(&bridge, "game") {
            give(&mut bridge, &game, session_id, &id.to_variant(), &weapon_id);
        }
    }
    #[func(gd_self)]
    fn _on_weapon_picked_up(this: Gd<Self>, player_id: StringName, weapon_id: StringName) {
        let mut bridge = this.upcast();
        if obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server"))
            && let Some(game) = obj(&bridge, "game")
        {
            give(
                &mut bridge,
                &game,
                session(&player_id),
                &player_id.to_variant(),
                &weapon_id,
            );
        }
    }
    #[func(gd_self)]
    fn _sync_multi(this: Gd<Self>, session_id: i64, id: StringName) {
        let _entered = crate::stock::entered(&this, "_sync_multi");
        let mut bridge = this.upcast();
        if let Some(game) = obj(&bridge, "game") {
            sync(&mut bridge, &game, session_id, &id.to_variant());
        }
    }
    #[func(gd_self)]
    fn _restore_tool_mode(this: Gd<Self>, session_id: i64, toy: Obj) {
        let _entered = crate::stock::entered(&this, "_restore_tool_mode");
        restore(&mut this.upcast(), session_id, toy)
    }
}
