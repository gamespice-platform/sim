use super::*;
use crate::{game_frame::float, stock::Stock};
type Obj = Gd<Object>;
const PAD: Vector2 = Vector2::new(8., 2.);
fn accent() -> Color {
    Color::from_rgb(0.36, 0.78, 1.)
}
static HUD: Stock = Stock::new(
    "gs_timer_hud.gd",
    &["comparison_time", "detail_font_size", "_stats_line"],
);
static RUN: Stock = Stock::new("gs_timer_run.gd", &["time", "split_time", "is_running"]);
struct Fragment {
    text: GString,
    colour: Color,
    chip: bool,
    px: i32,
    face: Gd<Font>,
    size: Vector2,
}
impl Fragment {
    fn new(font: &Gd<Font>, text: impl AsRef<str>, px: i32, colour: Color, chip: bool) -> Self {
        let text = GString::from(text.as_ref());
        let mut size = Vector2::new(width(font, &text, px), height(font, px));
        if chip {
            size += PAD * 2.;
        }
        Self {
            text,
            colour,
            chip,
            px,
            face: font.clone(),
            size,
        }
    }
}

pub(super) fn reading(run: &mut Obj) -> f64 {
    if RUN.own(run) & 1 != 0 {
        return run.call("time", &[]).to();
    }
    ((num(run, "ticks") - num(run, "start_offset") + num(run, "end_offset"))
        * num(run, "tick_interval")
        * num(run, "time_scale"))
    .max(0.)
}
fn stage(view: &Control, run: Option<&mut Obj>, count: i64) -> (String, Color) {
    let reached = run.as_ref().map_or(0, |r| r.get("stage").to::<i64>());
    let mut label = format!("Stage {reached} / {count}");
    let detail = colour(view, "detail_colour");
    let Some(run) = run.filter(|_| reached > 0) else {
        return (label, detail);
    };
    let reference = view.get("stage_comparison").to::<VarDictionary>();
    let against = reference
        .get(reached)
        .or_else(|| reference.get(&GString::from(reached.to_string().as_str())))
        .map_or(0., |v| float(&v));
    if against <= 0. {
        return (label, detail);
    }
    let split = if RUN.own(run) & 2 != 0 {
        run.call("split_time", &[reached.to_variant()]).to::<f64>()
    } else {
        let Some(ticks) = run.get("splits").to::<VarDictionary>().get(reached) else {
            return (label, detail);
        };
        ((float(&ticks) - num(run, "start_offset"))
            * num(run, "tick_interval")
            * num(run, "time_scale"))
        .max(0.)
    };
    if split < 0. {
        return (label, detail);
    }
    let delta = split - against;
    label.push_str("  ");
    label.push_str(&time(delta, true));
    (
        label,
        colour(
            view,
            if delta < 0. {
                "ahead_colour"
            } else {
                "behind_colour"
            },
        ),
    )
}
fn stats(row: &VarDictionary) -> String {
    let mut parts = Vec::new();
    for key in ["jumps", "strafes"] {
        if let Some(v) = row.get(key) {
            parts.push(format!("{} {key}", float(&v) as i64));
        }
    }
    if let Some(v) = row.get("sync") {
        parts.push(format!("{:.0}% sync", float(&v) * 100.));
    }
    parts.join("  ")
}
fn rows(view: &mut Gd<Control>, font: &Gd<Font>, bold: &Gd<Font>) -> Vec<Vec<Fragment>> {
    let host = view.clone().upcast::<Object>();
    let hooks = HUD.own(&host);
    let mut run = obj(&host, "run");
    let clock_size = integer(view, "clock_size") as i32;
    let detail_size = integer(view, "detail_size") as i32;
    let small = if hooks & 2 != 0 {
        view.call("detail_font_size", &[]).to::<i32>()
    } else if detail_size > 0 {
        detail_size
    } else {
        ((clock_size as f32 * 0.52).round() as i32).max(9)
    };
    let face = if small >= clock_size { bold } else { font };
    let neutral = colour(view, "neutral_colour");
    let ahead = colour(view, "ahead_colour");
    let behind = colour(view, "behind_colour");
    let detail = colour(view, "detail_colour");
    let pb = num(&host, "personal_best");
    let wr = num(&host, "world_record");
    let field = |value: &str, ink: Color| Fragment::new(face, value, small, ink, true);
    let mut rows = Vec::new();
    let notice = view.get("notice").to::<GString>();
    if !notice.is_empty() {
        rows.push(vec![Fragment::new(
            face,
            notice.to_string(),
            small,
            neutral,
            false,
        )]);
    }
    if flag(view, "show_time") {
        let mut clock = Vec::new();
        let status = run.as_ref().map_or(0, |r| r.get("status").to::<i64>());
        if flag(view, "show_practice")
            && run
                .as_ref()
                .is_some_and(|r| r.get("used_checkpoints").booleanize())
        {
            clock.push(field("PRACTICE", behind));
        }
        let elapsed = run.as_mut().map_or(0., reading);
        let ink = match status {
            3 => ahead,
            2 => behind,
            _ => neutral,
        };
        clock.push(Fragment::new(
            bold,
            time(elapsed, false),
            clock_size,
            ink,
            false,
        ));
        if flag(view, "show_split")
            && run.as_mut().is_some_and(|r| {
                if RUN.own(r) & 4 != 0 {
                    r.call("is_running", &[]).booleanize()
                } else {
                    status == 1
                }
            })
        {
            let against = if hooks & 1 != 0 {
                view.call("comparison_time", &[]).to::<f64>()
            } else {
                match integer(view, "comparison") {
                    1 => pb,
                    2 => wr,
                    _ => 0.,
                }
            };
            if against > 0. {
                let delta = elapsed - against;
                clock.push(field(
                    &time(delta, true),
                    if delta < 0. { ahead } else { behind },
                ));
            }
        }
        rows.push(clock);
    }
    let mut details = Vec::new();
    if flag(view, "show_speed") {
        details.push(field(
            &format!("{:.0} u/s", num(&host, "speed") * 100.),
            neutral,
        ));
    }
    let count = integer(view, "stage_count");
    if flag(view, "show_stage") && count > 0 {
        let (text, ink) = stage(view, run.as_mut(), count);
        details.push(field(&text, ink));
    }
    if flag(view, "show_track")
        && let Some(run) = run
    {
        let track = run.get("track").to::<i64>();
        let mut name = match track {
            0 => "Main".to_owned(),
            1..=2147483647 => format!("Bonus {track}"),
            _ => format!("Track {track}"),
        };
        let style = view.get("style_name").to::<GString>();
        if !style.is_empty() {
            name.push_str(" · ");
            name.push_str(&style.to_string());
        }
        details.push(field(&name, detail));
    }
    let data = view.get("stats").to::<VarDictionary>();
    if flag(view, "show_stats") && !data.is_empty() {
        let label = if hooks & 4 != 0 {
            view.call("_stats_line", &[]).stringify().to_string()
        } else {
            stats(&data)
        };
        details.push(field(&label, detail));
    }
    if flag(view, "compact") {
        if !details.is_empty() {
            rows.push(details);
        }
    } else {
        rows.extend(details.into_iter().map(|item| vec![item]));
    }
    if flag(view, "show_standing") {
        let mut standing = Vec::new();
        if wr > 0. {
            standing.push(field(&format!("WR {}", time(wr, false)), detail));
        }
        if pb > 0. {
            standing.push(field(&format!("PB {}", time(pb, false)), detail));
        }
        let rank = integer(view, "rank");
        let total = integer(view, "rank_total");
        if rank > 0 && total > 0 {
            standing.push(field(
                &format!("#{rank} / {total}"),
                if rank == 1 { ahead } else { detail },
            ));
        }
        if !standing.is_empty() {
            rows.push(standing);
        }
    }
    rows
}

fn card(view: &mut Control, rect: Rect2) {
    let fill = colour(view, "panel_colour");
    if fill.a <= 0. {
        return;
    }
    let edge = theme(view, "plate_edge", Color { a: 0.3, ..accent() });
    let radius = number(view, "panel_radius");
    box_at(
        view,
        "_plate",
        rect,
        radius,
        fill,
        edge,
        i32::from(edge.a > 0.),
    );
    let accent = theme(view, "accent", accent());
    let w = (rect.size.x * 0.35).min(96.);
    let line = Rect2::new(
        rect.position + Vector2::RIGHT * (rect.size.x - w) * 0.5,
        Vector2::new(w, 3.),
    );
    box_at(view, "_accent_line", line, 1.5, accent, accent, 0);
}
/// Where a plate of this size sits for the view's `corner` and `margin`.
pub(super) fn plate_origin(view: &Control, plate: Vector2) -> Vector2 {
    let corner = integer(view, "corner");
    let margin = view.get("margin").to::<Vector2>();
    let space = view.get_size() - plate;
    Vector2::new(
        match corner % 3 {
            1 => space.x * 0.5,
            2 => space.x - margin.x,
            _ => margin.x,
        },
        if corner >= 3 {
            space.y - margin.y
        } else {
            margin.y
        },
    )
}
pub(super) fn layout(view: &mut Gd<Control>, draw: bool) -> Vector2 {
    let Some(font) = font(view) else {
        return Vector2::ZERO;
    };
    let bold = bold(view, &font);
    let rows = rows(view, &font, &bold);
    if rows.is_empty() {
        return Vector2::ZERO;
    }
    let padding = view.get("padding").to::<Vector2>();
    let spacing = number(view, "field_spacing");
    let gap = number(view, "line_spacing");
    let mut block = Vector2::new(0., gap * (rows.len() - 1) as f32);
    let sizes: Vec<_> = rows
        .iter()
        .map(|row| {
            let mut size = Vector2::new(spacing * row.len().saturating_sub(1) as f32, 0.);
            for part in row {
                size.x += part.size.x;
                size.y = size.y.max(part.size.y);
            }
            block.x = block.x.max(size.x);
            block.y += size.y;
            size
        })
        .collect();
    let plate = block + padding * 2.;
    if !draw {
        return plate;
    }
    let corner = integer(view, "corner");
    let origin = plate_origin(view, plate);
    card(view, Rect2::new(origin, plate));
    let mut edge = theme(view, "keycap_edge", Color { a: 0.5, ..accent() });
    edge.a *= 0.6;
    let fill = theme(view, "keycap", Color::from_rgba(0.11, 0.125, 0.16, 0.96));
    let mut y = origin.y + padding.y;
    for (row, size) in rows.into_iter().zip(sizes) {
        let mut x = origin.x + padding.x + (block.x - size.x) * (corner % 3) as f32 * 0.5;
        for part in row {
            let mut at = Vector2::new(
                x,
                y + size.y - part.face.get_descent_ex().font_size(part.px).done(),
            );
            if part.chip {
                let rect = Rect2::new(Vector2::new(x, y + (size.y - part.size.y) * 0.5), part.size);
                box_at(view, "_chip", rect, 6., fill, edge, 1);
                at = rect.position
                    + PAD
                    + Vector2::DOWN * part.face.get_ascent_ex().font_size(part.px).done();
            }
            view.draw_string_ex(&part.face, at, &part.text)
                .font_size(part.px)
                .modulate(part.colour)
                .done();
            x += part.size.x + spacing;
        }
        y += size.y + gap;
    }
    plate
}
