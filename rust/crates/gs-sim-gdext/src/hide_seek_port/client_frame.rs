//! Input, local camera, interpolation and drawing for a Hide and Seek client.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{INode, Node, Node3D};
use godot::prelude::*;
type Obj = Gd<Object>;
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimHsClient {
    base: Base<Node>,
}

#[cfg(any(
    feature = "interp",
    feature = "net_history",
    feature = "predict",
    feature = "snapshot"
))]
fn frame(host: &Obj) -> Option<Gd<crate::gs_client::GSSimClientFrame>> {
    host.get("_client_frame").try_to().ok()
}

fn present(host: &mut Obj, delta: f64) {
    let net = obj(host, "net").filter(crate::net_frame::running);
    let networked = net.is_some();
    if let Some(mut net) = net.clone() {
        crate::net_frame::interpolate_frame(&mut net);
    }
    let player = obj(host, "player");
    if let Some(mut controller) = player.as_ref().and_then(|p| obj(p, "controller")) {
        controller.set(
            "render_clock",
            &net.and_then(|net| obj(&net, "clock")).to_variant(),
        );
    }
    let Some(game) = obj(host, "game") else {
        return;
    };
    let Ok(draw) = host.get("_draw").try_to::<Gd<super::draw::GSSimHideDraw>>() else {
        return;
    };
    let watched = crate::gs_net::spectate::client::through(host);
    let period = obj(&game, "config").map_or(2., |config| num(&config, "beacon_period"));
    let players = game.get("players").to::<godot::builtin::AnyDictionary>();
    let figures = host.get("_figures");
    let drawn = draw.bind().present(
        game,
        players,
        player,
        watched,
        figures.clone(),
        host.get("_colours").to::<PackedColorArray>(),
        !host.get("third_person").booleanize(),
        networked,
        delta,
        period,
    );
    if let Ok(mut script) = figures.try_to::<Obj>() {
        if let Ok(driver) = script
            .get("_queue_driver")
            .try_to::<Gd<crate::figure_batch::GSSimFigureBatch>>()
        {
            crate::figure_batch::GSSimFigureBatch::animate(
                driver,
                drawn.at(1).to(),
                drawn.at(2).to(),
                drawn.at(3).to(),
                -1,
            );
        } else if let Some(mut factory) = script.get_script() {
            factory.call("animate_all", &[drawn.at(1), drawn.at(2), drawn.at(3)]);
        }
        script.call("flush", &[]);
    }
}
static TOUCH: Stock = Stock::new("hs_touch.gd", &["sync"]);
static PLAYER: Stock = Stock::new("hs_player.gd", &["eye_position"]);
/// `HsPlayer.eye_position` over the feet: 1.6 standing, 0.8 crouched.
fn eye_height(player: &mut Obj, state: &Obj) -> f64 {
    if PLAYER.own(player) != 0 {
        let eye = player.call("eye_position", &[]).to::<Vector3>();
        return f64::from(eye.y - crate::fps_state::get(state, "position").to::<Vector3>().y);
    }
    let crouch = crate::fps_state::value::<f64>(state, "crouch_fraction").max(0.0);
    1.6 + (0.8 - 1.6) * crouch
}
fn camera(host: &mut Obj) {
    let (Some(mut player), Some(camera)) = (obj(host, "player"), obj(host, "camera")) else {
        return;
    };
    let Some(controller) = obj(&player, "controller") else {
        return;
    };
    let Some(state) = obj(&controller, "state") else {
        return;
    };
    let height = if host.get("third_person").booleanize() {
        num(host, "_rig_height")
    } else {
        eye_height(&mut player, &state)
    };
    let Ok(rig) = obj(host, "_arm").unwrap_or(camera).try_cast::<Node3D>() else {
        return;
    };
    let eyes = host
        .get("_eyes")
        .try_to::<Gd<crate::player_present::eye::GSSimEyeRig>>()
        .unwrap_or_else(|_| {
            let eyes = crate::player_present::eye::GSSimEyeRig::new_gd();
            host.set("_eyes", &eyes.to_variant());
            eyes
        });
    eyes.bind().place(player, rig, height, Vector2::ZERO, true);
}
#[godot_api]
impl INode for GSSimHsClient {
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        crate::game_input::hunt::input(host, event, crate::game_input::hunt::Game::Hide);
    }
    fn physics_process(&mut self, delta: f64) {
        #[cfg(any(
            feature = "interp",
            feature = "net_history",
            feature = "predict",
            feature = "snapshot"
        ))]
        {
            let host = self.to_gd().upcast::<Object>();
            if let Some(frame) = frame(&host) {
                frame
                    .bind()
                    .input_hide_seek(host, delta, StringName::from("hs_use"), 32);
            }
        }
    }
    fn process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        if let Some(mut touch) = obj(&host, "touch") {
            let sampler = if host.get("_offline").booleanize() {
                obj(&host, "player").and_then(|p| obj(&p, "sampler"))
            } else {
                None
            }
            .or_else(|| obj(&host, "_sampler"));
            let blocked = crate::game_frame::GSSimGameFrame::platform_blocked(&host);
            // The script builds the overlay's rows, so it is asked only when the sampler changes.
            let moved = sampler.is_some()
                && obj(&touch, "controls")
                    .is_some_and(|controls| obj(&controls, "sampler") != sampler);
            if moved || TOUCH.own(&touch) != 0 || !TOUCH.extends(&touch) {
                touch.call("sync", &[sampler.to_variant(), blocked.to_variant()]);
            } else {
                crate::gs_mobile::controls::pause(&touch, blocked);
            }
        }
        present(&mut host, delta);
        super::client_effects::countdown(&mut host);
        if let (Some(ambient), Some(camera), Some(physics)) = (
            obj(&host, "audio").and_then(|audio| obj(&audio, "ambient")),
            obj(&host, "camera").and_then(|camera| camera.try_cast::<Node3D>().ok()),
            obj(&host, "game").and_then(|game| obj(&game, "physics")),
        ) && camera.is_inside_tree()
            && let Some(world) = camera.get_world_3d()
        {
            crate::audio_ear::follow_roof(
                &ambient,
                delta,
                camera.get_global_position(),
                &world.get_direct_space_state(),
                crate::stock::layer_mask(&physics, &["world"]),
            );
        }
        if obj(&host, "camera").is_none() || obj(&host, "player").is_none() {
            return;
        }
        #[cfg(any(
            feature = "interp",
            feature = "net_history",
            feature = "predict",
            feature = "snapshot"
        ))]
        let watching = frame(&host).is_some_and(|frame| {
            frame
                .bind()
                .spectator_camera(self.to_gd().upcast(), StringName::from("hs_roam"))
        });
        #[cfg(not(any(
            feature = "interp",
            feature = "net_history",
            feature = "predict",
            feature = "snapshot"
        )))]
        let watching = false;
        if !watching {
            camera(&mut host);
        }
        super::client_effects::present(&mut host, delta);
    }
}

/// True while the load gate covers the screen. A client's own `_covered` still answers.
fn covered(host: &mut Obj) -> bool {
    static CLIENT: Stock = Stock::new("hs_client.gd", &["_covered"]);
    if CLIENT.own(host) != 0 {
        return host.call("_covered", &[]).booleanize();
    }
    !crate::game_frame::shown(host)
}

#[godot_api]
impl GSSimHsClient {
    #[func(gd_self)]
    fn _covered(this: Gd<Self>) -> bool {
        !crate::game_frame::shown(&this.upcast())
    }
    /// Whether the player is in the world for gyro: not out, not watching, not behind the cover. The touch overlay's
    /// `live_fn`, asked every frame.
    #[func(gd_self)]
    fn touch_live(this: Gd<Self>) -> bool {
        let mut host = this.upcast::<Object>();
        obj(&host, "player").is_some()
            && !crate::gs_net::spectate::client::status(&mut host, false)
            && !covered(&mut host)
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
    #[func(gd_self)]
    fn _watched_through_eyes(this: Gd<Self>) -> Option<Gd<Object>> {
        let _entered = crate::stock::entered(&this, "_watched_through_eyes");
        crate::gs_net::spectate::client::through(&mut this.upcast())
    }
}
