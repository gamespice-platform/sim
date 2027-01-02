//! Deathrun draws the same course time and player interpolation on each frame. The spectator
//! camera takes precedence over the local eye. The gun uses the actual command sent this tick.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Names, Obj};
use crate::game_frame::{num, obj};
use crate::gs_weapon::{aw_view, zee::aim};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{Camera3D, Engine, Input, Node, Node3D, input::MouseMode};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimDeathrunClientNode {
    base: Base<Node>,
    draw: Option<Gd<super::draw::GSSimDeathrunDraw>>,
    eyes: Option<Gd<crate::player_present::eye::GSSimEyeRig>>,
}

#[godot_api]
impl INode for GSSimDeathrunClientNode {
    fn input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        super::input::touch(&host, event);
    }
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        super::input::unhandled(&mut host, event);
    }
    fn physics_process(&mut self, delta: f64) {
        let client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if let Ok(frame) = client
            .get("_client_frame")
            .try_to::<Gd<crate::gs_client::GSSimClientFrame>>()
        {
            frame.bind().input_deathrun(client, delta);
        }
    }
    fn process(&mut self, delta: f64) {
        let client = self.to_gd().upcast::<Object>();
        let draw = self
            .draw
            .get_or_insert_with(super::draw::GSSimDeathrunDraw::new_gd)
            .clone();
        let eyes = self
            .eyes
            .get_or_insert_with(crate::player_present::eye::GSSimEyeRig::new_gd)
            .clone();
        let _free = self.base_mut();
        frame(client, delta, draw, eyes);
    }
}

#[godot_api]
impl GSSimDeathrunClientNode {
    #[func(gd_self)]
    fn _stamp(this: Gd<Self>, command: Obj) {
        let client = this.upcast::<Object>();
        crate::gs_client::input::stamp(
            client.clone(),
            Some(command),
            &client.get("_stamp_buttons").to(),
        );
    }
    #[func(gd_self)]
    fn _wheel_pressed(this: Gd<Self>, event: Gd<godot::classes::InputEvent>) -> bool {
        let mut client = this.upcast::<Object>();
        let watching = watching(&client).0 != 0;
        super::input::wheel(&mut client, &event, watching)
    }
    #[func(gd_self)]
    fn _aim_sent(this: Gd<Self>) -> bool {
        aim_sent(&this.upcast())
    }
    #[func(gd_self)]
    fn _aim_allowed(this: Gd<Self>) -> bool {
        allowed(&this.upcast())
    }
    #[func(gd_self)]
    fn _drive_view_model(this: Gd<Self>, command: Option<Obj>) {
        drive(&mut this.upcast(), command);
    }
    #[func(gd_self)]
    fn correct_drawn(this: Gd<Self>) -> bool {
        correct(&this.upcast())
    }
}

pub(crate) fn watching(client: &Obj) -> (i64, GString) {
    let (Some(host), Some(player)) = (
        obj(client, "game").and_then(|g| obj(&g, "spectate")),
        obj(client, "player"),
    ) else {
        return Default::default();
    };
    crate::spectate_camera::host::watching(&host, &player.get("player_id").stringify())
}

pub(crate) fn covered(client: &Obj) -> bool {
    static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
    obj(client, "gate").is_some_and(|mut g| {
        if GATE.extends(&g) && GATE.own(&g) == 0 {
            whole(&g, "_state") != 2
        } else {
            !g.call("is_open", &[]).booleanize()
        }
    })
}

fn allowed(client: &Obj) -> bool {
    Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
        && !flag(client, "third_person")
        && !covered(client)
        && watching(client).0 == 0
        && obj(client, "player").is_some_and(|p| Names::new().plays(&p))
}

pub(crate) fn aim_sent(client: &Obj) -> bool {
    allowed(client)
        && obj(client, "view_model")
            .map_or_else(|| flag(client, "_aiming"), |view| aim::is_aim_held(&view))
}

pub(crate) fn drive(client: &mut Obj, command: Option<Obj>) {
    let (Some(weapons), Some(game), Some(gun)) = (
        obj(client, "weapons"),
        obj(client, "game"),
        obj(client, "_gun_command_last"),
    ) else {
        return;
    };
    if obj(client, "player").is_none() {
        return;
    }
    let previous = client.get("_gun_command");
    client.set("_gun_command_last", &previous);
    client.set("_gun_command", &gun.to_variant());
    let tick =
        whole(&game, "round_number") * 100000 + Engine::singleton().get_physics_frames() as i64;
    let busy = crate::armed_turn::GSSimArmedTurn {}.drawn(
        weapons,
        command,
        gun,
        whole(client, "_slot"),
        aim_sent(client),
        tick,
    );
    let quiet = if busy {
        0.0
    } else {
        num(client, "_drawn_quiet") + 1.0 / whole(&game, "tick_rate").max(1) as f64
    };
    client.set("_drawn_quiet", &quiet.to_variant());
    if quiet >= 0.6 {
        correct(client);
    }
}

fn count(client: &Obj, rig: &Obj) -> Option<(i64, i64, i64)> {
    use crate::held_slot;
    if flag(client, "_offline") {
        let world = obj(&obj(client, "player")?, "weapons")?;
        if &world == rig {
            return None;
        }
        let arsenal = obj(&world, "arsenal")?;
        if held_slot::is_reloading(&arsenal) || held_slot::is_switching(&arsenal) {
            return None;
        }
        let slot = held_slot::current(&arsenal).try_to::<Obj>().ok()?;
        let kind = obj(&slot, "def")?.get("ammo_type");
        return Some((
            held_slot::current_slot(&arsenal).to(),
            whole(&slot, "magazine"),
            held_slot::reserve(&arsenal, &kind).unwrap_or(0),
        ));
    }
    let bridge = obj(client, "bridge")?;
    let rows = bridge.get("_behaviours").to::<AnyDictionary>();
    let mine = rows.get(whole(client, "_watch_id"))?.try_to::<Obj>().ok()?;
    if flag(&mine, "net_reloading") || flag(&mine, "net_switching") {
        return None;
    }
    Some((
        whole(&mine, "net_slot"),
        whole(&mine, "net_magazine"),
        whole(&mine, "net_reserve"),
    ))
}

fn correct(client: &Obj) -> bool {
    use crate::held_slot;
    if num(client, "_drawn_quiet") < 0.6 {
        return false;
    }
    let Some(rig) = obj(client, "weapons") else {
        return false;
    };
    let Some(arsenal) = obj(&rig, "arsenal") else {
        return false;
    };
    if held_slot::is_reloading(&arsenal) || held_slot::is_switching(&arsenal) {
        return false;
    }
    let Some((slot, magazine, reserve)) = count(client, &rig) else {
        return false;
    };
    if held_slot::current_slot(&arsenal).to::<i64>() != slot {
        return false;
    }
    let Ok(mut held) = held_slot::current(&arsenal).try_to::<Obj>() else {
        return false;
    };
    let Some(def) = obj(&held, "def") else {
        return false;
    };
    let mut changed = false;
    let max = whole(&def, "magazine");
    if max > 0 && whole(&held, "magazine") != magazine {
        held.set("magazine", &magazine.clamp(0, max).to_variant());
        changed = true;
    }
    let kind = def.get("ammo_type");
    if !kind.to::<StringName>().is_empty()
        && !flag(&def, "infinite_reserve")
        && held_slot::reserve(&arsenal, &kind) != Some(reserve)
        && let Some(mut ammo) = obj(&arsenal, "_ammo")
    {
        crate::gs_weapon::carry::set_pool(&mut ammo, &kind, reserve.max(0), false);
        changed = true;
    }
    changed
}

fn course(client: &mut Obj, game: &Obj, net: Option<&Obj>) {
    if let Some(mut stage) = obj(game, "stage").filter(|stage| stage.get("doc").booleanize()) {
        let mut tick = whole(game, "_tick");
        let mut alpha = Engine::singleton().get_physics_interpolation_fraction();
        if let Some(clock) = net.and_then(|net| obj(net, "clock")) {
            tick = whole(&clock, "tick");
            alpha = crate::net_clock_frame::render_alpha(&clock, -1.0, -1.0);
        }
        super::world::pose_at_time(
            &mut stage,
            (tick as f64 + alpha) / whole(game, "tick_rate").max(1) as f64,
        );
    }
    if whole(game, "phase") != 1 {
        client.set("_beeped", &(-1_i64).to_variant());
        return;
    }
    let Some(config) = obj(game, "config") else {
        return;
    };
    let second = (num(&config, "countdown_seconds") - num(game, "phase_elapsed")).ceil() as i64;
    if (1..=3).contains(&second) && second != whole(client, "_beeped") {
        client.set("_beeped", &second.to_variant());
        if let Some(mut audio) = obj(client, "audio") {
            audio.call("on_countdown", &[]);
        }
        if let Some(mut hud) = obj(client, "hud") {
            hud.call("shout", vslice![GString::from(&second.to_string()), 0.9]);
        }
    }
}

fn bodies(
    client: &Obj,
    game: &Obj,
    net: Option<&Obj>,
    draw: Gd<super::draw::GSSimDeathrunDraw>,
    delta: f64,
) {
    let own = obj(client, "player");
    if let Some(mut controller) = own.as_ref().and_then(|player| obj(player, "controller")) {
        controller.set(
            "render_clock",
            &net.map(|net| net.get("clock")).unwrap_or_default(),
        );
    }
    let players = game.get("players").to::<AnyDictionary>();
    let sides = game.get("sides").to::<AnyDictionary>();
    let (mode, target) = watching(client);
    let watched = if mode == 2 || mode == 4 {
        players
            .get(&StringName::from(&target))
            .and_then(|v| v.try_to::<Obj>().ok())
    } else {
        None
    };
    let unseen = if whole(game, "phase") != 3
        && obj(game, "config").is_some_and(|config| !flag(&config, "activators_seen"))
        && own
            .as_ref()
            .is_some_and(|player| super::side_of(&sides, &player.get("player_id")) == 1)
    {
        2
    } else {
        0
    };
    let colours = client.get("_team_colours").to();
    let batch = client.get("_figure_queue");
    let poses = draw.bind().present(
        game.clone(),
        players,
        own,
        watched,
        batch.clone(),
        colours,
        unseen,
        !flag(client, "third_person"),
        net.is_some(),
        delta,
    );
    if let Ok(driver) = client
        .get("_figure_driver")
        .try_to::<Gd<crate::figure_batch::GSSimFigureBatch>>()
    {
        crate::figure_batch::GSSimFigureBatch::animate(
            driver,
            poses.at(1).to(),
            poses.at(2).to(),
            poses.at(3).to(),
            -1,
        );
    }
    if let Ok(mut queue) = batch.try_to::<Obj>()
        && whole(&queue, "_count") > 0
    {
        queue.call("flush", &[]);
    }
}

fn sights(client: &Obj, camera: &mut Gd<Camera3D>) {
    let mut view = obj(client, "view_model");
    if let Some(view) = view.as_mut() {
        aim::aim_input(view, flag(client, "_aiming") && allowed(client));
    }
    if watching(client).0 != 0 {
        view = None;
    }
    let zoom = view.as_ref().map_or(1.0, aim::aim_fov_scale);
    camera.set_fov((num(client, "base_fov") * zoom) as f32);
    let Some(hud) = obj(client, "hud") else {
        return;
    };
    let scoped = view.as_ref().is_some_and(|view| aim::fraction(view) > 0.0);
    if let Some(mut scope) = obj(&hud, "scope") {
        scope.set(
            "fraction",
            &view
                .as_ref()
                .filter(|_| scoped)
                .map(|v| v.get("_aim_fraction"))
                .unwrap_or_else(|| 0.0.to_variant()),
        );
        if let Some(view) = view {
            crate::gs_weapon::scope_lens::follow(scope, view);
        }
    }
    if let Some(mut dot) = obj(&hud, "_aim_dot") {
        let mut colour = dot.get("modulate").to::<Color>();
        colour.a = if scoped { 0.0 } else { 1.0 };
        dot.set("modulate", &colour.to_variant());
    }
}

fn effects(client: &mut Obj, game: &Obj, player: &Obj, camera: Gd<Camera3D>, delta: f64) {
    let at = camera.get_global_position();
    let players = game.get("players").to::<AnyDictionary>();
    if let Some(mut audio) = obj(client, "audio") {
        static AUDIO: Stock = Stock::new("dr_audio.gd", &["listen_from"]);
        if AUDIO.extends(&audio) && AUDIO.own(&audio) == 0 {
            crate::audio_ear::listen(&audio, at);
        } else {
            audio.call("listen_from", &[at.to_variant()]);
        }
        crate::audio_ear::walkers(&audio, &players.values_array(), crate::any_dict::no_dict);
    }
    if let Some(mut fx) = obj(game, "effects") {
        fx.set("viewer_position", &at.to_variant());
        crate::gs_fx::manager_frame(&fx, delta);
    }
    if obj(client, "flash").is_none() || obj(client, "flash_crowd").is_none() {
        client.call("_make_flashlights", &[]);
    }
    let (Some(flash), Some(crowd)) = (obj(client, "flash"), obj(client, "flash_crowd")) else {
        return;
    };
    let (Ok(mut light), Ok(beams)) = (
        client
            .get("_eye_light")
            .try_to::<Gd<crate::eye_light::GSSimEyeLight>>(),
        client
            .get("_beams")
            .try_to::<Gd<crate::player_beams::GSSimPlayerBeams>>(),
    ) else {
        return;
    };
    let own = !flag(client, "third_person") && watching(client).0 == 0;
    let id = game
        .get("course_doc")
        .to::<AnyDictionary>()
        .get("id")
        .map(|v| v.stringify())
        .unwrap_or_default();
    let allowed = light.bind_mut().step(
        flash,
        crowd.clone(),
        player.clone(),
        players.clone(),
        camera.upcast(),
        own,
        id,
        whole(client, "_flash_msec"),
    );
    beams.bind().place(
        players,
        own.then_some(player.clone()),
        allowed,
        Vector2::splat(1.6),
        0.0,
        crowd,
    );
}

fn frame(
    mut client: Obj,
    delta: f64,
    draw: Gd<super::draw::GSSimDeathrunDraw>,
    eyes: Gd<crate::player_present::eye::GSSimEyeRig>,
) {
    let mut net = obj(&client, "net").filter(crate::net_frame::running);
    let game = obj(&client, "game");
    if let Some(game) = game.as_ref() {
        course(&mut client, game, net.as_ref());
    }
    if let Some(mut touch) = obj(&client, "_touch") {
        super::input::sync(&client, &mut touch);
    }
    if let Some(net) = net.as_mut() {
        crate::net_frame::interpolate_frame(net);
    }
    let Some(game) = game else {
        return;
    };
    bodies(&client, &game, net.as_ref(), draw, delta);
    if let Some(mut killcam) = obj(&client, "killcam") {
        #[cfg(feature = "killview")]
        super::replay::capture(&mut killcam);
        #[cfg(not(feature = "killview"))]
        killcam.call("frame", &[]);
    }
    let (Some(player), Ok(mut camera)) = (
        obj(&client, "player"),
        client.get("camera").try_to::<Gd<Camera3D>>(),
    ) else {
        return;
    };
    sights(&client, &mut camera);
    let watching = client
        .get("_client_frame")
        .try_to::<Gd<crate::gs_client::GSSimClientFrame>>()
        .is_ok_and(|frame| {
            frame
                .bind()
                .spectator_camera(client.clone().cast::<Node>(), StringName::from("dr_roam"))
        });
    if !watching {
        let rig = client
            .get("_arm")
            .try_to::<Gd<Node3D>>()
            .unwrap_or_else(|_| camera.clone().upcast());
        let weapons = obj(&client, "weapons");
        let punch = weapons.as_ref().map_or(Vector2::ZERO, aw_view::punch);
        let speed = eyes.bind().place(
            player.clone(),
            rig,
            num(&client, "_rig_height"),
            punch,
            true,
        );
        if let Some(weapons) = weapons
            && let Some(state) = Names::new().state(&player)
        {
            let angles = Vector2::new(
                crate::fps_state::value::<f64>(&state, "yaw") as f32,
                num(&state, "pitch") as f32,
            );
            aw_view::drive_rig(
                weapons,
                angles,
                speed,
                crate::fps_state::value::<i64>(&state, "mode") != 1,
                crate::fps_state::value::<f64>(&state, "crouch_fraction") > 0.5,
                f64::NAN,
            );
        }
    }
    effects(&mut client, &game, &player, camera, delta);
}

#[godot_api(secondary)]
impl GSSimDeathrunClientNode {
    /// True while the load gate covers the screen: no input, no sampling, no round clock. The game's `hold_clock`,
    /// asked every tick.
    #[func(gd_self)]
    fn _covered(this: Gd<Self>) -> bool {
        covered(&this.upcast())
    }
    /// Whether the phone's controls drive a runner: alive, not watching, not under the cover. Asked every frame.
    #[func(gd_self)]
    fn touch_live(this: Gd<Self>) -> bool {
        let client = this.upcast::<Object>();
        obj(&client, "player").is_some_and(|player| {
            obj(&player, "health").is_none_or(|health| flag(&health, "alive"))
        }) && !covered(&client)
            && !crate::gs_net::spectate::client::current(&client, false)
    }
    #[func(gd_self)]
    fn is_spectating(this: Gd<Self>) -> bool {
        crate::gs_net::spectate::client::current(&this.upcast(), false)
    }
    #[func(gd_self)]
    fn is_roaming(this: Gd<Self>) -> bool {
        crate::gs_net::spectate::client::current(&this.upcast(), true)
    }
    #[func(gd_self)]
    fn toggle_roam(this: Gd<Self>) {
        crate::gs_net::spectate::client::input(&mut this.upcast(), 0, true);
    }
    #[func(gd_self)]
    fn spectate_step(this: Gd<Self>, direction: i64) {
        crate::gs_net::spectate::client::input(&mut this.upcast(), direction, false);
    }
}
