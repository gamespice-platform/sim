// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use godot::global::HorizontalAlignment;

const CENTER: HorizontalAlignment = HorizontalAlignment::CENTER;
const LEFT: HorizontalAlignment = HorizontalAlignment::LEFT;

fn stat(piece: &mut Piece, mid: Vector2, tex: Option<&Gd<Texture2D>>, value: i64, tint: Color) {
    let words = GString::from(&value.to_string());
    let x = mid.x - (13. + width(&words, 11)) * 0.5;
    if let Some(tex) = tex {
        piece
            .draw_texture_rect_ex(
                tex,
                Rect2::new(Vector2::new(x + 1., mid.y - 4.), Vector2::ONE * 10.),
                false,
            )
            .modulate(Color::from_rgba(0., 0., 0., 0.7 * tint.a))
            .done();
        icon(
            piece,
            tex,
            Vector2::new(x, mid.y),
            10.,
            opacity(Color::WHITE, tint.a),
            10.,
        );
    }
    text(
        piece,
        0,
        Vector2::new(x + 13., mid.y + 4.),
        &words,
        11,
        tint,
        LEFT,
        -1.,
        3,
    );
}

fn shown(p: &mut Piece) -> Vec<VarDictionary> {
    static LOOK: Stock = Stock::inner(
        "res://game/fc_hud_glance.gd",
        "Portraits",
        &["shown", "fits"],
    );
    let rows = if LOOK.own(p) & 1 != 0 {
        p.call("shown", &[])
    } else {
        p.get("entries")
    };
    let mut rows: Vec<_> = rows.to::<Array<VarDictionary>>().iter_shared().collect();
    if rows.is_empty() || LOOK.own(p) & 1 != 0 {
        return rows;
    }
    let count = if LOOK.own(p) & 2 != 0 {
        p.call("fits", &[]).to::<i64>() as usize
    } else {
        let mut room = p.get_size().x;
        if p.is_inside_tree() {
            let inverse = p.get_global_transform().affine_inverse();
            let left = (inverse * Vector2::ZERO).x;
            let right = (inverse * Vector2::new(p.get_viewport_rect().size.x, 0.)).x;
            room = room.min(2. * (room * 0.5 - left).min(right - room * 0.5));
        }
        (((room - 60.) / 50.).floor() as i32 + 1).clamp(1, 10) as usize
    };
    if count > 0 && count < rows.len() {
        if let Some(me) = rows[count..]
            .iter()
            .find(|e| e.get("me").is_some_and(|v| v.booleanize()))
            .cloned()
        {
            rows[count - 1] = me;
        }
        rows.truncate(count);
    }
    rows
}

fn paint(p: &mut Piece) {
    let entries = shown(p);
    if entries.is_empty() {
        return;
    }
    let first = p.get_size().x * 0.5 - 25. * (entries.len() - 1) as f32;
    let objective = p.get("objective").booleanize();
    let flag = objective
        .then(|| texture(p, "res://assets/medals/flag.png"))
        .flatten();
    let skull = objective
        .then(|| texture(p, "res://assets/medals/skull.png"))
        .flatten();
    let white = theme(p, "text");
    let gold = theme(p, "highlight");
    for (idx, row) in entries.into_iter().enumerate() {
        let center = Vector2::new(first + idx as f32 * 50., 33.);
        let mine = row.get("me").is_some_and(|v| v.booleanize());
        let tint = if mine { gold } else { white };
        let ring = if mine {
            gold
        } else {
            row.get("ring")
                .map_or(opacity(Color::WHITE, 0.85), |v| v.to())
        };
        let rank = row.get("rank").map_or(idx as i64 + 1, |v| v.to());
        text(
            p,
            0,
            Vector2::new(center.x - 30., 11.),
            &GString::from(&format!("#{rank}")),
            11,
            if mine { tint } else { opacity(tint, 0.95) },
            CENTER,
            60.,
            3,
        );
        p.draw_circle(
            center + Vector2::new(0., 2.),
            22.,
            Color::from_rgba(0., 0., 0., 0.35),
        );
        p.draw_circle(center, 21.5, ring);
        let back = row
            .get("colour")
            .map_or(Color::from_rgb(0.3, 0.34, 0.45), |v| v.to());
        p.draw_circle(center, 19., back.darkened(0.25));
        if let Some(tex) = row
            .get("texture")
            .and_then(|v| v.try_to::<Gd<Texture2D>>().ok())
        {
            p.draw_texture_rect(
                &tex,
                Rect2::new(center - Vector2::ONE * 19., Vector2::ONE * 38.),
                false,
            );
        } else {
            let name = row
                .get("name")
                .map_or_else(|| GString::from("?"), |v| v.stringify());
            let initials = GString::from(
                &name
                    .to_string()
                    .chars()
                    .take(2)
                    .collect::<String>()
                    .to_uppercase(),
            );
            text(
                p,
                0,
                center + Vector2::new(-19., 6.),
                &initials,
                15,
                white,
                CENTER,
                38.,
                4,
            );
        }
        let kills = row.get("kills").map_or(0, |v| v.to::<i64>());
        if objective {
            stat(
                p,
                center + Vector2::new(0., 28.),
                flag.as_ref(),
                row.get("objectives").map_or(0, |v| v.to()),
                tint,
            );
            stat(
                p,
                center + Vector2::new(0., 39.),
                skull.as_ref(),
                kills,
                opacity(tint, 0.85),
            );
        } else {
            text(
                p,
                0,
                center + Vector2::new(-30., 36.),
                &GString::from(&kills.to_string()),
                14,
                tint,
                CENTER,
                60.,
                4,
            );
        }
    }
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimFcPortraitRow {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimFcPortraitRow {
    fn draw(&mut self) {
        let mut control = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        paint(&mut control);
    }
}
