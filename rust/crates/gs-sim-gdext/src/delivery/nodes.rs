//! Delivery's local world, client, camera controls, sound and HUD callbacks.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{frame, game, input, sound::GSSimDeliverySound, tick::GSSimDeliveryTick};
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::{
    Control, IControl, Input, InputEvent, InputEventKey, InputEventMouseButton,
    InputEventMouseMotion, InputEventScreenDrag, InputEventScreenTouch, Os, input::MouseMode,
};
use godot::global::{Key, MouseButton, wrapf};
use godot::prelude::*;

type Obj = Gd<Object>;
static CLIENT: Stock = Stock::new(
    "dd_client.gd",
    &[
        "_walking",
        "_on_road",
        "_can_orbit",
        "_can_orbit_touch",
        "_capture_on_click",
        "_touch_look",
        "use_prompt",
        "use_action",
        "_touch_pressed",
        "toggle_foot_view",
        "cycle_camera",
        "camera_allowed",
    ],
);
static WORLD: Stock = Stock::new("dd_game.gd", &[]);
static TOUCH: Stock = Stock::new("dd_touch.gd", &["contains_point"]);
static CHAT: Stock = Stock::new("gs_game_chat_client.gd", &["is_typing"]);

fn flag(o: &Obj, name: &str) -> bool {
    o.get(name).booleanize()
}

pub(super) fn typing(client: &Obj) -> bool {
    obj(client, "chat").is_some_and(|mut chat| {
        if CHAT.extends(&chat) && CHAT.own(&chat) == 0 {
            obj(&chat, "window").is_some_and(|w| flag(&w, "_open"))
        } else {
            chat.call("is_typing", &[]).booleanize()
        }
    })
}

pub(super) fn walking(client: &mut Obj, me: &Option<Obj>) -> bool {
    if CLIENT.own(client) & 1 != 0 {
        return client.call("_walking", &[]).booleanize();
    }
    if obj(client, "walker").is_none() || !me.as_ref().is_some_and(|p| flag(p, "on_foot")) {
        return false;
    }
    !on_road(client, me)
}

pub(super) fn on_road(client: &mut Obj, me: &Option<Obj>) -> bool {
    if CLIENT.own(client) & 2 != 0 {
        client.call("_on_road", &[]).booleanize()
    } else if flag(client, "_offline") {
        me.as_ref()
            .is_some_and(|p| obj(p, "truck").is_some() && obj(p, "trip").is_some())
    } else {
        obj(client, "bridge").is_some_and(|b| {
            game::dict(&b, "trip_view")
                .get("on_road")
                .is_some_and(|v| v.booleanize())
        })
    }
}

fn orbit(client: &mut Obj, me: &Option<Obj>, walk: bool, touch: bool) -> bool {
    let hooks = CLIENT.own(client);
    if hooks & (if touch { 8 } else { 4 }) != 0 {
        return client
            .call(
                if touch {
                    "_can_orbit_touch"
                } else {
                    "_can_orbit"
                },
                &[],
            )
            .booleanize();
    }
    !walk
        && me.as_ref().is_some_and(|p| obj(p, "truck").is_some())
        && game::int(client, "camera_mode") != 1
        && (touch || frame::pointer_mode(client, me, walk) != MouseMode::VISIBLE)
}

fn motion(client: &mut Obj, me: &Option<Obj>, relative: Vector2, touch: bool) {
    let walk = walking(client, me);
    if walk && (touch || Input::singleton().get_mouse_mode() == MouseMode::CAPTURED) {
        let mouse = client.get("_mouse").to::<Vector2>() + relative;
        client.set("_mouse", &mouse.to_variant());
    } else if (touch || flag(client, "_orbit_held")) && orbit(client, me, walk, touch) {
        let before = client.get("_orbit").to::<Vector2>();
        let yaw = wrapf(
            before.x as f64 - relative.x as f64 * 0.0025,
            -std::f64::consts::PI,
            std::f64::consts::PI,
        );
        let pitch = (before.y as f64 + relative.y as f64 * 0.0025).clamp(-0.25, 1.0);
        client.set(
            "_orbit",
            &Vector2::new(yaw as f32, pitch as f32).to_variant(),
        );
    }
}

fn press(client: &mut Obj, me: &Option<Obj>, button: Gd<InputEventMouseButton>) {
    let walk = walking(client, me);
    let mut input = Input::singleton();
    if CLIENT.own(client) & 16 != 0 {
        if client
            .call("_capture_on_click", &[button.to_variant()])
            .booleanize()
        {
            return;
        }
    } else if button.is_pressed()
        && Os::singleton().has_feature("web")
        && input.get_mouse_mode() != MouseMode::CAPTURED
        && frame::pointer_mode(client, me, walk) == MouseMode::CAPTURED
    {
        input.set_mouse_mode(MouseMode::CAPTURED);
        return;
    }
    let held = button.is_pressed() && orbit(client, me, walk, false);
    client.set("_orbit_held", &held.to_variant());
}

fn touch(client: &mut Obj, me: &Option<Obj>, mut controls: Obj, event: &Gd<InputEvent>) -> bool {
    if event.is_class("InputEventMouse") && event.get_device() == -1 {
        return true;
    }
    if CLIENT.own(client) & 32 != 0 {
        return client
            .call("_touch_look", &[event.to_variant()])
            .booleanize();
    }
    let finger = game::int(&controls, "look_finger");
    if let Ok(press) = event.clone().try_cast::<InputEventScreenTouch>() {
        let index = i64::from(press.get_index());
        if press.is_pressed() && finger < 0 {
            let point = press.get_position();
            let occupied = if TOUCH.own(&controls) != 0 {
                controls
                    .call("contains_point", &[point.to_variant()])
                    .booleanize()
            } else {
                ["right", "left"].iter().any(|side| {
                    obj(&controls, side).is_some_and(|buttons| {
                        crate::hud_piece::touch::contains(
                            &Callable::from_object_method(&buttons, "contains_point"),
                            point,
                        )
                    })
                })
            };
            if !occupied {
                controls.set("look_finger", &index.to_variant());
            }
        } else if !press.is_pressed() && index == finger {
            controls.set("look_finger", &(-1i64).to_variant());
        }
        return true;
    }
    if let Ok(drag) = event.clone().try_cast::<InputEventScreenDrag>() {
        if i64::from(drag.get_index()) == finger {
            motion(client, me, drag.get_relative(), true);
        }
        return true;
    }
    false
}

fn camera(client: &mut Obj, foot: bool) {
    let hooks = CLIENT.own(client);
    if hooks & (if foot { 512 } else { 1024 }) != 0 {
        client.call(
            if foot {
                "toggle_foot_view"
            } else {
                "cycle_camera"
            },
            &[],
        );
        return;
    }
    let force = game::int(client, "force_view");
    let mut refused = force != 0;
    if foot {
        if !refused {
            let first = !flag(client, "foot_first_person");
            client.set("foot_first_person", &first.to_variant());
        }
    } else {
        let current = game::int(client, "camera_mode");
        let mut next = current;
        for _ in 0..3 {
            next = (next + 1) % 3;
            let allowed = if hooks & 2048 != 0 {
                client.call("camera_allowed", vslice![next]).booleanize()
            } else {
                match force {
                    1 => next == 1,
                    2 => next != 1,
                    _ => true,
                }
            };
            if allowed {
                break;
            }
        }
        refused = next == current;
        client.set("camera_mode", &next.to_variant());
    }
    if refused && let Some(mut hud) = obj(client, "hud") {
        hud.call("say", vslice!["This server allows only this camera"]);
    }
}

fn action(client: &mut Obj, me: &Option<Obj>, id: &str) {
    match id {
        "use" => {
            let can = if CLIENT.own(client) & 192 != 0 {
                client.call("use_prompt", &[]).to_string().starts_with('E')
                    || !client.call("use_action", &[]).stringify().is_empty()
            } else {
                let choice = super::choice::client(client);
                choice.at("text").to_string().starts_with('E')
                    || !choice.at("action").stringify().is_empty()
            };
            if can {
                super::controls::act(client, "use", VarDictionary::new());
            }
        }
        "camera" => {
            let foot = walking(client, me);
            camera(client, foot);
        }
        "menu" => crate::game_input::settings(client),
        "flashlight" => {
            super::controls::flash(client, me);
        }
        _ => {
            super::controls::act(client, id, VarDictionary::new());
        }
    }
}

fn event(mut client: Obj, event: Gd<InputEvent>) {
    if input::covered(&mut client) {
        return;
    }
    let me = input::driver(&mut client);
    if let Some(controls) = obj(&client, "touch")
        && touch(&mut client, &me, controls, &event)
    {
        return;
    }
    if let Ok(button) = event.clone().try_cast::<InputEventMouseButton>()
        && button.get_button_index() == MouseButton::LEFT
    {
        press(&mut client, &me, button);
        return;
    }
    if event.is_action_pressed("gs_fps_jump") {
        if walking(&mut client, &me)
            && !obj(&client, "garage").is_some_and(|g| flag(&g, "visible"))
            && !typing(&client)
        {
            client.set("_wheel_jump", &true.to_variant());
        }
        return;
    }
    if let Ok(mouse) = event.clone().try_cast::<InputEventMouseMotion>() {
        motion(&mut client, &me, mouse.get_relative(), false);
        return;
    }
    let Ok(key) = event.try_cast::<InputEventKey>() else {
        return;
    };
    if !key.is_pressed() || key.is_echo() || typing(&client) {
        return;
    }
    for (binding, id) in [
        ("dd_use", "use"),
        ("dd_flashlight", "flashlight"),
        ("dd_solo", "solo"),
        ("dd_respawn", "respawn"),
        ("dd_restart", "restart"),
        ("dd_skip", "skip"),
        ("dd_camera", "camera"),
        ("dd_menu", "menu"),
        ("dd_garage", "garage"),
    ] {
        if key.is_action(binding) {
            action(&mut client, &me, id);
            return;
        }
    }
    if key.get_physical_keycode() == Key::ESCAPE {
        action(&mut client, &me, "garage");
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimDeliveryNode {
    base: Base<Node3D>,
}

#[godot_api]
impl GSSimDeliveryNode {}

#[godot_api]
impl INode3D for GSSimDeliveryNode {
    fn physics_process(&mut self, delta: f64) {
        let host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if WORLD.extends(&host) {
            GSSimDeliveryTick::physics(host, delta);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimDeliveryClientNode {
    base: Base<Node3D>,
}
#[godot_api]
impl INode3D for GSSimDeliveryClientNode {
    fn physics_process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        input::physics(&mut host, delta);
    }
    fn process(&mut self, delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        if CLIENT.extends(&host) {
            let _free = self.base_mut();
            frame::present(&mut host, delta);
        }
    }
    fn unhandled_input(&mut self, ev: Gd<InputEvent>) {
        let host = self.to_gd().upcast::<Object>();
        if CLIENT.extends(&host) {
            let _free = self.base_mut();
            event(host, ev);
        }
    }
}

#[godot_api]
impl GSSimDeliveryClientNode {
    /// True while the load gate covers the screen: no input, no sampling, no round clock. False without a gate. The
    /// game's `hold_clock`, asked every tick.
    #[func(gd_self)]
    fn _covered(this: Gd<Self>) -> bool {
        crate::game_input::covered(&this.upcast())
    }
    #[func(gd_self)]
    fn toggle_foot_view(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "toggle_foot_view");
        let mut client = this.upcast::<Object>();
        camera(&mut client, true);
    }
    #[func(gd_self)]
    fn cycle_camera(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "cycle_camera");
        let mut client = this.upcast::<Object>();
        camera(&mut client, false);
    }
    #[func(gd_self)]
    fn _touch_pressed(this: Gd<Self>, id: StringName) {
        let mut client = this.upcast::<Object>();
        if input::covered(&mut client)
            || obj(&client, "garage").is_some_and(|g| flag(&g, "visible"))
            || typing(&client)
        {
            return;
        }
        let me = input::driver(&mut client);
        match id.to_string().as_str() {
            "use" => action(&mut client, &me, "use"),
            "respawn" => action(&mut client, &me, "respawn"),
            "lot" => action(&mut client, &me, "garage"),
            "camera" => action(&mut client, &me, "camera"),
            _ => (),
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimDeliveryAudioNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimDeliveryAudioNode {
    fn process(&mut self, delta: f64) {
        let audio = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if let Ok(mix) = audio.get("_mix").try_to::<Gd<GSSimDeliverySound>>() {
            GSSimDeliverySound::frame(mix, audio, 0.35, delta);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimDeliveryHudNode {
    base: Base<Control>,
}

#[godot_api]
impl IControl for GSSimDeliveryHudNode {
    fn process(&mut self, delta: f64) {
        static GARAGE: Stock = Stock::new("dd_garage.gd", &[]);
        let widget = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if GARAGE.extends(&widget) {
            GSSimDeliveryTick::garage_frame(widget, delta);
        } else {
            GSSimDeliveryTick::hud_frame(widget.upcast(), delta);
        }
    }
}
