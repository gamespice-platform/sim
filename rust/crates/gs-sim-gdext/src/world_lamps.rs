//! [`GSSimWorld`]'s flashlights over a roster of player objects: FC's `fc_rust_tick.gd` loop around
//! [method GSSimWorld.step_flashlights] is the specification.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_world::{Lamp, Torch};

use crate::roster_tick::{field, put};
use crate::world::GSSimWorld;

/// The script names read and written here, made once per call.
struct Names {
    due: StringName,
    press: StringName,
    was: StringName,
    alive: StringName,
    on: StringName,
    charge: StringName,
    cfg: StringName,
    battery: StringName,
}

impl Names {
    fn new() -> Self {
        Self {
            due: "rust_lamp_due".into(),
            press: "rust_lamp_press".into(),
            was: "rust_lamp_was".into(),
            alive: "rust_lamp_alive".into(),
            on: "flashlight".into(),
            charge: "flashlight_charge".into(),
            cfg: "flashlight_cfg".into(),
            battery: "battery".into(),
        }
    }
}

/// The rules `ask` answers for `player`; `None` when it answers anything but its five numbers.
fn rules(ask: &Callable, player: &Gd<Object>) -> Option<Lamp> {
    let told: PackedFloat64Array = ask.call(&[player.to_variant()]).try_to().ok()?;
    let &[
        enabled,
        battery,
        battery_seconds,
        recharge_seconds,
        restart_charge,
    ] = told.as_slice()
    else {
        return None;
    };
    Some(Lamp {
        enabled: enabled != 0.0,
        battery: battery != 0.0,
        battery_seconds,
        recharge_seconds,
        restart_charge,
    })
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// One tick of the flashlights of the players in [param players] (ids in [param ids]) whose `rust_lamp_due` is set: clears
    /// it, steps the light from the player's own `flashlight`, `flashlight_charge` and `rust_lamp_*`, and writes both back
    /// (the charge only where the player's `flashlight_cfg` has a battery). [param rules] is asked once, with the first of
    /// them, for `[enabled, battery, battery seconds, recharge seconds, restart charge]`; it must not call this object.
    /// Returns how many were stepped; -1 changed nothing, as the rules were no such row.
    #[func]
    fn step_roster_lamps(
        &mut self,
        ids: PackedInt64Array,
        players: AnyArray,
        delta: f64,
        rules: Callable,
    ) -> i64 {
        crate::calls::hit("GSSimWorld.step_roster_lamps");
        let k = Names::new();
        let mut asked = false;
        let mut stepped = 0;
        for (&id, player) in ids.as_slice().iter().zip(players.iter_shared()) {
            let Ok(mut player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            if field(&player, &k.due) != Some(true) {
                continue;
            }
            if !asked {
                let Some(lamp) = self::rules(&rules, &player) else {
                    return -1;
                };
                self.lamp = lamp;
                asked = true;
            }
            put(&mut player, &k.due, false);
            let was_on = field(&player, &k.on).unwrap_or(false);
            let mut torch = Torch {
                on: was_on,
                held: field(&player, &k.was).unwrap_or(false),
                charge: field(&player, &k.charge).unwrap_or(1.0),
            };
            let pressed = field(&player, &k.press).unwrap_or(false);
            let alive = field(&player, &k.alive).unwrap_or(false);
            self.lamp.step(&mut torch, pressed, alive, delta);
            self.torches.insert(id, torch);
            if torch.on != was_on {
                put(&mut player, &k.on, torch.on);
            }
            let cfg: Option<Gd<Object>> = field(&player, &k.cfg);
            if cfg.is_some_and(|cfg| field(&cfg, &k.battery) == Some(true)) {
                put(&mut player, &k.charge, torch.charge);
            }
            stepped += 1;
        }
        stepped
    }
}
