//! The client's rendered frame, in the order it draws: the net, the view, the local player, the sound and the effects,
//! the bodies, then the cameras of the dead.

use super::super::{spectator::GSSimFcSpectator, view::GSSimFcView};
use crate::fc_tick::view::GSSimFcClientFrame;
use crate::fc_tick::who;
use godot::classes::{CanvasItem, Control, Engine, Node, Time};
use godot::prelude::*;

use super::step::tick_period;
use super::{Inner, Script, ask, draw_net, tell, usec, yes};
use crate::names::{alive, read, read_array};
use crate::roster_tick::{field, put};
use crate::stock::Stock;

static DEF: Stock = Stock::new("gs_weapon_def.gd", &["is_continuous"]);

/// `GSWeaponDef.Fire`: the two that a held button keeps going.
const AUTO: i64 = 1;
const HOLD: i64 = 4;

/// Seconds between two position reports.
const REPORT_SEC: f64 = 1.0;
/// `FcSpriteWeapon.Mode.VIEW`.
const SPRITE_VIEW: i64 = 0;

impl Inner {
    pub(super) fn frame(&self, client: &Script, delta: f64) {
        let k = &*self.k;
        self.probe.open(&self.parts.probe, &self.parts.cost, k);
        let started = usec();
        self.shed(client, started);
        self.menus(client);
        self.warm_rest(client);
        if let Some(knives) =
            alive::<Object>(client, &k.game).and_then(|g| alive::<Object>(&g, &k.knives))
        {
            let blood = alive::<Object>(client, &k.presentation)
                .and_then(|p| alive::<Object>(&p, &k.blood));
            tell(
                &knives,
                &k.bind_view,
                &[client.get(&k.ragdolls), blood.to_variant()],
            );
        }
        self.present(client, delta);
        self.probe.add("present", started);
        self.probe.close(&self.parts.probe);
        if self.probe.recording.get() {
            if !self.probe.log.borrow().running() {
                tell(client, &k._watch_draw, &[]);
            }
            let interval = self.probe.interval.get();
            let due = self.probe.log.borrow_mut().note(usec(), delta, interval);
            if let Some(mut report) = due {
                report.push(Callable::from_object_method(client, &k._probe_extra).to_variant());
                tell(&self.parts.probe, &k.report_frames, &report);
            }
        } else {
            self.probe.log.borrow_mut().stop();
        }
    }

    /// How far the game is behind the clock, which cosmetic sound is thinned by: a solo game's dropped ticks, or a
    /// joined game's long frames with `cl_shed_slow_frames`.
    fn shed(&self, client: &Script, now: i64) {
        let k = &*self.k;
        let before = self.frame_at.replace(now);
        let mut budget = self.parts.budget.clone();
        let mut shed = 0.0;
        if before > 0
            && let Some(mut cost) = self.tick_cost(client)
        {
            let frame = (now - before) as f64 / 1_000_000.0;
            let period = tick_period();
            if self.offline(client) {
                let cap = i64::from(Engine::singleton().get_max_physics_steps_per_frame());
                let (level, began) = cost.bind_mut().drew(frame, period, cap);
                shed = level;
                if began && let Some(script) = alive::<Object>(client, &k._tick_budget) {
                    tell(
                        &script,
                        &k._say_behind,
                        &[period.to_variant(), cap.to_variant()],
                    );
                }
            } else if yes(&budget, &k.shed_slow_frames) {
                shed = cost.bind_mut().drew_slow(frame, period);
            }
        }
        if read::<f64>(&budget, &k.shed_now) != shed {
            put(&mut budget, &k.shed_now, shed);
        }
    }

    /// The HUD and the touch controls stand back under a menu; auto-fire matches the gun in hand.
    fn menus(&self, client: &Script) {
        let k = &*self.k;
        let hud = alive::<Object>(client, &k.hud);
        let controls =
            alive::<Object>(client, &k._touch).and_then(|t| alive::<Object>(&t, &k.controls));
        if hud.is_none() && controls.is_none() {
            return;
        }
        let open = self.menu_open(client);
        if let Some(mut hud) = hud {
            put(&mut hud, &k.overlay_open, open);
        }
        let Some(mut controls) = controls else {
            return;
        };
        let busy = open
            || alive::<Object>(client, &k.presentation)
                .is_some_and(|p| ask(&p, &k.swallows_input, &[]).unwrap_or(false));
        put(&mut controls, &k.paused, busy);
        let gun = alive::<Object>(client, &k.player)
            .and_then(|p| alive::<Object>(&p, &k.arsenal))
            .and_then(|a| crate::held_slot::current_def(&a).try_to::<Script>().ok());
        let automatic = gun.is_none_or(|g| {
            if DEF.own(&g) != 0 {
                return ask(&g, &k.is_continuous, &[]).unwrap_or(false);
            }
            matches!(read::<i64>(&g, &k.fire_mode), AUTO | HOLD)
        });
        if let Some(mut autofire) = alive::<Object>(&controls, &k.autofire) {
            put(&mut autofire, &k.automatic, automatic);
        }
    }

    fn present(&self, client: &Script, delta: f64) {
        let k = &*self.k;
        let me = client.to_variant();
        let bridge = alive::<Object>(client, &k.bridge);
        if !self.offline(client) {
            self.draw_net(client, bridge.as_ref());
        }
        // Where every speaker is, so a proximity voice comes from the player who said it.
        if let Some(extras) = alive::<Object>(client, &k.extras)
            && alive::<Object>(&extras, &k.voice).is_some()
            && alive::<Object>(&extras, &k.bridge)
                .is_some_and(|b| alive::<Object>(&b, &k.link).is_some())
        {
            super::hooks::update_speakers(extras);
        }
        let view = alive::<GSSimFcView>(client, &k._view_native);
        if let Some(view) = &view {
            view.bind().look(client.clone(), delta);
        }
        let game = alive::<Object>(client, &k.game);
        self.own_body(client);
        if !self.plain(client) {
            tell(client, &k._face_a_respawn, &[]);
        } else if let Some(frame) = alive::<GSSimFcClientFrame>(client, &k._client_frame) {
            frame
                .bind()
                .face_a_respawn(client.clone(), self.parts.face_reach);
        }
        self.sprite_view(client);
        if let Some(presentation) = alive::<Object>(client, &k.presentation) {
            self.presentation(client, &presentation, view.as_ref(), game.as_ref(), delta);
        }
        self.report(client, delta);
        let Some(game) = game else {
            return;
        };
        if let Some(mut unsent) = bridge.and_then(|b| alive::<Object>(&b, &k.unsent)) {
            put(&mut unsent, &k._replay, self.watching_a_kill(client));
        }
        self.bodies(client, &game, delta);
        let started = usec();
        match view.filter(|_| self.plain(client)) {
            Some(mut view) => view.bind_mut().flashlights(client.clone()),
            None => tell(client, &k._present_flashlights, &[]),
        }
        self.probe.add("c_flashlights", started);
        let started = usec();
        self.cameras(client);
        self.probe.add("c_rest", started);
    }

    /// Every frame: remote players otherwise step at the snapshot rate.
    fn draw_net(&self, client: &Script, bridge: Option<&Script>) {
        let k = &*self.k;
        let Some(net) = alive::<Object>(client, &k.net) else {
            return;
        };
        let started = usec();
        match bridge {
            Some(bridge) => {
                let before = self.probe.replays(&net, k);
                draw_net(bridge, -1.0, Some(&self.probe), k);
                self.probe.count_replay(&self.parts.probe, &net, before, k);
            }
            None => crate::net_frame::interpolate_frame(&mut net.clone()),
        }
        self.probe.add("interpolate", started);
    }

    /// The player's own body when they look down.
    fn own_body(&self, client: &Script) {
        let k = &*self.k;
        let Some(mut player) = alive::<Object>(client, &k.player) else {
            return;
        };
        if alive::<Object>(client, &k.game).is_none()
            || alive::<Object>(&player, &k.controller).is_none()
        {
            return;
        }
        let mode = self.body_mode(client);
        let stock = player
            .get_script()
            .is_some_and(|s| s.instance_id() == self.parts.player.instance_id());
        if !stock {
            tell(
                &player,
                &k.present_own_body,
                &[mode.to_variant(), 0.0f64.to_variant()],
            );
            return;
        }
        put(&mut player, &k.own_body_mode, mode);
        if let Some(own) =
            alive::<crate::fc_client::own_view::GSSimFcOwnView>(&self.parts.player, &k._own_view)
        {
            crate::fc_client::own_view::GSSimFcOwnView::show_body(own, player, mode);
        }
    }

    /// `cl_weapon_sprites 1`: the gun in hand drawn as its picture, the model hidden where there is one.
    fn sprite_view(&self, client: &Script) {
        let k = &*self.k;
        let (Some(mut model), Some(player)) = (
            alive::<Object>(client, &k.view_model),
            alive::<Object>(client, &k.player),
        ) else {
            return;
        };
        let Some(mut camera) = alive::<Node>(&player, &k.camera) else {
            return;
        };
        let shown = alive::<Object>(client, &k._sprite_view);
        let on = alive::<Object>(&self.parts.icons, &k.shared).is_some_and(|s| yes(&s, &k.sprites));
        if !on {
            if let Some(shown) = shown {
                if let Ok(mut node) = shown.try_cast::<Node>() {
                    node.queue_free();
                }
                client.clone().set(&k._sprite_view, &Variant::nil());
                put(&mut model, &k.visible, true);
            }
            return;
        }
        let made = shown.is_none();
        let sprite = shown.or_else(|| {
            crate::fc_client::held::sprites::create(&self.parts.sprite, SPRITE_VIEW)
                .map(Gd::upcast::<Object>)
        });
        let Some(mut sprite) = sprite else {
            return;
        };
        if made {
            client.clone().set(&k._sprite_view, &sprite.to_variant());
            if let Ok(node) = sprite.clone().try_cast::<Node>() {
                camera.add_child(&node);
            }
        }
        let id = alive::<Object>(&player, &k.arsenal)
            .and_then(|a| crate::held_slot::current_def(&a).try_to::<Script>().ok())
            .map_or(StringName::default(), |d| read(&d, &k.id));
        let icons = alive::<Object>(&self.parts.icons, &k.shared);
        let style = icons.as_ref().map(|s| s.get(&k.style));
        if field::<StringName>(&sprite, &k._shown_id).as_ref() != Some(&id)
            || Some(sprite.get(&k._shown_style)) != style
        {
            crate::fc_client::held::sprites::choose(&mut sprite, icons.as_ref(), &id);
        }
        let living = self.living(&player);
        let drawn = !sprite.get(&k.texture).is_nil();
        if yes(&sprite, &k.visible) != (living && drawn) {
            crate::fc_client::held::sprites::living(&mut sprite, living);
        }
        if drawn && yes(&model, &k.visible) {
            put(&mut model, &k.visible, false);
        }
    }

    /// Neither gs-audio nor gs-fx ticks itself: a node's `_process` stops while paused.
    fn presentation(
        &self,
        client: &Script,
        presentation: &Script,
        view: Option<&Gd<GSSimFcView>>,
        game: Option<&Script>,
        delta: f64,
    ) {
        let k = &*self.k;
        let eye = self.camera_at(client);
        let forward = self.eye_camera(client).map_or(Vector3::FORWARD, |c| {
            -c.get_global_transform().basis.col_c()
        });
        let started = usec();
        advance_effects(presentation, delta, eye, forward, k);
        if let Some(view) = view {
            view.bind().shake(client.clone());
        }
        self.sway(client, presentation, delta);
        self.probe.add("c_presentation", started);
        let steps = alive::<Object>(presentation, &k.steps);
        if let Some(mut steps) = steps.clone()
            && let Some(slides) = alive::<Object>(client, &k.platform)
                .and_then(|p| alive::<Object>(&p, &k.slide_sounds))
        {
            if steps.get(&k.surf_rules) != slides.get(&k.surf_rules) {
                steps.set(&k.surf_rules, &slides.get(&k.surf_rules));
            }
        }
        let started = usec();
        if let (Some(steps), Some(game)) = (steps, game) {
            self.walkers(presentation, &steps, game);
        }
        self.probe.add("c_walkers", started);
        if let Some(view) = view {
            view.bind().roof(client.clone(), delta, eye);
        }
    }

    /// The footsteps keep a walker per player: told again only when the roster, the game or the footsteps changed.
    fn walkers(&self, presentation: &Script, steps: &Script, game: &Script) {
        let k = &*self.k;
        let generation = crate::fc_tick::who::roster_generation(game);
        let now = (
            game.instance_id().to_i64(),
            steps.instance_id().to_i64(),
            generation,
        );
        if yes(&self.parts.presentation, &k.walkers_on_change) && self.walkers.get() == now {
            return;
        }
        self.walkers.set(now);
        let players = who::players(&mut game.clone());
        static PRESENT: crate::stock::Stock =
            crate::stock::Stock::new("fc_presentation_vars_and_frame.gd", &["keep_walkers"]);
        if PRESENT.own(presentation) != 0 {
            tell(presentation, &k.keep_walkers, &[players]);
        } else if let Ok(bodies) = players.try_to() {
            if let Some(frame) =
                alive::<GSSimFcClientFrame>(presentation, &StringName::from("_walkers"))
            {
                frame.bind().keep_walkers(presentation.clone(), bodies);
            }
        }
    }

    /// Once a second the script logs where the local player is.
    fn report(&self, client: &Script, delta: f64) {
        let waited = self.reported.get() + delta;
        let due = waited >= REPORT_SEC && alive::<Object>(client, &self.k.player).is_some();
        self.reported.set(if due { 0.0 } else { waited });
        if due {
            tell(client, &self.k._report_position, &[]);
        }
    }

    /// The spectator's camera, the kill's, and the shell's HUD under a replay.
    fn cameras(&self, client: &Script) {
        let k = &*self.k;
        let (Some(mut spectator), Ok(node)) = (
            alive::<GSSimFcSpectator>(client, &k._spectator),
            client.clone().try_cast::<Node>(),
        ) else {
            return;
        };
        let started = usec();
        spectator.bind_mut().frame(node.clone());
        self.probe.add("c_spectate", started);
        spectator
            .bind_mut()
            .killcam(node.clone(), self.parts.match_end);
        let replay = spectator.bind().replaying(node.clone());
        if let Some(mut frame) = alive::<GSSimFcClientFrame>(client, &k._client_frame) {
            frame.bind_mut().cover_shell_hud(node, replay);
        }
    }
}

/// One frame of the sound, the effects and the blood, heard and seen from `eye` (`FcPresentation.present`).
pub(super) fn advance_effects(
    presentation: &Script,
    delta: f64,
    eye: Vector3,
    forward: Vector3,
    k: &super::Names,
) {
    if let Some(mut audio) = alive::<Object>(presentation, &k.audio) {
        put(&mut audio, &k.listener_position, eye);
    }
    if let Some(mut fx) = alive::<Object>(presentation, &k.fx) {
        put(&mut fx, &k.viewer_position, eye);
        put(&mut fx, &k.viewer_forward, forward);
        static FX: crate::stock::Stock = crate::stock::Stock::new("gs_fx_manager.gd", &["advance"]);
        if FX.extends(&fx) && FX.own(&fx) == 0 {
            crate::gs_fx::manager_frame(&fx, delta);
        } else {
            tell(&fx, &k.advance, &[delta.to_variant()]);
        }
    }
    if let Some(blood) = alive::<Object>(presentation, &k.blood) {
        static BLOOD: crate::stock::Stock =
            crate::stock::Stock::new("gs_fx_blood.gd", &["advance"]);
        if BLOOD.extends(&blood) && BLOOD.own(&blood) == 0 {
            crate::gs_fx::blood_frame(&blood, delta);
        } else {
            tell(&blood, &k.advance, &[delta.to_variant()]);
        }
    }
}

/// The presentation's own frame (`FcPresentation._process`).
pub(super) fn idle(presentation: &Script, _announcer_script: &Script, k: &super::Names) {
    if let (Some(mut announcer), Some(mut audio)) = (
        alive::<Object>(presentation, &k.announcer),
        alive::<Object>(presentation, &k.audio),
    ) {
        crate::fc_announcer::say(
            &mut announcer,
            &mut audio,
            Time::singleton().get_ticks_msec() as f64 * 0.001,
        );
    }
    if !read_array(presentation, &k._shot_queue).is_empty() {
        tell(presentation, &k._shot_slice, &[]);
    } else if presentation.get(&k._bake_ids).booleanize() {
        tell(presentation, &k._bake_slice, &[]);
    }
    if let Some(screen) = alive::<CanvasItem>(presentation, &k._chat_screen)
        && screen.is_inside_tree()
        && screen.get_viewport_rect().size != read::<Vector2>(presentation, &k._chat_frame)
    {
        static CHAT: crate::stock::Stock =
            crate::stock::Stock::new("fc_presentation_fields.gd", &["_fit_chat"]);
        if CHAT.own(presentation) != 0 {
            tell(presentation, &k._fit_chat, &[]);
        } else if let Ok(mut screen) = screen.try_cast::<Control>() {
            let frame = screen.get_viewport_rect().size;
            let factor = (frame.x / 1280.).min(frame.y / 720.).clamp(0.5, 1.);
            presentation
                .clone()
                .set(&k._chat_frame, &frame.to_variant());
            screen.set_scale(Vector2::ONE * factor);
            screen.set_position(Vector2::ZERO);
            screen.set_size(frame / factor);
        }
    }
}
