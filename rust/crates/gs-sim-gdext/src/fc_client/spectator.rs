//! `GSSimFcSpectator`: the camera of Fatal Contact's local player each frame (`game/fc_client.gd`): the projectile
//! layer's signals, the eye-view body, the fade distance, the look out of a dead body's eyes, the living view's use
//! prompt and the spectator cameras, the free one included. The client keeps the state other scripts read. Nothing is
//! bound across a script call.

use crate::fc_tick::who;
use crate::killview_roster::names;
use crate::roster_tick::{field, put};
use godot::classes::{
    Camera3D, Input, InputMap, Node, Node3D, PhysicsDirectSpaceState3D, ResourceLoader, Time,
};
use godot::prelude::*;
use std::rc::Rc;

names! {
    // The client.
    game, player, hud, killcam, killview, projectile_view, _heard_projectiles, _death_eyes, _free_cam, _roam_look,
    _eye_view_body, _killview_eye_killer, _view_reads_only, _muzzle_of_entity, _on_launched, _on_knocked,
    _on_detonated, _on_thrown, _stop_death_eyes, _new_free_cam, mouse_drives_view,
    // The game and gs-spectate.
    projectiles, spectate, manager, map_io, player_for, is_spectating, is_roaming, can_roam, camera_for, view, mode,
    target, move_free, camera_world, camera_mask, position, look, step, transform,
    // The projectile layer.
    muzzle_of, launched, knocked, detonated,
    // The player.
    player_id, is_alive, camera, body_mesh, controller, tunables, mouse_sensitivity, weapons, view_model,
    // The HUD, the death eyes, the prompt and the helpers.
    drop_click_notice, roam_hint, use_hint, blood_dead, running, pose, headshot, aim_from, r#use, in_reach,
    is_active, is_playing, update_panel, clip, pickup_view, fc_replay_camera,
}

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::new());
}

type Script = Gd<Object>;

/// `GSSpectatorView.Mode`.
const DEATH_CAM: i64 = 1;
const FREEZE_CAM: i64 = 2;
const FIRST_PERSON: i64 = 4;
const CHASE: i64 = 5;

/// How near a figure may come to the lens before the camera fade hides it: the player's own eye, then the death and
/// chase cameras, where one a metre off filled a third of the frame.
const FADE_NEAR: f64 = 0.25;
const SPECTATOR_FADE_NEAR: f64 = 1.0;

/// How often the use prompt's ray is cast, in milliseconds: a prompt 50 ms late reads the same.
const PICKUP_HINT_MSEC: i64 = 50;

fn ask<T: FromGodot>(of: &Script, name: &StringName, args: &[Variant]) -> Option<T> {
    of.clone().call(name, args).try_to().ok()
}

fn yes(of: &Script, name: &StringName, args: &[Variant]) -> bool {
    ask(of, name, args).unwrap_or(false)
}

fn set(of: &Option<Script>, name: &StringName, value: impl ToGodot) {
    if let Some(of) = of {
        put(&mut of.clone(), name, value);
    }
}

/// An action the InputMap does not have (a suite's client has applied no table) is at rest.
fn strength(action: &str) -> f64 {
    let action = StringName::from(action);
    if !InputMap::singleton().has_action(&action) {
        return 0.0;
    }
    f64::from(Input::singleton().get_action_strength(&action))
}

fn held(action: &str) -> bool {
    let action = StringName::from(action);
    InputMap::singleton().has_action(&action) && Input::singleton().is_action_pressed(&action)
}

/// Whether the screen shows a replay (the kill view or final killcam): live pickup prompts do not belong over it.
fn in_replay_view(client: &Gd<Node>, k: &Names) -> bool {
    client.is_inside_tree()
        && client
            .get_viewport()
            .and_then(|v| v.get_camera_3d())
            .is_some_and(|c| {
                c.has_meta(&k.fc_replay_camera) && c.get_meta(&k.fc_replay_camera).booleanize()
            })
}

fn connect_once(source: &mut Script, signal: &StringName, to: &Script, method: &StringName) {
    let handler = Callable::from_object_method(to, method);
    if !source.is_connected(signal, &handler) {
        source.connect(signal, &handler);
    }
}

/// Points the drawing and the explosions at whichever projectile layer the game has now: a map change builds a new
/// layer on the authority.
fn watch_projectiles(client: &mut Script, k: &Names) {
    let layer = field::<Script>(client, &k.game).and_then(|g| field::<Script>(&g, &k.projectiles));
    if let Some(mut drawn) = field::<Script>(client, &k.projectile_view) {
        drawn.set(
            &k.projectiles,
            &layer.as_ref().map_or(Variant::nil(), |l| l.to_variant()),
        );
        if !field::<Callable>(&drawn, &k.muzzle_of).is_some_and(|c| c.is_valid()) {
            let muzzle = Callable::from_object_method(client, &k._muzzle_of_entity);
            put(&mut drawn, &k.muzzle_of, muzzle);
        }
        connect_once(&mut drawn, &k.launched, client, &k._on_launched);
        connect_once(&mut drawn, &k.knocked, client, &k._on_knocked);
    }
    let heard = field::<Script>(client, &k._heard_projectiles);
    if layer.as_ref().map(|l| l.instance_id()) == heard.map(|l| l.instance_id()) {
        return;
    }
    client.set(
        &k._heard_projectiles,
        &layer.as_ref().map_or(Variant::nil(), |l| l.to_variant()),
    );
    if let Some(mut layer) = layer {
        connect_once(&mut layer, &k.detonated, client, &k._on_detonated);
        connect_once(&mut layer, &k.launched, client, &k._on_thrown);
    }
}

/// The player whose live body the death view hides because it looks out of their eye.
fn eye_watched(client: &Script, replay_over: bool, k: &Names) -> Option<Script> {
    let game = field::<Script>(client, &k.game)?;
    let spectate = field::<Script>(&game, &k.spectate)?;
    let manager = field::<Script>(&spectate, &k.manager)?;
    let player = field::<Script>(client, &k.player)?;
    if yes(&player, &k.is_alive, &[]) {
        return None;
    }
    if !replay_over {
        let showing = |name: &StringName, asked: &StringName| {
            field::<Script>(client, name).is_some_and(|s| yes(&s, asked, &[]))
        };
        if showing(&k.killview, &k.is_active) || showing(&k.killcam, &k.is_playing) {
            return None;
        }
    }
    let key = GString::from(&field::<i64>(&player, &k.player_id)?.to_string()).to_variant();
    if !yes(&spectate, &k.is_spectating, std::slice::from_ref(&key)) {
        return None;
    }
    // gs-spectate from API 5 can read a view without waking its sweep; an older one takes the key alone.
    let seen: Script = if field(client, &k._view_reads_only).unwrap_or(false) {
        ask(&manager, &k.view, &[key, false.to_variant()])?
    } else {
        ask(&manager, &k.view, &[key])?
    };
    let mode: i64 = field(&seen, &k.mode)?;
    let target: GString = field(&seen, &k.target)?;
    if (mode != FIRST_PERSON && mode != FREEZE_CAM) || target.is_empty() {
        return None;
    }
    let target: i64 = target.to_string().parse().unwrap_or(0);
    let watched: Script = ask(&game, &k.player_for, &[target.to_variant()])?;
    (watched != player).then_some(watched)
}

/// gs-spectate's first-person and freeze cameras sit at the watched player's eye and nothing hid that player's live
/// body. Hidden while watched so, shown again when the view moves on or the local player respawns.
fn eye_body(client: &mut Script, replay_over: bool, k: &Names) {
    let watched = eye_watched(client, replay_over, k);
    let was = field::<Script>(client, &k._eye_view_body);
    let body = |of: &Script| field::<Gd<Node3D>>(of, &k.body_mesh);
    if watched.as_ref().map(|w| w.instance_id()) != was.as_ref().map(|w| w.instance_id()) {
        client.set(
            &k._eye_view_body,
            &watched.as_ref().map_or(Variant::nil(), |w| w.to_variant()),
        );
        let killer = field::<Script>(client, &k._killview_eye_killer);
        if let Some(was) = was
            && killer.map(|w| w.instance_id()) != Some(was.instance_id())
            && yes(&was, &k.is_alive, &[])
            && let Some(mut mesh) = body(&was)
        {
            mesh.set_visible(true);
        }
    }
    if let Some(mut mesh) = watched.as_ref().and_then(body) {
        mesh.set_visible(false);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcSpectator {
    /// The local player's id and it as gs-spectate's key, made when the id changes.
    id: Option<i64>,
    key: GString,
    eye_fade: Option<Gd<Node>>,
    /// The physics space the free camera is clipped in, taken when a roam starts.
    free_space: Option<Gd<PhysicsDirectSpaceState3D>>,
    hint_msec: Option<i64>,
    hint: GString,
    drop_wiring: Option<Script>,
    free_clip: Option<Script>,
    killcam: super::killcam::Killcam,
}

fn script(cached: &mut Option<Script>, path: &str) -> Option<Script> {
    if cached.is_none() {
        *cached = ResourceLoader::singleton()
            .load(path)
            .map(|r| r.upcast::<Object>());
    }
    cached.clone()
}

impl GSSimFcSpectator {
    /// Death and chase cameras fade near bodies out from further away than a living eye does.
    fn fade_near(&self, client: &Gd<Node>, spectate: &Script, player: &Script, k: &Names) {
        let me: Script = client.clone().upcast();
        // From a dead body's eyes the lens is where the player's was: only a figure right at it is hidden.
        let key = self.key.to_variant();
        let dead = field::<Script>(&me, &k._death_eyes).is_none()
            && yes(spectate, &k.is_spectating, std::slice::from_ref(&key))
            && !yes(player, &k.is_alive, &[]);
        let mode = if dead {
            field::<Script>(spectate, &k.manager)
                .and_then(|m| ask::<Script>(&m, &k.view, &[key, false.to_variant()]))
                .and_then(|v| field::<i64>(&v, &k.mode))
                .unwrap_or(FIRST_PERSON)
        } else {
            FIRST_PERSON
        };
        let Some(mut fade) = self.eye_fade.clone().filter(|f| f.is_instance_valid()) else {
            return;
        };
        let behind = mode == DEATH_CAM || mode == CHASE;
        let near = if behind && !(dead && in_replay_view(client, k)) {
            SPECTATOR_FADE_NEAR
        } else {
            FADE_NEAR
        };
        fade.set("near", &near.to_variant());
    }

    /// The camera on your own dead body's eyes, ahead of the living view: the kill lands before the health that says
    /// dead. False hands the camera back (over, respawned, or the kill view has it).
    fn death_eyes(
        client: &Gd<Node>,
        eyes: &Script,
        player: &Script,
        camera: &mut Gd<Camera3D>,
        k: &Names,
    ) -> bool {
        let mut me: Script = client.clone().upcast();
        let alive = yes(player, &k.is_alive, &[]).to_variant();
        if in_replay_view(client, k) || !yes(eyes, &k.running, &[alive]) {
            me.call(&k._stop_death_eyes, &[]);
            return false;
        }
        let mask = who::level_mask(&me);
        if let Some(pose) = ask::<Transform3D>(eyes, &k.pose, &[mask]) {
            camera.set_global_transform(pose);
        }
        if !camera.is_current() {
            camera.set_current(true);
        }
        if let Some(model) = field::<Script>(player, &k.weapons)
            .and_then(|w| ask::<Gd<Node3D>>(&w, &k.view_model, &[]))
        {
            model.clone().set_visible(false);
        }
        let hud = field::<Script>(&me, &k.hud);
        set(&hud, &k.roam_hint, GString::new());
        set(&hud, &k.use_hint, GString::new());
        let blood = if field(eyes, &k.headshot).unwrap_or(false) {
            1.0
        } else {
            0.8
        };
        set(&hud, &k.blood_dead, blood);
        true
    }

    /// The prompt for the dropped weapon or map entity in front of the player, which the use key takes.
    fn pickup_hint(&mut self, game: &Script, player: &Script, k: &Names) -> GString {
        let io = field::<Script>(game, &k.map_io);
        let Some(io) = io.filter(|_| yes(player, &k.is_alive, &[])) else {
            self.hint_msec = None;
            return GString::new();
        };
        let now = Time::singleton().get_ticks_msec() as i64;
        if self.hint_msec.is_none_or(|at| now - at >= PICKUP_HINT_MSEC) {
            self.hint_msec = Some(now);
            self.hint = Self::aimed_hint(&io, player, k).unwrap_or_default();
        }
        self.hint.clone()
    }

    /// The usable map entity under the crosshair and in reach, by one ray.
    fn aimed_hint(io: &Script, player: &Script, k: &Names) -> Option<GString> {
        let camera = field::<Gd<Camera3D>>(player, &k.camera)?;
        let at = camera.get_global_transform();
        let id = field::<i64>(player, &k.player_id)?;
        #[cfg(feature = "movers")]
        let aimed = crate::fc_map_use::aim(io, at.origin, -at.basis.col_c(), id);
        #[cfg(not(feature = "movers"))]
        let args = [
            at.origin.to_variant(),
            (-at.basis.col_c()).to_variant(),
            id.to_variant(),
        ];
        #[cfg(not(feature = "movers"))]
        let aimed: VarDictionary = ask(io, &k.aim_from, &args)?;
        if aimed.is_empty() {
            return None;
        }
        let used = field::<Script>(io, &k.r#use)?;
        #[cfg(feature = "movers")]
        let near = crate::map_use::in_reach(&used, &aimed);
        #[cfg(not(feature = "movers"))]
        let near = yes(&used, &k.in_reach, &[aimed.to_variant()]);
        if !near {
            return None;
        }
        Some(aimed.get("label")?.stringify())
    }

    /// One frame of the free camera: the mouse turn folded in, then the movement keys. Seeded from where the camera
    /// was on the first frame of a roam.
    #[allow(clippy::too_many_arguments)]
    fn fly(
        &mut self,
        client: &Gd<Node>,
        spectate: &Script,
        player: &Script,
        camera: &Gd<Camera3D>,
        current: Transform3D,
        k: &Names,
    ) -> Transform3D {
        let mut me: Script = client.clone().upcast();
        if field::<Script>(&me, &k._free_cam).is_none() {
            me.call(&k._new_free_cam, &[current.to_variant()]);
            // Once per fly: null outside the tree, which clips nothing.
            self.free_space = if camera.is_inside_tree() {
                camera
                    .get_world_3d()
                    .and_then(|w| w.get_direct_space_state())
            } else {
                None
            };
        }
        let Some(mut cam) = field::<Script>(&me, &k._free_cam) else {
            return current;
        };
        let sens = field::<Script>(player, &k.controller)
            .and_then(|c| field::<Script>(&c, &k.tunables))
            .and_then(|t| field::<f64>(&t, &k.mouse_sensitivity))
            .map_or(0.0025, f64::to_radians);
        let turned: Vector2 = field(&me, &k._roam_look).unwrap_or(Vector2::ZERO);
        cam.call(&k.look, &[(-turned * sens as f32).to_variant()]);
        put(&mut me, &k._roam_look, Vector2::ZERO);
        let mut wish = Vector3::new(
            (strength("gs_fps_right") - strength("gs_fps_left")) as f32,
            (strength("gs_fps_jump") - strength("gs_fps_crouch")) as f32,
            (strength("gs_fps_forward") - strength("gs_fps_back")) as f32,
        );
        if !yes(&me, &k.mouse_drives_view, &[]) {
            wish = Vector3::ZERO;
        }
        let from: Vector3 = field(&cam, &k.position).unwrap_or(Vector3::ZERO);
        let args = [
            wish.to_variant(),
            held("gs_fps_sprint").to_variant(),
            held("gs_fps_walk").to_variant(),
            client.get_process_delta_time().to_variant(),
        ];
        let stepped: Transform3D = ask(&cam, &k.step, &args).unwrap_or(current);
        // gs-spectate's free cam reads no level: keep it out of the brushes (`FcFreeCamClip`).
        if let Some(mut clip) = script(&mut self.free_clip, "res://game/fc_free_cam_clip.gd") {
            let args = [
                self.free_space
                    .as_ref()
                    .map_or(Variant::nil(), |s| s.to_variant()),
                from.to_variant(),
                stepped.origin.to_variant(),
                who::level_mask(&me),
            ];
            cam.set(&k.position, &clip.call(&k.clip, &args));
        }
        let pose: Transform3D = ask(&cam, &k.transform, &[]).unwrap_or(stepped);
        if let Some(mut manager) = field::<Script>(spectate, &k.manager) {
            let id = self.id.unwrap_or(0).to_string();
            let args = [
                GString::from(&id).to_variant(),
                pose.origin.to_variant(),
                pose.basis.to_variant(),
            ];
            manager.call(&k.move_free, &args);
        }
        pose
    }

    /// The camera of a player with no living body: a dead view left where the body fell would look at a wall from the
    /// floor. A living one's use prompt is here too.
    fn drive(&mut self, client: &Gd<Node>, k: &Names) {
        let mut me: Script = client.clone().upcast();
        let game = field::<Script>(&me, &k.game);
        let spectate = game.as_ref().and_then(|g| field::<Script>(g, &k.spectate));
        let player = field::<Script>(&me, &k.player);
        let camera = player
            .as_ref()
            .and_then(|p| field::<Gd<Camera3D>>(p, &k.camera));
        let (Some(game), Some(spectate), Some(player), Some(mut camera)) =
            (game, spectate, player, camera)
        else {
            me.call(&k._stop_death_eyes, &[]);
            return;
        };
        let id: i64 = field(&player, &k.player_id).unwrap_or(0);
        if self.id != Some(id)
            || !self
                .eye_fade
                .as_ref()
                .is_some_and(|f| f.is_instance_valid())
        {
            self.id = Some(id);
            self.key = GString::from(&id.to_string());
            self.eye_fade = camera
                .get_node_or_null("Fade")
                .filter(|f| f.has_method("is_faded"));
        }
        let key = self.key.to_variant();

        // The eye-view body, and no click notice while the mouse drives the view.
        eye_body(&mut me, false, k);
        self.fade_near(client, &spectate, &player, k);
        let hud = field::<Script>(&me, &k.hud);
        if let Some(mut hud) = hud.clone()
            && yes(&me, &k.mouse_drives_view, &[])
        {
            hud.call(&k.drop_click_notice, &[]);
        }

        if let Some(eyes) = field::<Script>(&me, &k._death_eyes)
            && Self::death_eyes(client, &eyes, &player, &mut camera, k)
        {
            return;
        }

        // A living body owns the view: the kill event lands up to a snapshot before the health that says dead.
        if !yes(&spectate, &k.is_spectating, std::slice::from_ref(&key))
            || yes(&player, &k.is_alive, &[])
        {
            set(&hud, &k.roam_hint, GString::new());
            if let Some(mut wiring) =
                script(&mut self.drop_wiring, "res://game/fc_weapon_drop_wiring.gd")
            {
                let args = [
                    me.to_variant(),
                    held("arena_use").to_variant(),
                    client.get_process_delta_time().to_variant(),
                ];
                wiring.call(&k.update_panel, &args);
            }
            if hud.is_some() {
                // The world panel over a dropped weapon already says "Take ammo"; the HUD line would repeat it.
                let paneled = client.has_meta(&k.pickup_view)
                    && client
                        .get_meta(&k.pickup_view)
                        .try_to::<Gd<Node3D>>()
                        .is_ok_and(|p| p.is_visible());
                let hint = if paneled || in_replay_view(client, k) {
                    GString::new()
                } else {
                    self.pickup_hint(&game, &player, k)
                };
                set(&hud, &k.use_hint, hint);
            }
            // Never off a replay: the kill view starts on the kill event, before the health that says dead.
            if !camera.is_current() && !in_replay_view(client, k) {
                camera.set_current(true);
            }
            return;
        }

        // Dead and watching a replay: the live pickup panel must not stay up over the past.
        if client.has_meta(&k.pickup_view)
            && let Ok(mut panel) = client.get_meta(&k.pickup_view).try_to::<Gd<Node3D>>()
            && panel.is_visible()
        {
            panel.set_visible(false);
            set(&hud, &k.use_hint, GString::new());
        }

        let roaming = yes(&spectate, &k.is_roaming, std::slice::from_ref(&key));
        if hud.is_some() {
            // A replay (the kill view) is the killer's screen: the dead player's spectate key does nothing there.
            let hint = if in_replay_view(client, k) {
                ""
            } else if roaming {
                "Back to players"
            } else if yes(&spectate, &k.can_roam, std::slice::from_ref(&key)) {
                "Free camera"
            } else {
                ""
            };
            set(&hud, &k.roam_hint, GString::from(hint));
        }

        // The chase and death cameras are pulled out of the level by gs-spectate, given it.
        if let Some(mut manager) = field::<Script>(&spectate, &k.manager)
            && field::<Script>(&manager, &k.camera_world).is_none()
        {
            let world = camera.get_world_3d();
            manager.set(
                &k.camera_world,
                &world.map_or(Variant::nil(), |w| w.to_variant()),
            );
            let mask = who::level_mask(&me);
            manager.set(&k.camera_mask, &mask);
        }

        let mut place: Transform3D = ask(&spectate, &k.camera_for, std::slice::from_ref(&key))
            .unwrap_or(Transform3D::IDENTITY);
        if roaming {
            place = self.fly(client, &spectate, &player, &camera, place, k);
        } else {
            put(&mut me, &k._free_cam, Variant::nil());
        }
        if place != Transform3D::IDENTITY {
            camera.set_global_transform(place);
        }
    }
}

#[godot_api]
impl GSSimFcSpectator {
    /// The projectile layer's signals, then the local player's camera for this frame.
    #[func]
    fn frame(&mut self, client: Gd<Node>) {
        crate::calls::hit("GSSimFcSpectator.frame");
        let k = NAMES.with(Rc::clone);
        watch_projectiles(&mut client.clone().upcast(), &k);
        self.drive(&client, &k);
    }

    /// Whether a replay is on screen.
    #[func]
    fn replaying(&self, client: Gd<Node>) -> bool {
        crate::calls::hit("GSSimFcSpectator.replaying");
        in_replay_view(&client, &NAMES.with(Rc::clone))
    }

    /// The eye-view body alone; `replay_over` shows it even while the kill view is still up.
    #[func]
    fn eye_body(&self, client: Gd<Object>, replay_over: bool) {
        crate::calls::hit("GSSimFcSpectator.eye_body");
        let k = NAMES.with(Rc::clone);
        eye_body(&mut client.clone(), replay_over, &k);
    }

    /// The killcam's frame; `match_end` is `GSMatch.State.MATCH_END`.
    #[func]
    fn killcam(&mut self, client: Gd<Node>, match_end: i64) {
        crate::calls::hit("GSSimFcSpectator.killcam");
        self.killcam.frame(&client, match_end);
    }

    /// The camera fade alone, `delta` seconds on.
    #[func]
    fn replay_fade(&mut self, client: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimFcSpectator.replay_fade");
        self.killcam.fade(&client, delta);
    }

    /// Brings back a HUD left hidden with no replay or reveal up.
    #[func]
    fn restore_hud(&mut self, client: Gd<Node>) {
        crate::calls::hit("GSSimFcSpectator.restore_hud");
        self.killcam.restore_hud(&client);
    }
}
