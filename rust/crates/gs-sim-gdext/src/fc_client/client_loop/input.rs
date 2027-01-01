//! Fatal Contact's input routing. Shift recovery runs before the GUI. Only events the GUI
//! leaves alone can capture the pointer, turn the camera or reach the game.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::input::MouseMode;
use godot::classes::{
    Engine, Input, InputEvent, InputEventKey, InputEventMouseButton, InputEventMouseMotion,
    InputEventScreenDrag, InputEventScreenTouch, InputMap, Time,
};
use godot::prelude::*;

use super::{Inner, Script};
use crate::fc_client::fire_keys::GSSimFcFireKeys;
use crate::fc_tick::{float, int, object, path, who};
use crate::player_controller::sampler;
use crate::stock::Stock;

static CLIENT: Stock = Stock::new(
    "fc_client.gd",
    &[
        "_press_action",
        "_skip_death_watch",
        "_menu_open",
        "_ask_prop",
        "_cycled_slot",
        "_scoped",
        "cycle_scope_zoom",
    ],
);
static TOUCH: Stock = Stock::new("fc_touch.gd", &["takes"]);

pub(crate) fn action(event: &Gd<InputEvent>, name: &str) -> bool {
    let name = StringName::from(name);
    InputMap::singleton().has_action(&name) && event.is_action(&name)
}

fn notice(client: &Script, text: &str) {
    if let Some(mut hud) = object(client, "hud") {
        hud.call("notice", &[text.to_variant()]);
    }
}

fn talking(client: &Script, held: bool) {
    if let Some(mut extras) = object(client, "extras") {
        crate::voice_port::game::talking(&mut extras, held);
    }
}

/// Respect the touch overlay, including Godot's synthetic mouse motion for a touch.
fn touch_takes(client: &Script, event: &Gd<InputEvent>) -> bool {
    let Some(mut touch) = object(client, "_touch") else {
        return false;
    };
    if TOUCH.own(&touch) != 0 || !TOUCH.extends(&touch) {
        return touch.call("takes", &[event.to_variant()]).booleanize();
    }
    object(&touch, "controls").is_some_and(|c| c.get("touch").booleanize())
        && event.get_device() == -1
}

/// Lets go of the actions a stuck Shift holds, once per frame, when [param event] says Shift is up.
fn heal_shift(
    mut release: Script,
    event: &Gd<InputEvent>,
    sampler: Option<&Script>,
    bindings: Option<&Script>,
) {
    if !sampler::says_shift_up(event) || !release.get("shift_can_stick").booleanize() {
        return;
    }
    let frame = Engine::singleton().get_process_frames() as i64;
    if int(&release.get("_shift_checked_frame")) == frame {
        return;
    }
    release.set("_shift_checked_frame", &frame.to_variant());
    let mut pad = sampler::Pad::new();
    let mut held = |value: Variant| {
        let name = StringName::from(&value.stringify());
        sampler::release_shift(&mut pad, &name)
    };
    if let Some(sampler) = sampler
        && let Ok(actions) = sampler.get("actions").try_to::<AnyDictionary>()
        && actions.values_array().iter_shared().any(&mut held)
    {
        return;
    }
    if let Some(bindings) = bindings
        && let Ok(rows) = bindings.get("rows").try_to::<AnyArray>()
    {
        for row in rows.iter_shared() {
            if let Ok(row) = row.try_to::<AnyDictionary>()
                && row.get("action").is_some_and(&mut held)
            {
                break;
            }
        }
    }
}

#[godot_api(secondary)]
impl GSSimFcFireKeys {
    /// Lets go of the actions a stuck Shift holds, once per frame: [param release] is the FcHeldRelease script.
    #[func]
    fn heal_shift(
        release: Script,
        event: Gd<InputEvent>,
        sampler: Option<Script>,
        bindings: Option<Script>,
    ) {
        heal_shift(release, &event, sampler.as_ref(), bindings.as_ref());
    }
}

impl Inner {
    pub(super) fn heal_shift(&self, client: &Script, event: &Gd<InputEvent>) {
        if !sampler::says_shift_up(event) {
            return;
        }
        let Some(release) = object(client, "FcHeldRelease") else {
            return;
        };
        let sampler = object(client, "_sampler");
        heal_shift(
            release,
            event,
            sampler.as_ref(),
            path(client, &["presentation", "bindings"]).as_ref(),
        );
    }

    pub(super) fn unhandled(&self, mut client: Script, event: Gd<InputEvent>) {
        if swallows(&client) {
            return;
        }
        let mut input = Input::singleton();
        let mouse = event.clone().try_cast::<InputEventMouseButton>().is_ok();
        let menu = self.menu_open(&client);
        if mouse && event.is_pressed() && input.get_mouse_mode() != MouseMode::CAPTURED && !menu {
            client.set("_awaiting_click", &false.to_variant());
            input.set_mouse_mode(MouseMode::CAPTURED);
            notice(&client, "");
            return;
        }
        if menu {
            return;
        }
        if event.is_action_pressed("ui_cancel") {
            if input.get_mouse_mode() == MouseMode::CAPTURED {
                input.set_mouse_mode(MouseMode::VISIBLE);
                notice(&client, "Click to play. Escape again for the menu.");
            } else if let Some(mut menu) = object(&client, "game_menu") {
                menu.call("open", &[]);
            }
            return;
        }
        let Some(mut player) = object(&client, "player") else {
            return;
        };
        if self.skip_death_watch(&mut client, &mut player, &event) {
            return;
        }
        if event.clone().try_cast::<InputEventScreenTouch>().is_ok()
            || event.clone().try_cast::<InputEventScreenDrag>().is_ok()
        {
            return;
        }
        if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
            if self.drives_view(&client) && !touch_takes(&client, &event) {
                if self.roaming(&client) {
                    let old = client
                        .get("_roam_look")
                        .try_to::<Vector2>()
                        .unwrap_or_default();
                    client.set("_roam_look", &(old + motion.get_relative()).to_variant());
                } else if let Some(sampler) = object(&client, "_sampler") {
                    sampler::mouse_motion(sampler, event);
                }
            }
            return;
        }
        // A released talk button must close the microphone even with the pointer released.
        let voice = action(&event, "gs_voice_talk");
        if voice && !event.is_pressed() {
            talking(&client, false);
            return;
        }
        if mouse && !self.drives_view(&client) {
            return;
        }
        if !mouse && (event.clone().try_cast::<InputEventKey>().is_err() || event.is_echo()) {
            return;
        }
        if voice {
            talking(&client, event.is_pressed());
        } else if event.is_pressed() {
            if CLIENT.own(&client) & 1 != 0 {
                client.call("_press_action", &[event.to_variant()]);
            } else {
                self.press(&mut client, &event);
            }
        }
    }

    fn skip_death_watch(
        &self,
        client: &mut Script,
        player: &mut Script,
        event: &Gd<InputEvent>,
    ) -> bool {
        if CLIENT.own(client) & 2 != 0 {
            return client
                .call("_skip_death_watch", &[event.to_variant()])
                .booleanize();
        }
        if object(player, "health").is_none() || who::living(player) {
            return false;
        }
        let Some(rules) = path(client, &["game", "killview_rules"]) else {
            return false;
        };
        let skip = StringName::from(&rules.get("skip_action").stringify());
        if !event.is_action_pressed(&skip) {
            return false;
        }
        let died = int(&client.get("_died_at_ms"));
        let elapsed = Time::singleton().get_ticks_msec() as i64 - died;
        let delay = object(client, "FcSpectate").map_or(0.0, |s| float(&s.get("killview_delay")));
        if died == 0 || elapsed < 250 || elapsed as f64 / 1000.0 >= delay {
            return false;
        }
        client.set("_respawn_asked_ms", &died.to_variant());
        ask_respawn(client);
        true
    }

    pub(super) fn press(&self, client: &mut Script, event: &Gd<InputEvent>) {
        let is = |name: &str| action(event, name);
        if is("arena_use") {
            let ticks = client.get("USE_LATCH_TICKS");
            client.set("_use_ticks", &ticks);
        }
        let props = self.props(client);
        if props && is("arena_launch") {
            let holding = client.get("_holding").booleanize();
            ask_prop(client, i64::from(holding));
            client.set("_holding", &(!holding).to_variant());
            return;
        }
        let attach = self.parts.attach.clone();
        if InputMap::singleton().has_action(&attach) && event.is_action_pressed(&attach) {
            client.call("open_attachments", &[]);
            return;
        }
        for (key, method) in [
            ("arena_inspect", "inspect_weapon"),
            ("arena_flashlight", "switch_flashlight"),
        ] {
            if is(key) && event.is_action_pressed(key) {
                client.call(method, &[]);
                return;
            }
        }
        if props && is("arena_bash") {
            ask_prop(client, 2);
            return;
        }
        if is("arena_punt") {
            ask_prop(client, 3);
            client.set("_holding", &false.to_variant());
            return;
        }
        if is("arena_view") {
            client.call("toggle_view", &[]);
            return;
        }
        if is("arena_roam") {
            crate::fc_client::spectator::toggle(client);
            return;
        }
        for (index, key) in self.parts.slots.iter_shared().enumerate() {
            if InputMap::singleton().has_action(&key) && event.is_action(&key) {
                client.set("_wanted_slot", &((index + 1) as i64).to_variant());
                return;
            }
        }
        if is("arena_quick_grenade") && event.is_pressed() {
            if let Some(mut player) = object(client, "player")
                && who::living(&mut player)
                && let Ok(keys) = client.get("_fire_keys").try_to::<Gd<GSSimFcFireKeys>>()
            {
                let thrown = self.thrown_slot();
                keys.bind().press(
                    object(&player, "arsenal"),
                    int(&client.get("_last_slot")),
                    thrown,
                );
            }
            return;
        }
        let previous = is("arena_weapon_previous");
        let next = is("arena_weapon_next");
        if event.is_pressed() && (is("arena_scope_zoom") || ((previous || next) && scoped(client)))
        {
            cycle_scope_zoom(client);
        } else if previous || next {
            let step = if previous { -1_i64 } else { 1_i64 };
            let slot = cycled_slot(client, step).to_variant();
            client.set("_wanted_slot", &slot);
        } else if is("arena_weapon_last") {
            let slot = client.get("_last_slot");
            client.set("_wanted_slot", &slot);
        }
    }

    pub(super) fn menu_open(&self, client: &Script) -> bool {
        menu_open(client)
    }

    pub(super) fn stock_menu_open(client: &Script) -> bool {
        if screen_open(client) {
            return true;
        }
        let Some(tree) = Engine::singleton()
            .get_main_loop()
            .and_then(|t| t.try_cast::<SceneTree>().ok())
        else {
            return false;
        };
        crate::input_gates::modal(&tree)
    }
}

/// The workbench, the attachments panel or a page of the game's menu is up.
fn screen_open(client: &Script) -> bool {
    client.get("_workbench_open").booleanize()
        || object(client, "attach_panel").is_some_and(crate::input_gates::open)
        || object(client, "game_menu").is_some_and(crate::input_gates::screens)
}

/// Something other than the loading cover has the keyboard or the screen.
pub(super) fn busy(client: &Script) -> bool {
    screen_open(client) || swallows(client)
}

pub(crate) fn swallows(client: &Script) -> bool {
    static PRESENT: Stock = Stock::new("fc_presentation_vars_and_frame.gd", &["swallows_input"]);
    let Some(mut present) = object(client, "presentation") else {
        return false;
    };
    if !PRESENT.extends(&present) || PRESENT.own(&present) != 0 {
        return present.call("swallows_input", &[]).booleanize();
    }
    crate::input_gates::busy(&present)
}

pub(crate) fn menu_open(client: &Script) -> bool {
    if CLIENT.own(client) & 4 != 0 {
        return client.clone().call("_menu_open", &[]).booleanize();
    }
    Inner::stock_menu_open(client)
}

pub(crate) fn ask_respawn(client: &mut Script) {
    static STATE: Stock = Stock::new("fc_client_state.gd", &["_ask_respawn"]);
    if STATE.own(client) != 0 {
        client.call("_ask_respawn", &[]);
        return;
    }
    if let Some(mut bridge) = object(client, "bridge") {
        #[cfg(all(feature = "net_core", feature = "motor", feature = "present"))]
        crate::fatal_contact::send::request(&mut bridge, 1, PackedByteArray::new());
        #[cfg(not(all(feature = "net_core", feature = "motor", feature = "present")))]
        bridge.call("send_request", vslice![1i64]);
    } else if let Some(mut solo) = object(client, "solo_killview") {
        static SOLO: Stock = Stock::new("gs_killview_solo.gd", &["skip"]);
        if !SOLO.extends(&solo) || SOLO.own(&solo) != 0 {
            solo.call("skip", &[]);
            return;
        }
        #[cfg(feature = "motor")]
        if let Some(mut server) = object(&solo, "server") {
            let Some(p) = object(client, "player") else {
                return;
            };
            let tick = object(client, "game").map_or(0, |mut g| who::tick(&mut g));
            crate::fc_tick::killview_clips::skip(&mut server, p.get("player_id"), tick);
        }
        #[cfg(not(feature = "motor"))]
        solo.call("skip", &[]);
    }
}

pub(super) fn ask_prop(client: &mut Script, action: i64) {
    if CLIENT.own(client) & 8 != 0 {
        client.call("_ask_prop", &[action.to_variant()]);
        return;
    }
    client.set("last_prop_asked", &action.to_variant());
    if client.get("_offline").booleanize() {
        return;
    }
    let (Some(mut bridge), Some(state)) = (
        object(client, "bridge"),
        path(client, &["player", "controller", "state"]),
    ) else {
        return;
    };
    #[cfg(all(feature = "net_core", feature = "motor", feature = "present"))]
    {
        let body = crate::fatal_contact::event_wire::GSSimFcEventWire::write_prop_act(
            action,
            float(&crate::fps_state::get(&state, "yaw")),
            float(&state.get("pitch")),
        );
        crate::fatal_contact::send::request(&mut bridge, 3, body);
    }
    #[cfg(not(all(feature = "net_core", feature = "motor", feature = "present")))]
    bridge.call("send_request", &[3i64.to_variant(), Variant::nil()]);
}

pub(super) fn cycled_slot(client: &mut Script, step: i64) -> i64 {
    if CLIENT.own(client) & 16 != 0 {
        return int(&client.call("_cycled_slot", &[step.to_variant()]));
    }
    let Some(arsenal) = path(client, &["player", "arsenal"]) else {
        return 0;
    };
    let slots = crate::held_slot::slots(&arsenal);
    if slots.len() < 2 {
        return 0;
    }
    let current = int(&crate::held_slot::current_slot(&arsenal));
    let at = slots
        .iter()
        .position(|slot| *slot == current)
        .map_or(-1, |index| index as i64);
    slots[(at + step).rem_euclid(slots.len() as i64) as usize]
}

pub(super) fn scoped(client: &mut Script) -> bool {
    if CLIENT.own(client) & 32 != 0 {
        return client.call("_scoped", &[]).booleanize();
    }
    let Some(mut view) = object(client, "view_model") else {
        return false;
    };
    if !view.has_method("is_scoped") {
        return false;
    }
    #[cfg(all(feature = "world_hold", feature = "net_history"))]
    {
        static SCOPE: Stock = Stock::new("aw_view_model_scope.gd", &["is_scoped"]);
        if SCOPE.extends(&view) && SCOPE.own(&view) == 0 {
            let (Some(frame), Ok(node)) = (
                object(&view, "_frame")
                    .and_then(|f| f.try_cast::<crate::view_frame::GSSimViewModelFrame>().ok()),
                view.try_cast::<godot::classes::Node3D>(),
            ) else {
                return false;
            };
            return crate::view_frame::GSSimViewModelFrame::is_scoped(frame, node);
        }
    }
    view.call("is_scoped", &[]).booleanize()
}

pub(super) fn cycle_scope_zoom(client: &mut Script) -> i64 {
    if CLIENT.own(client) & 64 != 0 {
        return int(&client.call("cycle_scope_zoom", &[]));
    }
    let (Some(game), Some(player), Some(view)) = (
        object(client, "game"),
        object(client, "player"),
        object(client, "view_model"),
    ) else {
        return -1;
    };
    if super::super::view_tags::watching_other(&game, &player) || !view.has_method("cycle_zoom") {
        return -1;
    }
    let Ok(view) = view.try_cast::<godot::classes::Node3D>() else {
        return -1;
    };
    use crate::gs_weapon::view_hooks::GSSimWeaponViewHooks;
    if scoped(client)
        || view.has_method("can_cycle_sight") && GSSimWeaponViewHooks::can_cycle_sight(view.clone())
    {
        GSSimWeaponViewHooks::cycle_zoom(view)
    } else {
        -1
    }
}
