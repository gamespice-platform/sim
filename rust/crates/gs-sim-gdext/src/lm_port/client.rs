//! Look At Me's frame. A single clock sample precedes prediction and the
//! house follows its interpolated occupants, with its own player's eye last.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{look::GSSimLookAtMeLook, tick::GSSimLookAtMeTick, world};
use crate::witches::{
    GSSimWitchDraw,
    people::GSSimWitchPeople,
    scare_view::GSSimWitchScareView,
    scares::{Clear, GSSimWitchScares, View},
};
use crate::{
    game_frame::{num, obj},
    gs_client::GSSimClientFrame,
    gs_net::match_link::int,
    stock::Stock,
};
use godot::builtin::AnyDictionary;
use godot::classes::{ColorRect, INode3D, Label, Node, Node3D, ProgressBar, ShaderMaterial};
use godot::prelude::*;
type Obj = Gd<Object>;
static CLIENT: Stock = Stock::new(
    "lm_client_world.gd",
    &[
        "_place_camera",
        "_draw_house",
        "_present",
        "_hear_player",
        "_dread",
        "_scare_at",
        "scare_view_state",
    ],
);
static GAME: Stock = Stock::new("lm_game.gd", &["step_of", "last_level", "target_of"]);
static VIEW: Stock = Stock::new("lm_scare_view.gd", &["present"]);
static DIRECTOR: Stock = Stock::new("lm_scares.gd", &["tick"]);
fn frame(host: &Obj) -> Option<Gd<GSSimClientFrame>> {
    host.get("_client_frame").try_to().ok()
}
fn hud(host: &mut Obj, game: &Obj, player: &Obj, level: &Obj) {
    let look = game.get("_look").try_to::<Gd<GSSimLookAtMeLook>>().ok();
    let own = GAME.own(game);
    let step = if own & 1 != 0 {
        game.clone()
            .call("step_of", &[player.to_variant()])
            .to::<GString>()
    } else {
        look.as_ref().map_or_else(GString::new, |look| {
            GSSimLookAtMeLook::step(look.clone(), game.clone(), player.clone(), level.clone())
        })
    };
    let last = if own & 2 != 0 {
        game.clone().call("last_level", &[]).to::<i64>()
    } else {
        game.get("levels")
            .to::<AnyDictionary>()
            .keys_array()
            .iter_shared()
            .filter_map(|key| key.try_to::<i64>().ok())
            .max()
            .unwrap_or(0)
    };
    let now = int(player, "level");
    if now != int(host, "_hud_level")
        || last != int(host, "_hud_last")
        || step != host.get("_hud_step").to::<GString>()
    {
        host.set("_hud_level", &now.to_variant());
        host.set("_hud_last", &last.to_variant());
        host.set("_hud_step", &step.to_variant());
        if let Ok(mut label) = host.get("_step").try_to::<Gd<Label>>() {
            label.set_text(&GString::from(
                format!("Level {now} of {last} — {step}").as_str(),
            ));
        }
    }
    let holds = player.get("holds");
    let hash = holds.call("hash", &[]).to::<i64>();
    if hash != int(host, "_hud_holds") || host.get("_hud_holds_level") != level.to_variant() {
        host.set("_hud_holds", &hash.to_variant());
        host.set("_hud_holds_level", &level.to_variant());
        let names = if holds.to::<godot::builtin::AnyArray>().is_empty() {
            "nothing".to_string()
        } else {
            host.call("_hold_names", &[level.to_variant()])
                .to::<PackedStringArray>()
                .as_slice()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        if let Ok(mut label) = host.get("_holds").try_to::<Gd<Label>>() {
            label.set_text(&GString::from(format!("Holding: {names}").as_str()));
        }
    }
    let Some(mut prompt) = obj(host, "prompt") else {
        return;
    };
    let target = if own & 4 != 0 {
        game.clone()
            .call("target_of", &[player.get("player_key")])
            .to::<VarDictionary>()
    } else if let (Some(look), Ok(level), Some(config)) = (
        look,
        level.clone().try_cast::<Node3D>(),
        obj(game, "config"),
    ) {
        GSSimLookAtMeLook::target(look, player.clone(), level, num(&config, "reach"))
    } else {
        VarDictionary::new()
    };
    if target.is_empty() {
        if prompt.get("visible").booleanize() {
            prompt.call("clear", &[]);
        }
        return;
    }
    let text = target.get("text").unwrap_or_default();
    let action = if obj(host, "touch").is_some() {
        GString::new().to_variant()
    } else {
        obj(host, "Bindings").map_or_else(Variant::nil, |mut b| {
            b.call("describe_action", &[host.get("USE_ACTION")])
        })
    };
    prompt.call("show_prompt", &[text, action]);
}
fn scare_view(host: &mut Obj, player: &Obj, delta: f64) {
    let Some(mut view) = obj(host, "scare_view") else {
        return;
    };
    let Some(mut director) = obj(&view, "director") else {
        return;
    };
    let scripted = VIEW.own(&view) != 0;
    let asked = DIRECTOR.own(&director) != 0;
    let (eye, forward, events) = if CLIENT.own(host) & 64 != 0 || scripted || asked {
        let Some(state) = told(host, player, &director) else {
            return;
        };
        if scripted {
            view.call("present", &[delta.to_variant(), state.to_variant()]);
            return;
        }
        let events = if asked {
            director
                .call("tick", &[delta.to_variant(), state.to_variant()])
                .to::<godot::builtin::AnyArray>()
        } else if let Ok(native) = director.get("_native").try_to::<Gd<GSSimWitchScares>>() {
            native
                .bind()
                .tick(director, delta, state.clone())
                .upcast_any_array()
        } else {
            return;
        };
        let at = |key: &str| {
            state
                .get(key)
                .and_then(|v| v.try_to::<Vector3>().ok())
                .unwrap_or_default()
        };
        (at("eye"), at("forward"), events)
    } else {
        let (Ok(native), Some(seen)) = (
            director.get("_native").try_to::<Gd<GSSimWitchScares>>(),
            seen(host, player),
        ) else {
            return;
        };
        let (eye, forward) = (seen.eye, seen.forward);
        let events = native.bind().run(director, delta, seen);
        (eye, forward, events.upcast_any_array())
    };
    for event in events.iter_shared() {
        view.call("_on_event", &[event, eye.to_variant()]);
    }
    if let Ok(draw) = view.get("_native").try_to::<Gd<GSSimWitchScareView>>() {
        draw.bind().present(view, delta, eye, forward);
    }
}
/// What the scare director is told of this frame: the eye, the view, the meter, and the walls about them.
fn seen(host: &Obj, player: &Obj) -> Option<View> {
    let camera = host.get("camera").try_to::<Gd<Node3D>>().ok()?;
    let eye = camera.get_global_position();
    let space = camera
        .get_world_3d()
        .and_then(|world| world.get_direct_space_state());
    Some(View {
        level: Some(player.get("level").to()),
        who: i64::from(host.get("local_key").stringify().hash_u32()),
        meter: num(player, "meter"),
        eye,
        feet: player
            .clone()
            .try_cast::<Node3D>()
            .map_or(eye, |body| body.get_global_position()),
        forward: -camera.get_global_basis().col_c(),
        caught: num(player, "caught_left") > 0.0,
        clear: space.map_or(Clear::Unknown, Clear::Space),
    })
}
/// The same as a dictionary, for a client, a view or a director whose script has its own say.
fn told(host: &mut Obj, player: &Obj, director: &Obj) -> Option<AnyDictionary> {
    if CLIENT.own(host) & 64 != 0 {
        return host.call("scare_view_state", &[]).try_to().ok();
    }
    let view = seen(host, player)?;
    let clear = director
        .get("_native")
        .try_to::<Gd<GSSimWitchScares>>()
        .ok()
        .map(|native| {
            Callable::from_object_method(&native, "open_ahead").bindv(&varray![&host.get("camera")])
        });
    let told = vdict! {
        "meter" => view.meter,
        "level" => view.level.unwrap_or(0),
        "who" => view.who,
        "eye" => view.eye,
        "feet" => view.feet,
        "forward" => view.forward,
        "caught" => view.caught,
        "clear" => &clear.map_or_else(Variant::nil, |clear| clear.to_variant()),
    };
    Some(told.upcast_any_dictionary())
}
fn present(host: &mut Obj, player: &Obj, level: &Obj, delta: f64) {
    let own = CLIENT.own(host);
    if own & 4 != 0 {
        host.call("_present", &[delta.to_variant()]);
        return;
    }
    let Ok(mut camera) = host.get("camera").try_to::<Gd<Node3D>>() else {
        return;
    };
    let caught = num(player, "caught_left") > 0.;
    let was = host.get("_was_caught").booleanize();
    let number = int(player, "level");
    if caught != was || number != int(host, "_rest_level") {
        host.call("rest_sanity", &[]);
        host.set("_rest_level", &number.to_variant());
    }
    let audio = obj(host, "audio");
    let effects = obj(host, "effects");
    if caught && !was {
        if let Some(mut fx) = effects.clone() {
            fx.call("flash", &[StringName::from("caught").to_variant()]);
            fx.call(
                "shake_at",
                &[
                    StringName::from("caught_jolt").to_variant(),
                    camera.get_global_position().to_variant(),
                ],
            );
        }
        if let Some(mut audio) = audio.clone() {
            audio.call("scream", &[]);
        }
        let seconds = host.get("SCARE_SECONDS");
        host.set("_scare_left", &seconds);
        if let Some(mut scare) = obj(host, "_scare") {
            scare.call("lunge", &[]);
        }
    }
    host.set("_was_caught", &caught.to_variant());
    let house = host.get("_house").try_to::<Gd<GSSimWitchDraw>>().ok();
    if own & 32 != 0 {
        host.call("_scare_at", &[delta.to_variant()]);
    } else {
        if obj(host, "_scare").is_none() {
            host.call("_make_scare", &[]);
        }
        if let Some(house) = house.as_ref() {
            house.bind().scare(host.clone(), camera.clone(), delta);
        }
    }
    scare_view(host, player, delta);
    if own & 16 != 0 {
        host.call("_dread", &[delta.to_variant(), caught.to_variant()]);
    } else if let Some(house) = house {
        let flashes = obj(host, "settings")
            .and_then(|settings| obj(&settings, "settings"))
            .is_none_or(|settings| {
                crate::settings::read(
                    &settings,
                    &StringName::from("allow_flashes"),
                    true.to_variant(),
                    "get_bool",
                )
                .booleanize()
            });
        house.bind().dread(
            host.clone(),
            player.clone(),
            Some(level.clone()),
            caught,
            flashes,
            delta,
        );
    }
    if let Some(mut audio) = audio {
        audio.set(
            "meter",
            &(if caught { 0. } else { num(player, "meter") }).to_variant(),
        );
    }
    if let Some(mut fx) = effects {
        let at = camera.get_global_position();
        let basis = camera.get_global_basis();
        fx.set("viewer_position", &at.to_variant());
        fx.set("viewer_forward", &(-basis.col_c()).to_variant());
        crate::gs_fx::manager_frame(&fx, delta);
        camera.set_global_position(at + basis * crate::gs_fx::shake_offset(&fx));
        if let Ok(mut rect) = host.get("_flash_rect").try_to::<Gd<ColorRect>>() {
            rect.set_color(fx.get("flash_colour").to());
        }
    }
}
fn draw(host: &mut Obj, delta: f64) {
    let covered = world::covered(host);
    if let Some(touch) = obj(host, "touch")
        && let Some(mut controls) = obj(&touch, "controls")
    {
        let blocked = covered
            || obj(host, "platform").is_some_and(|mut platform| {
                crate::game_frame::GSSimGameFrame::blocks(&mut platform)
            });
        controls.set("paused", &blocked.to_variant());
    }
    let net = obj(host, "net").filter(crate::net_frame::running);
    if let Some(mut net) = net.clone() {
        crate::net_frame::interpolate_frame(&mut net);
    }
    let (Some(game), Some(player)) = (obj(host, "game"), obj(host, "player")) else {
        return;
    };
    if let Some(mut controller) = obj(&player, "controller") {
        controller.set(
            "render_clock",
            &net.and_then(|net| obj(&net, "clock")).to_variant(),
        );
    }
    let own = CLIENT.own(host);
    if own & 1 != 0 {
        host.call("_place_camera", &[]);
    } else if let (Some(frame), Ok(node)) = (frame(host), host.clone().try_cast::<Node>()) {
        frame.bind().look_at_me_camera(node, 1);
    }
    if let Some(mut lamp) = obj(host, "fl") {
        crate::flashlight::nodes::apply(&mut lamp, player.get("flashlight").booleanize(), false);
    }
    let crowd = obj(host, "crowd");
    if let (Some(mut crowd), Ok(camera)) =
        (crowd.clone(), host.get("camera").try_to::<Gd<Node3D>>())
    {
        crowd.set("_viewer", &camera.get_global_position().to_variant());
    }
    if let Ok(look) = game.get("_look").try_to::<Gd<GSSimLookAtMeLook>>() {
        look.bind()
            .show_only(game.get("levels").to(), int(&player, "level"));
    }
    if own & 2 != 0 {
        host.call("_draw_house", &[delta.to_variant()]);
    } else if let Ok(ticker) = game.get("_ticker").try_to::<Gd<GSSimLookAtMeTick>>() {
        ticker.bind().frame(host.clone(), delta);
    }
    let people = host.get("_people").try_to::<Gd<GSSimWitchPeople>>().ok();
    if let Some(people) = people.as_ref() {
        let drawn = people.bind().people(
            game.get("players").to(),
            player.clone(),
            crowd,
            host.get("third_person").booleanize(),
        );
        if let Some(mut figures) = obj(host, "Figures") {
            figures.call("animate_all", &[drawn.at(1), drawn.at(2), drawn.at(3)]);
        }
    }
    let Some(level) = world::level(&game, &player) else {
        if let Ok(mut label) = host.get("_step").try_to::<Gd<Label>>() {
            label.set_text("Joining…");
        }
        return;
    };
    hud(host, &game, &player, &level);
    let meter = num(&player, "meter");
    if let Ok(mut bar) = host.get("_meter_bar").try_to::<Gd<ProgressBar>>() {
        bar.set_value(meter);
        bar.set_visible(meter > 0.01);
    }
    if !covered {
        if own & 8 != 0 {
            host.call("_hear_player", &[level.to_variant()]);
        } else if let Some(people) = people {
            people
                .bind()
                .hear(host.clone(), player.clone(), level.clone());
        }
        present(host, &player, &level, delta);
    }
    if let Some(mut shader) = obj(host, "_vignette")
        .and_then(|rect| rect.get("material").try_to::<Gd<ShaderMaterial>>().ok())
    {
        shader.set_shader_parameter(
            "amount",
            &(if num(&player, "caught_left") <= 0. {
                meter * 0.85
            } else {
                1.
            })
            .to_variant(),
        );
    }
    let left = num(host, "_message_left");
    if left > 0. {
        host.set("_message_left", &(left - delta).to_variant());
        if left <= delta
            && let Ok(mut label) = host.get("_message").try_to::<Gd<Label>>()
        {
            label.set_text("");
        }
    }
}
#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimLmClient {
    base: Base<Node3D>,
}
#[godot_api]
impl INode3D for GSSimLmClient {
    fn input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if crate::game_input::takes(&host, "touch", &event) {
            return;
        }
        let motion = event.is_class("InputEventMouseMotion");
        if !(motion || crate::game_input::finger(&event) || event.is_class("InputEventMouseButton"))
            || world::covered(&host)
        {
            return;
        }
        if motion {
            static INPUT: Stock = Stock::new("lm_client_frame.gd", &["mouse_drives_view"]);
            let capture = host.get("mouse_capture_override");
            let drives = if INPUT.own(&host) != 0 {
                host.call("mouse_drives_view", &[]).booleanize()
            } else if !capture.is_nil() {
                capture.booleanize()
            } else {
                godot::classes::Input::singleton().get_mouse_mode()
                    == godot::classes::input::MouseMode::CAPTURED
            };
            if !drives {
                return;
            }
        }
        if let Some(sampler) = crate::game_input::sampler(&host) {
            crate::game_input::sample(&host, sampler, event);
        }
    }

    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        use godot::classes::{Input, InputEventKey, input::MouseMode};
        use godot::global::Key;
        let Ok(key) = event.try_cast::<InputEventKey>() else {
            return;
        };
        if !key.is_pressed() || key.is_echo() {
            return;
        }
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if obj(&host, "_command").is_some_and(|entry| entry.get("visible").booleanize())
            || obj(&host, "chat")
                .and_then(|chat| obj(&chat, "window"))
                .is_some_and(|window| window.get("_open").booleanize())
            || world::covered(&host)
        {
            return;
        }
        if key.is_action_pressed("lm_use") {
            host.call("_act", &["use".to_variant()]);
        } else if key.is_action("lm_flashlight") {
            host.call("_act", &["flashlight".to_variant()]);
        } else if key.is_action("lm_view") {
            host.call("_toggle_view", &[]);
        } else if key.is_action("lm_command") || key.get_keycode() == Key::ENTER {
            host.call("_open_command", &[]);
        } else if key.get_keycode() == Key::ESCAPE {
            Input::singleton().set_mouse_mode(MouseMode::VISIBLE);
            crate::game_input::settings(&host);
        }
    }

    fn physics_process(&mut self, delta: f64) {
        let host = self.to_gd().upcast::<Object>();
        if let Some(frame) = frame(&host) {
            frame.bind().input_look_at_me(host, delta);
        }
    }
    fn process(&mut self, delta: f64) {
        draw(&mut self.to_gd().upcast(), delta);
    }
}
#[godot_api]
impl GSSimLmClient {
    #[func(gd_self)]
    fn _covered(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "_covered");
        world::covered(&this.upcast())
    }
}
