//! A local player's three held buttons, prediction and view. Each physics
//! frame samples once before sending all the ticks the network clock owes.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{INode, Input, InputMap, Node, Node3D};
use godot::prelude::*;
type Obj = Gd<Object>;
static TOUCH: Stock = Stock::new("mm_touch.gd", &["sync", "active"]);
const SYNC: u32 = 1;
const ACTIVE: u32 = 2;
/// Whether the overlay answers `method` as `mm_touch.gd` does.
fn stock_touch(touch: &Obj, method: u32) -> bool {
    TOUCH.extends(touch) && TOUCH.own(touch) & method == 0
}
static CLIENT: Stock = Stock::new(
    "mm_client.gd",
    &[
        "_covered",
        "_pointer_ours",
        "_key_held",
        "_held",
        "_drive_spectator_camera",
        "_present_guns",
        "_present_view_model",
        "_present_hide",
        "_killcam_frame",
        "_present_effects",
        "_present_flashlights",
    ],
);
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimMmClient {
    base: Base<Node>,
}

fn flag(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}
fn covered(host: &mut Obj) -> bool {
    if CLIENT.own(host) & 1 != 0 {
        return host.call("_covered", &[]).booleanize();
    }
    !crate::game_frame::shown(host)
}
/// Whether the pointer is the game's: captured. A menu frees it and the platform takes it back.
fn pointer_ours(host: &mut Obj) -> bool {
    if CLIENT.own(host) & 2 != 0 {
        return host.call("_pointer_ours", &[]).booleanize();
    }
    captured()
}
fn captured() -> bool {
    Input::singleton().get_mouse_mode() == godot::classes::input::MouseMode::CAPTURED
}
fn held(action: &str) -> bool {
    let key = StringName::from(action);
    InputMap::singleton().has_action(&key) && Input::singleton().is_action_pressed(&key)
}
fn buttons(host: &mut Obj) -> [bool; 3] {
    if covered(host) {
        return [false; 3];
    }
    let touch = obj(host, "touch");
    let active = touch.as_ref().is_some_and(|touch| {
        if stock_touch(touch, ACTIVE) {
            obj(touch, "controls").is_some_and(|controls| flag(&controls, "touch"))
        } else {
            touch.clone().call("active", &[]).booleanize()
        }
    });
    let held_touch = |key: &str| touch.as_ref().is_some_and(|touch| flag(touch, key));
    let allowed = !crate::game_frame::GSSimGameFrame::platform_blocked(host);
    let keys = |host: &mut Obj, action: &str| {
        if CLIENT.own(host) & 4 != 0 {
            host.call("_key_held", &[StringName::from(action).to_variant()])
                .booleanize()
        } else {
            allowed && held(action)
        }
    };
    let use_key = keys(host, "mm_use") || held_touch("use_held");
    let attack = if CLIENT.own(host) & 8 != 0 {
        host.call("_held", &[StringName::from("mm_attack").to_variant()])
            .booleanize()
    } else {
        pointer_ours(host) && held("mm_attack")
    };
    let attack = (attack && !active || held_touch("attack_held"))
        && !crate::gs_net::spectate::client::status(host, false);
    let holster = keys(host, "mm_holster") || held_touch("holster_held");
    [use_key, attack, holster]
}
fn input(host: &mut Obj, delta: f64) {
    let buttons = buttons(host);
    if flag(host, "_offline") {
        if let Some(mut player) = obj(host, "player") {
            for (key, on) in ["wants_use", "wants_attack", "wants_holster"]
                .into_iter()
                .zip(buttons)
            {
                player.set(key, &on.to_variant());
            }
            player.set(
                "input_off",
                &crate::gs_net::spectate::client::status(host, true).to_variant(),
            );
        }
        return;
    }
    let (Some(mut net), Some(mut bridge)) = (
        obj(host, "net").filter(crate::net_frame::running),
        obj(host, "bridge"),
    ) else {
        return;
    };
    let Some(clock) = obj(&net, "clock") else {
        return;
    };
    crate::net_frame::flush_reconcile(&mut net);
    let steps = crate::net_clock_frame::advance(&clock, delta);
    if covered(host) {
        return;
    }
    let sampled = if let Some(sampler) = obj(host, "_sampler") {
        #[cfg(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        ))]
        {
            crate::player_controller::sampler::sample_command(sampler, delta)
        }
        #[cfg(not(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        )))]
        {
            sampler.call("sample", &[delta.to_variant()]).try_to().ok()
        }
    } else {
        obj(host, "FpsCommand")
            .and_then(|mut factory| factory.call("new", &[]).try_to::<Obj>().ok())
    };
    let Some(mut command) = sampled else {
        return;
    };
    let mut mask = command.get("buttons").to::<i64>() & !224;
    for (bit, on) in [32, 64, 128].into_iter().zip(buttons) {
        if on {
            mask |= bit;
        }
    }
    if crate::gs_net::spectate::client::status(host, true) {
        command.set("move", &Vector2::ZERO.to_variant());
        mask = 0;
    }
    command.set("buttons", &mask.to_variant());
    for i in 0..steps {
        if !crate::net_clock_frame::synced(&clock) {
            continue;
        }
        let tick = crate::net_clock_frame::input_tick(&clock) - (steps - 1 - i);
        if super::net::BRIDGE.extends(&bridge) && super::net::BRIDGE.own(&bridge) & 256 == 0 {
            super::net::client(bridge.clone(), tick, Some(command.clone()));
        } else {
            bridge.call("client_tick", &[tick.to_variant(), command.to_variant()]);
        }
    }
}
fn guns(host: &mut Obj) {
    let Some(game) = obj(host, "game").filter(|game| flag(game, "draw_world")) else {
        return;
    };
    let Ok(guns) = host
        .get("_guns")
        .try_to::<Gd<super::guns::GSSimMurderGuns>>()
    else {
        return;
    };
    guns.bind().draw(
        host.clone(),
        game.get("gun_drops").to::<godot::builtin::AnyDictionary>(),
        host.get("_gun_nodes").to::<VarDictionary>(),
    );
}
fn hand(host: &mut Obj) {
    let (Some(camera), Some(player), Ok(mut hand)) = (
        obj(host, "camera").and_then(|c| c.try_cast::<Node3D>().ok()),
        obj(host, "player"),
        host.get("_hand")
            .try_to::<Gd<super::hand::GSSimMurderHand>>(),
    ) else {
        return;
    };
    let shown = host.get("_view_model_of").to::<GString>();
    let own = !flag(host, "third_person") && !crate::gs_net::spectate::client::status(host, false);
    let model = obj(host, "_view_model").and_then(|m| m.try_cast::<Node3D>().ok());
    let arms = obj(host, "view_arms").and_then(|m| m.try_cast::<Node3D>().ok());
    let delta = host.clone().cast::<Node>().get_process_delta_time();
    let what = hand
        .bind_mut()
        .frame(camera, player, own, shown.clone(), model, arms, delta);
    if what != shown {
        host.call("_on_hand_changed", &[what.to_variant()]);
    }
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
    let Some(mut frame) = obj(host, "MmRoundFrame").and_then(|script| {
        script
            .get("native")
            .try_to::<Gd<crate::rounds::GSSimRoundFrame>>()
            .ok()
    }) else {
        return;
    };
    let watched = crate::gs_net::spectate::client::through(host);
    frame.bind_mut().frame(
        game.get("players")
            .to::<godot::builtin::AnyDictionary>()
            .values_array(),
        VarDictionary::new(),
        player,
        watched,
        networked,
        !flag(host, "third_person"),
        delta,
        2.,
        obj(host, "_figures"),
    );
}
fn camera(host: &mut Obj) {
    let (Some(camera), Some(mut player)) = (obj(host, "camera"), obj(host, "player")) else {
        return;
    };
    let Some(controller) = obj(&player, "controller") else {
        return;
    };
    let Some(state) = obj(&controller, "state") else {
        return;
    };
    let Ok(mut rig) = obj(host, "_arm").unwrap_or(camera).try_cast::<Node3D>() else {
        return;
    };
    rig.set_rotation(Vector3::new(
        num(&state, "pitch").to_radians() as f32,
        crate::fps_state::value::<f64>(&state, "yaw").to_radians() as f32,
        0.,
    ));
    let height = if flag(host, "third_person") {
        num(host, "_rig_height") as f32
    } else {
        super::body::eye_height(&mut player, &state) as f32
    };
    let drawn = crate::rounds::render_state(controller, &StringName::from("render_state"));
    if let Ok(drawn) = drawn.try_to::<Obj>() {
        rig.set_global_position(drawn.get("position").to::<Vector3>() + Vector3::UP * height);
    }
}
#[cfg(any(
    feature = "interp",
    feature = "net_history",
    feature = "predict",
    feature = "snapshot"
))]
fn spectator_camera(host: &Obj) -> bool {
    host.get("_client_frame")
        .try_to::<Gd<crate::gs_client::GSSimClientFrame>>()
        .is_ok_and(|frame| {
            frame
                .bind()
                .spectator_camera(host.clone().cast::<Node>(), StringName::from("mm_roam"))
        })
}
#[cfg(not(any(
    feature = "interp",
    feature = "net_history",
    feature = "predict",
    feature = "snapshot"
)))]
fn spectator_camera(_host: &Obj) -> bool {
    false
}
#[godot_api]
impl INode for GSSimMmClient {
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        crate::game_input::hunt::input(host, event, crate::game_input::hunt::Game::Murder);
    }
    fn physics_process(&mut self, delta: f64) {
        input(&mut self.to_gd().upcast(), delta);
    }
    fn process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        if let Some(mut touch) = obj(&host, "touch") {
            let blocked =
                covered(&mut host) || crate::game_frame::GSSimGameFrame::platform_blocked(&host);
            if stock_touch(&touch, SYNC) {
                crate::gs_mobile::controls::pause(&touch, blocked);
            } else {
                touch.call("sync", &[blocked.to_variant()]);
            }
        }
        if let Some(mut blood) = obj(&host, "blood") {
            static BLOOD: Stock = Stock::new("gs_fx_blood.gd", &["advance"]);
            if BLOOD.extends(&blood) && BLOOD.own(&blood) == 0 {
                crate::gs_fx::blood_frame(&blood, delta);
            } else {
                blood.call("advance", &[delta.to_variant()]);
            }
        }
        present(&mut host, delta);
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
        let own = CLIENT.own(&host);
        if own & 128 != 0 {
            host.call("_present_hide", &[]);
        } else {
            super::client_effects::countdown(&mut host);
        }
        if own & 32 != 0 {
            host.call("_present_guns", &[]);
        } else {
            guns(&mut host);
        }
        if own & 256 != 0 {
            host.call("_killcam_frame", &[]);
        } else {
            super::client_effects::killcam(&host);
        }
        if obj(&host, "camera").is_none() || obj(&host, "player").is_none() {
            return;
        }
        let watching = if own & 16 != 0 {
            host.call("_drive_spectator_camera", &[]).booleanize()
        } else {
            spectator_camera(&host)
        };
        if !watching {
            camera(&mut host);
            if own & 64 != 0 {
                host.call("_present_view_model", &[]);
            } else {
                hand(&mut host);
            }
        }
        if own & 512 != 0 {
            host.call("_present_effects", &[delta.to_variant()]);
            return;
        }
        if own & 1024 != 0 {
            host.call("_present_flashlights", &[]);
        } else {
            super::client_effects::lights(&mut host);
        }
        super::client_effects::heard(&host, delta);
    }
}
#[godot_api]
impl GSSimMmClient {
    #[func(gd_self)]
    fn _present_guns(this: Gd<Self>) {
        guns(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _present_view_model(this: Gd<Self>) {
        hand(&mut this.upcast());
    }
}

#[godot_api(secondary)]
impl GSSimMmClient {
    /// True while the load gate covers the screen: no input, no prediction sampling.
    #[func(gd_self)]
    fn _covered(this: Gd<Self>) -> bool {
        !crate::game_frame::shown(&this.upcast())
    }
    #[func(gd_self)]
    fn _pointer_ours(this: Gd<Self>) -> bool {
        let _ = this;
        captured()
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
