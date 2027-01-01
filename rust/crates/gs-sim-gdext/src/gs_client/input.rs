//! The physics frame: sample once, then one command sent for every tick the clock says has passed.

use godot::classes::{Input, InputMap};
use godot::prelude::*;

use super::{GSSimClientFrame, new_of};
use crate::gs_net::match_link::{self as m, held, object};
use crate::net_clock_frame::{input_tick, synced};

pub(super) fn truth(host: &mut Gd<Object>, method: &str) -> bool {
    #[cfg(feature = "net_bits")]
    if matches!(method, "is_roaming" | "is_spectating") {
        return crate::gs_net::spectate::client::status(host, method == "is_roaming");
    }
    host.call(method, &[]).booleanize()
}

fn flag(of: &Gd<Object>, name: &str) -> bool {
    of.get(name).booleanize()
}

pub(super) fn pressed(action: &StringName) -> bool {
    InputMap::singleton().has_action(action) && Input::singleton().is_action_pressed(action)
}

/// `net` and `bridge`, on a connected client only.
fn connected(host: &Gd<Object>) -> Option<(Gd<Object>, Gd<Object>)> {
    let net = held(host, "net")?;
    let bridge = held(host, "bridge")?;
    crate::net_frame::running(&net).then_some((net, bridge))
}

/// The host's sampled command, or an empty one.
fn sample(frame: &GSSimClientFrame, host: &Gd<Object>, delta: f64) -> Option<Gd<Object>> {
    match held(host, "_sampler") {
        #[cfg(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        ))]
        Some(sampler) => crate::player_controller::sampler::sample_command(sampler, delta),
        #[cfg(not(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        )))]
        Some(mut sampler) => object(&sampler.call("sample", &[delta.to_variant()])),
        None => new_of(&frame.command, &[]),
    }
}

/// The clock moved by `delta`: how many ticks that was.
fn advance(net: &Gd<Object>, delta: f64) -> i64 {
    held(net, "clock").map_or(0, |clock| crate::net_clock_frame::advance(&clock, delta))
}

/// One `bridge.client_tick(tick, move, ..extra)` a tick. Each pass is its own tick: the clock has already moved by all
/// of them, so `input_tick()` is the last one on every pass.
fn send(
    net: &Gd<Object>,
    bridge: &mut Gd<Object>,
    ticks: i64,
    command: &Gd<Object>,
    extra: &[Variant],
) {
    let Some(clock) = held(net, "clock") else {
        return;
    };
    for i in 0..ticks {
        if !synced(&clock) {
            continue;
        }
        let tick = input_tick(&clock) - (ticks - 1 - i);
        #[cfg(all(feature = "witches", feature = "net_bits", feature = "net_core"))]
        if crate::lm_port::net::client(bridge, tick, command) {
            continue;
        }

        #[cfg(all(
            feature = "deathrun",
            feature = "doors",
            feature = "crowd",
            feature = "net_bits"
        ))]
        if crate::hide_seek_port::net::BRIDGE.extends(bridge)
            && crate::hide_seek_port::net::BRIDGE.own(bridge) & 256 == 0
        {
            crate::hide_seek_port::net::client(bridge.clone(), tick, Some(command.clone()));
            continue;
        }
        #[cfg(all(
            feature = "buses",
            feature = "vehicle",
            feature = "playlot",
            feature = "motor",
            feature = "volumes",
            feature = "events",
            feature = "players",
            feature = "weapon",
            feature = "present",
            feature = "killview",
            feature = "hull_view",
            feature = "rank",
            feature = "net_bits",
            feature = "net_core",
            feature = "snapshot",
            feature = "net_pack",
            feature = "weapon_net"
        ))]
        if crate::buses_port::net::client_tick(bridge, tick, command) {
            continue;
        }
        #[cfg(all(
            feature = "deathrun",
            feature = "net_bits",
            feature = "motor",
            feature = "net_pack",
            feature = "weapon_net"
        ))]
        if crate::deathrun_port::net::client(bridge, tick, command, extra) {
            continue;
        }
        let mut args = vec![tick.to_variant(), command.to_variant()];
        args.extend_from_slice(extra);
        bridge.call("client_tick", &args);
    }
}

pub(super) fn hide_seek(
    frame: &GSSimClientFrame,
    mut host: Gd<Object>,
    delta: f64,
    use_action: StringName,
    use_button: i64,
) {
    // The use key, held: the game makes the press from the edge, on the server or here.
    let hands = truth(&mut host, "_pointer_ours") || held(&host, "touch").is_some();
    let using = hands && !truth(&mut host, "_covered") && pressed(&use_action);
    if flag(&host, "_offline") {
        if let Some(mut player) = held(&host, "player") {
            player.set("wants_use", &using.to_variant());
        }
        return;
    }
    let Some((mut net, mut bridge)) = connected(&host) else {
        return;
    };
    // Snapshots read since the last frame are reconciled before the clock moves.
    crate::net_frame::flush_reconcile(&mut net);
    let ticks = advance(&net, delta);
    // Under the cover only the sampling waits, so the server sees an idle body until it lifts.
    if truth(&mut host, "_covered") {
        return;
    }
    let Some(mut command) = sample(frame, &host, delta) else {
        return;
    };
    let buttons = command.get("buttons").to::<i64>();
    let buttons = if using {
        buttons | use_button
    } else {
        buttons & !use_button
    };
    command.set("buttons", &buttons.to_variant());
    if truth(&mut host, "is_roaming") {
        // The roaming spectator flies a camera and does not walk the dead body about.
        command.set("move", &Vector2::ZERO.to_variant());
        command.set("buttons", &0i64.to_variant());
    }
    send(&net, &mut bridge, ticks, &command, &[]);
}

pub(crate) fn stamp(mut host: Gd<Object>, command: Option<Gd<Object>>, buttons: &PackedInt64Array) {
    let Some(mut command) = command else {
        return;
    };
    for (i, name) in ["_firing", "_alt", "_reloading"].into_iter().enumerate() {
        if let Some(button) = buttons.get(i) {
            let bits = command.get("buttons").to::<i64>();
            let bits = if flag(&host, name) {
                bits | button
            } else {
                bits & !button
            };
            command.set("buttons", &bits.to_variant());
        }
    }
    #[cfg(all(
        feature = "deathrun",
        feature = "course",
        feature = "motor",
        feature = "rank",
        feature = "present",
        feature = "players",
        feature = "survivors",
        feature = "net_bits",
        feature = "figure"
    ))]
    static DEATHRUN: crate::stock::Stock =
        crate::stock::Stock::new("dr_client.gd", &["is_roaming"]);
    #[cfg(all(
        feature = "deathrun",
        feature = "course",
        feature = "motor",
        feature = "rank",
        feature = "present",
        feature = "players",
        feature = "survivors",
        feature = "net_bits",
        feature = "figure"
    ))]
    let roaming = if host.is_class("GSSimDeathrunClientNode") && DEATHRUN.own(&host) == 0 {
        crate::deathrun_port::client::watching(&host).0 == 6
    } else {
        truth(&mut host, "is_roaming")
    };
    #[cfg(not(all(
        feature = "deathrun",
        feature = "course",
        feature = "motor",
        feature = "rank",
        feature = "present",
        feature = "players",
        feature = "survivors",
        feature = "net_bits",
        feature = "figure"
    )))]
    let roaming = truth(&mut host, "is_roaming");
    if roaming {
        command.set("move", &Vector2::ZERO.to_variant());
        command.set("buttons", &0i64.to_variant());
    }
}

#[cfg(all(
    feature = "deathrun",
    feature = "course",
    feature = "motor",
    feature = "rank",
    feature = "present",
    feature = "players",
    feature = "survivors",
    feature = "net_bits",
    feature = "figure"
))]
pub(super) fn deathrun(frame: &GSSimClientFrame, mut host: Gd<Object>, delta: f64) {
    if flag(&host, "_offline") {
        // The world samples for itself; what is left is what the client owns.
        let Some(mut player) = held(&host, "player") else {
            return;
        };
        if held(&player, "sampler").is_none() {
            return;
        }
        let pending = held(&player, "controller").and_then(|c| held(&c, "current_command"));
        if let Some(pending) = &pending {
            stamp(
                host.clone(),
                Some(pending.clone()),
                &host.get("_stamp_buttons").to(),
            );
            player.set("wanted_slot", &host.get("_slot"));
        }
        player.set(
            "aiming",
            &crate::deathrun_port::client::aim_sent(&host).to_variant(),
        );
        let using = flag(&host, "_use") && !crate::deathrun_port::client::covered(&host);
        player.set("wants_use", &using.to_variant());
        crate::deathrun_port::client::drive(&mut host, pending);
        return;
    }
    let Some((mut net, mut bridge)) = connected(&host) else {
        return;
    };
    crate::net_frame::flush_reconcile(&mut net);
    let ticks = advance(&net, delta);
    if crate::deathrun_port::client::covered(&host) {
        return;
    }
    let Some(command) = sample(frame, &host, delta) else {
        return;
    };
    stamp(
        host.clone(),
        Some(command.clone()),
        &host.get("_stamp_buttons").to(),
    );
    let extra = [
        host.get("_slot"),
        host.get("_use"),
        crate::deathrun_port::client::aim_sent(&host).to_variant(),
    ];
    send(&net, &mut bridge, ticks, &command, &extra);
    // A teleport turns the predicted body in the tick; the next command would turn it back. Read after the tick, so a
    // replay that crossed the same teleport re-aims to where the body is looking by then.
    if let (Some(player), Some(mut sampler)) = (held(&host, "player"), held(&host, "_sampler")) {
        let warps = player.get("warps");
        if warps != host.get("_seen_warps") {
            host.set("_seen_warps", &warps);
            if let Some(state) = held(&player, "controller").and_then(|c| held(&c, "state")) {
                let angle = |name: &str| state.get(name).try_to_relaxed::<f64>().unwrap_or(0.0);
                crate::script_answers::look_at(&mut sampler, angle("yaw"), angle("pitch"));
            }
        }
    }
    crate::deathrun_port::client::drive(&mut host, Some(command));
}

pub(super) fn buses(frame: &GSSimClientFrame, mut host: Gd<Object>, delta: f64, swing_button: i64) {
    if flag(&host, "_offline") {
        return;
    }
    let Some((net, mut bridge)) = connected(&host) else {
        return;
    };
    let ticks = advance(&net, delta);
    #[cfg(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank",
        feature = "net_bits",
        feature = "net_core",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::buses_port::net::covered(&mut host) {
        return;
    }
    #[cfg(not(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank",
        feature = "net_bits",
        feature = "net_core",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net"
    )))]
    if truth(&mut host, "_covered") {
        return;
    }
    // The keys that fly the free camera must not also walk the body that fell.
    #[cfg(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank",
        feature = "net_bits",
        feature = "net_core",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    let roaming = crate::buses_port::net::roaming(&mut host);
    #[cfg(not(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank",
        feature = "net_bits",
        feature = "net_core",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net"
    )))]
    let roaming = truth(&mut host, "is_roaming");
    let command = if roaming {
        host.set("_swinging", &false.to_variant());
        new_of(&frame.command, &[])
    } else {
        sample(frame, &host, delta)
    };
    let Some(mut command) = command else {
        return;
    };
    if flag(&host, "_swinging") {
        let held_buttons = m::int(&command, "buttons");
        command.set("buttons", &(held_buttons | swing_button).to_variant());
    }
    send(&net, &mut bridge, ticks, &command, &[]);
}

pub(super) fn look_at_me(frame: &GSSimClientFrame, mut host: Gd<Object>, delta: f64) {
    if flag(&host, "_offline") {
        return;
    }
    let Some((mut net, mut bridge)) = connected(&host) else {
        return;
    };
    if let Some(mut link) = held(&host, "link")
        && link.has_method("is_playing")
        && !link.call("is_playing", &[]).booleanize()
    {
        return;
    }
    let typing = held(&host, "_command").is_some_and(|c| flag(&c, "visible"))
        || held(&host, "chat").is_some_and(|mut c| c.call("is_typing", &[]).booleanize());
    // Under the cover the keys are not read, so the server and the prediction see an idle body.
    #[cfg(feature = "witches")]
    let covered = crate::lm_port::world::covered(&host);
    #[cfg(not(feature = "witches"))]
    let covered = truth(&mut host, "_covered");
    let sampled = if !typing && !covered {
        sample(frame, &host, delta)
    } else {
        new_of(&frame.command, &[])
    };
    let Some(command) = held(&host, "command_override").or(sampled) else {
        return;
    };
    crate::net_frame::flush_reconcile(&mut net);
    let ticks = advance(&net, delta);
    send(&net, &mut bridge, ticks, &command, &[]);
}
