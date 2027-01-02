//! HUD control point and flag status. Read the mirrored objective state directly.
use super::*;
use crate::hud_piece::GSSimHudPiece;
use godot::classes::{ColorRect, Label, Label3D, ShaderMaterial};
static POINTS: Stock = Stock::new(
    "fc_hud_control_points.gd",
    &["present", "_show_rows", "_new_emblem"],
);
static VIEW: Stock = Stock::new("fc_cp_view.gd", &["present", "_build", "_paint"]);
static CAPTURE: Stock = Stock::new("gs_objective_capture.gd", &["progress", "progressing_team"]);
static HOLD: Stock = Stock::new("gs_objective_holdout.gd", &["leader", "remaining_for"]);
static FLAG: Stock = Stock::new("gs_objective_flag.gd", &["home_team"]);
fn cp(game: &Obj) -> bool {
    obj(game, "objectives").is_some_and(|o| o.get("layout").stringify().to_string() == "cp")
}
pub(super) fn items(game: &Obj) -> Vec<Obj> {
    obj(game, "objectives")
        .and_then(|o| obj(&o, "manager"))
        .and_then(|m| obj(&m, "objectives"))
        .and_then(|s| s.get("objectives").try_to::<AnyArray>().ok())
        .map_or_else(Vec::new, |rows| {
            rows.iter_shared().filter_map(|v| v.try_to().ok()).collect()
        })
}
pub(super) fn kind(point: &Obj) -> i64 {
    obj(point, "def").map_or(-1, |def| whole(&def, "kind"))
}
pub(super) fn home(point: &Obj) -> i64 {
    if FLAG.own(point) != 0 {
        return point.clone().call("home_team", &[]).to();
    }
    obj(point, "def").map_or(0, |def| whole(&def, "initial_team"))
}
fn capture(point: &Obj) -> (i64, f64) {
    let hooks = CAPTURE.own(point);
    let team = if hooks & 2 != 0 {
        point.clone().call("progressing_team", &[]).to()
    } else {
        whole(point, "_capturing_team")
    };
    let fraction = if hooks & 1 != 0 {
        point.clone().call("progress", &[]).to()
    } else if team <= 0 {
        0.
    } else {
        (1. - num(point, "_remaining") / num(point, "_total").max(1.)).clamp(0., 1.)
    };
    (team, fraction)
}
fn open(items: &[Obj], point: &Obj, def: &Obj, side: i64) -> bool {
    if whole(point, "owner_team") == side {
        return false;
    }
    let Some(raw) = def.get("requires_owned").to::<AnyDictionary>().get(side) else {
        return true;
    };
    let Ok(required) = raw.try_to::<AnyArray>() else {
        return false;
    };
    required.iter_shared().all(|id| {
        items.iter().any(|p| {
            whole(p, "owner_team") == side
                && obj(p, "def").is_some_and(|d| d.get("id").stringify() == id.stringify())
        })
    })
}
pub(super) fn rows(game: &Obj, items: &[Obj], setup: f64) -> Array<VarDictionary> {
    let mut rows = Array::new();
    if !cp(game) {
        return rows;
    }
    for p in items.iter().filter(|p| kind(p) == 0) {
        let Some(def) = obj(p, "def") else {
            continue;
        };
        let (capturing, progress) = capture(p);
        let locked = setup > 0. || !open(items, p, &def, 1) && !open(items, p, &def, 2);
        rows.push(&vdict!{"label"=>&def.get("label"),"owner"=>whole(p,"owner_team"),"capturing"=>capturing,"progress"=>progress,"locked"=>locked});
    }
    rows
}
fn progress(p: &Obj, def: &Obj) -> f64 {
    match whole(def, "kind") {
        0 => capture(p).1,
        1 => match whole(p, "state") {
            2 | 4 => (num(p, "_actor_ticks") / num(p, "_actor_total").max(1.)).clamp(0., 1.),
            3 => (1. - num(p, "_fuse_left") / num(def, "bomb_fuse_ticks").max(1.)).clamp(0., 1.),
            _ => 0.,
        },
        2 => (num(p, "distance") / num(p, "_total")).clamp(0., 1.),
        4 => {
            let mut required = whole(def, "rescue_required");
            if required <= 0 {
                required = crate::net_glue::len(&def.get("rescue_followers")) as i64;
            }
            if required <= 0 {
                0.
            } else {
                (num(p, "_rescued") / required as f64).clamp(0., 1.)
            }
        }
        _ => 0.,
    }
}
pub(super) fn line(game: &Obj, items: &[Obj]) -> String {
    if cp(game) || obj(game, "objectives").is_some_and(|o| obj(&o, "ctf").is_some()) {
        return String::new();
    }
    let mut parts = Vec::new();
    for p in items {
        let Some(def) = obj(p, "def") else {
            continue;
        };
        let mut name = def.get("label").stringify();
        if name.is_empty() {
            name = def.get("id").stringify();
        }
        let owner = whole(p, "owner_team");
        match kind(p) {
            5 => {
                let hooks = HOLD.own(p);
                let lead = if hooks & 1 != 0 {
                    p.clone().call("leader", &[]).to::<i64>()
                } else {
                    whole(p, "_leader")
                };
                if lead <= 0 {
                    parts.push(format!("{name} --"));
                    continue;
                }
                let left = if hooks & 2 != 0 {
                    p.clone().call("remaining_for", vslice![lead]).to::<i64>()
                } else {
                    p.get("clocks")
                        .to::<AnyDictionary>()
                        .get(lead)
                        .map_or_else(|| whole(&def, "holdout_ticks"), |v| v.to())
                };
                let seconds = left / whole(game, "tick_rate").max(1);
                parts.push(format!("{name} {}:{:02}", seconds / 60, seconds % 60));
            }
            3 => {
                let state = match whole(p, "state") {
                    1 => "CARR",
                    2 => "DROP",
                    _ => "HOME",
                };
                parts.push(format!("{name} {state}"));
            }
            _ if owner > 0 => parts.push(format!("{name}:{owner}")),
            _ => parts.push(format!("{name} {}%", (progress(p, &def) * 100.) as i64)),
        }
    }
    parts.join("  ")
}
pub(super) fn carried(hud: &Obj, flags: &[Obj]) -> String {
    if obj(hud, "game")
        .and_then(|game| obj(&game, "objectives"))
        .and_then(|o| obj(&o, "ctf"))
        .is_none()
    {
        return String::new();
    }
    let Some(player) = player(hud) else {
        return String::new();
    };
    let id = whole(&player, "player_id").to_string();
    for p in flags {
        if whole(p, "state") == 1 && p.get("carrier").stringify().to_string() == id {
            let team = crate::flag_view_parts::name_of(home(p));
            return format!("YOU HAVE THE {team} FLAG - TAKE IT TO YOUR BASE");
        }
    }
    String::new()
}
fn tint(team: i64) -> Color {
    match team {
        0 => Color::from_rgb(0.62, 0.86, 0.95),
        1 => Color::from_rgb(0.9, 0.24, 0.32),
        _ => Color::from_rgb(0.22, 0.5, 0.95),
    }
}
pub(super) fn show_points(cp: &mut Gd<Control>, rows: Array<VarDictionary>) {
    if POINTS.own(cp) & 1 != 0 {
        cp.call("present", vslice![rows]);
        return;
    }
    if cp.get("rows") == rows.to_variant() {
        return;
    }
    cp.set("rows", &rows.to_variant());
    cp.set_visible(!rows.is_empty());
    paint_points(cp);
}
fn paint_points(cp: &mut Gd<Control>) {
    if POINTS.own(cp) & 2 != 0 {
        cp.call("_show_rows", &[]);
        return;
    }
    let rows = cp.get("rows").to::<Array<VarDictionary>>();
    let mut emblems = cp.get("_emblems").to::<Array<Gd<ColorRect>>>();
    while emblems.len() < rows.len() {
        let Ok(emblem) = cp.call("_new_emblem", &[]).try_to::<Gd<ColorRect>>() else {
            return;
        };
        emblems.push(&emblem);
    }
    let middle = cp.get_size().x * 0.5;
    for (i, mut emblem) in emblems.iter_shared().enumerate() {
        emblem.set_visible(i < rows.len());
        let Some(row) = rows.get(i) else {
            continue;
        };
        let at = Vector2::new(
            middle + (i as f32 - (rows.len() as f32 - 1.) * 0.5) * 50.,
            23.,
        );
        let size = emblem.get_size();
        emblem.set_position(at - size * 0.5);
        let by = row.at("capturing").to::<i64>();
        let colour = tint(row.at("owner").to());
        let Some(mut mat) = emblem
            .get_material()
            .and_then(|m| m.try_cast::<ShaderMaterial>().ok())
        else {
            continue;
        };
        let capture = if by > 0 {
            tint(by).lightened(0.25)
        } else {
            colour
        };
        let amount = if by > 0 {
            crate::game_frame::float(&row.at("progress")).clamp(0., 1.)
        } else {
            0.
        };
        mat.set_shader_parameter("tint", &colour.to_variant());
        mat.set_shader_parameter("capture_tint", &capture.to_variant());
        mat.set_shader_parameter("progress", &amount.to_variant());
        mat.set_shader_parameter(
            "locked",
            &(if row.at("locked").booleanize() {
                1.
            } else {
                0.
            })
            .to_variant(),
        );
        if let Some(mut label) = emblem.get_child(0).and_then(|n| n.try_cast::<Label>().ok()) {
            label.set_text(&row.at("label").stringify());
            label.add_theme_color_override("font_color", colour.lightened(0.7));
        }
    }
}
pub(super) fn follow(game: &Obj, items: &[Obj]) {
    let Some(mut root) = obj(game, "objectives").and_then(|o| o.try_cast::<Node>().ok()) else {
        return;
    };
    let mut view = root.get_node_or_null("CpView");
    if !cp(game) || obj(&root.clone().upcast(), "manager").is_none() {
        if let Some(mut old) = view {
            old.set_name("CpViewGone");
            old.queue_free();
        }
        return;
    }
    if view.is_none() {
        let Some(mut script) = crate::fc_tick::global("res://game/fc_cp_view.gd") else {
            return;
        };
        let Ok(mut node) = script.call("new", &[]).try_to::<Gd<Node>>() else {
            return;
        };
        node.set_name("CpView");
        root.add_child(&node);
        view = Some(node);
    }
    let Some(mut view) = view else {
        return;
    };
    let hooks = VIEW.own(&view);
    if hooks & 1 != 0 {
        view.call("present", vslice![root.get("manager")]);
        return;
    }
    let line = items.iter().filter(|p| kind(p) == 0).collect::<Vec<_>>();
    let old = view.get("_line").to::<AnyArray>();
    if line.len() != old.len()
        || line
            .iter()
            .enumerate()
            .any(|(i, p)| p.to_variant() != old.at(i))
    {
        let mut source = VarArray::new();
        for p in &line {
            source.push(&p.to_variant());
        }
        view.call("_build_native_line", vslice![source]);
    }
    let marks = view.get("_marks").to::<AnyArray>();
    for (i, value) in marks.iter_shared().enumerate() {
        let Some(point) = line.get(i) else {
            break;
        };
        let mut mark = value.to::<VarArray>();
        let (by, amount) = capture(point);
        let state = Vector3::new(whole(point, "owner_team") as f32, by as f32, amount as f32);
        if mark.at(4) == state.to_variant() {
            continue;
        }
        mark.set(4, &state.to_variant());
        if hooks & 4 != 0 {
            view.call("_paint", vslice![mark, state]);
            continue;
        }
        let colour = if state.x > 0. {
            crate::flag_view_parts::color_of(state.x as i64)
        } else {
            tint(0)
        };
        let capture = if by > 0 {
            crate::flag_view_parts::color_of(by)
        } else {
            colour
        };
        mark.at(1)
            .to::<Gd<Label3D>>()
            .set_modulate(colour.lightened(0.6));
        let mut emblem = mark.at(2).to::<Gd<ShaderMaterial>>();
        emblem.set_shader_parameter("tint", &colour.to_variant());
        emblem.set_shader_parameter("capture_tint", &capture.to_variant());
        emblem.set_shader_parameter("progress", &(if by > 0 { amount } else { 0. }).to_variant());
        mark.at(3)
            .to::<Gd<ShaderMaterial>>()
            .set_shader_parameter("tint", &colour.to_variant());
    }
}
#[godot_api(secondary)]
impl GSSimHudPiece {
    /// Makes or refreshes the control point view of [param game], the node "CpView" under its objectives.
    #[func]
    fn follow_control_points(game: Obj) {
        follow(&game, &items(&game));
    }
    #[func(gd_self)]
    fn _show_rows(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_show_rows");
        paint_points(&mut this.upcast());
    }
    #[func(gd_self)]
    fn present_control_points(this: Gd<Self>, rows: Array<VarDictionary>) {
        show_points(&mut this.upcast(), rows);
    }
}
