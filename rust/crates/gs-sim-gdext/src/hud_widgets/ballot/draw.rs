//! One draw of the ballot. Measure labels only in the space left by the
//! voters on that row, then paint moving avatars over the whole panel.
use super::{BALLOT, Panel, now, num, obj};
use godot::classes::{Font, Os, StyleBoxFlat, Texture2D};
use godot::global::HorizontalAlignment;
use godot::prelude::*;
use std::f32::consts::TAU;

type Obj = Gd<Object>;
fn width(font: &Gd<Font>, text: &GString, size: i32) -> f32 {
    font.get_string_size_ex(text).font_size(size).done().x
}
fn fit(font: &Gd<Font>, text: &GString, room: f32, size: i32) -> GString {
    if room <= 0. {
        return GString::new();
    }
    if width(font, text, size) <= room {
        return text.clone();
    }
    let mut short = text.to_string();
    while short.chars().count() > 1
        && width(font, &GString::from(&format!("{short}…")), size) > room
    {
        short.pop();
    }
    GString::from(&format!("{}…", short.trim()))
}
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn text(
    panel: &Panel,
    font: &Gd<Font>,
    at: Vector2,
    words: &GString,
    alignment: HorizontalAlignment,
    room: f32,
    size: i32,
    colour: Color,
) {
    panel
        .draw_string_ex(font, at, words)
        .alignment(alignment)
        .width(room)
        .font_size(size)
        .modulate(colour)
        .done();
}
fn hint(panel: &Panel, count: usize) -> GString {
    let keys = if count > 1 {
        format!("1-{}", count.min(10))
    } else {
        "1".into()
    };
    let pointer = Os::singleton().get_keycode_string(panel.get("pointer_key").to());
    let active = panel.get("_pointer").booleanize();
    GString::from(&match panel.get("_input_mode").to_string().as_str() {
        "numbers" => format!("Press {keys} to vote"),
        "pointer" if active => "Click to vote".into(),
        "pointer" => format!("Press {pointer}, then click to vote"),
        _ if active => format!("Press {keys}, or click"),
        _ => format!("Press {keys} · {pointer} to use the mouse"),
    })
}
fn initial(panel: &mut Panel, voter: &GString, custom: bool) -> GString {
    let name = if custom {
        panel
            .call("_name_of", vslice![*voter])
            .to::<GString>()
            .to_string()
    } else {
        let name = panel
            .get("_people")
            .to::<VarDictionary>()
            .get(voter)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .and_then(|row| row.get("name"))
            .and_then(|v| v.try_to_relaxed::<GString>().ok())
            .unwrap_or_default();
        let clean:String=name.to_string().chars().filter(|ch| !matches!(*ch,'\0'..='\u{1f}'|'\u{7f}'|'\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}')).collect();
        if clean.trim().is_empty() {
            voter
                .to_string()
                .replacen("u", "", usize::from(voter.to_string().starts_with('u')))
        } else {
            clean.trim().to_owned()
        }
    };
    GString::from(
        &name
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect::<String>())
            .unwrap_or_default(),
    )
}
fn avatar(
    panel: &mut Panel,
    theme: &Obj,
    font: &Gd<Font>,
    id: &GString,
    at: Vector2,
    size: f32,
    hooks: u32,
) {
    if hooks & 4096 != 0 {
        panel.call("_draw_avatar", vslice![*id, at, *font]);
        return;
    }
    let r = size * 0.5;
    let texture = panel
        .get("_textures")
        .to::<VarDictionary>()
        .get(id)
        .and_then(|v| v.try_to::<Gd<Texture2D>>().ok());
    if let Some(tex) = texture {
        let mut points = PackedVector2Array::new();
        let mut uv = PackedVector2Array::new();
        for i in 0..24 {
            let a = TAU * i as f32 / 24.;
            let unit = Vector2::new(a.cos(), a.sin());
            points.push(at + unit * r);
            uv.push(Vector2::new(0.5, 0.5) + unit * 0.5);
        }
        panel
            .draw_colored_polygon_ex(&points, Color::WHITE)
            .uvs(&uv)
            .texture(&tex)
            .done();
    } else {
        let hue = (id.to_variant().hash_u32() as f64 * 0.6180339887).fract();
        panel.draw_circle(at, r, Color::from_hsv(hue, 0.55, 0.8));
        let letters = initial(panel, id, hooks & 8192 != 0);
        let px = (size * 0.55) as i32;
        text(
            panel,
            font,
            at + Vector2::new(-r, px as f32 * 0.36),
            &letters,
            HorizontalAlignment::CENTER,
            size,
            px,
            Color::WHITE,
        );
    }
    let edge = if id == &panel.get("local_voter").stringify() {
        "accent"
    } else {
        "background"
    };
    panel
        .draw_arc_ex(at, r, 0., TAU, 24, theme.get(edge).to())
        .width(2.)
        .done();
}
pub(in crate::hud_widgets) fn draw(panel: &mut Panel) {
    let hooks = BALLOT.own(panel);
    let theme = if hooks & 256 != 0 {
        panel.call("_theme", &[]).try_to().ok()
    } else {
        obj(&panel.clone().upcast(), "ui_theme")
    };
    let Some(theme) = theme else { return };
    let Some(font) = theme
        .get("font")
        .try_to::<Gd<Font>>()
        .ok()
        .or_else(|| panel.get_theme_default_font())
    else {
        return;
    };
    let fs = theme.get("font_size").to::<i32>();
    let pad = num(&theme, "padding") as f32;
    let corner = num(&theme, "corner") as i32;
    let accent = theme.get("accent").to::<Color>();
    let ink = theme.get("text").to::<Color>();
    let dim = theme.get("text_dim").to::<Color>();
    let good = theme.get("good").to::<Color>();
    let mut border = StyleBoxFlat::new_gd();
    border.set_bg_color(theme.get("background").to());
    border.set_border_color(theme.get("outline").to());
    border.set_border_width_all(num(&theme, "border") as i32);
    border.set_corner_radius_all(corner);
    let draw_style_box_now = Rect2::new(Vector2::ZERO, panel.get_size());
    panel.draw_style_box(&border, draw_style_box_now);
    let open = panel.get("_open").booleanize();
    let winner = panel.get("_winner").stringify();
    let title = panel.get("_title").stringify();
    let options = panel.get("_options").to::<Array<VarDictionary>>();
    let size = theme.get("heading_size").to::<i32>();
    let room = num(&panel.clone().upcast(), "panel_width") as f32 - pad * 2.;
    let y = pad + size as f32;
    let mut available = room;
    if open {
        let left = if hooks & 1024 != 0 {
            panel.call("seconds_left", &[]).to::<f64>().ceil() as i64
        } else {
            ((panel.get("_deadline_ms").to::<i64>() - now()).max(0) + 999) / 1000
        };
        let clock = GString::from(&format!("{}:{:02}", left / 60, left % 60));
        available -= width(&font, &clock, size) + 12.;
        text(
            panel,
            &font,
            Vector2::new(pad, y),
            &clock,
            HorizontalAlignment::RIGHT,
            room,
            size,
            if left <= 5 {
                theme.get("danger").to()
            } else {
                accent
            },
        );
        let hint = if hooks & 512 != 0 {
            panel.call("_hint", &[]).stringify()
        } else {
            hint(panel, options.len())
        };
        text(
            panel,
            &font,
            Vector2::new(pad, y + fs as f32 + 8.),
            &hint,
            HorizontalAlignment::LEFT,
            room,
            fs - 2,
            dim,
        );
    } else if !winner.is_empty() {
        text(
            panel,
            &font,
            Vector2::new(pad, y + fs as f32 + 8.),
            &GString::from(&format!("{winner} won")),
            HorizontalAlignment::LEFT,
            room,
            fs,
            good,
        );
    }
    let mut px = size;
    while px > fs && width(&font, &title, px) > available {
        px -= 1;
    }
    text(
        panel,
        &font,
        Vector2::new(pad, y),
        &fit(&font, &title, available, px),
        HorizontalAlignment::LEFT,
        -1.,
        px,
        ink,
    );
    let voters = panel.get("_voters").to::<VarDictionary>();
    let local = panel.get("local_voter").stringify();
    let mine = if local.is_empty() {
        -1
    } else {
        voters.get(&local).map_or(-1, |v| v.to::<i64>())
    };
    let numbered = if hooks & 4 != 0 {
        panel.call("allows_numbers", &[]).booleanize()
    } else {
        panel.get("_input_mode").to_string() != "pointer"
    };
    let avatar_size = num(&panel.clone().upcast(), "avatar_size") as f32;
    let hover = panel.get("_hover").to::<i64>();
    let rows = panel.get("_row_rects").to::<Array<Rect2>>();
    let mut counts = vec![0; rows.len()];
    for (_, id) in voters.iter_shared() {
        if let Some(slot) = counts.get_mut(id.to::<i64>() as usize) {
            *slot += 1;
        }
    }
    for (index, rect) in rows.iter_shared().enumerate() {
        let Some(option) = options.get(index) else {
            break;
        };
        let label = option.at("label").stringify();
        let mut row = StyleBoxFlat::new_gd();
        row.set_corner_radius_all(corner);
        row.set_bg_color(
            theme
                .get(if index as i64 == hover {
                    "surface_hover"
                } else {
                    "surface"
                })
                .to(),
        );
        if !open && !winner.is_empty() && label == winner {
            row.set_border_width_all(2);
            row.set_border_color(good);
        } else if index as i64 == mine {
            row.set_border_width_all(2);
            row.set_border_color(accent);
        }
        panel.draw_style_box(&row, rect);
        let y = rect.position.y + rect.size.y * 0.5 + fs as f32 * 0.35;
        let digit = if numbered {
            GString::from(&((index + 1) % 10).to_string())
        } else {
            GString::from("•")
        };
        text(
            panel,
            &font,
            Vector2::new(rect.position.x + 8., y),
            &digit,
            HorizontalAlignment::LEFT,
            20.,
            fs,
            accent,
        );
        let count = counts[index];
        let strip = if hooks & 2048 != 0 {
            panel.call("_strip_left", vslice![index as i64]).to::<f64>() as f32
        } else if count == 0 {
            rect.end().x - 34.
        } else {
            rect.end().x
                - 34.
                - avatar_size
                - (avatar_size + 3.).min(rect.size.x * 0.45 / count as f32) * (count - 1) as f32
        };
        let width = strip - rect.position.x - 38.;
        text(
            panel,
            &font,
            Vector2::new(rect.position.x + 30., y),
            &fit(&font, &label, width, fs),
            HorizontalAlignment::LEFT,
            -1.,
            fs,
            ink,
        );
        let votes = option.at("votes").to::<f64>();
        let tally = if (votes - votes.round()).abs() < 1e-5 * votes.abs().max(1.) {
            (votes as i64).to_string()
        } else {
            format!("{votes:.1}")
        };
        text(
            panel,
            &font,
            Vector2::new(rect.position.x, y),
            &GString::from(&tally),
            HorizontalAlignment::RIGHT,
            rect.size.x - 8.,
            fs,
            dim,
        );
    }
    for (voter, at) in panel.get("_positions").to::<VarDictionary>().iter_shared() {
        avatar(
            panel,
            &theme,
            &font,
            &voter.stringify(),
            at.to(),
            avatar_size,
            hooks,
        );
    }
}
