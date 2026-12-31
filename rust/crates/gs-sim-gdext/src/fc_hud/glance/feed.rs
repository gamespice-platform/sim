use super::*;
use godot::classes::canvas_item::TextureFilter;
use godot::global::HorizontalAlignment::LEFT;

fn short(raw: &Variant) -> GString {
    let name = raw.stringify();
    if name.len() <= 14 {
        return name;
    }
    GString::from(&format!(
        "{}…",
        name.to_string().chars().take(13).collect::<String>()
    ))
}

fn picture(p: &Piece, style: Option<&Obj>, id: &StringName) -> Option<Gd<Texture2D>> {
    if id == &StringName::default() {
        return None;
    }
    if let Some(style) = style
        && style.get("style").stringify() != "silhouette"
    {
        let mut style = style.clone();
        if let Some(set) = obj(&style, "_set") {
            let key = set
                .get("_by_id")
                .to::<VarDictionary>()
                .get(id)
                .unwrap_or_else(|| id.to_variant());
            let cache = set.get("_cache").to::<VarDictionary>();
            if let Some(tex) = cache.get(&key).and_then(|v| v.try_to().ok()) {
                return Some(tex);
            }
        }
        if let Ok(tex) = style.call("texture", vslice![id]).try_to() {
            return Some(tex);
        }
    }
    texture(p, &format!("res://assets/weapon_icons/{id}.png"))
}

fn halo(p: &mut Piece, style: &Obj, id: &StringName, at: Vector2, fade: f32) {
    if style.get("style").stringify() != "pixel" {
        return;
    }
    let Some(mut set) = obj(style, "_set") else {
        return;
    };
    let tint = opacity(Color::WHITE, 0.9);
    let tag = StringName::default();
    let key = varray![id, tag, tint, set.get("profile")];
    let raw = set
        .get("_flat_cache")
        .to::<VarDictionary>()
        .get(&key)
        .unwrap_or_else(|| set.call("silhouette_for", vslice![id, tag, tint]));
    if let Ok(tex) = raw.try_to::<Gd<Texture2D>>() {
        for offset in [Vector2::LEFT, Vector2::RIGHT, Vector2::UP, Vector2::DOWN] {
            icon(
                p,
                &tex,
                at + offset,
                20.,
                opacity(Color::WHITE, 0.55 * fade),
                64.,
            );
        }
    }
}
fn paint(p: &mut Piece) -> Rect2 {
    let style = obj(p.upcast_ref(), "_native_icons").and_then(|class| obj(&class, "shared"));
    if let Some(style) = style.as_ref() {
        let filter = if style.get("style").stringify() == "silhouette" {
            TextureFilter::PARENT_NODE
        } else {
            TextureFilter::NEAREST
        };
        if p.get_texture_filter() != filter {
            p.set_texture_filter(filter);
        }
    }
    let mut area = Rect2::default();
    let life = num(p.upcast_ref(), "lifetime_sec");
    let left = flag(p.upcast_ref(), "align_left");
    for (idx, row) in p
        .get("entries")
        .to::<Array<VarDictionary>>()
        .iter_shared()
        .enumerate()
    {
        let y = idx as f32 * 31.;
        let fade = if life <= 0. {
            1.
        } else {
            ((life - crate::game_frame::float(&row.at("age"))) / 0.6).clamp(0., 1.) as f32
        };
        let killer = short(&row.at("killer"));
        let victim = short(&row.at("victim"));
        let id = row.at("weapon").to::<StringName>();
        let headshot = row.at("headshot").booleanize();
        let weapon = picture(p, style.as_ref(), &id);
        let words = GString::from(&format!("[{}]", row.at("weapon_text").stringify()));
        let kill_width = if killer.is_empty() {
            0.
        } else {
            width(&killer, 15) + 10.
        };
        let icon_width = weapon.as_ref().map_or_else(
            || width(&words, 13),
            |t| {
                let s = t.get_size();
                (s.x * 20. / s.y.max(1.)).min(64.)
            },
        );
        let total = kill_width + icon_width + width(&victim, 15) + if headshot { 52. } else { 30. };
        let rect = Rect2::new(
            Vector2::new(if left { 0. } else { p.get_size().x - total }, y),
            Vector2::new(total, 28.),
        );
        area = if idx == 0 { rect } else { area.merge(rect) };
        let bg = theme(p, "plate");
        let involved = row.at("involved").booleanize();
        let border = theme(p, "plate_edge");
        let edge = if involved {
            opacity(theme(p, "highlight"), 0.95 * fade)
        } else {
            opacity(border, border.a * fade)
        };
        plate(
            p,
            rect,
            opacity(bg, bg.a * fade),
            6,
            edge,
            if involved { 2 } else { 1 },
        );
        let mut x = rect.position.x + 10.;
        let baseline = y + 19.4;
        if !killer.is_empty() {
            text(
                p,
                0,
                Vector2::new(x, baseline),
                &killer,
                15,
                opacity(row.at("killer_colour").to(), fade),
                LEFT,
                -1.,
                4,
            );
            x += kill_width;
        }
        if let Some(tex) = weapon {
            let at = Vector2::new(x, y + 14.);
            if let Some(style) = &style {
                halo(p, style, &id, at, fade);
            }
            x += icon(p, &tex, at, 20., opacity(Color::WHITE, fade), 64.);
        } else {
            text(
                p,
                0,
                Vector2::new(x, baseline),
                &words,
                13,
                opacity(theme(p, "dim"), fade),
                LEFT,
                -1.,
                3,
            );
            x += icon_width;
        }
        if headshot && let Some(head) = texture(p, "res://assets/medals/target.png") {
            p.draw_texture_rect_ex(
                &head,
                Rect2::new(Vector2::new(x + 4., y + 6.), Vector2::ONE * 16.),
                false,
            )
            .modulate(Color::from_rgba(1., 0.45, 0.3, fade))
            .done();
            x += 22.;
        }
        text(
            p,
            0,
            Vector2::new(x + 10., baseline),
            &victim,
            15,
            opacity(row.at("victim_colour").to(), fade),
            LEFT,
            -1.,
            4,
        );
    }
    area
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimFcFeedRow {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimFcFeedRow {
    fn draw(&mut self) {
        let mut p = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        paint(&mut p);
    }
}
