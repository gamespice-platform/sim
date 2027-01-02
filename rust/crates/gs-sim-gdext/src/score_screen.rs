//! Score screen refresh and shared table layout.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{
    classes::{
        Control, Engine, Font, HBoxContainer, IControl, IHBoxContainer, InputEvent, Label,
        StyleBox, Texture2D, TextureRect, VBoxContainer,
    },
    prelude::*,
};
mod games;
type Obj = Gd<Object>;
static TABLE: Stock = Stock::new(
    "gs_table_view.gd",
    &[
        "_rebuild",
        "_make_cell",
        "_make_icon",
        "_tone_colour",
        "set_rows",
        "set_columns",
        "_make_row",
        "_ensure_grid",
    ],
);
static SCREEN: Stock = Stock::new(
    "gs_scoreboard_screen.gd",
    &["refresh", "_build", "_apply_look", "_show_count"],
);
#[derive(GodotClass)]
#[class(base=HBoxContainer,init)]
pub struct GSSimTableRow {
    base: Base<HBoxContainer>,
    hot: bool,
    rest: Option<Gd<StyleBox>>,
    over: Option<Gd<StyleBox>>,
}
#[godot_api]
impl IHBoxContainer for GSSimTableRow {
    fn draw(&mut self) {
        let box_style = self
            .rest
            .clone()
            .or_else(|| if self.hot { self.over.clone() } else { None });
        if let Some(style) = box_style {
            let size = self.base().get_size();
            self.base_mut()
                .draw_style_box(&style, Rect2::new(Vector2::ZERO, size));
        }
    }
}
#[godot_api]
impl GSSimTableRow {
    #[func]
    fn changed(&mut self, hot: bool) {
        crate::calls::hit("GSSimTableRow.changed");
        self.hot = hot;
        self.base_mut().queue_redraw();
    }
}
fn row(table: &mut Obj, header: bool, mine: bool) -> Gd<HBoxContainer> {
    let hooks = TABLE.own(table);
    let chip = if mine { obj(table, "_chip") } else { None };
    let hover = if header { None } else { obj(table, "_hover") };
    if hooks & 64 != 0 {
        let mut line = table.call("_make_row", &[]).to::<Gd<HBoxContainer>>();
        if !header {
            line.call("arm", vslice![chip, hover]);
        }
        return line;
    }
    let mut line = GSSimTableRow::new_alloc();
    {
        let mut bound = line.bind_mut();
        bound.rest = chip.and_then(|c| c.try_cast().ok());
        bound.over = hover.and_then(|c| c.try_cast().ok());
    }
    if line.bind().over.is_some() {
        line.set("mouse_filter", &1i64.to_variant());
        let redraw = Callable::from_object_method(&line, "changed");
        line.connect("mouse_entered", &redraw.bindv(&varray![true]));
        line.connect("mouse_exited", &redraw.bindv(&varray![false]));
    }
    line.add_theme_constant_override("separation", num(table, "column_gap") as i32);
    line.upcast()
}
fn tint(
    table: &mut Obj,
    column: &VarDictionary,
    row: &VarDictionary,
    value: &Variant,
    fallback: Color,
) -> Color {
    if TABLE.own(table) & 8 != 0 {
        return table
            .call("_tone_colour", vslice![*column, *row, *value, fallback])
            .to();
    }
    let Some(mut theme) = obj(table, "_look") else {
        return fallback;
    };
    match column
        .get("tone")
        .map(|t| t.stringify().to_string())
        .as_deref()
    {
        Some("team") => row
            .get("team_colour")
            .and_then(|t| t.try_to().ok())
            .unwrap_or(fallback),
        Some("ping") if matches!(value.get_type(), VariantType::INT | VariantType::FLOAT) => {
            static THEME: Stock = Stock::new("gs_ui_theme.gd", &["ping_colour"]);
            let ms = crate::game_frame::float(value);
            if !THEME.extends(&theme) || THEME.own(&theme) != 0 {
                return theme.call("ping_colour", vslice![ms]).to();
            }
            let key = if ms <= 60. {
                "tag_good"
            } else if ms <= 120. {
                "text"
            } else if ms <= 200. {
                "tag_warn"
            } else {
                "tag_error"
            };
            theme.get(key).to()
        }
        _ => fallback,
    }
}
fn icon(table: &mut Obj, value: &Variant, column: &VarDictionary) -> Gd<Control> {
    if TABLE.own(table) & 4 != 0 {
        return table.call("_make_icon", vslice![*value, *column]).to();
    }
    let side = column
        .get("size")
        .map_or(24., |v| crate::game_frame::float(&v)) as f32;
    let mut icon = TextureRect::new_alloc();
    icon.set_custom_minimum_size(Vector2::ONE * side);
    icon.set("expand_mode", &1i64.to_variant());
    icon.set("stretch_mode", &5i64.to_variant());
    icon.set("size_flags_horizontal", &4i64.to_variant());
    if let Ok(tex) = value.try_to::<Gd<Texture2D>>() {
        icon.set_texture(&tex);
    }
    icon.upcast()
}
fn cell(table: &mut Obj, text: GString, colour: Color, column: &VarDictionary) -> Gd<Control> {
    if TABLE.own(table) & 2 != 0 {
        return table
            .call("_make_cell", vslice![text, colour, *column])
            .to();
    }
    let mut label = Label::new_alloc();
    label.set_text(&text);
    label.add_theme_color_override("font_color", colour);
    if let Ok(font) = table.get("_font").try_to::<Gd<Font>>() {
        label.add_theme_font_override("font", &font);
    }
    label.set(
        "horizontal_alignment",
        &column.get("align").unwrap_or_else(|| 0i64.to_variant()),
    );
    let width = column
        .get("width")
        .map_or(1., |v| crate::game_frame::float(&v));
    label.set("clip_text", &(width > 0.).to_variant());
    label.set(
        "size_flags_horizontal",
        &(if width > 0. { 3i64 } else { 4i64 }).to_variant(),
    );
    if width > 0. {
        label.set("size_flags_stretch_ratio", &width.to_variant());
    }
    label.upcast()
}
fn rebuild(table: &mut Obj) {
    let hooks = TABLE.own(table);
    if hooks & 1 != 0 {
        table.call("_rebuild", &[]);
        return;
    }
    if hooks & 128 != 0 || obj(table, "_grid").is_none() {
        table.call("_ensure_grid", &[]);
    }
    let Some(mut grid) = obj(table, "_grid").and_then(|g| g.try_cast::<VBoxContainer>().ok())
    else {
        return;
    };
    for mut child in grid.get_children().iter_shared() {
        grid.remove_child(&child);
        child.queue_free();
    }
    let columns = table.get("columns").to::<Array<VarDictionary>>();
    if columns.is_empty() {
        return;
    }
    if table.get("show_header").booleanize() {
        let mut line = row(table, true, false);
        let colour = table.get("header_colour").to::<Color>();
        for column in columns.iter_shared() {
            let text = column
                .get("title")
                .map_or_else(GString::new, |v| v.stringify());
            line.add_child(&cell(table, text, colour, &column));
        }
        grid.add_child(&line);
    }
    let limit = table.get("max_rows").to::<i64>();
    let rows = table.get("_rows").to::<Array<VarDictionary>>();
    let n = if limit <= 0 {
        rows.len()
    } else {
        rows.len().min(limit as usize)
    };
    for entry in rows.iter_shared().take(n) {
        let mine = entry.get("highlight").is_some_and(|v| v.booleanize());
        let colour: Color = if mine {
            table.get("highlight_colour").to()
        } else {
            entry
                .get("colour")
                .unwrap_or_else(|| table.get("row_colour"))
                .to()
        };
        let mut line = row(table, false, mine);
        for column in columns.iter_shared() {
            let key = column
                .get("key")
                .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
            let value = entry.get(&key);
            let widget = if column.get("kind").is_some_and(|k| k.stringify() == "icon") {
                icon(table, &value.unwrap_or_default(), &column)
            } else {
                let value = value.unwrap_or_else(|| "".to_variant());
                let tone = tint(table, &column, &entry, &value, colour);
                cell(table, value.stringify(), tone, &column)
            };
            line.add_child(&widget);
        }
        grid.add_child(&line);
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimTableNode {
    base: Base<Control>,
}
#[godot_api]
impl GSSimTableNode {
    #[func(gd_self)]
    fn _rebuild(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_rebuild");
        rebuild(&mut this.upcast());
    }
    #[func(gd_self)]
    fn set_rows(this: Gd<Self>, rows: Array<VarDictionary>) {
        let mut table = this.upcast::<Object>();
        table.set("_rows", &rows.to_variant());
        rebuild(&mut table);
    }
    #[func(gd_self)]
    fn set_columns(this: Gd<Self>, columns: Array<VarDictionary>) {
        let mut table = this.upcast::<Object>();
        table.set("columns", &columns.to_variant());
        rebuild(&mut table);
    }
}
fn refresh(screen: &mut Obj) {
    let hooks = SCREEN.own(screen);
    if hooks & 1 != 0 {
        screen.call("refresh", &[]);
        return;
    }
    screen.set("_since", &0.0.to_variant());
    if hooks & 2 != 0 || obj(screen, "table").is_none() {
        screen.call("_build", &[]);
    }
    let Some(mut table) = obj(screen, "table") else {
        return;
    };
    if let Some(mut title) = obj(screen, "_title").and_then(|t| t.try_cast::<Label>().ok()) {
        let text = screen.get("title_text").to::<GString>();
        if title.get_text() != text {
            title.set_text(&text);
        }
    }
    let look = screen.get("look");
    if hooks & 4 != 0 || look.is_nil() || look != screen.get("_applied") {
        screen.call("_apply_look", &[]);
    }
    let columns = screen.get("columns").to::<Array<VarDictionary>>();
    let stock = TABLE.extends(&table);
    if !columns.is_empty() {
        if !stock || TABLE.own(&table) & 32 != 0 {
            table.call("set_columns", vslice![columns]);
        } else {
            table.set("columns", &columns.to_variant());
        }
    }
    let callback = screen.get("row_fn").to::<Callable>();
    let raw = if callback.is_valid() {
        callback
            .callv(&varray![])
            .try_to::<godot::builtin::AnyArray>()
            .ok()
    } else {
        None
    };
    let Some(raw) = raw else {
        // No new rows: the columns set above still have to be drawn.
        if !columns.is_empty() && stock && TABLE.own(&table) & 32 == 0 {
            rebuild(&mut table);
        }
        return;
    };
    let mut rows = Array::<VarDictionary>::new();
    for value in raw.iter_shared() {
        if let Ok(row) = value.try_to::<VarDictionary>() {
            rows.push(&row);
        }
    }
    let count = rows.len() as i64;
    if !stock || TABLE.own(&table) & 16 != 0 {
        table.call("set_rows", vslice![rows]);
    } else {
        table.set("_rows", &rows.to_variant());
        rebuild(&mut table);
    }
    if hooks & 8 != 0 {
        screen.call("_show_count", vslice![count]);
    } else if count != screen.get("_counted").to::<i64>() {
        screen.set("_counted", &count.to_variant());
        screen.emit_signal("_count_changed", vslice![count]);
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimScreenNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimScreenNode {
    fn unhandled_key_input(&mut self, event: Gd<InputEvent>) {
        let control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        games::search(control, event);
    }
    fn process(&mut self, delta: f64) {
        let mut screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if !SCREEN.extends(&screen) {
            games::process(&mut screen, delta);
            return;
        }
        if Engine::singleton().is_editor_hint() || !screen.get("visible").booleanize() {
            return;
        }
        let since = num(&screen, "_since") + delta;
        screen.set("_since", &since.to_variant());
        if since >= num(&screen, "refresh_sec") {
            refresh(&mut screen);
        }
    }
}
#[godot_api]
impl GSSimScreenNode {
    #[func(gd_self)]
    fn refresh_scoreboard(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "refresh");
        refresh(&mut this.upcast());
    }
}
