// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use crate::game_frame::num;
use godot::builtin::AnyArray;
use godot::classes::{IControl, InputEventJoypadButton};
use godot::global::JoyButton;
use godot::obj::EngineEnum;
type Event = Gd<InputEvent>;
static TEAM: Stock = Stock::new(
    "gs_menu_team_screen.gd",
    &[
        "handle_key",
        "close",
        "move",
        "pick",
        "columns_for",
        "_view_size",
    ],
);
static LOADOUT: Stock = Stock::new(
    "gs_menu_loadout_screen.gd",
    &[
        "handle_key",
        "close",
        "move",
        "pick",
        "show_slot",
        "revert",
        "toggle_random_spawn",
        "request_random",
        "_focus_equipped",
    ],
);
static OFFER: Stock = Stock::new(
    "gs_menu_loadout_offer.gd",
    &[
        "slots",
        "choices",
        "may_choose",
        "changes",
        "spawn_locked",
        "slot_locked",
        "over_budget_by",
        "current_slot",
    ],
);
fn key(event: &Event) -> Option<Key> {
    let key = event.clone().try_cast::<InputEventKey>().ok()?;
    let physical = key.get_physical_keycode();
    Some(if physical.ord() == 0 {
        key.get_keycode()
    } else {
        physical
    })
}
fn button(event: &Event) -> Option<JoyButton> {
    event
        .clone()
        .try_cast::<InputEventJoypadButton>()
        .ok()
        .map(|b| b.get_button_index())
}
fn digit(code: Key) -> Option<i64> {
    let n = code.ord() - 49;
    (0..9).contains(&n).then_some(n as i64)
}
fn team_width(screen: &mut Obj, count: i64, hooks: u32) -> i64 {
    if hooks & 16 != 0 {
        return screen.call("columns_for", vslice![count]).to();
    }
    let control = screen.clone().cast::<Control>();
    let width = if hooks & 32 != 0 {
        screen.call("_view_size", &[]).to::<Vector2>().x
    } else if control.is_inside_tree() {
        control.get_viewport_rect().size.x
    } else {
        1280.
    };
    let base = if count <= 4 {
        count.max(1)
    } else {
        (count + 1) / 2
    };
    base.min((((width * 0.9 - 60.) / 202.) as i64).max(1))
}
fn team(screen: &mut Obj, event: &Event, hooks: u32) {
    let entries = screen.get("entries").to::<AnyArray>();
    let count = entries.len() as i64;
    let code = key(event);
    let joy = button(event);
    let direction = match (code, joy) {
        (Some(Key::LEFT | Key::A), _) | (_, Some(JoyButton::DPAD_LEFT)) => -1,
        (Some(Key::RIGHT | Key::D), _) | (_, Some(JoyButton::DPAD_RIGHT)) => 1,
        (Some(Key::UP | Key::W), _) | (_, Some(JoyButton::DPAD_UP)) => {
            -team_width(screen, count, hooks)
        }
        (Some(Key::DOWN | Key::S), _) | (_, Some(JoyButton::DPAD_DOWN)) => {
            team_width(screen, count, hooks)
        }
        _ => 0,
    };
    if direction != 0 {
        if hooks & 4 != 0 {
            screen.call("move", vslice![direction]);
        } else if count > 0 {
            let focus_now = (whole(screen, "focus") + direction)
                .rem_euclid(count)
                .to_variant();
            screen.set("focus", &focus_now);
            screen.call("_rebuild", &[]);
        }
        return;
    }
    if code == Some(Key::ESCAPE) || joy == Some(JoyButton::B) {
        close(screen, true);
        return;
    }
    let choice = if matches!(code, Some(Key::ENTER | Key::KP_ENTER | Key::SPACE))
        || joy == Some(JoyButton::A)
    {
        Some(whole(screen, "focus"))
    } else {
        code.and_then(|code| {
            digit(code).or_else(|| {
                let n = code.ord() - Key::KP_1.ord();
                (0..9).contains(&n).then_some(n as i64)
            })
        })
    };
    let Some(index) = choice else {
        return;
    };
    if hooks & 8 != 0 {
        screen.call("pick", vslice![index]);
        return;
    }
    let Some(row) = entries
        .get(index as usize)
        .and_then(|r| r.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let reason = row.get_or_nil("closed").stringify();
    if row.get_or_nil("current").booleanize() {
        close(screen, true);
    } else if !reason.is_empty() {
        screen.set("last_result", &reason.to_variant());
        screen.call("_rebuild", &[]);
    } else {
        screen.set("focus", &index.to_variant());
        screen.emit_signal("chosen", vslice![row.get_or_nil("id").stringify()]);
    }
}
fn changes(screen: &mut Obj) -> VarDictionary {
    if OFFER.own(screen) & 8 != 0 {
        return screen.call("changes", &[]).to();
    }
    let draft = screen.get("draft").to::<VarDictionary>();
    let original = screen.get("_original").to::<VarDictionary>();
    let mut changed = VarDictionary::new();
    for (slot, item) in draft.iter_shared() {
        if original
            .get(&slot)
            .map(|v| v.stringify())
            .unwrap_or_default()
            != item.stringify()
        {
            changed.set(&slot, &item);
        }
    }
    changed
}
fn may_choose(screen: &mut Obj) -> bool {
    if OFFER.own(screen) & 4 != 0 {
        return screen.call("may_choose", &[]).booleanize();
    }
    screen
        .get("offer")
        .to::<VarDictionary>()
        .get("choose")
        .is_none_or(|v| v.booleanize())
}
pub(super) fn close(screen: &mut Obj, team: bool) {
    let stock = if team { &TEAM } else { &LOADOUT };
    if !stock.extends(screen) || stock.own(screen) & 2 != 0 {
        screen.call("close", &[]);
        return;
    }
    if !flag(screen, "visible") {
        return;
    }
    screen.set("visible", &false.to_variant());
    if !team {
        let changed = changes(screen);
        if !changed.is_empty() && may_choose(screen) {
            screen.emit_signal("committed", vslice![changed]);
        }
    }
    screen.emit_signal("closed", &[]);
}
fn slots(screen: &mut Obj) -> AnyArray {
    if OFFER.own(screen) & 1 != 0 {
        return screen.call("slots", &[]).to();
    }
    screen
        .get("offer")
        .to::<VarDictionary>()
        .get_or_nil("slots")
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}
fn current(screen: &mut Obj) -> VarDictionary {
    if OFFER.own(screen) & 128 != 0 {
        return screen.call("current_slot", &[]).to();
    }
    slots(screen)
        .get(whole(screen, "slot_index") as usize)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
fn choices(screen: &mut Obj) -> AnyArray {
    if OFFER.own(screen) & 2 != 0 {
        return screen.call("choices", &[]).to();
    }
    current(screen)
        .get_or_nil("choices")
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}
fn focus(screen: &mut Obj, hooks: u32) {
    if hooks & 256 != 0 {
        screen.call("_focus_equipped", &[]);
        return;
    }
    let slot = current(screen);
    let id = slot.get_or_nil("id").stringify();
    let held = screen
        .get("draft")
        .to::<VarDictionary>()
        .get(&id)
        .map(|v| v.stringify())
        .unwrap_or_default();
    let index = choices(screen)
        .iter_shared()
        .position(|v| v.to::<VarDictionary>().get_or_nil("id").stringify() == held)
        .unwrap_or(0);
    screen.set("card_index", &(index as i64).to_variant());
}
fn show(screen: &mut Obj, index: i64, hooks: u32) {
    if hooks & 16 != 0 {
        screen.call("show_slot", vslice![index]);
        return;
    }
    let len = slots(screen).len() as i64;
    if len == 0 {
        return;
    }
    screen.set("slot_index", &index.rem_euclid(len).to_variant());
    focus(screen, hooks);
    screen.set("_hover", &(-1).to_variant());
    screen.set("_status_text", &"".to_variant());
    screen.call("_rebuild", &[]);
}
fn locked(screen: &mut Obj) -> bool {
    if OFFER.own(screen) & 16 != 0 {
        return screen.call("spawn_locked", &[]).booleanize();
    }
    let random = screen
        .get("offer")
        .to::<VarDictionary>()
        .get_or_nil("random")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    let rule = random
        .get_or_nil("spawn")
        .try_to_relaxed::<i64>()
        .unwrap_or(0);
    rule > 0
        && random.get_or_nil("enabled").booleanize()
        && may_choose(screen)
        && (rule == 2 || random.get_or_nil("spawn_on").booleanize())
}
fn over(screen: &mut Obj, id: &GString, item: &VarDictionary) -> i64 {
    if OFFER.own(screen) & 64 != 0 {
        return screen.call("over_budget_by", vslice![*id, *item]).to();
    }
    let budget = screen
        .get("offer")
        .to::<VarDictionary>()
        .get_or_nil("budget")
        .try_to_relaxed::<i64>()
        .unwrap_or(0);
    if budget <= 0 {
        return 0;
    }
    let draft = screen.get("draft").to::<VarDictionary>();
    let mut total = 0;
    for slot in slots(screen)
        .iter_shared()
        .filter_map(|v| v.try_to::<VarDictionary>().ok())
    {
        let key = slot.get_or_nil("id").stringify();
        let held = if key == *id {
            item.get_or_nil("id").stringify()
        } else {
            draft.get(&key).map(|v| v.stringify()).unwrap_or_default()
        };
        let choices = slot
            .get_or_nil("choices")
            .try_to::<AnyArray>()
            .unwrap_or_else(|_| crate::any_dict::no_array());
        if let Some(row) = choices
            .iter_shared()
            .filter_map(|v| v.try_to::<VarDictionary>().ok())
            .find(|c| c.get_or_nil("id").stringify() == held)
        {
            total += row.get_or_nil("cost").try_to_relaxed::<i64>().unwrap_or(0);
        }
    }
    (total - budget).max(0)
}
fn pick(screen: &mut Obj, hooks: u32) {
    let index = whole(screen, "card_index");
    if hooks & 8 != 0 {
        screen.call("pick", vslice![index]);
        return;
    }
    let Some(item) = choices(screen)
        .get(index as usize)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let slot = current(screen);
    let id = slot.get_or_nil("id").stringify();
    let fixed = slot.get_or_nil("fixed").booleanize();
    let allowed = may_choose(screen);
    let blocked = if OFFER.own(screen) & 32 != 0 {
        screen.call("slot_locked", vslice![slot]).booleanize()
    } else {
        fixed || !allowed || locked(screen)
    };
    let mut status = String::new();
    if blocked {
        status = if fixed {
            "The server sets this slot."
        } else if allowed {
            "Random every spawn is on: untick it to change your loadout."
        } else {
            "The server sets every loadout here."
        }
        .into();
    } else if item.get_or_nil("locked").booleanize() {
        status = "Locked: get it in the store.".into();
    } else {
        let excess = over(screen, &id, &item);
        if excess > 0 {
            let name = item
                .get("name")
                .unwrap_or_else(|| item.get_or_nil("id"))
                .stringify();
            let plural = if excess == 1 { "" } else { "s" };
            status = format!("{name} is {excess} point{plural} over the budget.");
        } else {
            let mut draft = screen.get("draft").to::<VarDictionary>();
            draft.set(&id, &item.get_or_nil("id").stringify());
        }
    }
    screen.set("_status_text", &status.to_variant());
    screen.call("_rebuild", &[]);
}
fn loadout(screen: &mut Obj, event: &Event, hooks: u32) {
    let slot = whole(screen, "slot_index");
    let code = key(event);
    let joy = button(event);
    match (code, joy) {
        (Some(Key::ESCAPE), _) => return close(screen, false),
        (Some(Key::Q | Key::PAGEUP), _) | (_, Some(JoyButton::LEFT_SHOULDER)) => {
            return show(screen, slot - 1, hooks);
        }
        (Some(Key::E | Key::PAGEDOWN), _) | (_, Some(JoyButton::RIGHT_SHOULDER)) => {
            return show(screen, slot + 1, hooks);
        }
        (Some(Key::TAB), _) => {
            let shift = event.clone().cast::<InputEventKey>().is_shift_pressed();
            return show(screen, if shift { slot - 1 } else { slot + 1 }, hooks);
        }
        (Some(Key::BACKSPACE), _) | (_, Some(JoyButton::Y)) => {
            if hooks & 32 != 0 {
                screen.call("revert", &[]);
            } else if !locked(screen) {
                let original = screen.get("_original").to::<VarDictionary>();
                screen.set("draft", &original.duplicate_shallow().to_variant());
                screen.set("_status_text", &"Back to what you had.".to_variant());
                focus(screen, hooks);
                screen.call("_rebuild", &[]);
            }
            return;
        }
        (Some(Key::R), _) | (_, Some(JoyButton::X)) => {
            screen.call("request_random", &[]);
            return;
        }
        (Some(Key::T), _) | (_, Some(JoyButton::RIGHT_STICK)) => {
            screen.call("toggle_random_spawn", &[]);
            return;
        }
        _ => {}
    }
    if let Some(n) = code.and_then(digit) {
        if n < slots(screen).len() as i64 {
            show(screen, n, hooks);
        }
        return;
    }
    for (action, direction) in [
        ("ui_left", Vector2i::LEFT),
        ("ui_right", Vector2i::RIGHT),
        ("ui_up", Vector2i::UP),
        ("ui_down", Vector2i::DOWN),
    ] {
        if !event.is_action_pressed(action) {
            continue;
        }
        if hooks & 4 != 0 {
            screen.call("move", vslice![direction]);
            return;
        }
        let count = choices(screen).len() as i64;
        let index = whole(screen, "card_index") + i64::from(direction.x + direction.y * 4);
        if count == 0 || direction.y != 0 && !(0..count).contains(&index) {
            return;
        }
        screen.set("card_index", &index.clamp(0, count - 1).to_variant());
        screen.set("_hover", &(-1).to_variant());
        screen.call("_rebuild", &[]);
        return;
    }
    if event.is_action_pressed("ui_accept") {
        pick(screen, hooks);
    } else if event.is_action_pressed("ui_cancel") {
        close(screen, false);
    }
}
fn handle(screen: &mut Obj, event: &Event, team_screen: bool) -> bool {
    let hooks = if team_screen {
        TEAM.own(screen)
    } else {
        LOADOUT.own(screen)
    };
    if hooks & 1 != 0 {
        return screen.call("handle_key", vslice![*event]).booleanize();
    }
    if event.is_class("InputEventMouse") {
        return false;
    }
    let digital = key(event).is_some() || button(event).is_some();
    if !event.is_pressed()
        || event.is_echo()
            && (team_screen
                || !["ui_left", "ui_right", "ui_up", "ui_down"]
                    .iter()
                    .any(|a| event.is_action(*a)))
    {
        return digital;
    }
    if action(screen, event, "toggle_action") {
        close(screen, team_screen);
        return true;
    }
    if team_screen {
        team(screen, event, hooks);
        return true;
    }
    loadout(screen, event, hooks);
    digital
}
fn input(control: Gd<Control>, event: Event, team_screen: bool) {
    if control.is_visible_in_tree()
        && handle(&mut control.clone().upcast(), &event, team_screen)
        && let Some(mut viewport) = control.get_viewport()
    {
        viewport.set_input_as_handled();
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimTeamScreenNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimTeamScreenNode {
    fn process(&mut self, delta: f64) {
        let mut screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let refresh = num(&screen, "refresh_sec");
        if !flag(&screen, "visible") || refresh <= 0. {
            return;
        }
        let since = num(&screen, "_since_refresh") + delta;
        let due = since >= refresh;
        screen.set(
            "_since_refresh",
            &(if due { 0. } else { since }).to_variant(),
        );
        if due {
            screen.emit_signal("refresh_requested", &[]);
        }
    }
    fn input(&mut self, event: Event) {
        let control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        input(control, event, true);
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimLoadoutScreenNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimLoadoutScreenNode {
    fn input(&mut self, event: Event) {
        let control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        input(control, event, false);
    }
}
#[godot_api]
impl GSSimTeamScreenNode {
    #[func(gd_self)]
    fn handle_key(this: Gd<Self>, event: Event) -> bool {
        let _entered = crate::stock::entered(&this, "handle_key");
        handle(&mut this.upcast(), &event, true)
    }
}
#[godot_api]
impl GSSimLoadoutScreenNode {
    #[func(gd_self)]
    fn handle_key(this: Gd<Self>, event: Event) -> bool {
        let _entered = crate::stock::entered(&this, "handle_key");
        handle(&mut this.upcast(), &event, false)
    }
}
