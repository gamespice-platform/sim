//! The halves of a player behaviour's tick that are one game's own, each handed to by a `GSSimNetPlayerWork`
//! (`input_by`, `step_by`): Playlot, Airdrift, Hungario and Fatal Contact.

use godot::classes::Time;
use godot::prelude::*;

use super::seat_behaviour::Seats;
use crate::names::read_dict;
use crate::stock::Stock;
use crate::{command_copy, controller_turn, hull_step};

type Obj = Gd<Object>;

fn held(owner: &Obj, name: &str) -> Option<Obj> {
    // A freed object does not convert.
    owner.get(name).try_to::<Obj>().ok()
}

fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}

fn authority(behaviour: &Obj) -> bool {
    held(behaviour, "identity").is_some_and(|identity| flag(&identity, "is_authoritative"))
}

/// The predicted player's controller, holding a copy of the behaviour's last command.
fn commanded(behaviour: &Obj, player: &Obj) -> Option<Obj> {
    let controller = held(player, "controller")?;
    if let Some(last) = held(behaviour, "last_move") {
        controller_turn::give(&controller, &command_copy::of(&last));
    }
    Some(controller)
}

fn ticked(behaviour: &Obj, method: &str, tick: i64) {
    if let Some(mut bridge) = held(behaviour, "bridge") {
        bridge.call(method, &[tick.to_variant()]);
    }
}

static PLAYLOT: Stock = Stock::new("playlot_player_net.gd", &["pull"]);
static AIRDRIFT: Stock = Stock::new("airdrift_player_net.gd", &["pull"]);
static HUNGARIO: Stock = Stock::new("hungry_piece_net.gd", &["pull"]);
/// The bridge and the combat layer hear an input through these; a class that overrides one is called.
static AIRDRIFT_COMBAT: Stock = Stock::new("airdrift_combat.gd", &["set_fire_command"]);
static HUNGARIO_BRIDGE: Stock = Stock::new("hungry_net_bridge.gd", &["note_command"]);

/// `GSWeaponCommand.BUTTON_ATTACK`.
const BUTTON_ATTACK: i64 = 1;

/// `PlaylotPlayerNet`'s tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotPlayerWork {
    seats: Seats,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimPlaylotPlayerWork {
    /// `wire` copies a ticked player onto its behaviour.
    #[func]
    fn seats(&mut self, wire: Obj) {
        crate::calls::hit("GSSimPlaylotPlayerWork.seats");
        self.seats.set(wire);
    }

    /// On the authority the whole game's tick. A predicting client steps its one player, against the players as it
    /// sees them while the hull view is live; a rider takes the command and is not walked.
    #[func]
    pub(crate) fn simulate(&self, behaviour: Obj, tick: i64, delta: f64, timer_scale: Variant) {
        crate::calls::hit("GSSimPlaylotPlayerWork.simulate");
        let Some(player) = held(&behaviour, "player") else {
            return;
        };
        if authority(&behaviour) {
            #[cfg(all(feature = "playlot", feature = "net_bits"))]
            if let Some(bridge) = held(&behaviour, "bridge")
                && super::playlot::ensure_game_ticked(&bridge, tick)
            {
                self.seats.pull(&PLAYLOT, behaviour, &timer_scale);
                return;
            }
            ticked(&behaviour, "ensure_game_ticked", tick);
        } else if let Some(_controller) = commanded(&behaviour, &player)
            && !flag(&player, "riding")
        {
            #[cfg(all(feature = "playlot", feature = "net_bits"))]
            if let Some(game) = held(&behaviour, "bridge").and_then(|bridge| held(&bridge, "game"))
            {
                crate::hull_step::against(&game, &player.get("player_id"), tick, || {
                    crate::playlot_port::players::move_player(&player, tick, delta);
                });
                self.seats.pull(&PLAYLOT, behaviour, &timer_scale);
                return;
            }
            let step = Callable::from_object_method(&player, "step_controller")
                .bind(&[tick.to_variant(), delta.to_variant()]);
            let hulls = held(&behaviour, "bridge")
                .and_then(|bridge| held(&bridge, "game"))
                .and_then(|game| held(&game, "hull_view"));
            match hulls.filter(|hulls| hulls.clone().call("live", &[]).booleanize()) {
                Some(mut hulls) => {
                    hulls.call(
                        "around",
                        &[
                            player.get("player_id"),
                            tick.to_variant(),
                            step.to_variant(),
                        ],
                    );
                }
                _ => {
                    player
                        .clone()
                        .call("step_controller", &[tick.to_variant(), delta.to_variant()]);
                }
            }
        }
        self.seats.pull(&PLAYLOT, behaviour, &timer_scale);
    }
}

/// What `AirdriftPlayerNet` does after an input's rows, and its tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftPlayerWork {
    seats: Seats,
    /// `gs_weapon_command.gd`, for the trigger an input carries.
    command: Option<Obj>,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimAirdriftPlayerWork {
    /// `wire` copies a ticked player onto its behaviour; `command` is the script of a weapon command.
    #[func]
    fn seats(&mut self, wire: Obj, command: Obj) {
        crate::calls::hit("GSSimAirdriftPlayerWork.seats");
        self.seats.set(wire);
        self.command = Some(command);
    }

    /// The trigger reaches the combat layer with the input, which a replay runs as a fresh tick does.
    #[func]
    pub(crate) fn after_input(&self, behaviour: Obj, input: Obj) {
        crate::calls::hit("GSSimAirdriftPlayerWork.after_input");
        let (Some(mut player), Some(script)) = (held(&behaviour, "player"), &self.command) else {
            return;
        };
        let combat = held(&behaviour, "bridge")
            .and_then(|bridge| held(&bridge, "game"))
            .and_then(|game| held(&game, "combat"));
        let Some(mut combat) = combat else {
            return;
        };
        let Ok(mut command) = script.clone().call("new", &[]).try_to::<Obj>() else {
            return;
        };
        if flag(&input, "attack") {
            command.set("buttons", &BUTTON_ATTACK.to_variant());
        }
        if AIRDRIFT_COMBAT.own(&combat) == 0 {
            // What `set_fire_command` does: the hands read it on the player's next tick.
            player.set_meta("airdrift_fire", &command.to_variant());
        } else {
            let args = [player.get("player_id"), command.to_variant()];
            combat.call("set_fire_command", &args);
        }
    }

    /// On the authority the whole game's tick. A predicting client steps its one player.
    #[func]
    pub(crate) fn simulate(&self, behaviour: Obj, tick: i64, delta: f64, timer_scale: Variant) {
        crate::calls::hit("GSSimAirdriftPlayerWork.simulate");
        let Some(mut player) = held(&behaviour, "player") else {
            return;
        };
        if authority(&behaviour) {
            #[cfg(all(feature = "airdrift", feature = "net_bits"))]
            if let Some(bridge) = held(&behaviour, "bridge")
                && super::airdrift::ensure_game_ticked(&bridge, tick)
            {
                self.seats.pull(&AIRDRIFT, behaviour, &timer_scale);
                return;
            }
            ticked(&behaviour, "ensure_game_ticked", tick);
        } else if let Some(controller) = commanded(&behaviour, &player) {
            player.set("predicted_tick", &tick.to_variant());
            let step = || controller_turn::tick(&controller, tick, delta);
            let game = held(&behaviour, "bridge").and_then(|bridge| held(&bridge, "game"));
            let hulls = game
                .as_ref()
                .and_then(|game| held(game, "hull_view").map(|hulls| (game, hulls)));
            if let Some((game, hulls)) = hulls {
                let rules = held(game, "body_rules");
                let id = player.get("player_id");
                let bodies = read_dict(game, &"hull_bodies".into());
                hull_step::around(&hulls, &rules, &id, bodies, tick, step);
            } else {
                step();
            }
            #[cfg(all(feature = "airdrift", feature = "net_bits"))]
            {
                super::airdrift::replay_teleport(&mut player, tick);
                if let Some(bridge) = held(&behaviour, "bridge")
                    && super::airdrift::timers_after_predicted_move(&bridge, tick)
                {
                    self.seats.pull(&AIRDRIFT, behaviour, &timer_scale);
                    return;
                }
            }
            #[cfg(not(all(feature = "airdrift", feature = "net_bits")))]
            player.call("replay_teleport", &[tick.to_variant()]);
            ticked(&behaviour, "timers_after_predicted_move", tick);
        }
        self.seats.pull(&AIRDRIFT, behaviour, &timer_scale);
    }
}

/// `HungryPieceNet`'s input and tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHungryPieceWork {
    seats: Seats,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimHungryPieceWork {
    /// `wire` copies a ticked player onto its behaviour.
    #[func]
    fn seats(&mut self, wire: Obj) {
        crate::calls::hit("GSSimHungryPieceWork.seats");
        self.seats.set(wire);
    }

    /// A command for the piece's owner. A replay hands each tick its own recorded command; `predict_piece` reads the
    /// monster's last one.
    #[func]
    pub(crate) fn apply_input(&self, behaviour: Obj, input: Obj) {
        crate::calls::hit("GSSimHungryPieceWork.apply_input");
        let (Some(mut bridge), Some(piece), Some(command)) = (
            held(&behaviour, "bridge"),
            held(&behaviour, "piece"),
            held(&input, "command"),
        ) else {
            return;
        };
        let owner = piece.get("owner_id");
        match bridge.get("_commands").try_to::<VarDictionary>() {
            Ok(mut commands) if HUNGARIO_BRIDGE.own(&bridge) == 0 => {
                commands.set(&owner, &command.to_variant());
            }
            _ => {
                bridge.call("note_command", &[owner.clone(), command.to_variant()]);
            }
        }
        if held(&behaviour, "identity").is_some_and(|i| !flag(&i, "is_authoritative")) {
            let monster = held(&bridge, "world")
                .and_then(|world| {
                    world
                        .get("_monsters")
                        .to::<godot::builtin::AnyDictionary>()
                        .get(&owner)
                })
                .and_then(|v| v.try_to::<Obj>().ok());
            if let Some(mut monster) = monster {
                monster.set("last_command", &command_copy::of(&command));
            }
        }
    }

    /// On the authority the whole world's tick. A predicting client predicts its own piece.
    #[func]
    pub(crate) fn simulate(&self, behaviour: Obj, tick: i64, delta: f64, timer_scale: Variant) {
        crate::calls::hit("GSSimHungryPieceWork.simulate");
        let Some(piece) = held(&behaviour, "piece") else {
            return;
        };
        #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
        if let Some(mut bridge) = held(&behaviour, "bridge")
            && super::hungry::BRIDGE.extends(&bridge)
        {
            let hooks = super::hungry::BRIDGE.own(&bridge);
            if authority(&behaviour) && hooks & 128 == 0 {
                super::hungry::ensure(&mut bridge, tick);
                self.seats.pull(&HUNGARIO, behaviour, &timer_scale);
                return;
            }
            if !authority(&behaviour) && hooks & 8192 == 0 {
                super::hungry::predict_piece(&bridge, piece, tick, delta);
                self.seats.pull(&HUNGARIO, behaviour, &timer_scale);
                return;
            }
        }
        if authority(&behaviour) {
            ticked(&behaviour, "ensure_world_ticked", tick);
        } else if let Some(mut bridge) = held(&behaviour, "bridge") {
            bridge.call(
                "predict_piece",
                &[piece.to_variant(), tick.to_variant(), delta.to_variant()],
            );
        }
        self.seats.pull(&HUNGARIO, behaviour, &timer_scale);
    }
}

/// `FcPlayerNet`'s tick. Its input is `GSSimFcNetInput.run`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcPlayerTick {
    /// The game's frame probe, told what a pull outside the batch cost.
    probe: Option<Obj>,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFcPlayerTick {
    #[func]
    fn setup(&mut self, probe: Obj) {
        crate::calls::hit("GSSimFcPlayerTick.setup");
        self.probe = Some(probe);
    }

    /// On the authority the game's tick, which settles and pulls every player in one pass; a player it settled is
    /// done. A predicting client runs `_predict`. What is left is pulled when somebody will read it: a server-owned
    /// player's copy between snapshots is not.
    #[func]
    pub(super) fn simulate(
        &self,
        mut behaviour: Obj,
        tick: i64,
        delta: f64,
        _timer_scale: Variant,
    ) {
        crate::calls::hit("GSSimFcPlayerTick.simulate");
        if held(&behaviour, "player").is_none() {
            return;
        }
        let mut bridge = held(&behaviour, "bridge");
        let authority = held(&behaviour, "identity")
            .as_ref()
            .is_some_and(|identity| flag(identity, "is_authoritative"));
        if !authority {
            crate::fc_tick::player_net::predict(&mut behaviour, tick, delta);
        } else if let Some(bridge) = bridge.as_mut() {
            let settled =
                |bridge: &Obj| bridge.get("settled_tick").try_to::<i64>().ok() == Some(tick);
            if !settled(bridge) {
                crate::fc_tick::bridge::ensure_game_ticked(bridge, tick);
            }
            if settled(bridge) {
                return;
            }
        }
        if !behaviour.is_instance_valid()
            || behaviour.get("_batched_tick").try_to::<i64>().ok() == Some(tick)
        {
            return;
        }
        if !crate::fc_tick::asks::pulls_now(&behaviour) {
            return;
        }
        let started = Time::singleton().get_ticks_usec() as i64;
        crate::fc_tick::player_net::pull(&mut behaviour);
        if let Some(probe) = self.probe.clone() {
            crate::fc_tick::probe::Probe::new(probe).add("srv_netpull", started);
        }
    }
}
