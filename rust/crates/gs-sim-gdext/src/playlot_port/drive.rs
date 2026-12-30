//! `GSSimPlaylotDrive`: the local player's physics tick (`playlot_client_net.gd`). Connected, the netcode clock says how
//! many commands are stamped and the drawn gun runs from the same ones. Offline, the tools in hand act here and the rig's
//! shots are decided here.

use godot::classes::{Engine, Node3D};
use godot::prelude::*;

use super::{hands, object, shots};
use crate::fc_prop_guns::{carry_one, hold_one};
use crate::names::{alive, held, names, read, read_array, write};
use crate::stock::Stock;

/// `GSWeaponCommand.BUTTON_ATTACK` and `BUTTON_RELOAD`.
const BUSY_BUTTONS: i64 = 1 | (1 << 2);

static TOY: Stock = Stock::new("playlot_weapon.gd", &["tick", "_tick"]);

names!(Keys {
    _aim_sent,
    _holding,
    _net_buttons,
    _pulling,
    _reloading,
    _sampler,
    _synced,
    _zee_buttons,
    advance,
    age,
    arsenal,
    bridge,
    buttons,
    client_tick,
    clock,
    config,
    controller,
    flush_reconcile,
    gate,
    grav_gun,
    is_authority,
    is_open,
    is_running,
    link,
    net,
    phys_gun,
    pitch,
    player,
    player_id,
    playlot,
    predict_launches,
    sample,
    simulate_tick,
    spawns,
    state,
    tick,
    tick_rate,
    touch_others_props,
    weapon,
    yaw,
    zee_quiet,
    zee_rig,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The client's own tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotDrive {}

#[godot_api]
impl GSSimPlaylotDrive {
    /// One physics tick of [param client], a `PlaylotClient`.
    #[func]
    fn tick(&self, client: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimPlaylotDrive.tick");
        KEYS.with(|k| {
            if held::<Object>(&client, &k.link).is_some() {
                linked(k, client, delta);
            } else {
                alone(k, client, delta);
            }
        });
    }

    /// One tick of the drawn gun's quiet clock on [param player] (`zee_quiet`): reset by a trigger, a reload or a
    /// switch, else counted up by [param delta] seconds.
    #[func]
    fn note_drawn(
        &self,
        player: Option<Gd<Object>>,
        rig: Option<Gd<Object>>,
        command: Option<Gd<Object>>,
        delta: f64,
    ) {
        crate::calls::hit("GSSimPlaylotDrive.note_drawn");
        if let (Some(mut player), Some(rig)) = (player, rig) {
            KEYS.with(|k| quiet(k, &mut player, &rig, command.as_ref(), delta));
        }
    }
}

/// `_covered`: the load gate is still shut.
fn covered(k: &Keys, client: &Gd<Object>) -> bool {
    alive::<Object>(client, &k.gate)
        .is_some_and(|mut gate| !gate.call(&k.is_open, &[]).booleanize())
}

/// The netcode clock drives, not the engine's frame: the engine's rate and the server's need not agree.
fn linked(k: &Keys, mut client: Gd<Object>, delta: f64) {
    let net = alive::<Object>(&client, &k.net);
    let (Some(mut net), Some(mut bridge)) = (net, alive::<Object>(&client, &k.bridge)) else {
        return;
    };
    if !net.call(&k.is_running, &[]).booleanize() {
        return;
    }
    // Snapshots read since the last frame are reconciled before the clock moves: the replay runs to the clock's tick,
    // and after `advance` that is a tick `predict_tick` has yet to simulate.
    net.call(&k.flush_reconcile, &[]);
    let Some(mut clock) = held::<Object>(&net, &k.clock) else {
        return;
    };
    let ticks: i64 = clock
        .call(&k.advance, &[delta.to_variant()])
        .try_to()
        .unwrap_or(0);
    // Only the sampling waits for the cover: the mouse does not pile up a turn behind it.
    let Some(mut sampler) = held::<Object>(&client, &k._sampler) else {
        return;
    };
    if covered(k, &client) {
        return;
    }
    let step = alive::<Object>(&client, &k.playlot)
        .map_or(1, |game| read::<i64>(&game, &k.tick_rate))
        .max(1);
    for i in 0..ticks {
        if !read::<bool>(&clock, &k.is_authority) && !read::<bool>(&clock, &k._synced) {
            continue;
        }
        // `advance` moved the clock by every pass at once, so the passes still to come are taken off.
        let tick = read::<i64>(&clock, &k.tick) - (ticks - 1 - i);
        let sampled = sampler.call(&k.sample, &[delta.to_variant()]);
        let Some(mut command) = object(&sampled) else {
            continue;
        };
        let buttons = read::<i64>(&command, &k.buttons) | read::<i64>(&client, &k._net_buttons);
        write(&mut command, &k.buttons, buttons);
        let aim = client.call(&k._aim_sent, &[]).booleanize();
        let with = [tick.to_variant(), command.to_variant(), aim.to_variant()];
        bridge.call(&k.client_tick, &with);
        let span = 1.0 / step as f64;
        drawn(k, &client, &mut bridge, &command, tick, aim, span);
    }
}

/// The hands, from the command the server will run. What they fire is drawn and heard here and decided there.
fn drawn(
    k: &Keys,
    client: &Gd<Object>,
    bridge: &mut Gd<Object>,
    sent: &Gd<Object>,
    tick: i64,
    aim: bool,
    delta: f64,
) {
    let Some(mut player) = alive::<Object>(client, &k.player) else {
        return;
    };
    let Some(mut rig) = alive::<Object>(&player, &k.zee_rig) else {
        return;
    };
    let buttons = read(sent, &k.buttons);
    let (yaw, pitch) = (sent.get(&k.yaw), sent.get(&k.pitch));
    let Some(command) = hands::gun_command(&rig, buttons, &yaw, &pitch, aim) else {
        return;
    };
    let with = [command.to_variant(), tick.to_variant()];
    if let Some(outcome) = object(&rig.call(&k.simulate_tick, &with))
        && !read_array(&outcome, &k.spawns).is_empty()
    {
        let with = [outcome.to_variant(), player.to_variant()];
        bridge.call(&k.predict_launches, &with);
    }
    quiet(k, &mut player, &rig, Some(&command), delta);
}

fn quiet(
    k: &Keys,
    player: &mut Gd<Object>,
    rig: &Gd<Object>,
    command: Option<&Gd<Object>>,
    delta: f64,
) {
    let Some(arsenal) = alive::<Object>(rig, &k.arsenal) else {
        return;
    };
    let busy = command.is_some_and(|c| read::<i64>(c, &k.buttons) & BUSY_BUTTONS != 0)
        || read(&arsenal, &k._reloading)
        || crate::held_slot::is_switching(&arsenal);
    let now = if busy {
        0.0
    } else {
        read::<f64>(player, &k.zee_quiet) + delta.max(0.0)
    };
    write(player, &k.zee_quiet, now);
}

/// Offline the client is the server: its tools move props and its rig's shots shove and hurt.
fn alone(k: &Keys, mut client: Gd<Object>, delta: f64) {
    let Some(player) = alive::<Object>(&client, &k.player) else {
        return;
    };
    if covered(k, &client) {
        return;
    }
    let state = held::<Object>(&player, &k.controller).and_then(|c| held::<Object>(&c, &k.state));
    let Some(state) = state else {
        return;
    };
    // From the physics tick: the spring writes a velocity the solver takes on this step.
    if read(&client, &k._holding)
        && let Some(mut gun) = held::<Object>(&player, &k.phys_gun)
        && let Some((from, aim)) = hands::sight_line(&player)
    {
        let yaw = read::<f64>(&state, &k.yaw).to_radians() as f32;
        let view = Basis::from_axis_angle(Vector3::UP, yaw);
        hold_one(&mut gun, from, aim, view, delta);
    }
    if read(&client, &k._pulling)
        && let Some(mut gun) = held::<Object>(&player, &k.grav_gun)
        && let Some((from, aim)) = hands::sight_line(&player)
    {
        carry_one(&mut gun, from, aim, delta);
    }
    if let Some(toy) = alive::<Object>(&client, &k.weapon) {
        toy_tick(k, toy, &player, delta);
    }
    let Some(mut rig) = alive::<Object>(&player, &k.zee_rig) else {
        return;
    };
    let aim = client.call(&k._aim_sent, &[]).booleanize();
    let buttons = read(&client, &k._zee_buttons);
    let (yaw, pitch) = (state.get(&k.yaw), state.get(&k.pitch));
    let Some(command) = hands::gun_command(&rig, buttons, &yaw, &pitch, aim) else {
        return;
    };
    let tick = Engine::singleton().get_physics_frames() as i64;
    let with = [command.to_variant(), tick.to_variant()];
    let Some(outcome) = object(&rig.call(&k.simulate_tick, &with)) else {
        return;
    };
    let Some(game) = alive::<Object>(&client, &k.playlot) else {
        return;
    };
    let may_touch =
        held::<Object>(&game, &k.config).is_none_or(|c| read(&c, &k.touch_others_props));
    shots::shove(&player, &outcome, may_touch);
    shots::player_fired(&game, &read(&client, &k.player_id), &outcome);
}

/// A toy is ticked whether or not a button is down, for a charge, a cooldown or a beam: by its own script when it has
/// one, else only its age moves.
fn toy_tick(k: &Keys, mut toy: Gd<Object>, player: &Gd<Object>, delta: f64) {
    if TOY.own(&toy) == 0 {
        let age: f64 = read(&toy, &k.age);
        write(&mut toy, &k.age, age + delta);
        return;
    }
    let Some((from, aim)) = hands::sight_line(player) else {
        return;
    };
    let space = player
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .filter(|body| body.is_inside_tree())
        .and_then(|body| body.get_world_3d())
        .and_then(|mut world| world.get_direct_space_state());
    let with = [
        space.to_variant(),
        from.to_variant(),
        aim.to_variant(),
        delta.to_variant(),
    ];
    toy.call(&k.tick, &with);
}
