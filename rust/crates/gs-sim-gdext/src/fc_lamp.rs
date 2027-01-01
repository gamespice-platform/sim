//! Fatal Contact's flashlight switch on one player for one tick, for the tick loops that take the hands
//! ([`crate::own_tick`], [`crate::roster_turn`]).

use crate::roster_tick::{field, put};
use godot::prelude::*;
use gs_sim_world::{Lamp, Torch};
use std::rc::Rc;

crate::killview_roster::names! {
    _flashlight_held, _start_flashlight, allowed_maps, battery, battery_seconds, enabled, flashlight, flashlight_cfg,
    flashlight_charge, flashlight_map, flashlight_ready, is_alive, recharge_seconds, restart_charge, rust_lamp,
    rust_lamp_alive, rust_lamp_due, rust_lamp_press, rust_lamp_was,
}

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::new());
}

fn yes(of: &Gd<Object>, name: &StringName) -> bool {
    field(of, name).unwrap_or(false)
}

/// Takes the switch bit `pressed`: the light follows its rising edge. A player whose light the roster steps
/// (`rust_lamp`) only leaves the press for it.
pub(crate) fn hands(player: &mut Gd<Object>, pressed: bool, delta: f64) {
    let k = NAMES.with(Rc::clone);
    let was = yes(player, &k._flashlight_held);
    if was != pressed {
        put(player, &k._flashlight_held, pressed);
    }
    let Some(cfg) = field::<Gd<Object>>(player, &k.flashlight_cfg) else {
        return;
    };
    if !yes(player, &k.flashlight_ready) {
        player.call(&k._start_flashlight, &[]);
    }
    let edge = pressed && !was;
    let batched = yes(player, &k.rust_lamp);
    let alive = (edge || batched)
        && player
            .call(&k.is_alive, &[])
            .try_to_relaxed::<bool>()
            .unwrap_or(false);
    if batched {
        put(player, &k.rust_lamp_due, true);
        put(player, &k.rust_lamp_press, pressed);
        put(player, &k.rust_lamp_was, was);
        put(player, &k.rust_lamp_alive, alive);
        return;
    }
    let battery = yes(&cfg, &k.battery);
    if !battery && !(edge && alive) {
        return;
    }
    let number = |name: &StringName| field::<f64>(&cfg, name).unwrap_or(1.0);
    let lamp = Lamp {
        enabled: edge && yes(&cfg, &k.enabled) && allowed(player, &cfg, &k),
        battery,
        battery_seconds: number(&k.battery_seconds),
        recharge_seconds: number(&k.recharge_seconds),
        restart_charge: number(&k.restart_charge),
    };
    let on = yes(player, &k.flashlight);
    let mut torch = Torch {
        on,
        held: was,
        charge: field(player, &k.flashlight_charge).unwrap_or(1.0),
    };
    lamp.step(&mut torch, pressed, alive, delta);
    if torch.on != on {
        put(player, &k.flashlight, torch.on);
    }
    if battery {
        put(player, &k.flashlight_charge, torch.charge);
    }
}

/// Whether the map being played lets a light work.
fn allowed(player: &Gd<Object>, cfg: &Gd<Object>, k: &Names) -> bool {
    let maps: PackedStringArray = field(cfg, &k.allowed_maps).unwrap_or_default();
    let map: GString = field(player, &k.flashlight_map).unwrap_or_default();
    maps.is_empty() || maps.as_slice().contains(&map)
}
