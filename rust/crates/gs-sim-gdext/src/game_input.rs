//! Input shared by the minigame clients. Device events reach the local sampler
//! once, after the cover, touch overlay and spectator controls have had them.
pub(crate) mod hunt;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{
    Input, InputEvent, InputEventJoypadButton, InputEventKey, InputEventMouseButton,
    InputEventMouseMotion, InputMap, Node, input::MouseMode,
};
use godot::global::{JoyButton, Key, MouseButton};
use godot::prelude::*;

type Obj = Gd<Object>;
type Event = Gd<InputEvent>;
static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
static TOUCH: Stock = Stock::new("gs_mobile_controls.gd", &["takes"]);
static BUS: Stock = Stock::new(
    "bfh_client_view.gd",
    &[
        "_covered",
        "_pointer_ours",
        "_active_sampler",
        "_set_swing",
        "_roam_mouse",
        "_ask_to_watch",
        "toggle_roam",
        "toggle_view",
    ],
);
static LIGHT: Stock = Stock::new("bfh_client_flashlight.gd", &["_can_switch_light"]);
static WO: Stock = Stock::new(
    "wo_client.gd",
    &[
        "_game_key",
        "_wheel_pressed",
        "_pointer_ours",
        "_covered",
        "is_spectating",
        "is_roaming",
    ],
);
static SC: Stock = Stock::new(
    "sc_client_spectate.gd",
    &[
        "_handle_key",
        "_wheel_pressed",
        "_pointer_ours",
        "_covered",
        "is_spectating",
        "is_roaming",
        "_handle_pointer",
        "_on_screen_touch",
    ],
);

fn flag(host: &Obj, field: &str) -> bool {
    host.get(field).booleanize()
}
fn action(event: &Event, name: &str) -> bool {
    InputMap::singleton().has_action(name) && event.is_action_pressed(name)
}

pub(crate) fn covered(host: &Obj) -> bool {
    obj(host, "gate").is_some_and(|mut gate| {
        if GATE.extends(&gate) && GATE.own(&gate) == 0 {
            gate.get("_state").to::<i64>() != 2
        } else {
            !gate.call("is_open", &[]).booleanize()
        }
    })
}

pub(crate) fn takes(host: &Obj, key: &str, event: &Event) -> bool {
    let Some(mut touch) = obj(host, key) else {
        return false;
    };
    let Some(controls) = obj(&touch, "controls") else {
        return false;
    };
    static WO_TOUCH: Stock = Stock::new("wo_touch.gd", &["takes"]);
    static SC_TOUCH: Stock = Stock::new("sc_touch.gd", &["takes"]);
    static BUS_TOUCH: Stock = Stock::new("bfh_touch.gd", &["takes"]);
    static LM_TOUCH: Stock = Stock::new("lm_touch.gd", &["takes"]);
    static HS_TOUCH: Stock = Stock::new("hs_touch.gd", &["takes"]);
    static PH_TOUCH: Stock = Stock::new("ph_touch.gd", &["takes"]);
    static MM_TOUCH: Stock = Stock::new("mm_touch.gd", &["takes"]);
    if TOUCH.own(&controls) != 0
        || [
            &WO_TOUCH, &SC_TOUCH, &BUS_TOUCH, &LM_TOUCH, &HS_TOUCH, &PH_TOUCH, &MM_TOUCH,
        ]
        .iter()
        .any(|s| s.extends(&touch) && s.own(&touch) != 0)
    {
        return touch.call("takes", &[event.to_variant()]).booleanize();
    }
    flag(&controls, "touch")
        && (finger(event) || event.is_class("InputEventMouse") && event.get_device() == -1)
}

pub(crate) fn finger(event: &Event) -> bool {
    event.is_class("InputEventScreenTouch") || event.is_class("InputEventScreenDrag")
}

pub(crate) fn settings(host: &Obj) {
    if let Some(mut settings) = obj(host, "settings") {
        settings.call("open", &[]);
    }
}

pub(crate) fn sampler(host: &Obj) -> Option<Obj> {
    if flag(host, "_offline")
        && let Some(player) = obj(host, "player")
        && let Some(sampler) = obj(&player, "sampler")
    {
        return Some(sampler);
    }
    obj(host, "_sampler")
}

pub(crate) fn sample(host: &Obj, sampler: Obj, event: Event) {
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    {
        use crate::player_controller::sampler as input;
        if finger(&event)
            && input::touch(&sampler)
            && let Ok(node) = host.clone().try_cast::<Node>()
            && let Some(view) = node.get_viewport()
        {
            input::screen_width(&sampler, (view.get_visible_rect().size.x as f64).max(1.0));
        }
        input::mouse_motion(sampler, event);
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
        sampler.clone().call("handle_event", &[event.to_variant()]);
    }
}

fn mode(host: &Obj) -> i64 {
    let Some((player, spectate)) =
        obj(host, "player").zip(obj(host, "game").and_then(|g| obj(&g, "spectate")))
    else {
        return 0;
    };
    crate::spectate_camera::host::watching(&spectate, &player.get("player_id").stringify()).0
}

pub(crate) fn wheel(host: &mut Obj, step: i64, copter: bool) -> bool {
    let Some(arsenal) = obj(host, "weapons").and_then(|w| obj(&w, "arsenal")) else {
        return !copter;
    };
    let slots = crate::held_slot::slots(&arsenal);
    if slots.len() < 2 {
        return true;
    }
    let pending = host.get("_slot").to::<i64>();
    let current = if copter && pending > 0 {
        pending
    } else {
        crate::held_slot::current_slot(&arsenal)
            .try_to_relaxed::<i64>()
            .unwrap_or_default()
    };
    let index = slots.iter().position(|i| *i == current).map_or(0, |i| {
        (i as i64 + step).rem_euclid(slots.len() as i64) as usize
    });
    host.set("_slot", &slots[index].to_variant());
    true
}

pub(crate) fn step(event: &Event) -> i64 {
    if action(event, "gs_menu_weapon_next") {
        return 1;
    }
    if action(event, "gs_menu_weapon_previous") {
        return -1;
    }
    if let Ok(button) = event.clone().try_cast::<InputEventJoypadButton>()
        && button.is_pressed()
    {
        return match button.get_button_index() {
            JoyButton::RIGHT_SHOULDER => 1,
            JoyButton::LEFT_SHOULDER => -1,
            _ => 0,
        };
    }
    0
}

fn weapon_key(host: &mut Obj, event: &Event, copter: bool, watch: bool) -> bool {
    let (roam, view, flash, slots) = if copter {
        (
            "sc_roam",
            "sc_view",
            "sc_flashlight",
            [
                "sc_slot_1",
                "sc_slot_2",
                "sc_slot_3",
                "sc_slot_4",
                "sc_slot_5",
            ],
        )
    } else {
        (
            "wo_roam",
            "wo_view",
            "wo_flashlight",
            [
                "wo_slot_1",
                "wo_slot_2",
                "wo_slot_3",
                "wo_slot_4",
                "wo_slot_5",
            ],
        )
    };
    if action(event, roam) && watch {
        host.call("toggle_roam", &[]);
        return true;
    }
    if action(event, view) {
        if watch {
            host.call("spectate_step", &[0i64.to_variant()]);
        } else {
            host.call("toggle_view", &[]);
        }
        return true;
    }
    if action(event, flash) || !copter && action(event, "wo_drop_weapon") {
        let active = !watch
            && obj(host, "player").is_some_and(|p| {
                obj(&p, "health").is_none_or(|h| flag(&h, "alive"))
                    && (copter || !flag(&p, "watching"))
            });
        if active {
            if !copter && action(event, "wo_drop_weapon") {
                host.call("ask_drop_weapon", &[]);
            } else if let Some(mut flash) = obj(host, "flash") {
                crate::flashlight::nodes::toggle(&mut flash);
            }
        }
        return active || !copter;
    }
    for (i, slot) in slots.iter().enumerate() {
        if action(event, slot) {
            host.set("_slot", &(i as i64 + 1).to_variant());
            return true;
        }
    }
    for (name, field) in [
        (if copter { "sc_reload" } else { "wo_reload" }, "_reloading"),
        (
            if copter { "sc_aim" } else { "wo_grab" },
            if copter { "_aiming" } else { "_grab" },
        ),
    ] {
        if event.is_action(name) {
            host.set(field, &event.is_pressed().to_variant());
            return true;
        }
    }
    if copter && action(event, "sc_board") {
        if let Some(mut bridge) = obj(host, "bridge") {
            bridge.call("ask_board", &[]);
        } else if let Some((mut game, player)) = obj(host, "game").zip(obj(host, "player")) {
            game.call("try_board", &[player.get("player_id")]);
        }
        return true;
    }
    false
}

pub(crate) fn armed(mut host: Obj, event: Event, copter: bool) {
    let hooks = if copter { SC.own(&host) } else { WO.own(&host) };
    if copter && event.is_action_pressed("ui_cancel") {
        settings(&host);
        return;
    }
    let blocked = if hooks & 8 != 0 {
        host.call("_covered", &[]).booleanize()
    } else {
        covered(&host)
    };
    if blocked || takes(&host, "_touch", &event) {
        return;
    }
    if !copter && event.is_action_pressed("ui_cancel") {
        settings(&host);
        return;
    }
    let mode = mode(&host);
    let watch = if hooks & 16 != 0 {
        host.call("is_spectating", &[]).booleanize()
    } else {
        mode != 0
    };
    let roaming = if hooks & 32 != 0 {
        host.call("is_roaming", &[]).booleanize()
    } else {
        mode == 6
    };
    let pointer = if hooks & 4 != 0 {
        host.call("_pointer_ours", &[]).booleanize()
    } else {
        Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
    };
    if copter && finger(&event) {
        if hooks & 128 != 0 {
            host.call("_on_screen_touch", &[event.to_variant()]);
        } else if !roaming && let Some(sampler) = sampler(&host) {
            sample(&host, sampler, event);
        }
        return;
    }
    if !copter || event.is_class("InputEventMouseButton") {
        if hooks & 2 != 0 {
            if host
                .call("_wheel_pressed", &[event.to_variant()])
                .booleanize()
            {
                return;
            }
        } else if pointer && !watch {
            let step = step(&event);
            if step != 0 && wheel(&mut host, step, copter) {
                return;
            }
        }
    }
    if event.is_class("InputEventKey") {
        let done = if hooks & 1 != 0 {
            host.call(
                if copter { "_handle_key" } else { "_game_key" },
                &[event.to_variant()],
            )
            .booleanize()
        } else {
            weapon_key(&mut host, &event, copter, watch)
        };
        if done {
            return;
        }
    }
    if copter && hooks & 64 != 0 {
        if host
            .call("_handle_pointer", &[event.to_variant()])
            .booleanize()
        {
            return;
        }
    } else if let Ok(button) = event.clone().try_cast::<InputEventMouseButton>() {
        let index = button.get_button_index();
        if watch {
            host.set("_firing", &false.to_variant());
            host.set("_alt", &false.to_variant());
            if button.is_pressed() && matches!(index, MouseButton::LEFT | MouseButton::RIGHT) {
                let direction = if index == MouseButton::LEFT { 1i64 } else { -1 };
                host.call("spectate_step", &[direction.to_variant()]);
            }
            return;
        }
        if index == MouseButton::LEFT {
            host.set("_firing", &button.is_pressed().to_variant());
        } else if copter && button.is_action("sc_aim") {
            host.set("_aiming", &button.is_pressed().to_variant());
        } else if index == MouseButton::RIGHT {
            host.set("_alt", &button.is_pressed().to_variant());
        }
        if copter {
            return;
        }
    }
    if obj(&host, "player").is_none() {
        return;
    }
    if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
        if !pointer {
            return;
        }
        if roaming {
            let look = host.get("_roam_look").to::<Vector2>() + motion.get_relative();
            host.set("_roam_look", &look.to_variant());
            return;
        }
    } else if copter {
        return;
    }
    if let Some(sampler) = sampler(&host) {
        sample(&host, sampler, event);
    }
}

pub(crate) fn ask(event: &Event) -> Option<i64> {
    if event.is_pressed() && event.get_device() != -1 && event.is_class("InputEventScreenTouch") {
        return Some(0);
    }
    if let Ok(button) = event.clone().try_cast::<InputEventMouseButton>()
        && button.is_pressed()
    {
        return match button.get_button_index() {
            MouseButton::LEFT if event.get_device() != -1 => Some(0),
            MouseButton::RIGHT => Some(1),
            MouseButton::MIDDLE => Some(2),
            _ => None,
        };
    }
    if let Ok(key) = event.clone().try_cast::<InputEventKey>()
        && key.is_pressed()
        && !key.is_echo()
    {
        let jump = if InputMap::singleton().has_action("gs_fps_jump") {
            key.is_action("gs_fps_jump")
        } else {
            key.get_physical_keycode() == Key::SPACE
        };
        if jump {
            return Some(2);
        }
    }
    None
}

pub(crate) fn bus(mut host: Obj, event: Event) {
    let hooks = BUS.own(&host);
    let blocked = if hooks & 1 != 0 {
        host.call("_covered", &[]).booleanize()
    } else {
        covered(&host)
    };
    let player = obj(&host, "player");
    let mode = mode(&host);
    if !blocked
        && action(&event, "bfh_flashlight")
        && let Some(p) = player.as_ref()
    {
        let allowed = if LIGHT.own(&host) != 0 {
            host.call("_can_switch_light", &[]).booleanize()
        } else {
            mode == 0 && obj(p, "health").is_some_and(|h| flag(&h, "alive"))
        };
        if allowed {
            if let Some(mut flash) = obj(&host, "flash") {
                crate::flashlight::nodes::toggle(&mut flash);
            }
            if let Ok(node) = host.try_cast::<Node>()
                && let Some(mut view) = node.get_viewport()
            {
                view.set_input_as_handled();
            }
            return;
        }
    }
    if event.is_action_pressed("ui_cancel") {
        settings(&host);
        return;
    }
    if blocked {
        return;
    }
    if finger(&event) {
        if !takes(&host, "_touch", &event) {
            let sampler = if hooks & 4 != 0 {
                host.call("_active_sampler", &[]).try_to().ok()
            } else {
                sampler(&host)
            };
            if let Some(sampler) = sampler {
                sample(&host, sampler, event);
            }
        }
        return;
    }
    let pointer = if hooks & 2 != 0 {
        host.call("_pointer_ours", &[]).booleanize()
    } else {
        Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
    };
    if mode != 0 {
        if action(&event, "bfh_roam") {
            host.call("toggle_roam", &[]);
        } else if mode == 6 {
            if pointer && let Ok(motion) = event.try_cast::<InputEventMouseMotion>() {
                if hooks & 16 != 0 {
                    host.call("_roam_mouse", &[motion.to_variant()]);
                    return;
                }
                let tune = obj(&host, "_sampler")
                    .or_else(|| sampler(&host))
                    .and_then(|s| obj(&s, "tunables"));
                let degrees = tune.as_ref().map_or(0.12, |t| num(t, "mouse_sensitivity"));
                let invert = if tune.is_some_and(|t| flag(&t, "invert_look_y")) {
                    -1.0
                } else {
                    1.0
                };
                let relative = motion.get_relative();
                let look = host.get("_roam_look").to::<Vector2>()
                    + Vector2::new(-relative.x, -relative.y * invert) * degrees.to_radians() as f32;
                host.set("_roam_look", &look.to_variant());
            }
        } else if let Some(index) = ask(&event) {
            host.call("_ask_to_watch", &[index.to_variant()]);
        }
        return;
    }
    if event.is_class("InputEventKey") && action(&event, "bfh_view") {
        host.call("toggle_view", &[]);
        return;
    }
    if takes(&host, "_touch", &event) {
        return;
    }
    if let Ok(button) = event.clone().try_cast::<InputEventMouseButton>()
        && button.get_button_index() == MouseButton::LEFT
    {
        let pressed = button.is_pressed();
        if hooks & 8 != 0 {
            host.call("_set_swing", &[pressed.to_variant()]);
        } else {
            #[cfg(all(
                feature = "buses",
                feature = "vehicle",
                feature = "playlot",
                feature = "motor",
                feature = "volumes",
                feature = "events",
                feature = "players",
                feature = "weapon",
                feature = "present",
                feature = "killview",
                feature = "hull_view",
                feature = "rank",
                feature = "net_bits",
                feature = "net_core",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            crate::buses_port::client::press_swing(&mut host, pressed);
        }
    }
    if pointer
        && player.is_some()
        && let Some(sampler) = sampler(&host)
    {
        sample(&host, sampler, event);
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimPackInput {}

#[godot_api]
impl GSSimPackInput {
    #[func]
    fn wheel(mut host: Obj, step: i64, copter: bool) {
        crate::calls::hit("GSSimPackInput.wheel");
        if !covered(&host) && mode(&host) == 0 {
            wheel(&mut host, step, copter);
        }
    }
    #[func]
    fn key(mut host: Obj, event: Event, copter: bool) -> bool {
        crate::calls::hit("GSSimPackInput.key");
        let watching = mode(&host) != 0;
        weapon_key(&mut host, &event, copter, watching)
    }
}
