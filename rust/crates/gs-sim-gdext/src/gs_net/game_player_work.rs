//! The halves of a player behaviour's tick that are one game's own, each handed to by a `GSSimNetPlayerWork`
//! (`input_by`, `step_by`): Playlot, Airdrift, Hungario and Fatal Contact.

use godot::classes::Time;
use godot::prelude::*;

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
    let mut controller = held(player, "controller")?;
    if let Some(mut last) = held(behaviour, "last_move") {
        controller.call("apply_command", &[last.call("duplicate_command", &[])]);
    }
    Some(controller)
}

fn ticked(behaviour: &Obj, method: &str, tick: i64) {
    if let Some(mut bridge) = held(behaviour, "bridge") {
        bridge.call(method, &[tick.to_variant()]);
    }
}

fn pull(behaviour: &mut Obj) {
    if behaviour.is_instance_valid() {
        behaviour.call("pull", &[]);
    }
}

/// `PlaylotPlayerNet`'s tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotPlayerWork {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimPlaylotPlayerWork {
    /// On the authority the whole game's tick. A predicting client steps its one player, against the players as it
    /// sees them while the hull view is live; a rider takes the command and is not walked.
    #[func]
    fn simulate(&self, mut behaviour: Obj, tick: i64, delta: f64, _timer_scale: Variant) {
        crate::calls::hit("GSSimPlaylotPlayerWork.simulate");
        let Some(player) = held(&behaviour, "player") else {
            return;
        };
        if authority(&behaviour) {
            ticked(&behaviour, "ensure_game_ticked", tick);
        } else if let Some(_controller) = commanded(&behaviour, &player) {
            if !flag(&player, "riding") {
                let step = Callable::from_object_method(&player, "step_controller")
                    .bind(&[tick.to_variant(), delta.to_variant()]);
                let hulls = held(&behaviour, "bridge")
                    .and_then(|bridge| held(&bridge, "game"))
                    .and_then(|game| held(&game, "hull_view"));
                match hulls {
                    Some(mut hulls) if hulls.call("live", &[]).booleanize() => {
                        hulls.call(
                            "around",
                            &[player.get("player_id"), tick.to_variant(), step.to_variant()],
                        );
                    }
                    _ => {
                        player
                            .clone()
                            .call("step_controller", &[tick.to_variant(), delta.to_variant()]);
                    }
                }
            }
        }
        pull(&mut behaviour);
    }
}

/// What `AirdriftPlayerNet` does after an input's rows, and its tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftPlayerWork {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimAirdriftPlayerWork {
    /// The trigger reaches the combat layer with the input, which a replay runs as a fresh tick does.
    #[func]
    fn after_input(&self, behaviour: Obj, input: Obj) {
        crate::calls::hit("GSSimAirdriftPlayerWork.after_input");
        if let Some(mut bridge) = held(&behaviour, "bridge") {
            bridge.call("note_attack", &[behaviour.get("player"), input.get("attack")]);
        }
    }

    /// On the authority the whole game's tick. A predicting client steps its one player.
    #[func]
    fn simulate(&self, mut behaviour: Obj, tick: i64, delta: f64, _timer_scale: Variant) {
        crate::calls::hit("GSSimAirdriftPlayerWork.simulate");
        let Some(mut player) = held(&behaviour, "player") else {
            return;
        };
        if authority(&behaviour) {
            ticked(&behaviour, "ensure_game_ticked", tick);
        } else if let Some(mut controller) = commanded(&behaviour, &player) {
            player.set("predicted_tick", &tick.to_variant());
            let args = [tick.to_variant(), delta.to_variant()];
            let game = held(&behaviour, "bridge").and_then(|bridge| held(&bridge, "game"));
            let hulls = game
                .as_ref()
                .and_then(|game| held(game, "hull_view").map(|hulls| (game, hulls)));
            if let Some((game, mut hulls)) = hulls {
                let step = Callable::from_object_method(&controller, "simulate_tick").bind(&args);
                hulls.call(
                    "around",
                    &[
                        game.get("body_rules"),
                        player.get("player_id"),
                        game.get("hull_bodies"),
                        tick.to_variant(),
                        step.to_variant(),
                    ],
                );
            } else {
                controller.call("simulate_tick", &args);
            }
            player.call("replay_teleport", &[tick.to_variant()]);
            ticked(&behaviour, "timers_after_predicted_move", tick);
        }
        pull(&mut behaviour);
    }
}

/// `HungryPieceNet`'s input and tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHungryPieceWork {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimHungryPieceWork {
    /// A command for the piece's owner. A replay hands each tick its own recorded command; `predict_piece` reads the
    /// monster's last one.
    #[func]
    fn apply_input(&self, behaviour: Obj, input: Obj) {
        crate::calls::hit("GSSimHungryPieceWork.apply_input");
        let (Some(mut bridge), Some(piece), Some(mut command)) = (
            held(&behaviour, "bridge"),
            held(&behaviour, "piece"),
            held(&input, "command"),
        ) else {
            return;
        };
        let owner = piece.get("owner_id");
        bridge.call("note_command", &[owner.clone(), command.to_variant()]);
        if held(&behaviour, "identity").is_some_and(|i| !flag(&i, "is_authoritative")) {
            let monster = held(&bridge, "world")
                .and_then(|mut world| world.call("monster_for", &[owner]).try_to::<Obj>().ok());
            if let Some(mut monster) = monster {
                monster.set("last_command", &command.call("duplicate_command", &[]));
            }
        }
    }

    /// On the authority the whole world's tick. A predicting client predicts its own piece.
    #[func]
    fn simulate(&self, mut behaviour: Obj, tick: i64, delta: f64, _timer_scale: Variant) {
        crate::calls::hit("GSSimHungryPieceWork.simulate");
        let Some(piece) = held(&behaviour, "piece") else {
            return;
        };
        if authority(&behaviour) {
            ticked(&behaviour, "ensure_world_ticked", tick);
        } else if let Some(mut bridge) = held(&behaviour, "bridge") {
            bridge.call(
                "predict_piece",
                &[piece.to_variant(), tick.to_variant(), delta.to_variant()],
            );
        }
        pull(&mut behaviour);
    }
}

/// `FcPlayerNet`'s tick. Its input is `GSSimFcNetInput.run`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcPlayerTick {
    /// The game's frame probe, told what a pull outside the batch cost.
    probe: Option<Obj>,
    base: Base<RefCounted>,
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
    fn simulate(&self, mut behaviour: Obj, tick: i64, delta: f64, _timer_scale: Variant) {
        crate::calls::hit("GSSimFcPlayerTick.simulate");
        if held(&behaviour, "player").is_none() {
            return;
        }
        let mut bridge = held(&behaviour, "bridge");
        let identity = held(&behaviour, "identity");
        let authority = identity
            .as_ref()
            .is_some_and(|identity| flag(identity, "is_authoritative"));
        if !authority {
            behaviour.call("_predict", &[tick.to_variant(), delta.to_variant()]);
        } else if let Some(bridge) = bridge.as_mut() {
            let settled = |bridge: &Obj| bridge.get("settled_tick").try_to::<i64>() == Ok(tick);
            if !settled(bridge) {
                bridge.call("ensure_game_ticked", &[tick.to_variant()]);
            }
            if settled(bridge) {
                return;
            }
        }
        if !behaviour.is_instance_valid()
            || behaviour.get("_batched_tick").try_to::<i64>() == Ok(tick)
        {
            return;
        }
        let server_owned = authority
            && identity.is_some_and(|i| i.get("owner_peer_id").try_to::<i64>() == Ok(0));
        if server_owned && flag(&behaviour, "skip_idle_pull") {
            if let Some(mut bridge) = bridge {
                if !bridge.call("snapshot_due", &[]).booleanize() {
                    return;
                }
            }
        }
        let started = Time::singleton().get_ticks_usec() as i64;
        behaviour.call("pull", &[]);
        if let Some(mut probe) = self.probe.clone() {
            probe.call("add", &["srv_netpull".to_variant(), started.to_variant()]);
        }
    }
}
