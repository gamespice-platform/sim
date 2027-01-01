//! Update existing rows when the visible columns, teams and row counts are unchanged.
use super::*;
use godot::classes::Texture2D;

static UPDATE: Stock = Stock::new(
    "gs_menu_scoreboard_update.gd",
    &[
        "apply",
        "refill",
        "_same_avatar",
        "_shape_of",
        "_group",
        "_team_heads",
        "_rows_live",
    ],
);
static CELL: Stock = Stock::new(
    "gs_menu_scoreboard.gd",
    &[
        "_cell_text",
        "_cell_colour",
        "_cell_value",
        "format_value",
        "ping_colour",
        "_columns_sig",
        "_same_id",
        "_spectators_text",
    ],
);
fn field(row: &VarDictionary, key: &str) -> Variant {
    row.get(key).unwrap_or_default()
}
fn read_cell(board: &mut Obj, col: &VarDictionary, row: &VarDictionary) -> Variant {
    if CELL.own(board) & 4 != 0 {
        return board.call("_cell_value", vslice![*col, *row]);
    }
    let key = field(col, "key").stringify();
    row.get(&StringName::from(&key))
        .or_else(|| row.get(&key))
        .unwrap_or_default()
}
fn text(board: &mut Obj, col: &VarDictionary, row: &VarDictionary, value: &Variant) -> GString {
    let hooks = CELL.own(board);
    if hooks & 1 != 0 {
        return board.call("_cell_text", vslice![*col, *row]).stringify();
    }
    let kind = field(col, "kind").stringify();
    let mut text = if hooks & 8 != 0 {
        board
            .call("format_value", vslice![*col, *value, *row])
            .to_string()
    } else if let Ok(format) = field(col, "format").try_to::<Callable>() {
        format.call(vslice![*value, *row]).to_string()
    } else {
        let seconds = if value.is_nil() {
            -1
        } else {
            crate::net_glue::int(value)
        };
        match kind.to_string().as_str() {
            "ping" => {
                if seconds < 0 {
                    "-".into()
                } else {
                    seconds.to_string()
                }
            }
            "duration" => {
                if seconds < 0 {
                    "-".into()
                } else if seconds >= 3600 {
                    format!(
                        "{}:{:02}:{:02}",
                        seconds / 3600,
                        seconds / 60 % 60,
                        seconds % 60
                    )
                } else {
                    format!("{}:{:02}", seconds / 60, seconds % 60)
                }
            }
            "number" if value.is_nil() => "-".into(),
            "number" => {
                let n = float(value);
                if godot::global::is_equal_approx(n, n.round()) {
                    (n as i64).to_string()
                } else {
                    format!("{n:.1}")
                }
            }
            _ if value.is_nil() => String::new(),
            _ => value.to_string(),
        }
    };
    if field(col, "key").stringify() == "name" && field(row, "bot").booleanize() {
        text.push_str("  BOT");
    }
    GString::from(&text)
}
fn color(board: &mut Obj, col: &VarDictionary, row: &VarDictionary, value: &Variant) -> Color {
    let hooks = CELL.own(board);
    if hooks & 2 != 0 {
        return board.call("_cell_colour", vslice![*col, *row]).to();
    }
    let Some(palette) = obj(board, "kit").and_then(|kit| obj(&kit, "palette")) else {
        return Color::WHITE;
    };
    let key = if field(col, "kind").stringify() == "ping" {
        let ms = if value.is_nil() {
            -1
        } else {
            crate::net_glue::int(value)
        };
        if hooks & 16 != 0 {
            return board.call("ping_colour", vslice![ms]).to();
        }
        match ms {
            ..0 => "dim",
            0..60 => "hud_ahead",
            60..120 => "text",
            120..200 => "warn",
            _ => "danger",
        }
    } else if field(col, "key").stringify() == "name" && field(row, "you").booleanize() {
        "accent"
    } else {
        "text"
    };
    palette.get(key).to()
}

fn refill(
    update: &mut Obj,
    board: &mut Obj,
    panel: &mut Gd<Control>,
    row: &VarDictionary,
    cols: &Array<VarDictionary>,
) {
    if UPDATE.own(update) & 2 != 0 {
        update.call("refill", vslice![*board, *panel, *row]);
        return;
    }
    panel.set_meta("gs_row", &row.to_variant());
    let you = field(row, "you").booleanize();
    if panel
        .get_meta_ex("gs_you")
        .default(&false.to_variant())
        .done()
        .booleanize()
        != you
    {
        panel.set_meta("gs_you", &you.to_variant());
        if let Ok(style) = board
            .call("_row_box", vslice![you])
            .try_to::<Gd<godot::classes::StyleBox>>()
        {
            panel.add_theme_stylebox_override("panel", &style);
        }
    }
    let Some(mut line) = panel.get_child(0) else {
        return;
    };
    for (i, col) in cols.iter_shared().enumerate() {
        let Some(mut old) = line
            .get_child(i as i32)
            .and_then(|c| c.try_cast::<Control>().ok())
        else {
            continue;
        };
        let kind = field(&col, "kind").stringify();
        let value = read_cell(board, &col, row);
        if kind == "avatar" {
            let same = if UPDATE.own(update) & 4 != 0 {
                update
                    .call("_same_avatar", vslice![old, value])
                    .booleanize()
            } else if old.get_child_count() == 0 {
                value.try_to::<Gd<Texture2D>>().is_err()
            } else {
                old.get_child(0)
                    .is_some_and(|pic| pic.get("texture") == value)
            };
            if same {
                continue;
            }
        }
        if kind == "custom" || kind == "avatar" || !old.is_class("Label") {
            if let Ok(cell) = board
                .call("_cell", vslice![col, *row])
                .try_to::<Gd<Control>>()
            {
                if let Some(mut look) = obj(board, "_look") {
                    look.call("size_cell", vslice![cell, col]);
                }
                line.add_child(&cell);
                line.move_child(&cell, i as i32);
                line.remove_child(&old);
                old.queue_free();
            }
            continue;
        }
        let Ok(mut label) = old.try_cast::<Label>() else {
            continue;
        };
        let words = text(board, &col, row, &value);
        if label.get_text() != words {
            label.set_text(&words);
        }
        let tint = color(board, &col, row, &value);
        if label.get_theme_color("font_color") != tint {
            label.add_theme_color_override("font_color", tint);
        }
    }
}

fn group(update: &mut Obj, board: &mut Obj, all: &VarArray, teams: &VarArray, grouped: bool) {
    if UPDATE.own(update) & 16 != 0 {
        update.call("_group", vslice![*board, *all, *teams, grouped]);
        return;
    }
    let mut order = Array::<VarDictionary>::new();
    let mut counts = PackedInt32Array::new();
    let mut names = PackedStringArray::new();
    let custom = CELL.own(board) & 64 != 0;
    if !grouped {
        for raw in all.iter_shared() {
            order.push(&raw.to::<VarDictionary>());
        }
        counts.push(order.len() as i32);
    } else {
        let key = board.get("group_by");
        let mut used = vec![false; all.len()];
        for team in teams.iter_shared() {
            let id = team
                .to::<VarDictionary>()
                .get("id")
                .unwrap_or_else(|| "".to_variant());
            let start = order.len();
            for (i, raw) in all.iter_shared().enumerate() {
                let row = raw.to::<VarDictionary>();
                let side = row.get(&key).unwrap_or_else(|| "".to_variant());
                let matched = if custom {
                    board.call("_same_id", vslice![side, id]).booleanize()
                } else if side.get_type() == id.get_type() {
                    side == id
                } else {
                    side.stringify() == id.stringify()
                };
                if matched {
                    used[i] = true;
                    order.push(&row);
                }
            }
            counts.push((order.len() - start) as i32);
        }
        for (i, raw) in all.iter_shared().enumerate() {
            if !used[i] {
                let name = raw
                    .to::<VarDictionary>()
                    .get("name")
                    .unwrap_or_else(|| "?".to_variant());
                names.push(&name.stringify());
            }
        }
    }
    update.set("_order", &order.to_variant());
    update.set("_counts", &counts.to_variant());
    update.set("_names", &names.to_variant());
}

fn shape(
    update: &mut Obj,
    board: &mut Obj,
    cols: &Array<VarDictionary>,
    teams: &VarArray,
    grouped: bool,
) -> i64 {
    if UPDATE.own(update) & 8 != 0 {
        return update
            .call("_shape_of", vslice![*board, *teams, grouped])
            .to();
    }
    let mut keys = obj(board, "kit").map_or(0, |kit| kit.instance_id().to_i64());
    if CELL.own(board) & 32 != 0 {
        keys = board.call("_columns_sig", &[]).to();
    } else {
        for col in cols.iter_shared() {
            let key = col.get("key").unwrap_or_else(|| "".to_variant());
            let kind = col
                .get("kind")
                .unwrap_or_else(|| StringName::from("text").to_variant());
            keys = keys
                .wrapping_mul(31)
                .wrapping_add(i64::from(key.hash_u32()) * 7)
                .wrapping_add(i64::from(kind.hash_u32()));
        }
    }
    let names = update.get("_names").to::<PackedStringArray>();
    let size = board
        .clone()
        .try_cast::<Control>()
        .map_or(Vector2::ZERO, |node| node.get_viewport_rect().size);
    let mut parts = varray![
        keys,
        grouped,
        &board.get("side_by_side"),
        &board.get("flow_columns"),
        names.is_empty(),
        &update.get("_counts"),
        size
    ];
    for col in cols.iter_shared() {
        let entry = varray![
            &col.get("title").unwrap_or_else(|| "".to_variant()),
            &col.get("width").unwrap_or_else(|| 1f64.to_variant()),
            &col.get("align").unwrap_or_else(|| (-1i64).to_variant())
        ];
        parts.push(&entry.to_variant());
    }
    if grouped {
        for raw in teams.iter_shared() {
            let row = raw.to::<VarDictionary>();
            parts.push(&row.get("id").unwrap_or_else(|| "".to_variant()));
        }
    }
    i64::from(parts.to_variant().hash_u32())
}
fn forget(update: &mut Obj, shape: i64) {
    update.set("_shape", &shape.to_variant());
    for key in ["_blocks", "_heads"] {
        update.get(key).call("clear", &[]);
    }
    update.set("spectators", &Variant::nil());
}
fn headers(
    update: &mut Obj,
    board: &mut Obj,
    teams: &VarArray,
    order: &Array<VarDictionary>,
    counts: &PackedInt32Array,
) {
    if UPDATE.own(update) & 32 != 0 {
        update.call("_team_heads", vslice![*board, *teams]);
        return;
    }
    let mut from = 0;
    let blocks = update.get("_blocks").to::<Array<Gd<Control>>>();
    let heads = update.get("_heads");
    for (i, team) in teams.iter_shared().enumerate() {
        let end = from + counts.as_slice()[i] as usize;
        let mut members = VarArray::new();
        for j in from..end {
            members.push(&order.at(j).to_variant());
        }
        from = end;
        let Some(mut block) = blocks.get(i) else {
            continue;
        };
        let head = board
            .call("_team_head", vslice![team, members])
            .try_to::<Gd<Control>>()
            .ok();
        let old = heads
            .call("get", vslice![i as i64])
            .try_to::<Gd<Control>>()
            .ok();
        if old == head {
            continue;
        }
        if let Some(mut old) = old {
            block.remove_child(&old);
            old.queue_free();
        }
        if let Some(head) = head.as_ref() {
            block.add_child(head);
            block.move_child(head, 0);
        }
        heads.call("set", vslice![i as i64, head]);
    }
}

pub(super) fn apply(
    update: &mut Obj,
    board: &mut Obj,
    snap: &VarDictionary,
    all: &VarArray,
    teams: &VarArray,
) -> bool {
    if UPDATE.own(update) & 1 != 0 {
        return update
            .call("apply", vslice![*board, *snap, *all, *teams])
            .booleanize();
    }
    if !flag(board, "update_in_place")
        || !flag(board, "reuse_rows")
        || board.get("build_row").to::<Callable>().is_valid()
        || !board
            .clone()
            .try_cast::<Node>()
            .is_ok_and(|n| n.is_inside_tree())
    {
        forget(update, 0);
        return false;
    }
    let grouped = !teams.is_empty() && !board.get("group_by").stringify().is_empty();
    group(update, board, all, teams, grouped);
    let cols = columns(board);
    let shape = shape(update, board, &cols, teams, grouped);
    let counts = update.get("_counts").to::<PackedInt32Array>();
    let order = update.get("_order").to::<Array<VarDictionary>>();
    let live = board.get("_live_rows").to::<AnyArray>();
    let valid = if UPDATE.own(update) & 64 != 0 {
        update.call("_rows_live", vslice![*board]).booleanize()
    } else {
        live.len() == order.len()
            && live.iter_shared().all(|v| {
                v.try_to::<Gd<Control>>()
                    .is_ok_and(|n| !n.is_queued_for_deletion() && n.get_parent().is_some())
            })
    };
    if shape != whole(update, "_shape")
        || !valid
        || update.get("_blocks").to::<AnyArray>().len() != counts.len()
    {
        forget(update, shape);
        return false;
    }
    board.call("_draw_head", vslice![*snap]);
    if grouped {
        headers(update, board, teams, &order, &counts);
    }
    for (raw, row) in live.iter_shared().zip(order.iter_shared()) {
        if let Ok(mut panel) = raw.try_to::<Gd<Control>>() {
            refill(update, board, &mut panel, &row, &cols);
        }
    }
    if let Ok(mut label) = update.get("spectators").try_to::<Gd<Label>>() {
        let names = update.get("_names").to::<PackedStringArray>();
        let text = if CELL.own(board) & 128 != 0 {
            board.call("_spectators_text", vslice![names]).stringify()
        } else {
            GString::from(&format!(
                "{}:  {}",
                board.get("spectators_title").stringify(),
                names
                    .as_slice()
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        };
        label.set_text(&text);
    }
    true
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimScoreboardUpdate {}
#[godot_api]
impl GSSimScoreboardUpdate {
    #[func(gd_self)]
    fn apply(
        this: Gd<Self>,
        mut board: Obj,
        snap: VarDictionary,
        all: VarArray,
        team_list: VarArray,
    ) -> bool {
        let _entered = crate::stock::entered(&this, "apply");
        apply(&mut this.upcast(), &mut board, &snap, &all, &team_list)
    }
    #[func(gd_self)]
    fn refill(this: Gd<Self>, mut board: Obj, mut panel: Gd<Control>, row: VarDictionary) {
        let _entered = crate::stock::entered(&this, "refill");
        let cols = columns(&mut board);
        refill(&mut this.upcast(), &mut board, &mut panel, &row, &cols);
    }
}
