// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use crate::game_frame::num;
use godot::classes::{Button, IButton, IControl, INode, StyleBoxFlat};

fn seconds() -> f64 {
    Time::singleton().get_ticks_msec() as f64 / 1000.
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimMenuScreenNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimMenuScreenNode {
    fn process(&mut self, _delta: f64) {
        let screen = self.to_gd().upcast::<Object>();
        let Some(mut toast) = obj(&screen, "_toast").and_then(|n| n.try_cast::<Label>().ok())
        else {
            return;
        };
        if !toast.get_text().is_empty() && seconds() > num(&screen, "_toast_until") {
            toast.set_text("");
        }
    }
}
#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimMenuStatsPanelNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimMenuStatsPanelNode {
    fn process(&mut self, _delta: f64) {
        let mut panel = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if !panel.is_visible() {
            return;
        }
        let mut owner = panel.clone().upcast::<Object>();
        let until = num(&owner, "_until");
        if until <= 0. || seconds() < until {
            return;
        }
        static PANEL: Stock = Stock::new("gs_menu_stats_panel.gd", &["close", "_ask"]);
        let hooks = PANEL.own(&owner);
        if hooks & 1 != 0 {
            owner.call("close", &[]);
            return;
        }
        if hooks & 2 != 0 {
            owner.call("_ask", vslice![false]);
        } else if let Some(mut feed) =
            obj(&owner, "feed").filter(|f| f.has_method("want_scoreboard"))
        {
            scoreboard::request(&mut feed, false);
        }
        panel.hide();
    }
}
fn key(col: &VarDictionary) -> StringName {
    StringName::from(&col.get_or_nil("key").stringify())
}
fn intact(stats: &Obj, board: &Obj) -> bool {
    let keys = stats.get("_keys").to::<Array<StringName>>();
    let cols = board.get("columns").to::<Array<VarDictionary>>();
    keys.iter_shared()
        .all(|k| cols.iter_shared().any(|c| key(&c) == k))
}
fn sync(stats: &mut Obj) {
    let Some(mut board) = obj(stats, "board") else {
        return;
    };
    let snapshot = board.get("snapshot");
    stats.set("_seen", &snapshot);
    let listed = if flag(stats, "enabled") {
        snapshot
            .to::<VarDictionary>()
            .get("stat_columns")
            .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
            .unwrap_or_else(crate::any_dict::no_array)
    } else {
        crate::any_dict::no_array()
    };
    let signature = listed.to_variant().stringify();
    if stats.get("_signature").to::<GString>() == signature && intact(stats, &board) {
        return;
    }
    let mut keys = stats.get("_keys").to::<Array<StringName>>();
    let mut cols = board.get("columns").to::<Array<VarDictionary>>();
    for old in keys.iter_shared() {
        let index = cols.iter_shared().position(|col| key(&col) == old);
        if let Some(i) = index {
            cols.remove(i);
        }
    }
    keys.clear();
    stats.set("_signature", &signature.to_variant());
    for entry in listed
        .iter_shared()
        .filter_map(|v| v.try_to::<VarDictionary>().ok())
    {
        let mode = entry.get_or_nil("column").stringify();
        if mode == "hidden" {
            continue;
        }
        let name = StringName::from(&format!("lt_{}", key(&entry)));
        let title = entry
            .get("title")
            .map_or_else(|| GString::from(&name), |v| v.stringify());
        let col = vdict! {"key" => &name,"title" => &title,"kind" => &StringName::from("text"),"hidden" => mode!="default"};
        let existing = cols.iter_shared().position(|c| key(&c) == name);
        if let Some(i) = existing {
            cols.set(i, &col);
        } else {
            let before = cols
                .iter_shared()
                .position(|c| key(&c) == "ping")
                .unwrap_or(cols.len());
            cols.insert(before, &col);
        }
        keys.push(&name);
    }
    if flag(&board, "visible") {
        scoreboard::redraw(&mut board);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimMenuStatsNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimMenuStatsNode {
    fn process(&mut self, _delta: f64) {
        let mut stats = self.to_gd().upcast::<Object>();
        let Some(board) = obj(&stats, "board").filter(|b| flag(b, "visible")) else {
            return;
        };
        if !godot::global::is_same(&board.get("snapshot"), &stats.get("_seen"))
            || !intact(&stats, &board)
        {
            stats.call_deferred("stock_sync", &[]);
        }
    }
}
#[godot_api]
impl GSSimMenuStatsNode {
    #[func(gd_self)]
    fn stock_sync(this: Gd<Self>) {
        sync(&mut this.upcast());
    }
}
#[derive(GodotClass)]
#[class(base=Button,init)]
pub struct GSSimMenuSwitchNode {
    base: Base<Button>,
}
fn tint(mut c: Color, alpha: f32) -> Color {
    c.a = alpha;
    c
}
fn style(fill: Color, radius: i32, edge: Color, width: i32) -> Gd<StyleBoxFlat> {
    let mut style = StyleBoxFlat::new_gd();
    style.set_bg_color(fill);
    style.set_corner_radius_all(radius);
    style.set_corner_detail(6);
    style.set_anti_aliased(true);
    if width > 0 {
        style.set_border_color(edge);
        style.set_border_width_all(width);
    }
    style
}
#[godot_api]
impl IButton for GSSimMenuSwitchNode {
    fn process(&mut self, delta: f64) {
        let mut button = self.to_gd().upcast::<Button>();
        let goal = if button.is_pressed() { 1. } else { 0. };
        let t = button.get("_t").to::<f64>();
        if (goal - t).abs() > 0.00001 {
            button.set(
                "_t",
                &(t + (goal - t).clamp(-delta * 9., delta * 9.)).to_variant(),
            );
            button.queue_redraw();
        }
    }
    fn draw(&mut self) {
        let mut button = self.to_gd().upcast::<Button>();
        let Some(p) = obj(&button.clone().upcast(), "kit").and_then(|kit| obj(&kit, "palette"))
        else {
            return;
        };
        let text = p.get("text").to::<Color>();
        let track = button.get("_track").to::<Vector2>();
        let size = button.get_size();
        let rect = Rect2::new(
            Vector2::new(size.x - track.x, (size.y - track.y) * 0.5),
            track,
        );
        let t = button.get("_t").to::<f32>();
        let eased = t * t * (3. - 2. * t);
        let disabled = button.is_disabled();
        let fill = if disabled {
            tint(text, 0.05)
        } else {
            tint(text, 0.12).lerp(p.get("accent_deep").to(), eased as f64)
        };
        let radius = (track.y * 0.5) as i32;
        let edge = if button.is_hovered() && !disabled {
            1
        } else {
            0
        };
        button.draw_style_box(&style(fill, radius, tint(text, 0.18), edge), rect);
        if button.has_focus() {
            let ring = style(
                Color::TRANSPARENT_BLACK,
                radius + 3,
                tint(p.get("accent").to(), 0.6),
                2,
            );
            button.draw_style_box(&ring, rect.grow(3.));
        }
        let r = track.y * 0.5 - 3.;
        let middle = rect.position
            + Vector2::new(track.y * 0.5 + (track.x - track.y) * eased, track.y * 0.5);
        let knob = if disabled { p.get("dim").to() } else { text };
        button.draw_circle(middle + Vector2::DOWN, r, tint(Color::BLACK, 0.25));
        button.draw_circle(middle, r, knob);
    }
}
