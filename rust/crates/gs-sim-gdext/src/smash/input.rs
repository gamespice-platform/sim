//! One sample per physics frame, shared by the clock's catch-up ticks.
use super::game::{Obj, flag, int};
use super::{camera, net};
use crate::copter::GSSimCopter;
use crate::game_frame::{num, obj};
use crate::gs_weapon::{carry, zee::aim};
use crate::held_slot;
use crate::stock::Stock;
use godot::classes::{Engine, Input, input::MouseMode};
use godot::prelude::*;

pub(super) static CLIENT: Stock = Stock::new(
    "sc_client.gd",
    &[
        "_covered",
        "_stamp",
        "_aim_allowed",
        "_aim_sent",
        "_drive_view_model",
        "correct_drawn",
        "_server_count",
        "_follow_look",
        "_drive_offline",
        "_pointer_ours",
        "is_spectating",
        "is_roaming",
        "_present_aim",
        "_drive_spectator_camera",
        "_present_effects",
        "_present_flashlights",
        "_eye_is_ours",
        "_sync_touch",
        "_watched_through_eyes",
        "_fly_free_camera",
        "_key",
        "_level_mask",
        "_active_sampler",
    ],
);

pub(super) fn covered(client: &mut Obj) -> bool {
    if CLIENT.own(client) & 1 != 0 {
        return client.call("_covered", &[]).booleanize();
    }
    let Some(mut gate) = obj(client, "gate") else {
        return false;
    };
    static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
    if GATE.extends(&gate) && GATE.own(&gate) == 0 {
        int(&gate, "_state") != 2
    } else {
        !gate.call("is_open", &[]).booleanize()
    }
}

pub(super) fn pointer(client: &mut Obj) -> bool {
    if CLIENT.own(client) & (1 << 9) != 0 {
        return client.call("_pointer_ours", &[]).booleanize();
    }
    Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
}

pub(super) fn allowed(client: &mut Obj) -> bool {
    if CLIENT.own(client) & 4 != 0 {
        return client.call("_aim_allowed", &[]).booleanize();
    }
    pointer(client)
        && !flag(client, "third_person")
        && camera::mode(client) == 0
        && !covered(client)
        && obj(client, "player").is_some_and(|p| super::world::alive(&p) && !flag(&p, "riding"))
}

fn sent(client: &mut Obj) -> bool {
    if CLIENT.own(client) & 8 != 0 {
        return client.call("_aim_sent", &[]).booleanize();
    }
    allowed(client)
        && obj(client, "view_model")
            .map_or_else(|| flag(client, "_aiming"), |view| aim::is_aim_held(&view))
}

fn stamp(client: &mut Obj, command: &mut Obj) {
    if CLIENT.own(client) & 2 != 0 {
        client.call("_stamp", vslice![*command]);
        return;
    }
    if camera::mode(client) == 6 {
        command.set("move", &Vector2::ZERO.to_variant());
        command.set("buttons", &0i64.to_variant());
        return;
    }
    let mut buttons = int(command, "buttons") & !(7 << 5);
    for (name, bit) in [("_firing", 5), ("_alt", 6), ("_reloading", 7)] {
        if flag(client, name) {
            buttons |= 1 << bit;
        }
    }
    command.set("buttons", &buttons.to_variant());
}

fn count(client: &mut Obj, rig: &Obj) -> Option<(i64, i64, i64)> {
    if CLIENT.own(client) & 64 != 0 {
        let source = client
            .call("_server_count", &[])
            .try_to::<VarDictionary>()
            .ok()?;
        if source.is_empty() || source.get("busy").is_some_and(|v| v.booleanize()) {
            return None;
        }
        return Some((
            source.at("slot").to(),
            source.at("magazine").to(),
            source.at("reserve").to(),
        ));
    }
    if flag(client, "_offline") {
        let world = obj(&obj(client, "player")?, "weapons")?;
        if world.instance_id() == rig.instance_id() {
            return None;
        }
        let arsenal = obj(&world, "arsenal")?;
        if held_slot::is_switching(&arsenal) || held_slot::is_reloading(&arsenal) {
            return None;
        }
        let held = held_slot::current(&arsenal).try_to::<Obj>().ok()?;
        let pool = obj(&held, "def")?.get("ammo_type").to::<StringName>();
        let reserve = if pool.is_empty() {
            0
        } else {
            carry::counts(&arsenal, &pool).0
        };
        return Some((
            held_slot::current_slot(&arsenal).to(),
            int(&held, "magazine"),
            reserve,
        ));
    }
    let bridge = obj(client, "bridge")?;
    let mine = bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .get(&client.get("_watch_id"))?
        .try_to::<Obj>()
        .ok()?;
    if flag(&mine, "net_reloading") || flag(&mine, "net_switching") {
        return None;
    }
    Some((
        int(&mine, "net_slot"),
        int(&mine, "net_magazine"),
        int(&mine, "net_reserve"),
    ))
}

fn correct(client: &mut Obj) -> bool {
    if CLIENT.own(client) & 32 != 0 {
        return client.call("correct_drawn", &[]).booleanize();
    }
    if num(client, "_drawn_quiet") < 0.6 {
        return false;
    }
    let Some(rig) = obj(client, "weapons") else {
        return false;
    };
    let Some(arsenal) = obj(&rig, "arsenal") else {
        return false;
    };
    let Some((slot, magazine, reserve)) = count(client, &rig) else {
        return false;
    };
    let Ok(mut held) = held_slot::current(&arsenal).try_to::<Obj>() else {
        return false;
    };
    if held_slot::current_slot(&arsenal).to::<i64>() != slot
        || held_slot::is_reloading(&arsenal)
        || held_slot::is_switching(&arsenal)
    {
        return false;
    }
    let Some(def) = obj(&held, "def") else {
        return false;
    };
    let capacity = int(&def, "magazine");
    let mut changed = false;
    if capacity > 0 && int(&held, "magazine") != magazine {
        held.set("magazine", &magazine.clamp(0, capacity).to_variant());
        changed = true;
    }
    let pool = def.get("ammo_type").to::<StringName>();
    if !pool.is_empty()
        && !flag(&def, "infinite_reserve")
        && carry::counts(&arsenal, &pool).0 != reserve
        && let Some(mut ammo) = obj(&arsenal, "_ammo")
    {
        carry::set_pool(&mut ammo, &pool.to_variant(), reserve.max(0), false);
        changed = true;
    }
    changed
}

fn drawn(client: &mut Obj, command: Option<Obj>) {
    if CLIENT.own(client) & 16 != 0 {
        client.call("_drive_view_model", vslice![command]);
        return;
    }
    let (Some(game), Some(weapons), Some(gun), Ok(turn)) = (
        obj(client, "game"),
        obj(client, "weapons"),
        obj(client, "_gun_command_last"),
        client
            .get("_gun_turn")
            .try_to::<Gd<crate::armed_turn::GSSimArmedTurn>>(),
    ) else {
        return;
    };
    if obj(client, "player").is_none() {
        return;
    }
    let previous = client.get("_gun_command");
    client.set("_gun_command_last", &previous);
    client.set("_gun_command", &gun.to_variant());
    let tick =
        int(&game, "round_number") * 100000 + Engine::singleton().get_physics_frames() as i64;
    let busy = turn.bind().drawn(
        weapons,
        command,
        gun,
        int(client, "_slot"),
        sent(client),
        tick,
    );
    let quiet = if busy {
        0.0
    } else {
        num(client, "_drawn_quiet") + 1.0 / num(&game, "tick_rate").max(1.0)
    };
    client.set("_drawn_quiet", &quiet.to_variant());
    correct(client);
}

/// Binds the settings' sensitivity and invert to the tunables the offline sampler reads now: a
/// respawn builds fresh ones. The old object is unbound, so a session does not collect one a round.
fn look(client: &mut Obj, sampler: &Obj) {
    if CLIENT.own(client) & 128 != 0 {
        client.call("_follow_look", &[]);
        return;
    }
    if let Some(mut settings) = obj(client, "settings")
        && let Some(tuned) = obj(sampler, "tunables")
        && client.get("_look_tunables") != tuned.to_variant()
    {
        if let Some(old) = obj(client, "_look_tunables")
            && let Some(mut applier) = obj(&settings, "applier")
        {
            applier.call("unbind", vslice![old]);
        }
        client.set("_look_tunables", &tuned.to_variant());
        settings.call("bind_look", vslice![tuned]);
    }
}

fn offline(client: &mut Obj, delta: f64) {
    if CLIENT.own(client) & 256 != 0 {
        client.call("_drive_offline", vslice![delta]);
        return;
    }
    let Some(mut player) = obj(client, "player") else {
        return;
    };
    let Some(sampler) = obj(&player, "sampler") else {
        return;
    };
    look(client, &sampler);
    let mut pending =
        obj(&player, "controller").and_then(|controller| obj(&controller, "current_command"));
    if let Some(command) = pending.as_mut() {
        stamp(client, command);
        player.set("wanted_slot", &client.get("_slot"));
        player.set("aiming", &sent(client).to_variant());
    }
    drawn(client, pending);
}

pub(super) fn physics(client: &mut Obj, delta: f64) {
    if flag(client, "_offline") {
        offline(client, delta);
        return;
    }
    let Some(mut net) = obj(client, "net").filter(crate::net_frame::running) else {
        return;
    };
    let (Some(mut bridge), Some(clock)) = (obj(client, "bridge"), obj(&net, "clock")) else {
        return;
    };
    crate::net_frame::flush_reconcile(&mut net);
    let ticks = crate::net_clock_frame::advance(&clock, delta);
    if covered(client) {
        return;
    }
    let mut command = obj(client, "_sampler")
        .and_then(|sampler| crate::player_controller::sampler::sample_command(sampler, delta))
        .or_else(crate::player_controller::drive::new_command);
    if let Some(move_cmd) = command.as_mut() {
        stamp(client, move_cmd)
    }
    for i in 0..ticks {
        if !crate::net_clock_frame::synced(&clock) {
            continue;
        }
        let tick = crate::net_clock_frame::input_tick(&clock) - (ticks - 1 - i);
        let slot = int(client, "_slot");
        let aim = sent(client);
        if !net::BRIDGE.extends(&bridge) || net::BRIDGE.own(&bridge) & 4 != 0 {
            bridge.call("client_tick", vslice![tick, command, slot, aim]);
        } else {
            net::client_tick(&mut bridge, tick, command.clone(), slot, aim)
        }
    }
    drawn(client, command);
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn physics_client(mut client: Obj, delta: f64) {
        physics(&mut client, delta)
    }
    #[func]
    fn stamp_client(mut client: Obj, command: Option<Obj>) {
        let _entered = crate::stock::entered(&client, "_stamp");
        if let Some(mut command) = command {
            stamp(&mut client, &mut command)
        }
    }
    #[func]
    fn drawn_client(mut client: Obj, command: Option<Obj>) {
        let _entered = crate::stock::entered(&client, "_drive_view_model");
        drawn(&mut client, command)
    }
    /// Once, when a client adopts its offline player.
    #[func]
    fn follow_look(mut client: Obj) {
        if let Some(sampler) = obj(&client, "player").and_then(|p| obj(&p, "sampler")) {
            look(&mut client, &sampler)
        }
    }
    /// What the command says about the sights; for a tool.
    #[func]
    fn aim_sent(mut client: Obj) -> bool {
        sent(&mut client)
    }
    #[func]
    fn correct_drawn(mut client: Obj) -> bool {
        let _entered = crate::stock::entered(&client, "correct_drawn");
        correct(&mut client)
    }
}
