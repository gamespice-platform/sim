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
                crate::player_controller::sampler::look_now(sampler.clone());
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
        crate::script_answers::look_at(&mut sampler.clone(), yaw, pitch);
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
        let fitted = arsenal
            .filter(|_| gun.is_some())
            .map_or_else(VarArray::new, attachments);
        let Some(mut native) = field::<Gd<GSSimAimSway>>(&state, &k._native) else {
            return Vector2::ZERO;
        };
        // What the gun and its attachments do to the sway is the pack's rule, asked once per gun in hand.
        let held = gun.to_variant();
        if state.get(&k._gun) != held || state.get(&k._fitted) != fitted.to_variant() {
            if SWAY.own(&state) & 1 != 0 {
                tell(&state, &k._bind_gun, vslice![held, fitted]);
            } else {
                let kind = kind(gun.as_ref());
                let steady = steady(&fitted);
                put(&mut state, &k._kind, kind);
                put(&mut state, &k._steady, steady);
                state.set(&k._gun, &held);
                state.set(&k._fitted, &fitted.to_variant());
            }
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
            && let Some(mut audio) = alive::<Object>(presentation, &k.audio)
        {
            for id in events.iter_shared() {
                #[cfg(feature = "audio")]
                crate::audio_nodes::play(&mut audio, id, 1.);
                #[cfg(not(feature = "audio"))]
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
        static COMMAND: Stock = Stock::new("gs_fps_command.gd", &["is_pressed", "set_button"]);
        let hooks = COMMAND.own(command);
        let pressed = driven
            && (key
                || if hooks & 1 != 0 {
                    ask(command, &k.is_pressed, &sprint).unwrap_or(false)
                } else {
                    command.get("buttons").to::<i64>() & BUTTON_SPRINT != 0
                });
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
        let took = if SWAY.own(&aim) & 2 != 0 {
            ask(&aim, &k.takes_key, &args).unwrap_or(false)
        } else {
            let scoped = held
                && yes(&player, &k.aim_held)
                && alive::<Object>(&aim, &k.rules)
                    .is_some_and(|rules| read::<f64>(&rules, &k.scale) > 0.)
                && kind(gun.as_ref()) == "sniper";
            let blocking = scoped
                || aim.get("_blocking").booleanize() && held && yes(&tunables, &k.dash_enabled);
            aim.clone().set("_blocking", &blocking.to_variant());
            blocking
        };
        put(&mut sway, &k._took, took);
        if !took {
            return;
        }
        if hooks & 2 != 0 {
            tell(command, &k.set_button, vslice![BUTTON_SPRINT, false]);
        } else {
            let bits = command.get("buttons").to::<i64>() & !BUTTON_SPRINT;
            command.clone().set("buttons", &bits.to_variant());
        }
        if toggles && let Some(mut sampler) = alive::<Object>(client, &k._sampler) {
            put(&mut sampler, &k._sprint_on, false);
        }
    }
}

use crate::stock::Stock;
static SWAY: Stock = Stock::new("aw_aim_sway.gd", &["_bind_gun", "takes_key"]);
fn kind(gun: Option<&Script>) -> StringName {
    let Some(gun) = gun else {
        return StringName::from("none");
    };
    let path = gun.get("behaviour_path").stringify().to_string();
    let file = path.rsplit('/').next().unwrap_or_default();
    if matches!(file, "gs_weapon_melee.gd" | "gs_weapon_thrown.gd") {
        return StringName::from("none");
    }
    static DEF: Stock = Stock::new("gs_weapon_def.gd", &["has_tag"]);
    let tags = gun.get("tags").to::<Array<StringName>>();
    let tag = |name: &str| {
        let key = StringName::from(name);
        if !DEF.extends(gun) || DEF.own(gun) != 0 {
            return gun.clone().call("has_tag", vslice![key]).booleanize();
        }
        tags.contains(&key)
    };
    StringName::from(if tag("scoped") {
        "sniper"
    } else if tag("heavy") || read::<f64>(gun, &StringName::from("weight")) >= 6. {
        "heavy"
    } else {
        "normal"
    })
}
fn attachments(mut arsenal: Script) -> VarArray {
    static CARRY: Stock = Stock::new("gs_weapon_arsenal_carry.gd", &["fitting_ref"]);
    static FIT: Stock = Stock::new("gs_weapon_fitting.gd", &["ids"]);
    let fit = if !CARRY.extends(&arsenal) || CARRY.own(&arsenal) != 0 {
        let slot = crate::held_slot::current_slot(&arsenal);
        arsenal.call("fitting_ref", vslice![slot]).try_to().ok()
    } else {
        crate::held_slot::current(&arsenal)
            .try_to::<Script>()
            .ok()
            .and_then(|slot| crate::game_frame::obj(&slot, "fitting"))
    };
    let Some(mut fit) = fit else {
        return VarArray::new();
    };
    if !FIT.extends(&fit) || FIT.own(&fit) != 0 {
        return crate::any_dict::array(fit.call("ids", &[]).to());
    }
    let mut names = fit
        .get("_fitted")
        .to::<VarDictionary>()
        .iter_shared()
        .map(|(_, v)| v)
        .collect::<Vec<_>>();
    names.sort_by_cached_key(|entry| entry.stringify().to_string());
    names.into_iter().collect()
}
fn steady(ids: &VarArray) -> f64 {
    thread_local! {
        static ATTACHMENTS:VarDictionary=crate::gs_weapon::hand_model::constant("res://addons/fc_weapons/content/aw_attachment_pack.gd","ROWS").try_to().unwrap_or_default();
    }
    ATTACHMENTS.with(|pack| {
        ids.iter_shared()
            .filter_map(|id| pack.get(&id)?.try_to::<VarDictionary>().ok()?.get("sway"))
            .map(|v| crate::game_frame::float(&v))
            .product()
    })
}
