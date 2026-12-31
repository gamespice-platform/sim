use crate::game_frame::num;
use crate::stock::Stock;
use godot::classes::{Control, Time};
use godot::prelude::*;

pub(super) static FEED: Stock =
    Stock::new("gs_feed_view.gd", &["expire", "_is_fading", "opacity_of"]);

pub(super) fn expire(feed: &mut Gd<Control>, now: i64) -> i64 {
    let life = num(&feed.clone().upcast(), "lifetime_sec");
    if feed.get("hold").booleanize() || life <= 0.0 {
        return 0;
    }
    let mut lines = feed.get("_lines").to::<Array<VarDictionary>>();
    let limit = (life * 1000.0) as i64;
    let mut count = 0;
    while let Some(oldest) = lines.get(0) {
        if now - oldest.at("at_ms").to::<i64>() < limit {
            break;
        }
        lines.remove(0);
        feed.emit_signal("line_expired", &[oldest.to_variant()]);
        count += 1;
    }
    if count > 0 {
        feed.queue_redraw();
    }
    count
}

pub(super) fn frame(feed: &mut Gd<Control>) {
    let now = Time::singleton().get_ticks_msec() as i64;
    let hooks = FEED.own(feed);
    let removed = if hooks & 1 != 0 {
        feed.call("expire", &[now.to_variant()]).to::<i64>()
    } else {
        expire(feed, now)
    };
    if removed != 0 {
        return;
    }
    let fading = if hooks & 2 != 0 {
        feed.call("_is_fading", &[now.to_variant()]).booleanize()
    } else {
        let life = num(&feed.clone().upcast(), "lifetime_sec");
        let fade = num(&feed.clone().upcast(), "fade_sec");
        !feed.get("hold").booleanize()
            && life > 0.0
            && fade > 0.0
            && feed
                .get("_lines")
                .to::<Array<VarDictionary>>()
                .get(0)
                .is_some_and(|line| {
                    now - line.at("at_ms").to::<i64>() >= ((life - fade) * 1000.0) as i64
                })
    };
    if fading {
        feed.queue_redraw();
    }
}

pub(super) fn draw(feed: &mut Gd<Control>) {
    use godot::global::HorizontalAlignment;
    let Some(font) = feed.get_theme_default_font() else {
        return;
    };
    let lines = feed.get("_lines").to::<Array<VarDictionary>>();
    if lines.is_empty() {
        return;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    let size = feed.get_theme_default_font_size();
    let height = num(&feed.clone().upcast(), "line_height") as f32;
    let step = height + num(&feed.clone().upcast(), "line_gap") as f32;
    let fade = num(&feed.clone().upcast(), "fade_sec");
    let life = num(&feed.clone().upcast(), "lifetime_sec");
    let hold = feed.get("hold").booleanize();
    let newest = feed.get("newest_last").booleanize();
    let alignment = feed.get("alignment").to::<HorizontalAlignment>();
    let outline = feed.get("outline_size").to::<i32>();
    let edge = crate::hud_piece::ink::themed(feed, "outline_colour", "ink");
    let text = crate::hud_piece::ink::theme(feed, "text");
    let custom = FEED.own(feed) & 4 != 0;
    for (index, line) in lines.iter_shared().enumerate() {
        let alpha = if custom {
            feed.call("opacity_of", vslice![line, now]).to::<f64>()
        } else if hold || fade <= 0. || life <= 0. {
            1.
        } else {
            ((life - (now - line.at("at_ms").to::<i64>()) as f64 * 0.001) / fade).clamp(0., 1.)
        } as f32;
        if alpha <= 0. {
            continue;
        }
        let row = if newest {
            index
        } else {
            lines.len() - 1 - index
        };
        let y = row as f32 * step + height;
        let parts = line.at("parts").to::<godot::builtin::AnyArray>();
        let mut spans = Vec::with_capacity(parts.len());
        let mut width = 0.;
        for part in parts.iter_shared() {
            let Ok(part) = part.try_to::<VarDictionary>() else {
                continue;
            };
            let Some(words) = part
                .get("text")
                .map(|v| v.stringify())
                .filter(|v| !v.is_empty())
            else {
                continue;
            };
            let mut colour = part
                .get("colour")
                .and_then(|v| v.try_to::<Color>().ok())
                .filter(|c| c.a > 0.)
                .unwrap_or(text);
            colour.a *= alpha;
            let measured = font.get_string_size_ex(&words).font_size(size).done().x;
            width += measured;
            spans.push((words, colour, measured));
        }
        let mut x = match alignment {
            HorizontalAlignment::RIGHT => feed.get_size().x - width,
            HorizontalAlignment::CENTER => (feed.get_size().x - width) * 0.5,
            _ => 0.,
        };
        for (words, colour, advance) in spans {
            let at = Vector2::new(x, y);
            if outline > 0 {
                let mut ink = edge;
                ink.a *= alpha;
                feed.draw_string_outline_ex(&font, at, &words)
                    .font_size(size)
                    .size(outline)
                    .modulate(ink)
                    .done();
            }
            feed.draw_string_ex(&font, at, &words)
                .font_size(size)
                .modulate(colour)
                .done();
            x += advance;
        }
    }
}
