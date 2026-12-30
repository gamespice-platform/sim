//! The aim's sway: the breathing behind a scope, the breath key the dash gives up, and the turn a stun adds
//! (`game/fc_sway.gd` keeps the rules and the sounds).

use godot::prelude::*;

use super::{Inner, Script, ask, tell, yes};
use crate::aim_sway::GSSimAimSway;
use crate::names::{alive, read};
use crate::roster_tick::{field, put};

/// `GSFpsCommand.BUTTON_SPRINT`.
const BUTTON_SPRINT: i64 = 4;

impl Inner {
    /// Turns the view by this frame's sway and stun and plays the breath sounds.
    pub(super) fn sway(&self, client: &Script, presentation: &Script, delta: f64) {
        let k = &*self.k;
        let player = alive::<Object>(client, &k.player);
        let active = player.as_ref().is_some_and(|p| self.living(p))
            && (self.drives_view(client) || self.touch_on(client))
            && !self.roaming(client)
            && !self.watching_a_kill(client);
        let sampler = alive::<Object>(client, &k._sampler);
        if let (Some(sway), Some(player), Some(game)) = (
            alive::<Object>(client, &k._sway),
            player,
            alive::<Object>(client, &k.game),
        ) {
            let turn = self.breathe(&sway, &game, player, presentation, delta, active);
            if let Some(sampler) = sampler.as_ref().filter(|_| turn != Vector2::ZERO) {
                // look_at_angles drops the mouse motion not yet applied, so apply it first.
                tell(sampler, &k.look_now, &[]);
                self.turn(sampler, turn);
            }
        }
        let stun =
            alive::<Object>(client, &k._hurt_sway).and_then(|h| alive::<Object>(&h, &k.stun));
        if let (Some(stun), Some(sampler)) = (stun, sampler) {
            let turn = self.stunned(stun, delta, active);
            if turn != Vector2::ZERO {
                self.turn(&sampler, turn);
            }
        }
    }

    /// Moves the stun (`game/fc_concussion.gd`) a frame on; the aim's turn this frame in radians, zero while not `active`:
    /// what a menu held back is kept, so the sway still gives the aim back where it was.
    fn stunned(&self, mut stun: Script, delta: f64, active: bool) -> Vector2 {
        let k = &*self.k;
        if read::<f64>(&stun, &k.level) <= 0.0 {
            return Vector2::ZERO;
        }
        let Some(native) = alive::<Object>(&stun, &k.native) else {
            return Vector2::ZERO;
        };
        let got: Option<PackedFloat64Array> = ask(&native, &k.step, &[delta.to_variant()]);
        let Some(got) = got.filter(|got| got.len() >= 7) else {
            return Vector2::ZERO;
        };
        let got = got.as_slice();
        put(&mut stun, &k.look, got[2]);
        put(&mut stun, &k.level, got[3]);
        let gun = Vector3::new(got[4] as f32, got[5] as f32, got[6] as f32);
        put(&mut stun, &k.gun, gun);
        let owed: Vector2 = read(&stun, &k._owed);
        let turn = owed + Vector2::new(got[0] as f32, got[1] as f32);
        let (now, later) = if active {
            (turn, Vector2::ZERO)
        } else {
            (Vector2::ZERO, turn)
        };
        put(&mut stun, &k._owed, later);
        now
    }

    fn turn(&self, sampler: &Script, by: Vector2) {
        let k = &*self.k;
        let yaw = read::<f64>(sampler, &k.yaw) + f64::from(by.x);
        let pitch = read::<f64>(sampler, &k.pitch) + f64::from(by.y);
        tell(
            sampler,
            &k.look_at_angles,
            &[yaw.to_variant(), pitch.to_variant()],
        );
    }

    /// One frame of the breathing under the game's sway rules: the turn it makes, zero without rules.
    fn breathe(
        &self,
        sway: &Script,
        game: &Script,
        mut player: Script,
        presentation: &Script,
        delta: f64,
        active: bool,
    ) -> Vector2 {
        let k = &*self.k;
        let Some(rules) = alive::<Object>(game, &k.sway_rules) else {
            return Vector2::ZERO;
        };
        let state = alive::<Object>(sway, &k._aim).or_else(|| ask(sway, &k.make_state, &[]));
        let Some(mut state) = state else {
            return Vector2::ZERO;
        };
        put(&mut state, &k.rules, rules.clone());
        // The sway replaces the scoped camera's drawn breathing, which moved the picture and not the shot.
        put(
            &mut player,
            &k.sway_moves_aim,
            read::<f64>(&rules, &k.scale) > 0.0,
        );
        let arsenal = alive::<Object>(&player, &k.arsenal);
        let gun = arsenal
            .as_ref()
            .and_then(|a| crate::held_slot::current_def(a).try_to::<Script>().ok());
        let fitting = arsenal.filter(|_| gun.is_some()).and_then(|a| {
            let slot = crate::held_slot::current_slot(&a);
            ask::<Script>(&a, &k.fitting_ref, &[slot])
        });
        let fitted = match fitting {
            Some(mut f) => f.call(&k.ids, &[]),
            None => VarArray::new().to_variant(),
        };
        let Some(mut native) = field::<Gd<GSSimAimSway>>(&state, &k._native) else {
            return Vector2::ZERO;
        };
        // What the gun and its attachments do to the sway is the pack's rule, asked once per gun in hand.
        let held = gun.to_variant();
        if state.get(&k._gun) != held || state.get(&k._fitted) != fitted {
            tell(&state, &k._bind_gun, &[held, fitted]);
        }
        let kind: StringName = read(&state, &k._kind);
        let steady = field::<f64>(&state, &k._steady).unwrap_or(1.0);
        let aimed = yes(&player, &k.aim_held);
        let key = active && self.dash_held();
        let (turn, events) = {
            let mut native = native.bind_mut();
            let on = active && gun.is_some();
            let turn = native.step(delta, rules, kind, steady, aimed, key, on);
            (turn, native.take_events())
        };
        if !events.is_empty()
            && let Some(audio) = alive::<Object>(presentation, &k.audio)
        {
            for id in events.iter_shared() {
                tell(&audio, &k.play, &[id.to_variant()]);
            }
        }
        turn
    }

    /// Takes the sprint key's bit off the tick's command while it holds the breath behind a scope, so it does not dash,
    /// and undoes the press for a sprint toggle. With dash on, the key stays taken after unscoping until it comes up.
    pub(super) fn take_dash(&self, client: &Script, command: &Script, driven: bool) {
        let k = &*self.k;
        let Some(mut sway) = alive::<Object>(client, &k._sway) else {
            return;
        };
        let key = driven && self.dash_held();
        let sprint = [BUTTON_SPRINT.to_variant()];
        let pressed = driven && (key || ask(command, &k.is_pressed, &sprint).unwrap_or(false));
        // No key and none taken: the state has nothing to forget. That is nearly every tick.
        if !pressed && !yes(&sway, &k._took) {
            return;
        }
        let Some(player) = alive::<Object>(client, &k.player) else {
            return;
        };
        let (Some(aim), Some(controller)) = (
            alive::<Object>(&sway, &k._aim),
            alive::<Object>(&player, &k.controller),
        ) else {
            return;
        };
        let Some(tunables) = alive::<Object>(&controller, &k.tunables) else {
            return;
        };
        // A tap shorter than a tick is only in the sampled command; a sprint toggle's bit is not the key.
        let toggles = yes(&tunables, &k.sprint_toggle);
        let held = key || (pressed && !toggles);
        let gun = alive::<Object>(&player, &k.arsenal)
            .and_then(|a| crate::held_slot::current_def(&a).try_to::<Script>().ok());
        let args = [
            gun.to_variant(),
            yes(&player, &k.aim_held).to_variant(),
            held.to_variant(),
            tunables.get(&k.dash_enabled),
        ];
        let took = ask(&aim, &k.takes_key, &args).unwrap_or(false);
        put(&mut sway, &k._took, took);
        if !took {
            return;
        }
        tell(
            command,
            &k.set_button,
            &[BUTTON_SPRINT.to_variant(), false.to_variant()],
        );
        if toggles && let Some(mut sampler) = alive::<Object>(client, &k._sampler) {
            put(&mut sampler, &k._sprint_on, false);
        }
    }
}
