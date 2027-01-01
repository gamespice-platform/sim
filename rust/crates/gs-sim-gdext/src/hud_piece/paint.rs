//! Draw and cover geometry for the shared glance HUD.
use super::ink::{self, CLEAR, DEFAULT, Piece, alpha, colour, label, plate, text, width};
use crate::game_frame::{float, num};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::{Camera3D, Texture2D, canvas_item::TextureFilter};
use godot::global::HorizontalAlignment;
use godot::prelude::*;

const CENTER: HorizontalAlignment = HorizontalAlignment::CENTER;
const RIGHT: HorizontalAlignment = HorizontalAlignment::RIGHT;

static AMMO: Stock = Stock::new("gs_ammo_counter.gd", &["_rest", "_plate", "footprint"]);
static FIRE: Stock = Stock::new(
    "gs_fire_mode_indicator.gd",
    &["_shown", "_bullet", "footprint"],
);
static HIT: Stock = Stock::new("gs_hit_marker.gd", &["alpha", "footprint"]);
static DAMAGE: Stock = Stock::new("gs_damage_numbers.gd", &["_where", "footprint"]);
static ICON: Stock = Stock::new(
    "gs_weapon_icon_plate.gd",
    &["icon_size", "_apply_filter", "footprint"],
);
static SCORE: Stock = Stock::new("gs_score_strip.gd", &["under_text", "_side", "footprint"]);

pub(crate) fn n(p: &Piece, name: &str) -> f32 {
    num(&p.clone().upcast(), name) as f32
}
pub(crate) fn i(p: &Piece, name: &str) -> i64 {
    whole(&p.clone().upcast(), name)
}
pub(crate) fn on(p: &Piece, name: &str) -> bool {
    flag(&p.clone().upcast(), name)
}

fn ammo(p: &mut Piece, draw: bool) -> Rect2 {
    let name = p.get("weapon_name").call("to_upper", &[]).to::<GString>();
    let count = i(p, "magazine");
    if name.is_empty() && count < 0 {
        return Rect2::default();
    }
    let reserve = i(p, "reserve");
    let rest = if count < 0 {
        GString::new()
    } else if AMMO.own(p) & 1 != 0 {
        p.call("_rest", &[]).to()
    } else if on(p, "infinite") {
        GString::from("| ∞")
    } else if reserve >= 0 {
        GString::from(&format!("| {reserve}"))
    } else {
        GString::new()
    };
    let mag = GString::from(&count.to_string());
    let mag_width = if count < 0 { 0. } else { width(p, &mag, 36) };
    let rest_width = if rest.is_empty() {
        0.
    } else {
        width(p, &rest, 22)
    };
    let gap = if rest.is_empty() { 0. } else { 10. };
    let w = width(p, &name, 15).max(mag_width + gap + rest_width) + 28.;
    let right = p.get_size().x;
    let rect = if AMMO.own(p) & 2 != 0 {
        p.call("_plate", &[]).to()
    } else {
        Rect2::new(
            Vector2::new(right - w + 14., -4.),
            Vector2::new(w, if count < 0 { 32. } else { 70. }),
        )
    };
    if draw {
        plate(p, rect, DEFAULT, 9, DEFAULT, 1);
        text(
            p,
            Vector2::new(0., 18.),
            &name,
            15,
            alpha(colour(p, "text"), 0.95),
            RIGHT,
            right,
            4,
            false,
        );
        if count >= 0 {
            if !rest.is_empty() {
                label(
                    p,
                    Vector2::new(right - rest_width, 56.),
                    &rest,
                    22,
                    colour(p, "dim"),
                    5,
                );
            }
            label(
                p,
                Vector2::new(right - rest_width - gap - mag_width, 56.),
                &mag,
                36,
                colour(p, if on(p, "low") { "low" } else { "text" }),
                6,
            );
        }
    }
    rect
}

fn fire(p: &mut Piece, draw: bool) -> Rect2 {
    let available = p.get("available").to::<Array<StringName>>();
    let shown = if FIRE.own(p) & 1 != 0 {
        p.call("_shown", &[]).booleanize()
    } else {
        available.len() > 1
    };
    if !shown {
        return Rect2::default();
    }
    let w = n(p, "cell_width");
    let h = n(p, "cell_height");
    let width = available.len() as f32 * w;
    let mut x = p.get_size().x - width;
    let rect = Rect2::new(Vector2::new(x, 0.), Vector2::new(width, h));
    if !draw {
        return rect;
    }
    let active = p.get("active").to::<StringName>();
    for mode in available.iter_shared() {
        let lit = mode == active;
        let tint = colour(p, if lit { "text" } else { "dim" });
        let cell = Rect2::new(Vector2::new(x + 2., 0.), Vector2::new(w - 4., h));
        plate(
            p,
            cell,
            DEFAULT,
            6,
            if lit { tint } else { DEFAULT },
            if lit { 2 } else { 1 },
        );
        let center = cell.position + cell.size * 0.5;
        match mode.to_string().as_str() {
            "auto" => text(
                p,
                center + Vector2::new(0., 6.),
                &GString::from("A"),
                17,
                tint,
                CENTER,
                0.,
                3,
                false,
            ),
            "semi" => bullet(p, center, tint),
            "burst" => {
                for offset in [-8., 0., 8.] {
                    bullet(p, center + Vector2::new(offset, 0.), tint);
                }
            }
            _ => {}
        }
        x += w;
    }
    rect
}

fn bullet(p: &mut Piece, center: Vector2, tint: Color) {
    if FIRE.own(p) & 2 != 0 {
        p.call("_bullet", vslice![center.x, center.y, tint]);
        return;
    }
    p.draw_rect(
        Rect2::new(center - Vector2::new(2.5, 1.), Vector2::new(5., 8.)),
        tint,
    );
    let points = [(-2.5, -1.), (-1.5, -5.), (0., -7.), (1.5, -5.), (2.5, -1.)]
        .map(|(x, y)| center + Vector2::new(x, y));
    p.draw_colored_polygon(&PackedVector2Array::from(points), tint);
}

fn hit(p: &mut Piece, draw: bool) -> Rect2 {
    let age = n(p, "age");
    let a = if HIT.own(p) & 1 != 0 {
        p.call("alpha", &[]).to::<f64>() as f32
    } else {
        (1. - age / n(p, "life")).clamp(0., 1.)
    };
    if a <= 0. {
        return Rect2::default();
    }
    let center = p.get_size() * 0.5;
    if draw {
        let kill = on(p, "kill");
        let pop = 1. + 0.5 * (1. - age / 0.08).max(0.);
        let gap = if kill { 9. } else { 7. } * pop;
        let reach = gap + if kill { 16. } else { 10. } * pop;
        let thick = if kill { 4. } else { 2.5 };
        let tint = if kill {
            colour(p, "low")
        } else if on(p, "headshot") {
            ink::themed(p, "headshot_colour", "highlight")
        } else {
            ink::themed(p, "hit_colour", "text")
        };
        let edge = alpha(colour(p, "ink"), 0.55 * a);
        for d in [
            Vector2::ONE,
            Vector2::new(1., -1.),
            Vector2::new(-1., 1.),
            -Vector2::ONE,
        ] {
            let v = d.normalized();
            p.draw_line_ex(center + v * (gap - 1.), center + v * (reach + 1.), edge)
                .width(thick + 2.5)
                .antialiased(true)
                .done();
            p.draw_line_ex(center + v * gap, center + v * reach, alpha(tint, a))
                .width(thick)
                .antialiased(true)
                .done();
        }
    }
    Rect2::new(center - Vector2::ONE * 39., Vector2::ONE * 78.)
}

fn position(p: &mut Piece, row: &VarDictionary) -> Option<Vector2> {
    if DAMAGE.own(p) & 1 != 0 {
        let pos = p.call("_where", vslice![*row]).to::<Vector2>();
        return (!pos.x.is_nan()).then_some(pos);
    }
    let pos = row.at("at").to::<Vector2>();
    if !pos.x.is_nan() {
        return Some(pos);
    }
    let camera = p
        .get("camera")
        .try_to::<Gd<Camera3D>>()
        .ok()
        .or_else(|| p.get_viewport()?.get_camera_3d())?;
    let point = row.at("point").to::<Vector3>();
    if !camera.is_inside_tree() || camera.is_position_behind(point) {
        return None;
    }
    Some(p.get_global_transform().affine_inverse() * camera.unproject_position(point))
}
fn damage(p: &mut Piece, draw: bool) -> Rect2 {
    let life = num(&p.clone().upcast(), "life_sec");
    let rise = n(p, "rise_px");
    let mut rect = Rect2::default();
    for row in p.get("entries").to::<Array<VarDictionary>>().iter_shared() {
        let Some(pos) = position(p, &row) else {
            continue;
        };
        let drift = float(&row.at("drift")) as f32;
        if !draw {
            let one = Rect2::new(
                pos + Vector2::new(drift - 40., -rise - 34.),
                Vector2::new(80., rise + 40.),
            );
            rect = if rect.has_area() {
                rect.merge(one)
            } else {
                one
            };
            continue;
        }
        let age = float(&row.at("age"));
        let t = age / life;
        let head = row.at("headshot").booleanize();
        let at = pos + Vector2::new(drift - 60., -rise * (1. - (1. - t).powi(2)) as f32);
        let pop = 1. + 0.6 * (1. - age / 0.1).max(0.);
        let size = (num(
            &p.clone().upcast(),
            if head { "headshot_size" } else { "font_size" },
        ) * pop)
            .round() as i32;
        let tint = alpha(
            colour(p, if head { "highlight" } else { "text" }),
            ((1. - t) / 0.4).clamp(0., 1.) as f32,
        );
        let words = GString::from(&(float(&row.at("amount")).round() as i64).to_string());
        text(p, at, &words, size, tint, CENTER, 120., 7, true);
    }
    rect
}

fn icon(p: &mut Piece, draw: bool) -> Rect2 {
    let Ok(tex) = p.get("texture").try_to::<Gd<Texture2D>>() else {
        return Rect2::default();
    };
    let size = if ICON.own(p) & 1 != 0 {
        p.call("icon_size", &[]).to()
    } else {
        let src = tex.get_size();
        let w = (src.x * n(p, "icon_height") / src.y.max(1.)).min(n(p, "max_width"));
        Vector2::new(w, w * src.y / src.x.max(1.))
    };
    let padding = Vector2::ONE * n(p, "padding");
    let outer = size + padding * 2.;
    let rect = Rect2::new(
        Vector2::new(p.get_size().x - outer.x, (p.get_size().y - outer.y) * 0.5),
        outer,
    );
    if !draw {
        return rect;
    }
    if ICON.own(p) & 2 != 0 {
        p.call("_apply_filter", &[]);
    } else {
        let smooth = if on(p, "smooth") {
            TextureFilter::LINEAR_WITH_MIPMAPS
        } else {
            TextureFilter::NEAREST
        };
        p.set_texture_filter(smooth);
    }
    if on(p, "show_plate") {
        plate(p, rect, DEFAULT, 9, DEFAULT, 1);
    }
    let at = rect.position + padding;
    if on(p, "shadow") {
        p.draw_texture_rect_ex(&tex, Rect2::new(at + Vector2::ONE * 1.5, size), false)
            .modulate(Color::from_rgba(0., 0., 0., 0.55))
            .done();
    }
    p.draw_texture_rect(&tex, Rect2::new(at, size), false);
    rect
}

fn under(p: &mut Piece) -> GString {
    if SCORE.own(p) & 1 != 0 {
        return p.call("under_text", &[]).to();
    }
    let target = p.get("target").to::<GString>();
    let mode = p.get("mode_name").to::<GString>();
    if mode.is_empty() {
        target
    } else if target.is_empty() {
        mode
    } else {
        GString::from(&format!("{target}   ·   {mode}"))
    }
}

fn side(p: &mut Piece, rect: Rect2, fill: Color, tag: GString, score: i64) {
    if SCORE.own(p) & 2 != 0 {
        p.call("_side", vslice![rect, fill, tag, score]);
        return;
    }
    let k = (ink::constant(p, "team_fill", 38) as f32 / 100.).clamp(0., 1.);
    let bg = colour(p, "plate");
    let a = bg.a.max(0.8);
    let body = alpha(bg.lerp(fill.darkened(0.15), k as f64), a + (0.9 - a) * k);
    let deep = k < 0.8;
    let edge = if deep {
        alpha(fill.lightened(0.15), 0.9)
    } else {
        alpha(Color::WHITE, 0.35)
    };
    plate(p, rect, body, 8, edge, if deep { 2 } else { 1 });
    if deep {
        plate(
            p,
            Rect2::new(
                rect.position + Vector2::new(6., 2.),
                Vector2::new(rect.size.x - 12., 3.),
            ),
            alpha(fill.lightened(0.2), 0.95),
            2,
            CLEAR,
            0,
        );
    } else {
        plate(
            p,
            Rect2::new(
                rect.position + Vector2::ONE * 2.,
                Vector2::new(rect.size.x - 4., rect.size.y * 0.45),
            ),
            alpha(Color::WHITE, 0.12),
            6,
            CLEAR,
            0,
        );
    }
    if !tag.is_empty() {
        let tone = if deep {
            alpha(fill.lightened(0.45), 0.95)
        } else {
            alpha(Color::WHITE, 0.9)
        };
        text(
            p,
            rect.position + Vector2::new(0., 15.),
            &tag,
            11,
            tone,
            CENTER,
            rect.size.x,
            3,
            false,
        );
    }
    text(
        p,
        rect.position + Vector2::new(0., rect.size.y - 7.),
        &GString::from(&score.to_string()),
        26,
        colour(p, "text"),
        CENTER,
        rect.size.x,
        5,
        false,
    );
}

fn score(p: &mut Piece, draw: bool) -> Rect2 {
    let mid = p.get_size().x * 0.5;
    let clock = p.get("clock").to::<GString>();
    let sides = on(p, "sides");
    let under = under(p);
    let visible = sides || !clock.is_empty();
    static TEAM: Stock = Stock::inner(
        "res://game/fc_hud_glance.gd",
        "TeamStrip",
        &["plate_width", "plate_rect"],
    );
    let teams = if TEAM.extends(p) && p.has_method("plate_width") {
        p.get("teams").to::<Array<VarDictionary>>()
    } else {
        Array::new()
    };
    let multi = teams.len() > 2;
    let per = teams.len().div_ceil(2) as f32;
    let plate_w = if !multi {
        132.
    } else if TEAM.own(p) & 1 != 0 {
        p.call("plate_width", &[]).to::<f64>() as f32
    } else {
        ((mid - 56.) / per - 6.).clamp(44., 132.)
    };
    let plates: f32 = if multi {
        112. + 2. * per * (plate_w + 6.)
    } else if sides {
        388.
    } else if visible {
        112.
    } else {
        0.
    };
    let w = plates.max(if under.is_empty() {
        0.
    } else {
        width(p, &under, 15)
    });
    if w <= 0. {
        return Rect2::default();
    }
    let top = if visible { 0. } else { 52. };
    let rect = Rect2::new(Vector2::new(mid - w * 0.5, top), Vector2::new(w, 74. - top));
    if !draw {
        return rect;
    }
    let center = Rect2::new(Vector2::new(mid - 56., 0.), Vector2::new(112., 46.));
    if multi {
        for (index, team) in teams.iter_shared().enumerate() {
            let outer = (index / 2) as f32;
            let x = if index % 2 == 0 {
                mid - 56. - (6. + plate_w) * (outer + 1.)
            } else {
                mid + 62. + (6. + plate_w) * outer
            };
            let rect = if TEAM.own(p) & 2 != 0 {
                p.call("plate_rect", vslice![index as i64]).to()
            } else {
                Rect2::new(Vector2::new(x, 0.), Vector2::new(plate_w, 46.))
            };
            let tag = if plate_w < 80. {
                GString::new()
            } else {
                team.at("tag").stringify()
            };
            side(p, rect, team.at("colour").to(), tag, team.at("score").to());
        }
    } else if sides {
        side(
            p,
            Rect2::new(Vector2::new(mid - 194., 0.), Vector2::new(132., 46.)),
            p.get("left_colour").to(),
            p.get("left_tag").to(),
            i(p, "left_score"),
        );
        side(
            p,
            Rect2::new(Vector2::new(mid + 62., 0.), Vector2::new(132., 46.)),
            p.get("right_colour").to(),
            p.get("right_tag").to(),
            i(p, "right_score"),
        );
    }
    if visible {
        let bg = colour(p, "plate");
        plate(p, center, alpha(bg, (bg.a + 0.2).min(1.)), 8, DEFAULT, 1);
        text(
            p,
            Vector2::new(mid - 56., 34.),
            &clock,
            26,
            colour(p, if on(p, "clock_low") { "low" } else { "text" }),
            CENTER,
            112.,
            5,
            false,
        );
    }
    if !under.is_empty() {
        text(
            p,
            Vector2::new(0., 68.),
            &under,
            15,
            alpha(colour(p, "text"), 0.92),
            CENTER,
            p.get_size().x,
            5,
            false,
        );
    }
    rect
}

pub(super) fn paint(piece: &mut Piece, draw: bool) -> Option<Rect2> {
    for (rule, render, hook) in [
        (&AMMO, ammo as fn(&mut Piece, bool) -> Rect2, 4),
        (&FIRE, fire, 4),
        (&HIT, hit, 2),
        (&DAMAGE, damage, 2),
        (&ICON, icon, 4),
        (&SCORE, score, 4),
        (&super::vitals::VITALS, super::vitals::vitals, 1),
        (&super::labels::PROMPT, super::labels::prompt, 1),
        (&super::labels::HINT, super::labels::hints, 1),
        (&super::labels::STATUS, super::labels::lines, 1),
        (&super::labels::TOUCH, super::labels::touch, 1),
        (&super::slots::SLOTS, super::slots::slots, 1),
    ] {
        if rule.extends(piece) {
            if !draw && rule.own(piece) & hook != 0 {
                return None;
            }
            return Some(render(piece, draw));
        }
    }
    None
}
