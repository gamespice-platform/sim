//! Inputs are sampled once, then used for each tick the network clock caught up by.
use super::map::{child, flag, num, real};
use super::view::GSSimWipeoutView;
use crate::stock::Stock;
use godot::classes::Engine;
use godot::prelude::*;

type Obj = Gd<Object>;
static CLIENT: Stock = Stock::new(
    "wo_client.gd",
    &[
        "_covered",
        "_fire_held",
        "_stamp",
        "_drive_view_model",
        "is_roaming",
        "is_spectating",
    ],
);
static BRIDGE: Stock = Stock::new("wo_net_bridge.gd", &["client_tick"]);
static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
static MOBILE: Stock = Stock::new("gs_mobile_controls.gd", &["is_held"]);

pub(super) fn covered(client: &mut Obj) -> bool {
    if CLIENT.own(client) & 1 != 0 {
        return client.call("_covered", &[]).booleanize();
    }
    let Some(mut gate) = child(client, "gate") else {
        return false;
    };
    if GATE.extends(&gate) && GATE.own(&gate) == 0 {
        num(&gate, "_state") != 2
    } else {
        !gate.call("is_open", &[]).booleanize()
    }
}

fn firing(client: &mut Obj) -> bool {
    if CLIENT.own(client) & 2 != 0 {
        return client.call("_fire_held", &[]).booleanize();
    }
    if flag(client, "_firing") {
        return true;
    }
    let Some(touch) = child(client, "_touch") else {
        return false;
    };
    if super::camera::mode(client) != 0 {
        return false;
    }
    let Some(mut controls) = child(&touch, "controls") else {
        return false;
    };
    let fire = StringName::from("fire");
    if !MOBILE.extends(&controls) || MOBILE.own(&controls) != 0 {
        return controls.call("is_held", vslice![fire]).booleanize();
    }
    if child(&controls, "autofire").is_some_and(|auto| flag(&auto, "firing")) {
        return true;
    }
    flag(&controls, "touch")
        && child(&controls, "buttons").is_some_and(|buttons| {
            buttons
                .get("_fingers")
                .to::<VarDictionary>()
                .iter_shared()
                .any(|(_, id)| id == fire.to_variant())
        })
}

fn busy(arsenal: &Obj) -> bool {
    flag(arsenal, "_reloading") || num(arsenal, "_switch_done_tick") >= 0
}
fn hand(arsenal: &Obj) -> Option<Obj> {
    arsenal
        .get("_slots")
        .to::<VarDictionary>()
        .get(&arsenal.get("_current"))?
        .try_to()
        .ok()
}
pub(super) fn definition(rig: &Obj) -> Option<Obj> {
    child(rig, "arsenal")
        .and_then(|arsenal| hand(&arsenal))
        .and_then(|slot| child(&slot, "def"))
}
fn reserve(arsenal: &Obj, pool: &StringName) -> i64 {
    child(arsenal, "_ammo")
        .and_then(|ammo| ammo.get("_pools").to::<VarDictionary>().get(pool))
        .and_then(|value| value.try_to().ok())
        .unwrap_or_default()
}

struct Count {
    slot: i64,
    magazine: i64,
    reserve: i64,
}
fn count(client: &Obj, rig: &Obj) -> Option<Count> {
    if flag(client, "_offline") {
        let world = child(&child(client, "player")?, "weapons")?;
        if world.instance_id() == rig.instance_id() {
            return None;
        }
        let arsenal = child(&world, "arsenal")?;
        if busy(&arsenal) {
            return None;
        }
        let held = hand(&arsenal)?;
        let def = child(&held, "def")?;
        let pool = def.get("ammo_type").to::<StringName>();
        return Some(Count {
            slot: num(&arsenal, "_current"),
            magazine: num(&held, "magazine"),
            reserve: reserve(&arsenal, &pool),
        });
    }
    let bridge = child(client, "bridge")?;
    let mine = bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .get(&client.get("_watch_id"))?
        .try_to::<Obj>()
        .ok()?;
    if flag(&mine, "net_reloading") || flag(&mine, "net_switching") {
        return None;
    }
    Some(Count {
        slot: num(&mine, "net_slot"),
        magazine: num(&mine, "net_magazine"),
        reserve: num(&mine, "net_reserve"),
    })
}

/// Seconds the drawn gun must be quiet before the server's count may overwrite it: longer than a shot's trip to the
/// server and its snapshot back, so no shot still in flight is undone.
const DRAWN_SETTLE_SEC: f64 = 0.6;

/// The drawn gun predicts, so a refused shot or a refill leaves it wrong and nothing else corrects it. True when it
/// changed anything.
fn correct(client: &Obj, rig: &Obj, arsenal: &Obj) -> bool {
    if real(client, "_drawn_quiet") < DRAWN_SETTLE_SEC || busy(arsenal) {
        return false;
    }
    let Some(source) = count(client, rig).filter(|source| source.slot == num(arsenal, "_current"))
    else {
        return false;
    };
    let Some(mut held) = hand(arsenal) else {
        return false;
    };
    let Some(def) = child(&held, "def") else {
        return false;
    };
    let mut changed = false;
    let capacity = num(&def, "magazine");
    if capacity > 0 && num(&held, "magazine") != source.magazine {
        held.set("magazine", &source.magazine.clamp(0, capacity).to_variant());
        changed = true;
    }
    let pool = def.get("ammo_type").to::<StringName>();
    if !pool.is_empty()
        && !flag(&def, "infinite_reserve")
        && reserve(arsenal, &pool) != source.reserve
        && let Some(mut ammo) = child(arsenal, "_ammo")
    {
        crate::gs_weapon::carry::set_pool(
            &mut ammo,
            &pool.to_variant(),
            source.reserve.max(0),
            false,
        );
        changed = true;
    }
    changed
}

#[godot_api(secondary)]
impl GSSimWipeoutView {
    /// Brings the drawn gun to the server's count now, by the same rule every physics frame uses.
    #[func]
    fn correct_drawn(client: Obj) -> bool {
        let Some(rig) = child(&client, "weapons") else {
            return false;
        };
        child(&rig, "arsenal").is_some_and(|arsenal| correct(&client, &rig, &arsenal))
    }

    #[func]
    fn stamp_client(&self, mut client: Obj, command: Obj) {
        let _entered = crate::stock::entered(&client, "_stamp");
        self.buttons(&mut client, &command);
    }
}

impl GSSimWipeoutView {
    pub(super) fn buttons(&self, client: &mut Obj, command: &Obj) {
        if CLIENT.own(client) & 4 != 0 {
            client.call("_stamp", vslice![*command]);
            return;
        }
        let fire = firing(client);
        self.stamp(
            Some(command.clone()),
            fire,
            flag(client, "_alt"),
            flag(client, "_reloading"),
        );
    }

    fn drive(&self, client: &mut Obj, command: Option<Obj>) {
        if CLIENT.own(client) & 8 != 0 {
            client.call("_drive_view_model", vslice![command]);
            return;
        }
        let Some(rig) = child(client, "weapons") else {
            return;
        };
        let Some(game) = child(client, "game") else {
            return;
        };
        if child(client, "player").is_none() {
            return;
        }
        let Some(gun) = child(client, "_gun_command_last") else {
            return;
        };
        let previous = client.get("_gun_command");
        client.set("_gun_command_last", &previous);
        client.set("_gun_command", &gun.to_variant());
        let pressed = self.gun(command, gun.clone(), num(client, "_slot"));
        let tick =
            num(&game, "round_number") * 100000 + Engine::singleton().get_physics_frames() as i64;
        crate::armed_turn::simulate(client, rig.clone(), gun, tick);
        let Some(arsenal) = child(&rig, "arsenal") else {
            return;
        };
        let quiet = if pressed & 5 != 0 || busy(&arsenal) {
            0.
        } else {
            real(client, "_drawn_quiet") + 1. / num(&game, "tick_rate").max(1) as f64
        };
        client.set("_drawn_quiet", &quiet.to_variant());
        correct(client, &rig, &arsenal);
    }

    pub(super) fn physics(&self, client: &mut Obj, delta: f64) {
        if flag(client, "_offline") {
            let Some(mut player) =
                child(client, "player").filter(|player| child(player, "sampler").is_some())
            else {
                return;
            };
            let pending = child(&player, "controller")
                .and_then(|controller| child(&controller, "current_command"));
            if let Some(command) = &pending {
                self.buttons(client, command);
                player.set("wanted_slot", &client.get("_slot"));
            }
            player.set("wants_grab", &client.get("_grab"));
            self.drive(client, pending);
            return;
        }
        #[cfg(all(
            feature = "net_bits",
            feature = "snapshot",
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present",
            feature = "net_pack",
            feature = "weapon_net"
        ))]
        {
            let Some(mut net) = child(client, "net").filter(crate::net_frame::running) else {
                return;
            };
            let Some(mut bridge) = child(client, "bridge") else {
                return;
            };
            let Some(clock) = child(&net, "clock") else {
                return;
            };
            let mut command = child(client, "_sampler")
                .filter(|_| !covered(client))
                .and_then(|sampler| {
                    crate::player_controller::sampler::sample_command(sampler, delta)
                })
                .or_else(crate::player_controller::drive::new_command);
            if let Some(command) = &mut command {
                self.buttons(client, command);
                if super::camera::mode(client) == 6 {
                    command.set("move", &Vector2::ZERO.to_variant());
                    command.set("buttons", &0i64.to_variant());
                }
            }
            crate::net_frame::flush_reconcile(&mut net);
            let ticks = crate::net_clock_frame::advance(&clock, delta);
            for i in 0..ticks {
                if !crate::net_clock_frame::synced(&clock) {
                    continue;
                }
                let tick = crate::net_clock_frame::input_tick(&clock) - (ticks - 1 - i);
                let slot = num(client, "_slot");
                let grab = flag(client, "_grab");
                if BRIDGE.extends(&bridge) && BRIDGE.own(&bridge) == 0 {
                    super::net::client_tick(&mut bridge, tick, command.clone(), slot, grab);
                } else {
                    bridge.call("client_tick", vslice![tick, command, slot, grab]);
                }
            }
            self.drive(client, command);
        }
    }
}
