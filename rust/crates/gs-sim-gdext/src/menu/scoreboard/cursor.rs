// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use godot::classes::{INode, InputEventMouseButton, PopupMenu, ScrollContainer};
use godot::global::MouseButton;

static CURSOR: Stock = Stock::new("gs_menu_scoreboard_cursor.gd", &["release"]);
static PLAYERS: Stock = Stock::new(
    "gs_menu_scoreboard_players.gd",
    &["close_card", "menu_open", "close_menu", "row_at"],
);
static PROFILE: Stock = Stock::new("gs_profile_view.gd", &["card_open", "close_card"]);

fn dismiss_menu(players: &mut Obj) -> bool {
    if PLAYERS.own(players) & 6 != 0 {
        if !players.call("menu_open", &[]).booleanize() {
            return false;
        }
        players.call("close_menu", &[]);
        return true;
    }
    let Some(mut popup) = obj(players, "_menu")
        .and_then(|p| p.try_cast::<PopupMenu>().ok())
        .filter(|p| p.is_visible())
    else {
        return false;
    };
    popup.hide();
    true
}
fn dismiss_card(players: &mut Obj) -> bool {
    if PLAYERS.own(players) & 1 != 0 {
        return players.call("close_card", &[]).booleanize();
    }
    let Some(mut profile) = crate::gs_net::service("gs_profile_view") else {
        return false;
    };
    if !PROFILE.extends(&profile) || PROFILE.own(&profile) != 0 {
        if !profile.has_method("card_open") || !profile.call("card_open", &[]).booleanize() {
            return false;
        }
        profile.call("close_card", &[]);
        return true;
    }
    let Some(mut layer) = obj(&profile, "_card_layer").and_then(|n| n.try_cast::<Node>().ok())
    else {
        return false;
    };
    layer.queue_free();
    profile.set("_card_layer", &Variant::nil());
    true
}
pub(super) fn release(cursor: &mut Obj, board: &Obj) {
    if !CURSOR.extends(cursor) || CURSOR.own(cursor) != 0 {
        cursor.call("release", &[]);
        return;
    }
    restore(cursor, board);
}
fn restore(cursor: &mut Obj, board: &Obj) {
    let Ok(mut node) = cursor.clone().try_cast::<Node>() else {
        return;
    };
    node.remove_from_group("gs_pointer_modal");
    if let Some(mut players) = obj(board, "players") {
        dismiss_menu(&mut players);
        dismiss_card(&mut players);
    }
    Input::singleton().set_mouse_mode(cursor.get("_was").to());
}
fn scroll(board: &Obj) -> Option<Gd<ScrollContainer>> {
    obj(&obj(board, "_frame")?, "_scroll")?
        .try_cast::<ScrollContainer>()
        .ok()
}
fn row(board: &Obj, players: &mut Obj, at: Vector2) -> VarDictionary {
    if PLAYERS.own(players) & 8 != 0 {
        return players.call("row_at", vslice![at]).to();
    }
    if !scroll(board).is_some_and(|s| s.get_global_rect().contains_point(at)) {
        return VarDictionary::new();
    }
    let Some(mut body) = obj(board, "_body") else {
        return VarDictionary::new();
    };
    let controls = body
        .call("find_children", vslice!["*", "Control", true, false])
        .to::<Array<Gd<Node>>>();
    for control in controls
        .iter_shared()
        .filter_map(|node| node.try_cast::<Control>().ok())
    {
        if control.has_meta("gs_row")
            && !control.is_queued_for_deletion()
            && control.is_visible_in_tree()
            && control.get_global_rect().contains_point(at)
        {
            return control.get_meta("gs_row").to();
        }
    }
    VarDictionary::new()
}
fn press(board: &mut Obj, players: &mut Obj, click: &Gd<InputEventMouseButton>) {
    if dismiss_menu(players) {
        return;
    }
    let button = click.get_button_index();
    if button == MouseButton::WHEEL_UP || button == MouseButton::WHEEL_DOWN {
        if let Some(mut scroll) = scroll(board) {
            let offset = if button == MouseButton::WHEEL_UP {
                -60
            } else {
                60
            };
            let at = scroll.get_v_scroll() + offset;
            scroll.set_v_scroll(at);
        }
        return;
    }
    if button != MouseButton::LEFT && button != MouseButton::RIGHT {
        return;
    }
    let control = board.clone().cast::<Control>();
    let at = control.get_canvas_transform().affine_inverse() * click.get_position();
    let row = row(board, players, at);
    if button == MouseButton::LEFT {
        players.call("activate_row", vslice![row]);
    } else if !players.call("open_menu", vslice![row, at]).booleanize() {
        close(board);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimScoreboardCursor {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimScoreboardCursor {
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let mut node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        let Some(mut board) = node
            .get_parent()
            .map(|n| n.upcast::<Object>())
            .filter(|b| flag(b, "visible"))
        else {
            return;
        };
        let Some(mut players) = obj(&board, "players") else {
            return;
        };
        let sticky = node.is_in_group("gs_pointer_modal");
        if let Ok(click) = event.clone().try_cast::<InputEventMouseButton>() {
            if sticky {
                if click.is_pressed() {
                    press(&mut board, &mut players, &click);
                }
            } else if click.is_pressed() && click.get_button_index() == MouseButton::RIGHT {
                let mut input = Input::singleton();
                node.set("_was", &input.get_mouse_mode().to_variant());
                node.add_to_group("gs_pointer_modal");
                input.set_mouse_mode(MouseMode::VISIBLE);
            } else {
                return;
            }
        } else if sticky
            && event.try_cast::<InputEventKey>().is_ok_and(|k| {
                k.is_pressed() && !k.is_echo() && k.get_physical_keycode() == Key::ESCAPE
            })
        {
            if !dismiss_menu(&mut players) && !dismiss_card(&mut players) {
                close(&mut board);
            }
        } else {
            return;
        }
        if let Some(mut view) = node.get_viewport() {
            view.set_input_as_handled();
        }
    }
}
#[godot_api]
impl GSSimScoreboardCursor {
    #[func(gd_self)]
    fn stock_release(this: Gd<Self>) {
        if let Some(board) = this.get_parent() {
            restore(&mut this.upcast(), &board.upcast());
        }
    }
}
