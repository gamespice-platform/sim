//! The multi-tool's mode selector (R held) and the weapon wheel: what the local player's keys, mouse and pad do to the
//! tool in hand. The client's script keeps the fields, builds the borrowed bracelet and switches the tool.
use godot::builtin::AnyArray;
use godot::classes::{InputEvent, InputEventJoypadButton, InputMap, Node};
use godot::prelude::*;

use super::client::GSSimPlaylotClientNode;
use super::{buttons, child, flag, object};

type Obj = Gd<Object>;

/// `PlaylotMultitool.MODES`; the first two need no weapon behind them.
const MODES: [&str; 6] = ["phys", "grav", "impulse", "spawn", "remover", "toolgun"];
const BUILT_IN: usize = 2;
/// `PlaylotMultitool.HOLD_SECONDS`.
const HOLD_SECONDS: f64 = 0.25;
const RELOAD_TAP: f64 = 0.1;

fn weapon_ids(client: &Obj) -> Vec<StringName> {
    let Some(game) = child(client, "playlot") else {
        return Vec::new();
    };
    game.get("weapons")
        .try_to::<AnyArray>()
        .unwrap_or_else(|_| crate::any_dict::no_array())
        .iter_shared()
        .filter_map(|def| object(&def)?.get("id").try_to().ok())
        .collect()
}

/// The modes the selector lists, in menu order: the ones this server has a weapon for.
fn modes(client: &Obj) -> Array<StringName> {
    let all = child(client, "playlot").is_none();
    let known = weapon_ids(client);
    MODES
        .iter()
        .enumerate()
        .map(|(at, id)| (at, StringName::from(*id)))
        .filter(|(at, id)| all || *at < BUILT_IN || known.contains(id))
        .map(|(_, id)| id)
        .collect()
}

/// The tools in hand order: the physics gun, the gravity gun, then every weapon this server offers.
fn ring(client: &Obj) -> Array<StringName> {
    let mut ring: Array<StringName> = MODES[..BUILT_IN]
        .iter()
        .map(|id| StringName::from(*id))
        .collect();
    for id in weapon_ids(client) {
        if !ring.contains(&id) {
            ring.push(&id);
        }
    }
    ring
}

fn tool(client: &Obj) -> StringName {
    client.get("tool").try_to_relaxed().unwrap_or_default()
}

fn set_flag(client: &mut Obj, field: &str, on: bool) {
    client.set(field, &on.to_variant());
}

/// The first-person device: the tool's own, or a borrowed one when a gun owns the view model.
fn device(client: &mut Obj) -> Option<Obj> {
    child(client, "toy_view")
        .or_else(|| child(client, "_multi_temp"))
        .or_else(|| {
            child(client, "camera")?;
            object(&client.call("_make_multi_temp", &[]))
        })
}

fn raise(client: &Obj, up: bool) {
    if let Some(mut player) = child(client, "player") {
        player.set("multi_raised", &up.to_variant());
    }
    if let Some(mut bridge) = child(client, "bridge") {
        bridge.call("ask_multi_raise", &[up.to_variant()]);
    }
}

fn cursor(client: &Obj) -> f64 {
    client.get("_multi_cursor").try_to_relaxed().unwrap_or(0.0)
}

/// The row under the cursor.
fn row(at: f64, count: usize) -> i64 {
    (at.round() as i64).clamp(0, count.saturating_sub(1) as i64)
}

fn hover(device: &mut Obj, index: i64) {
    device.call("hover", &[index.to_variant()]);
}

pub(super) fn press(client: &mut Obj) {
    if flag(client, "_multi_held") {
        return;
    }
    let hold = child(client, "presentation")
        .and_then(|shown| child(&shown, "settings"))
        .and_then(|mut settings| {
            let id = StringName::from("multitool_hold_seconds");
            super::number(&settings.call("get_float", vslice![id, HOLD_SECONDS]))
        })
        .unwrap_or(HOLD_SECONDS);
    set_flag(client, "_multi_held", true);
    set_flag(client, "_multi_used", false);
    client.set("_multi_held_for", &0.0.to_variant());
    client.set("_multi_threshold", &hold.to_variant());
    // The mouse stops being the trigger while the selector is in prospect.
    buttons::primary_up(client);
    buttons::secondary_up(client);
    if hold <= 0.0 {
        open(client);
    }
}

pub(super) fn open(client: &mut Obj) {
    if flag(client, "_multi_open") || child(client, "player").is_none() {
        return;
    }
    set_flag(client, "_multi_open", true);
    let modes = modes(client);
    let tool = tool(client);
    let at = modes.find(&tool, None).unwrap_or(0) as i64;
    client.set("_multi_cursor", &(at as f64).to_variant());
    if let Some(mut device) = device(client) {
        device.call("set_modes", &[modes.to_variant()]);
        device.call("set_mode", &[tool.to_variant()]);
        device.call("set_raised", &[true.to_variant()]);
        hover(&mut device, at);
    }
    raise(client, true);
}

/// The cursor moved `rows` down the hologram. The device is told only when it reaches another row.
pub(super) fn shift(client: &mut Obj, rows: f64) {
    let count = modes(client).len();
    let was = cursor(client);
    let now = (was + rows).clamp(0.0, count.saturating_sub(1) as f64);
    client.set("_multi_cursor", &now.to_variant());
    if row(was, count) != row(now, count)
        && let Some(mut device) = device(client)
    {
        hover(&mut device, row(now, count));
    }
}

/// A number key: that mode, at once, whether or not the selector had opened.
pub(super) fn pick(client: &mut Obj, index: i64) {
    if index >= modes(client).len() as i64 {
        if let Some(mut hud) = child(client, "hud") {
            hud.call("notice", &[format!("No mode {}.", index + 1).to_variant()]);
        }
        set_flag(client, "_multi_used", true);
        return;
    }
    open(client);
    client.set("_multi_cursor", &(index as f64).to_variant());
    commit(client, index);
}

/// The mode under the cursor, chosen.
pub(super) fn choose(client: &mut Obj) {
    let index = row(cursor(client), modes(client).len());
    commit(client, index);
}

fn commit(client: &mut Obj, index: i64) {
    let modes = modes(client);
    let Some(mode) = usize::try_from(index).ok().and_then(|at| modes.get(at)) else {
        return;
    };
    set_flag(client, "_multi_used", true);
    if let Some(mut device) = device(client) {
        hover(&mut device, index);
    }
    client.call("_set_tool", &[mode.to_variant()]);
    // `_set_tool` rebuilds the first-person device: the new one is raised too.
    if let Some(mut device) = device(client)
        && flag(client, "_multi_open")
    {
        device.call("set_modes", &[modes.to_variant()]);
        device.call("set_raised", &[true.to_variant()]);
        hover(&mut device, index);
    }
}

pub(super) fn release(client: &mut Obj) {
    if !flag(client, "_multi_held") {
        return;
    }
    set_flag(client, "_multi_held", false);
    let used = flag(client, "_multi_used");
    if flag(client, "_multi_open") {
        if !used {
            choose(client);
        }
        close(client);
        return;
    }
    if used {
        return;
    }
    // A tap: what R always did.
    if buttons::rig(client).is_none() && tool(client) != StringName::from("toolgun") {
        client.call("_unfreeze_all", &[]);
        return;
    }
    buttons::reload(client, true);
    if let Ok(node) = client.clone().try_cast::<Node>()
        && node.is_inside_tree()
    {
        let up = Callable::from_object_method(client, "_set_reload").bind(&[false.to_variant()]);
        node.get_tree()
            .create_timer(RELOAD_TAP)
            .connect("timeout", &up);
    }
}

fn close(client: &mut Obj) {
    set_flag(client, "_multi_open", false);
    if let Some(mut device) = device(client) {
        device.call("set_raised", &[false.to_variant()]);
    }
    raise(client, false);
}

pub(super) fn cancel(client: &mut Obj) {
    set_flag(client, "_multi_held", false);
    if flag(client, "_multi_open") {
        close(client);
    }
}

/// `GSWeaponWheel.step_for`: 1 for the next weapon, -1 for the one before, 0 for any other event.
fn step_of(wheel: &Obj, event: &Gd<InputEvent>) -> i64 {
    let actions = InputMap::singleton();
    let hit = |field: &str| {
        let name: StringName = wheel.get(field).try_to_relaxed().unwrap_or_default();
        actions.has_action(&name) && event.is_action_pressed(&name)
    };
    if hit("next_action") {
        return 1;
    }
    if hit("previous_action") {
        return -1;
    }
    let Ok(pad) = event.clone().try_cast::<InputEventJoypadButton>() else {
        return 0;
    };
    if !pad.is_pressed() {
        return 0;
    }
    let button = pad.get_button_index().ord() as i64;
    let bound = |field: &str| {
        let bound = wheel.get(field).try_to_relaxed::<i64>().unwrap_or(-1);
        bound >= 0 && bound == button
    };
    if bound("next_joy_button") {
        1
    } else if bound("previous_joy_button") {
        -1
    } else {
        0
    }
}

/// The previous and next weapon actions (so a rebind works) and the pad shoulders. True when the wheel took the event.
/// A held prop keeps the wheel for push and pull.
pub(super) fn wheel(client: &mut Obj, event: &Gd<InputEvent>) -> bool {
    let Some(wheel) = child(client, "_wheel") else {
        return false;
    };
    let step = step_of(&wheel, event);
    if step == 0 || flag(client, "_holding") {
        return false;
    }
    let ring = ring(client);
    let count = ring.len() as i64;
    let to = match ring.find(&tool(client), None) {
        None => 0,
        Some(at) => {
            let to = at as i64 + step;
            if !flag(&wheel, "wrap") && !(0..count).contains(&to) {
                return true;
            }
            to.rem_euclid(count)
        }
    };
    client.call("_set_tool", &[ring.at(to as usize).to_variant()]);
    true
}

#[godot_api(secondary)]
impl GSSimPlaylotClientNode {
    /// The modes the selector lists, in menu order.
    #[func(gd_self)]
    fn multi_modes(this: Gd<Self>) -> Array<StringName> {
        modes(&this.upcast())
    }

    #[func(gd_self)]
    fn _tool_ring(this: Gd<Self>) -> Array<StringName> {
        ring(&this.upcast())
    }

    #[func(gd_self)]
    fn _multi_raise(this: Gd<Self>, up: bool) {
        raise(&this.upcast(), up);
    }

    #[func(gd_self)]
    fn _multi_cancel(this: Gd<Self>) {
        cancel(&mut this.upcast());
    }

    #[func(gd_self)]
    fn _wheel_cycle(this: Gd<Self>, event: Gd<InputEvent>) -> bool {
        wheel(&mut this.upcast(), &event)
    }
}
