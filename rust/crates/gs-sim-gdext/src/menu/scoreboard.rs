// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod cursor;
mod update;
use super::*;
use crate::game_frame::{float, num};
use godot::builtin::AnyArray;
use godot::classes::object::ConnectFlags;
use godot::classes::{IControl, Script};
use std::cmp::Ordering;
static BOARD: Stock = Stock::new(
    "gs_menu_scoreboard.gd",
    &[
        "_pull",
        "drawn_snapshot",
        "redraw",
        "_signature",
        "rows",
        "teams",
        "_before",
        "visible_columns",
        "column_hidden",
    ],
);
fn source(board: &Obj) -> Option<Callable> {
    board
        .get("source")
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}
fn pull(board: &mut Obj) {
    if BOARD.own(board) & 1 != 0 {
        board.call("_pull", &[]);
        return;
    }
    if let Some(source) = source(board) {
        let data = source.call(&[]);
        if data.get_type() == VariantType::DICTIONARY {
            board.set("snapshot", &data);
        }
    }
}
fn snapshot(board: &mut Obj) -> VarDictionary {
    if BOARD.own(board) & 2 != 0 {
        return board.call("drawn_snapshot", &[]).to();
    }
    let raw = board.get("snapshot").to::<VarDictionary>();
    let prepare = board.get("prepare").to::<Callable>();
    if !prepare.is_valid() {
        return raw;
    }
    let copy = if flag(board, "prepare_shallow") {
        raw.duplicate_shallow()
    } else {
        raw.duplicate_deep()
    };
    prepare.call(vslice![copy]);
    copy
}

fn columns(board: &mut Obj) -> Array<VarDictionary> {
    let hooks = BOARD.own(board);
    if hooks & 128 != 0 {
        return board.call("visible_columns", &[]).to();
    }
    let hidden = board.get("player_hidden").to::<VarDictionary>();
    let mut cols = Array::new();
    for col in board
        .get("columns")
        .to::<Array<VarDictionary>>()
        .iter_shared()
    {
        let key = StringName::from(&col.get("key").unwrap_or_default().stringify());
        let required = col
            .get("required")
            .map_or(key == "name", |v| v.booleanize());
        let hide = if hooks & 256 != 0 {
            board.call("column_hidden", vslice![col]).booleanize()
        } else {
            !required
                && hidden
                    .get(&key)
                    .or_else(|| col.get("hidden"))
                    .is_some_and(|v| v.booleanize())
        };
        if !hide {
            cols.push(&col);
        }
    }
    cols
}
fn signature(board: &mut Obj, snap: &VarDictionary) -> i64 {
    if BOARD.own(board) & 8 != 0 {
        return board.call("_signature", vslice![*snap]).to();
    }
    let mut keys = 0i64;
    for col in columns(board).iter_shared() {
        let key = col.get("key").unwrap_or_else(|| "".to_variant());
        keys = keys
            .wrapping_mul(31)
            .wrapping_add(i64::from(key.hash_u32()));
    }
    let id = obj(board, "kit").map_or(0, |kit| kit.instance_id().to_i64());
    let hidden = board.get("player_hidden").hash_u32() as i64;
    let parts = varray![
        i64::from(snap.to_variant().hash_u32()),
        keys,
        &board.get("group_by"),
        &board.get("sort_by"),
        &board.get("side_by_side"),
        &board.get("title_text"),
        &board.get("spectators_title"),
        id,
        hidden
    ];
    i64::from(parts.to_variant().hash_u32())
}
fn before(
    board: &mut Obj,
    a: &VarDictionary,
    b: &VarDictionary,
    key: &Variant,
    sort: &Callable,
    custom: bool,
) -> Ordering {
    if custom || sort.is_valid() {
        let mut compare = |left: &VarDictionary, right: &VarDictionary| {
            if custom {
                board.call("_before", vslice![*left, *right]).booleanize()
            } else {
                sort.call(vslice![*left, *right]).booleanize()
            }
        };
        if compare(a, b) {
            return Ordering::Less;
        }
        if compare(b, a) {
            return Ordering::Greater;
        }
        return Ordering::Equal;
    }
    let left = a.get(key).unwrap_or_else(|| 0i64.to_variant());
    let right = b.get(key).unwrap_or_else(|| 0i64.to_variant());
    let numeric = |v: &Variant| matches!(v.get_type(), VariantType::INT | VariantType::FLOAT);
    if numeric(&left) && numeric(&right) && float(&left) != float(&right) {
        return float(&right).total_cmp(&float(&left));
    }
    let name = |row: &VarDictionary| row.get("name").map_or_else(GString::new, |v| v.stringify());
    let cmp = name(a)
        .to_variant()
        .call("naturalnocasecmp_to", vslice![name(b)])
        .to::<i64>();
    cmp.cmp(&0)
}

fn rows(board: &mut Obj, snap: &VarDictionary) -> VarArray {
    let hooks = BOARD.own(board);
    if hooks & 16 != 0 {
        return board.call("rows", vslice![*snap]).to();
    }
    let mut rows = Vec::new();
    let you = snap.get("you").filter(|v| !v.is_nil());
    let decorate = board.get("decorate").to::<Callable>();
    if let Some(players) = snap
        .get("players")
        .and_then(|v| v.try_to::<AnyArray>().ok())
    {
        for raw in players.iter_shared() {
            let Ok(data) = raw.try_to::<VarDictionary>() else {
                continue;
            };
            let mut row = data.duplicate_shallow();
            if !row.contains_key("you") {
                let id = row.get("id").map_or_else(GString::new, |v| v.stringify());
                row.set("you", you.as_ref().is_some_and(|v| v.stringify() == id));
            }
            if decorate.is_valid() {
                decorate.call(vslice![row]);
            }
            rows.push(row);
        }
    }
    let key = board.get("sort_by");
    let sort = board.get("sort_with").to::<Callable>();
    rows.sort_by(|a, b| before(board, a, b, &key, &sort, hooks & 64 != 0));
    rows.into_iter().map(|row| row.to_variant()).collect()
}
fn teams(board: &mut Obj, snap: &VarDictionary) -> VarArray {
    if BOARD.own(board) & 32 != 0 {
        return board.call("teams", vslice![*snap]).to();
    }
    snap.get("teams")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .map_or_else(VarArray::new, |rows| {
            rows.iter_shared()
                .filter(|row| row.get_type() == VariantType::DICTIONARY)
                .collect()
        })
}
pub(super) fn redraw(board: &mut Obj) {
    if BOARD.own(board) & 4 != 0 {
        board.call("redraw", &[]);
        return;
    }
    if !flag(board, "_built") {
        return;
    }
    let snap = snapshot(board);
    let signature = signature(board, &snap);
    let Some(mut body) = obj(board, "_body").and_then(|n| n.try_cast::<Node>().ok()) else {
        return;
    };
    if signature == whole(board, "_drawn_sig") && body.get_child_count() > 0 {
        return;
    }
    board.set("_drawn_sig", &signature.to_variant());
    let rows = rows(board, &snap);
    let teams = teams(board, &snap);
    if let Some(mut update) = obj(board, "_update")
        && update::apply(&mut update, board, &snap, &rows, &teams)
    {
        return;
    }
    board.call("_harvest_rows", &[]);
    for mut child in body.get_children().iter_shared() {
        body.remove_child(&child);
        child.queue_free();
    }
    board.call("_redraw_body", vslice![snap, rows, teams]);
    let pool = board.get("_row_pool");
    for raw in pool.to::<AnyArray>().iter_shared() {
        if let Ok(mut spare) = raw.try_to::<Gd<Node>>() {
            spare.queue_free();
        }
    }
    pool.call("clear", &[]);
}
pub(super) fn sticky(board: &Obj) -> bool {
    if BOARDS.own(board) & 2 != 0 {
        return board.clone().call("is_sticky", &[]).booleanize();
    }
    obj(board, "_cursor")
        .and_then(|n| n.try_cast::<Node>().ok())
        .is_some_and(|n| n.is_in_group("gs_pointer_modal"))
}
pub(super) fn request(feed: &mut Obj, want: bool) {
    static LINK: Stock = Stock::new("gs_client_link_services.gd", &["want_scoreboard"]);
    if !LINK.extends(feed) || LINK.own(feed) != 0 {
        feed.call("want_scoreboard", vslice![want]);
        return;
    }
    feed.set("_scoreboard_held", &want.to_variant());
    if flag(feed, "_connected") {
        crate::server_frame::packets::reply(
            feed,
            &StringName::from("scoreboard.want"),
            vdict! {"open" => want,"paged" => true},
            0,
        );
    }
}
fn feed(board: &mut Obj, want: bool) {
    if let Some(mut feed) = obj(board, "_feed").filter(|f| f.has_method("want_scoreboard")) {
        request(&mut feed, want);
        if want && source(board).is_none() {
            let last = feed.get("scoreboard");
            if last.try_to::<VarDictionary>().is_ok_and(|v| !v.is_empty()) {
                board.set("snapshot", &last);
            }
        }
    }
}
pub(super) fn close(board: &mut Obj) {
    if BOARDS.own(board) & 8 != 0 {
        board.call("close", &[]);
        return;
    }
    if !flag(board, "visible") {
        return;
    }
    board.set("visible", &false.to_variant());
    if sticky(board)
        && let Some(mut cursor) = obj(board, "_cursor")
    {
        cursor::release(&mut cursor, board);
    }
    feed(board, false);
    board.emit_signal("closed", &[]);
}
fn open(board: &mut Obj) {
    if BOARDS.own(board) & 4 != 0 {
        board.call("open", &[]);
        return;
    }
    if flag(board, "visible") {
        if sticky(board) {
            close(board);
        }
        return;
    }
    board.set("visible", &true.to_variant());
    feed(board, true);
    pull(board);
    redraw(board);
    board.emit_signal("opened", &[]);
}

pub(super) fn press(board: &mut Obj) {
    let was = flag(board, "visible");
    open(board);
    if was {
        return;
    }
    let Ok(mut owner) = board.clone().try_cast::<Node>() else {
        return;
    };
    let Ok(mut script) = try_load::<Script>("res://addons/gs_menu/ui/gs_menu_scoreboard_hold.gd")
    else {
        return;
    };
    let Ok(hold) = script.call("new", &[]).try_to::<Gd<Node>>() else {
        return;
    };
    owner.add_child(&hold);
    board.connect_flags(
        "closed",
        &Callable::from_object_method(&hold, "queue_free"),
        ConnectFlags::ONE_SHOT,
    );
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimMenuScoreboard {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimMenuScoreboard {
    fn process(&mut self, delta: f64) {
        let mut board = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if !flag(&board, "visible") || source(&board).is_none() {
            return;
        }
        let elapsed = num(&board, "_since") + delta;
        if elapsed >= num(&board, "refresh_sec") {
            board.set("_since", &0f64.to_variant());
            pull(&mut board);
            redraw(&mut board);
        } else {
            board.set("_since", &elapsed.to_variant());
        }
    }
}
#[godot_api]
impl GSSimMenuScoreboard {
    #[func(gd_self)]
    fn redraw(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "redraw");
        redraw(&mut this.upcast());
    }
    #[func(gd_self)]
    fn open(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "open");
        open(&mut this.upcast());
    }
    #[func(gd_self)]
    fn close(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "close");
        close(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _pull(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_pull");
        pull(&mut this.upcast());
    }
    #[func(gd_self)]
    fn drawn_snapshot(this: Gd<Self>) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "drawn_snapshot");
        snapshot(&mut this.upcast())
    }
    #[func(gd_self)]
    fn visible_columns(this: Gd<Self>) -> Array<VarDictionary> {
        let _entered = crate::stock::entered(&this, "visible_columns");
        columns(&mut this.upcast())
    }
}
