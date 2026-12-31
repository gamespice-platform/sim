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

/// The rules of `player`'s `flashlight_cfg` on its `flashlight_map` (`GSFlashlightRules.allowed_on`); `None` without one.
fn rules(player: &Gd<Object>) -> Option<Lamp> {
    let cfg: Gd<Object> = player.get("flashlight_cfg").try_to().ok()?;
    let number = |name: &str| cfg.get(name).try_to_relaxed::<f64>().ok();
    let maps = cfg.get("allowed_maps");
    let listed = || {
        maps.call("has", &[player.get("flashlight_map")])
            .booleanize()
    };
    let anywhere = maps.call("is_empty", &[]).booleanize();
    Some(Lamp {
        enabled: cfg.get("enabled").booleanize() && (anywhere || listed()),
        battery: cfg.get("battery").booleanize(),
        battery_seconds: number("battery_seconds")?,
        recharge_seconds: number("recharge_seconds")?,
        restart_charge: number("restart_charge")?,
    })
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// One tick of the flashlights of the players in [param players] (ids in [param ids]) whose `rust_lamp_due` is set: clears
    /// it, steps the light from the player's own `flashlight`, `flashlight_charge` and `rust_lamp_*`, and writes both back
    /// (the charge only where the player's `flashlight_cfg` has a battery). The first of them has the
    /// rules for all: its `flashlight_cfg` on its `flashlight_map`. Returns how many were stepped; -1 changed nothing, as
    /// it has no such rules.
    #[func]
    pub(crate) fn step_roster_lamps(
        &mut self,
        ids: PackedInt64Array,
        players: AnyArray,
        delta: f64,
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
                let Some(lamp) = rules(&player) else {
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
