//! One input sample per physics frame. Reconcile before advancing the clock,
//! then send every due tick and step the view weapon once.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{BRIDGE, Obj, flag, num, obj, whole};
use crate::stock::Stock;
mod death;
mod effects;
#[cfg(feature = "killview")]
mod replay;
mod weapon;
use godot::classes::{Engine, INode, Node, Node3D};
use godot::prelude::*;
static TOUCH: Stock = Stock::new("ph_touch.gd", &["sync", "show_for"]);
static CLIENT: Stock = Stock::new(
    "ph_client.gd",
    &[
        "_drive_offline",
        "_stamp",
        "_drive_view_model",
        "_aim_sent",
        "_covered",
        "is_hunter",
        "is_spectating",
        "_present_aim",
        "_present_effects",
        "_drive_spectator_camera",
    ],
);
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPhClient {
    base: Base<Node>,
}

pub(super) fn covered(host: &mut Obj) -> bool {
    if CLIENT.own(host) & 16 != 0 {
        return host.call("_covered", &[]).booleanize();
    }
    gate_shut(host)
}
/// The load gate covers the screen: no input, no prediction sampling.
fn gate_shut(host: &Obj) -> bool {
    !crate::game_frame::shown(host)
}
fn hunter(host: &mut Obj) -> bool {
    if CLIENT.own(host) & 32 != 0 {
        return host.call("is_hunter", &[]).booleanize();
    }
    hunts(host)
}
fn hunts(host: &Obj) -> bool {
    let (Some(player), Some(game)) = (obj(host, "player"), obj(host, "game")) else {
        return false;
    };
    game.get("sides")
        .to::<godot::builtin::AnyDictionary>()
        .get(&player.get("player_id"))
        .is_some_and(|side| side.to::<i64>() == 2)
}
fn spectating(host: &mut Obj) -> bool {
    crate::gs_net::spectate::client::status(host, false)
}
fn aim(host: &mut Obj) -> bool {
    if CLIENT.own(host) & 8 != 0 {
        return host.call("_aim_sent", &[]).booleanize();
    }
    if !weapon::allowed(host) {
        return false;
    }
    obj(host, "view_model").map_or_else(
        || flag(host, "_aiming"),
        |hands| crate::gs_weapon::zee::aim::is_aim_held(&hands),
    )
}
/// `PhTouch.is_held` for the fire button: a thumb on it, or auto-fire.
fn fire_held(mut touch: Obj) -> bool {
    static TOUCH: Stock = Stock::new("ph_touch.gd", &["is_held"]);
    let fire = StringName::from("fire");
    if !TOUCH.extends(&touch) || TOUCH.own(&touch) != 0 {
        return touch.call("is_held", vslice![fire]).booleanize();
    }
    obj(&touch, "controls")
        .is_some_and(|mut controls| crate::gs_mobile::controls::held(&mut controls, &fire))
}
fn stamp(host: &mut Obj, mut command: Obj) {
    if CLIENT.own(host) & 2 != 0 {
        host.call("_stamp", &[command.to_variant()]);
        return;
    }
    let fire = flag(host, "_firing")
        || obj(host, "touch").is_some_and(fire_held) && hunter(host) && !spectating(host);
    let mut buttons = whole(&command, "buttons") & !224;
    buttons |= i64::from(fire) << 5;
    buttons |= i64::from(flag(host, "_alt")) << 6;
    buttons |= i64::from(flag(host, "_reloading")) << 7;
    command.set("buttons", &buttons.to_variant());
}

fn drawn(host: &mut Obj, command: Option<Obj>) {
    if CLIENT.own(host) & 4 != 0 {
        host.call("_drive_view_model", &[command.to_variant()]);
        return;
    }
    let (Some(weapons), Some(game), Some(gun), Ok(turn)) = (
        obj(host, "weapons"),
        obj(host, "game"),
        obj(host, "_gun_command_last"),
        host.get("_gun_turn")
            .try_to::<Gd<crate::armed_turn::GSSimArmedTurn>>(),
    ) else {
        return;
    };
    if obj(host, "player").is_none() {
        return;
    }
    let last = host.get("_gun_command");
    host.set("_gun_command_last", &last);
    host.set("_gun_command", &gun.to_variant());
    let tick =
        whole(&game, "round_number") * 100000 + Engine::singleton().get_physics_frames() as i64;
    let slot = whole(host, "_slot");
    let aim = aim(host);
    let busy = turn.bind().drawn(weapons, command, gun, slot, aim, tick);
    let quiet = if busy {
        0.
    } else {
        num(host, "_drawn_quiet") + 1. / whole(&game, "tick_rate").max(1) as f64
    };
    host.set("_drawn_quiet", &quiet.to_variant());
    if quiet >= 0.6 {
        weapon::correct(host);
    }
}

fn offline(host: &mut Obj) {
    let Some(mut player) = obj(host, "player").filter(|player| obj(player, "sampler").is_some())
    else {
        return;
    };
    let pending =
        obj(&player, "controller").and_then(|controller| obj(&controller, "current_command"));
    if let Some(command) = pending.as_ref() {
        stamp(host, command.clone());
        player.set("wanted_slot", &host.get("_slot"));
        player.set("aiming", &aim(host).to_variant());
    }
    drawn(host, pending);
}
fn input(host: &mut Obj, delta: f64) {
    if flag(host, "_offline") {
        if CLIENT.own(host) & 1 != 0 {
            host.call("_drive_offline", &[]);
        } else {
            offline(host);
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
    let sampled = if let Some(sampler) = obj(host, "_sampler")
        && !covered(host)
    {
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
    let Some(command) = sampled else {
        return;
    };
    stamp(host, command.clone());
    crate::net_frame::flush_reconcile(&mut net);
    let steps = crate::net_clock_frame::advance(&clock, delta);
    for i in 0..steps {
        if !crate::net_clock_frame::synced(&clock) {
            continue;
        }
        let tick = crate::net_clock_frame::input_tick(&clock) - (steps - 1 - i);
        let slot = whole(host, "_slot");
        let aim = aim(host);
        if BRIDGE.extends(&bridge) && BRIDGE.own(&bridge) & 256 == 0 {
            super::client(bridge.clone(), tick, Some(command.clone()), slot, aim);
        } else {
            bridge.call(
                "client_tick",
                &[
                    tick.to_variant(),
                    command.to_variant(),
                    slot.to_variant(),
                    aim.to_variant(),
                ],
            );
        }
    }
    drawn(host, Some(command));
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
    let period = obj(&game, "config").map_or(2., |cfg| num(&cfg, "beacon_period"));
    let Some(mut frame) = obj(host, "PhRoundFrame").and_then(|script| {
        script
            .get("native")
            .try_to::<Gd<crate::rounds::GSSimRoundFrame>>()
            .ok()
    }) else {
        return;
    };
    let watched = if spectating(host) {
        crate::gs_net::spectate::client::through(host)
    } else {
        None
    };
    frame.bind_mut().frame(
        game.get("players")
            .to::<godot::builtin::AnyDictionary>()
            .values_array(),
        game.get("sides").to::<VarDictionary>(),
        player,
        watched,
        networked,
        !flag(host, "third_person"),
        delta,
        period,
        obj(host, "_figures"),
    );
}

fn camera(host: &mut Obj, delta: f64) {
    let (Some(camera), Some(player)) = (obj(host, "camera"), obj(host, "player")) else {
        return;
    };
    if CLIENT.own(host) & 128 != 0 {
        host.call("_present_aim", &[]);
    } else {
        weapon::aim(host);
    }
    if super::camera::drive(host) {
        effects::present(host, delta);
        return;
    }
    let Some(controller) = obj(&player, "controller") else {
        return;
    };
    let Some(state) = obj(&controller, "state") else {
        return;
    };
    let mut pitch = num(&state, "pitch");
    let mut yaw = crate::fps_state::value::<f64>(&state, "yaw");
    let mut weapons = obj(host, "weapons");
    if let Some(weapons) = weapons.as_mut() {
        let punch = crate::gs_weapon::aw_view::punch(weapons);
        pitch += f64::from(punch.x);
        yaw += f64::from(punch.y);
    }
    let Ok(mut rig) = obj(host, "_arm").unwrap_or(camera).try_cast::<Node3D>() else {
        return;
    };
    rig.set_rotation(Vector3::new(
        pitch.to_radians() as f32,
        yaw.to_radians() as f32,
        0.,
    ));
    let drawn = crate::rounds::render_state(controller, &StringName::from("render_state"));
    if let Ok(drawn) = drawn.try_to::<Obj>() {
        rig.set_global_position(
            drawn.get("position").to::<Vector3>() + Vector3::UP * num(host, "_rig_height") as f32,
        );
    }
    if let Some(weapons) = weapons {
        let velocity = state.get("velocity").to::<Vector3>();
        let speed = Vector2::new(velocity.x, velocity.z).length();
        let angles = Vector2::new(
            crate::fps_state::value::<f64>(&state, "yaw") as f32,
            num(&state, "pitch") as f32,
        );
        #[cfg(feature = "world_hold")]
        crate::gs_weapon::aw_view::drive_rig(
            weapons,
            angles,
            f64::from(speed),
            crate::fps_state::value::<i64>(&state, "mode") != 1,
            crate::fps_state::value::<f64>(&state, "crouch_fraction") > 0.5,
            f64::NAN,
        );
        #[cfg(not(feature = "world_hold"))]
        weapons.call(
            "drive_view",
            &[
                angles.to_variant(),
                speed.to_variant(),
                (crate::fps_state::value::<i64>(&state, "mode") != 1).to_variant(),
                (crate::fps_state::value::<f64>(&state, "crouch_fraction") > 0.5).to_variant(),
            ],
        );
        let show = obj(&player, "health").is_none_or(|health| flag(&health, "alive"))
            && hunter(host)
            && !flag(host, "third_person")
            && !spectating(host);
        #[cfg(feature = "arms")]
        if let Some(mut arms) =
            obj(host, "_held_arms").and_then(|node| node.try_cast::<Node3D>().ok())
        {
            crate::arms_tick::held_view::present(&mut arms, show, f64::from(speed), delta);
        }
        #[cfg(not(feature = "arms"))]
        host.call(
            "_present_held_arms",
            &[show.to_variant(), speed.to_variant(), delta.to_variant()],
        );
    }
    effects::present(host, delta);
}
#[godot_api]
impl INode for GSSimPhClient {
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        crate::game_input::hunt::input(host, event, crate::game_input::hunt::Game::Prop);
    }
    fn physics_process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        input(&mut host, delta);
    }
    fn process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if let Some(mut touch) = obj(&host, "touch") {
            let blocked =
                covered(&mut host) || crate::game_frame::GSSimGameFrame::platform_blocked(&host);
            let hunter = hunter(&mut host);
            // The script lays the buttons out again, so it is asked only when the side changes.
            if TOUCH.extends(&touch) && TOUCH.own(&touch) == 0 && flag(&touch, "_hunter") == hunter
            {
                crate::gs_mobile::controls::pause(&touch, blocked);
            } else {
                touch.call("sync", &[blocked.to_variant(), hunter.to_variant()]);
            }
        }
        present(&mut host, delta);
        effects::countdown(&mut host);
        #[cfg(feature = "killview")]
        replay::frame(&host);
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
        camera(&mut host, delta);
    }
}
#[godot_api]
impl GSSimPhClient {
    #[func(gd_self)]
    fn _drive_spectator_camera(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "_drive_spectator_camera");
        super::camera::drive(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _refresh_watching_line(this: Gd<Self>) {
        super::camera::refresh(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _drive_free_camera(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_drive_free_camera");
        super::camera::fly(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _drive_offline(this: Gd<Self>) {
        offline(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _stamp(this: Gd<Self>, command: Option<Obj>) {
        let _entered = crate::stock::entered(&this, "_stamp");
        if let Some(command) = command {
            stamp(&mut this.upcast(), command);
        }
    }
    #[func(gd_self)]
    fn _drive_view_model(this: Gd<Self>, command: Option<Obj>) {
        let _entered = crate::stock::entered(&this, "_drive_view_model");
        drawn(&mut this.upcast(), command);
    }
}

#[godot_api(secondary)]
impl GSSimPhClient {
    /// Whether the avatar's actions are off, polled each frame: behind a menu, or disguised (no figure to play on).
    #[func(gd_self)]
    fn actions_blocked(this: Gd<Self>) -> bool {
        let host = this.upcast::<Object>();
        crate::game_frame::GSSimGameFrame::platform_blocked(&host)
            || obj(&host, "player")
                .is_some_and(|player| crate::prophunt::world::requests::disguised(&player))
    }
    #[func(gd_self)]
    fn _covered(this: Gd<Self>) -> bool {
        gate_shut(&this.upcast())
    }
    /// Whether auto-fire and aim assist may act: a living hunter who is not watching somebody. The touch overlay's
    /// `live_fn`, asked every frame.
    #[func(gd_self)]
    fn touch_live(this: Gd<Self>) -> bool {
        let mut host = this.upcast::<Object>();
        obj(&host, "player").is_some_and(|player| crate::prophunt::world::requests::alive(&player))
            && hunter(&mut host)
            && !spectating(&mut host)
            && !covered(&mut host)
    }
    #[func(gd_self)]
    fn is_hunter(this: Gd<Self>) -> bool {
        hunts(&this.upcast())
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
