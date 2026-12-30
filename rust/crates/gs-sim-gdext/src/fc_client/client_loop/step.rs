//! The client's physics tick: the sampled command, the keys on it, then the solo game's tick or the send to the server.

use godot::classes::Engine;
use godot::prelude::*;

use super::tick_cost::GSSimFcTickCost;
use super::{Inner, Script, ask, tell, usec, yes};
use crate::fc_client::offline_bots;
use crate::fc_tick::who;
use crate::names::{alive, read};
use crate::roster_tick::put;

/// Ticks between two reads of the launch key's name: a rebind shows within a quarter second.
const LAUNCH_KEY_TICKS: i32 = 16;

impl Inner {
    pub(super) fn tick(&self, client: &Script, delta: f64) {
        let k = &*self.k;
        self.probe.open(&self.parts.probe, &self.parts.cost, k);
        let started = usec();
        self.advance(client, delta);
        self.probe.add("physics", started);
        if self.offline(client)
            && let Some(mut cost) = self.tick_cost(client)
        {
            let took = (usec() - started) as f64 / 1_000_000.0;
            let budget = &self.parts.budget;
            let period = tick_period();
            let (steps, stretch) = {
                let mut cost = cost.bind_mut();
                cost.ticked();
                (
                    cost.steps(took, read(budget, &k.max_steps)),
                    cost.load(period),
                )
            };
            let steps = if yes(client, &k._changing) { 1 } else { steps };
            Engine::singleton().set_max_physics_steps_per_frame(steps as i32);
            if let Some(mut tiers) = alive::<Object>(&self.parts.bots, &k.tiers) {
                put(&mut tiers, &k.load_scale, stretch);
            }
        }
        self.probe.close(&self.parts.probe);
    }

    /// The solo game's measured tick cost; none in a joined game.
    pub(super) fn tick_cost(&self, client: &Script) -> Option<Gd<GSSimFcTickCost>> {
        let budget = alive::<Object>(client, &self.k._tick_budget)?;
        alive::<GSSimFcTickCost>(&budget, &self.k._native)
    }

    fn advance(&self, client: &Script, delta: f64) {
        let k = &*self.k;
        let sampled = match alive::<Object>(client, &k._sampler) {
            Some(sampler) => ask::<Script>(&sampler, &k.sample, &[delta.to_variant()]),
            None => ask::<Script>(&self.parts.move_command, &k.new, &[]),
        };
        let Some(command) = sampled else {
            return;
        };
        let given = command.to_variant();
        if let Some(bits) = alive::<Object>(client, &k._client_bits) {
            tell(&bits, &k.gate_jump, &[client.to_variant(), given.clone()]);
        }
        let launch = self.launch_key(client);
        // The roaming spectator flies a camera and does not walk the dead player about; typing in the chat box does
        // not throw anybody into the air.
        let driven = self.drives_view(client);
        let roaming = self.roaming(client);
        if let Some(keys) = alive::<Object>(client, &k._fire_keys) {
            let args = [
                given.clone(),
                launch.to_variant(),
                driven.to_variant(),
                roaming.to_variant(),
            ];
            tell(&keys, &k.launch, &args);
        }
        self.read_fire(client, &given, driven, roaming);
        self.take_dash(client, &command, driven);
        if self.offline(client) {
            self.tick_solo(client, &given);
        } else {
            self.send(client, &given, delta);
        }
    }

    /// The action the launch key is bound to under the mode shown; its name goes on the HUD.
    fn launch_key(&self, client: &Script) -> StringName {
        let k = &*self.k;
        let action = if self.props(client) {
            &self.parts.launch_props
        } else {
            &self.parts.launch
        };
        self.launch_wait.set(self.launch_wait.get() - 1);
        if self.launch_wait.get() > 0 && *self.launch_action.borrow() == *action {
            return action.clone();
        }
        let hud = alive::<Object>(client, &k.hud);
        let bindings =
            alive::<Object>(client, &k.presentation).and_then(|p| alive::<Object>(&p, &k.bindings));
        if let (Some(mut hud), Some(mut bindings)) = (hud, bindings) {
            self.launch_wait.set(LAUNCH_KEY_TICKS);
            self.launch_action.replace(action.clone());
            let name = bindings.call(&k.key_for, &[action.to_variant()]);
            hud.set(&k.launch_key_text, &name);
        }
        action.clone()
    }

    /// The solo game: the bots think, the game ticks on everybody's commands, and the local player's kill is recorded.
    fn tick_solo(&self, client: &Script, command: &Variant) {
        let k = &*self.k;
        let Some(game) = alive::<Object>(client, &k.game) else {
            return;
        };
        let commander = alive::<Object>(client, &k._offline_bots);
        let started = usec();
        if commander.is_some() && !read_bots(client, k).is_empty() {
            let scripts = offline_bots::Scripts {
                bots: &self.parts.bots,
                threads: &self.parts.bot_threads,
                spacing: &self.parts.bot_spacing,
            };
            offline_bots::drive(client, &game, &scripts);
        }
        self.probe.add("bots", started);
        let started = usec();
        let player = alive::<Object>(client, &k.player);
        let fire = client.get(&k._fire);
        if let (Some(player), Some(shot)) =
            (&player, alive::<Object>(&self.parts.shot_class, &k.shot))
        {
            tell(
                &shot,
                &k.apply,
                &[player.to_variant(), command.clone(), fire.clone()],
            );
        }
        let commands = match commander {
            Some(mut bots) => {
                let id = player.map_or(-1, |p| read::<i64>(&p, &k.player_id));
                let args = [
                    id.to_variant(),
                    command.clone(),
                    fire,
                    client.get(&k._bots),
                    self.parts.move_command.to_variant(),
                    self.parts.fire_command.to_variant(),
                ];
                bots.call(&k.commands, &args)
            }
            None => VarDictionary::new().to_variant(),
        };
        tell(&game, &k.tick, &[commands]);
        self.probe.add("game_tick", started);
        if let Some(view) = alive::<Object>(client, &k.solo_killview) {
            let at = who::tick(&mut game.clone()).to_variant();
            tell(&view, &k.tick, &[at]);
        }
    }

    /// A joined game: the clock says how many ticks this frame is worth, nearly always one. `advance` has already moved
    /// it by all of them, so `input_tick` is the last one's and each pass counts back to its own.
    fn send(&self, client: &Script, command: &Variant, delta: f64) {
        let k = &*self.k;
        let (Some(net), Some(bridge)) = (
            alive::<Object>(client, &k.net),
            alive::<Object>(client, &k.bridge),
        ) else {
            return;
        };
        if !ask(&net, &k.is_running, &[]).unwrap_or(false) {
            return;
        }
        let Some(clock) = alive::<Object>(&net, &k.clock) else {
            return;
        };
        super::net_tick::release(&bridge, delta, k);
        let ticks: i64 = ask(&clock, &k.advance, &[delta.to_variant()]).unwrap_or(0);
        for i in 0..ticks {
            if !ask(&clock, &k.is_synced, &[]).unwrap_or(false) {
                continue;
            }
            let last: i64 = ask(&clock, &k.input_tick, &[]).unwrap_or(0);
            let tick = (last - (ticks - 1 - i)).to_variant();
            let args = [client.to_variant(), tick.clone(), command.clone()];
            tell(&self.parts.vehicles, &k.client_tick, &args);
            tell(
                &bridge,
                &k.send_input,
                &[tick, command.clone(), client.get(&k._fire)],
            );
        }
    }
}

fn read_bots(client: &Script, k: &super::Names) -> AnyDictionary {
    crate::names::read_dict(client, &k._bots)
}

/// The length of a physics tick, seconds.
pub(super) fn tick_period() -> f64 {
    1.0 / f64::from(Engine::singleton().get_physics_ticks_per_second()).max(1.0)
}
