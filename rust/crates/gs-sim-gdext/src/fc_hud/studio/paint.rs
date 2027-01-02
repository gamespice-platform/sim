use super::*;
use godot::classes::{Font, StyleBoxFlat};
use godot::global::HorizontalAlignment;
const INK: Color = Color::from_rgb(0.93, 0.95, 0.97);
const DIM: Color = Color::from_rgb(0.62, 0.66, 0.72);
const FAINT: Color = Color::from_rgb(0.42, 0.46, 0.52);
const ACCENT: Color = Color::from_rgb(1., 0.72, 0.18);
const GOOD: Color = Color::from_rgb(0.36, 0.86, 0.48);
const BAD: Color = Color::from_rgb(0.96, 0.36, 0.32);
const PLATE: Color = Color::from_rgba(0.07, 0.08, 0.1, 0.82);
const HI: Color = Color::from_rgba(0.16, 0.17, 0.2, 0.92);
fn alpha(mut colour: Color, a: f32) -> Color {
    colour.a = a;
    colour
}
pub(super) fn backdrop(view: &mut View) {
    let a = view.get("_open_t").to::<f32>();
    let size = view.get_size();
    let top = Color::from_rgba(0.03, 0.035, 0.05, 0.97 * a);
    let mid = Color::from_rgba(0.05, 0.06, 0.08, 0.95 * a);
    let low = alpha(mid, 0.5 * a);
    for (y, end, first, last) in [(0., 0.8, top, mid), (0.8, 1., mid, low)] {
        let shape = PackedVector2Array::from(
            &[
                Vector2::new(0., size.y * y),
                Vector2::new(size.x, size.y * y),
                Vector2::new(size.x, size.y * end),
                Vector2::new(0., size.y * end),
            ][..],
        );
        let shades = PackedColorArray::from(&[first, first, last, last][..]);
        view.draw_polygon(&shape, &shades);
    }
    let at = Vector2::new(size.x * 0.37, size.y * 0.42);
    for i in 0..10 {
        view.draw_circle(
            at,
            size.y * (0.46 - i as f32 * 0.04),
            Color::from_rgba(0.3, 0.36, 0.46, 0.022 * a),
        );
    }
    view.draw_line(
        Vector2::new(size.x * 0.06, size.y * 0.6),
        Vector2::new(size.x * 0.66, size.y * 0.6),
        alpha(Color::WHITE, 0.05 * a),
    );
}
fn plate(canvas: &mut View, rect: Rect2, colour: Color, radius: f32, outline: f32) {
    let mut style = StyleBoxFlat::new_gd();
    style.set_corner_radius_all(radius as i32);
    style.set_anti_aliased(true);
    if outline > 0. {
        style.set_draw_center(false);
        style.set_border_color(colour);
        style.set_border_width_all((outline.round() as i32).max(1));
    } else {
        style.set_bg_color(colour);
    }
    canvas.draw_style_box(&style, rect);
}
fn name(mount: &StringName) -> GString {
    match mount.to_string().as_str() {
        "optic" => "Optic",
        "muzzle" => "Muzzle",
        "underbarrel" => "Underbarrel",
        "side" => "Side rail",
        "magazine" => "Magazine",
        "warhead" => "Warhead",
        _ => return GString::from(mount).capitalize(),
    }
    .into()
}
fn label(view: &Obj, id: &StringName) -> GString {
    if id.is_empty() {
        return "None".into();
    }
    let attachment = obj(view, "_catalogue")
        .and_then(|c| c.get("_by_id").try_to::<AnyDictionary>().ok())
        .and_then(|d| d.get(id))
        .and_then(|v| v.try_to::<Obj>().ok());
    attachment
        .map(|a| a.get("display_name").to::<GString>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| GString::from(id).capitalize())
}
mod icons;
struct Paint {
    o: View,
    plain: Gd<Font>,
    bold: Gd<Font>,
    size: Vector2,
    u: f32,
    a: f32,
}
impl Paint {
    fn px(&self, n: f32) -> i32 {
        (self.u * n).round().max(1.) as i32
    }
    fn width(&self, text: &GString, n: f32, bold: bool) -> f32 {
        let font = if bold { &self.bold } else { &self.plain };
        font.get_string_size_ex(text).font_size(self.px(n)).done().x
    }
    #[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
    fn text(
        &mut self,
        at: Vector2,
        text: &GString,
        n: f32,
        colour: Color,
        bold: bool,
        width: f32,
        right: bool,
    ) {
        let font = if bold { &self.bold } else { &self.plain };
        let size = self.px(n);
        let align = if right {
            HorizontalAlignment::RIGHT
        } else {
            HorizontalAlignment::LEFT
        };
        self.o
            .draw_string_ex(font, at, text)
            .font_size(size)
            .width(width)
            .alignment(align)
            .modulate(colour)
            .done();
    }
    fn hints(&mut self, pad: bool) {
        let keys = if pad {
            ["LB RB", "D-pad", "A", "R-stick", "B"]
        } else {
            ["Q E", "↑ ↓", "Enter", "Drag", "Esc"]
        };
        let u = self.u;
        let mut x = self.size.x - 40. * u;
        for (key, word) in keys
            .into_iter()
            .zip(["Slot", "Choose", "Equip", "Rotate", "Back"])
            .rev()
        {
            let word = GString::from(word);
            let key = GString::from(key);
            x -= self.width(&word, 14., false);
            self.text(
                Vector2::new(x, 60. * u),
                &word,
                14.,
                alpha(DIM, self.a),
                false,
                -1.,
                false,
            );
            let width = self.width(&key, 12., true) + 14. * u;
            x -= width + 8. * u;
            plate(
                &mut self.o,
                Rect2::new(Vector2::new(x, 43. * u), Vector2::new(width, 23. * u)),
                alpha(Color::WHITE, 0.1 * self.a),
                4. * u,
                0.,
            );
            self.text(
                Vector2::new(x + 7. * u, 59. * u),
                &key,
                12.,
                alpha(INK, self.a),
                true,
                -1.,
                false,
            );
            x -= 22. * u;
        }
    }
    fn chips(&mut self, view: &Obj) {
        let u = self.u;
        let a = self.a;
        let sockets = view.get("_sockets").to::<VarDictionary>();
        let chips = view.get("_chips").to::<VarDictionary>();
        for (index, mount) in mounts(view).iter_shared().enumerate() {
            let Some(rect) = chips.get(&mount).map(|r| r.to::<Rect2>()) else {
                continue;
            };
            let chosen = index as i64 == whole(view, "_slot");
            let hot = index as i64 == whole(view, "_hover_chip");
            if let Some(socket) = sockets.get(&mount).map(|v| v.to::<Vector2>()) {
                let end = Vector2::new(
                    socket
                        .x
                        .clamp(rect.position.x + 12. * u, rect.end().x - 12. * u),
                    if rect.center().y < socket.y {
                        rect.end().y
                    } else {
                        rect.position.y
                    },
                );
                let colour = if chosen {
                    alpha(ACCENT, 0.9 * a)
                } else {
                    alpha(INK, 0.35 * a)
                };
                self.o
                    .draw_line_ex(socket, end, colour)
                    .width(if chosen { 2. * u } else { 1.2 * u })
                    .antialiased(true)
                    .done();
                self.o.draw_circle(socket, 4. * u, colour);
                if chosen {
                    let pulse = 0.5 + 0.5 * (num(view, "_time") as f32 * 4.).sin();
                    self.o
                        .draw_arc_ex(
                            socket,
                            (8. + pulse * 4.) * u,
                            0.,
                            std::f32::consts::TAU,
                            32,
                            alpha(ACCENT, (0.7 - pulse * 0.5) * a),
                        )
                        .width(1.5 * u)
                        .antialiased(true)
                        .done();
                }
            }
            let fill = if chosen || hot { HI } else { PLATE };
            plate(&mut self.o, rect, alpha(fill, fill.a * a), 6. * u, 0.);
            if chosen {
                plate(&mut self.o, rect, alpha(ACCENT, a), 6. * u, 2. * u);
            }
            let fitted = on(view, &mount);
            let head = GString::from(&format!("{}  {}", index + 1, name(&mount).to_upper()));
            let width = rect.size.x - 20. * u;
            self.text(
                rect.position + Vector2::new(12., 20.) * u,
                &head,
                11.,
                alpha(if chosen { ACCENT } else { DIM }, a),
                true,
                width,
                false,
            );
            let empty = fitted.is_empty();
            let text = if empty {
                "Empty".into()
            } else {
                label(view, &fitted)
            };
            if !empty {
                icons::draw(
                    &mut self.o,
                    &fitted,
                    Rect2::new(
                        rect.end() - Vector2::new(40., 36.) * u,
                        Vector2::new(30., 28.) * u,
                    ),
                    alpha(INK, a),
                );
            }
            self.text(
                rect.position + Vector2::new(12., 42.) * u,
                &text,
                16.,
                alpha(if empty { FAINT } else { INK }, a),
                !empty,
                width,
                false,
            );
        }
    }
    fn stats(&mut self, view: &Obj) {
        let u = self.u;
        let a = self.a;
        let rect = Rect2::new(
            Vector2::new(40. * u, self.size.y * 0.635),
            Vector2::new(440. * u, self.size.y * 0.2),
        );
        plate(&mut self.o, rect, alpha(PLATE, PLATE.a * a), 8. * u, 0.);
        self.text(
            rect.position + Vector2::new(18., 28.) * u,
            &"STATS".into(),
            12.,
            alpha(DIM, a),
            true,
            -1.,
            false,
        );
        let height = (rect.size.y - 44. * u) / 6.;
        let width = rect.size.x - 168. * u;
        let now = view.get("_bars_now").to::<Array<f64>>();
        let then = view.get("_bars_then").to::<Array<f64>>();
        for (i, title) in [
            "Damage",
            "Accuracy",
            "Recoil control",
            "Range",
            "Handling",
            "Ammo",
        ]
        .into_iter()
        .enumerate()
        {
            let y = rect.position.y + 44. * u + (i as f32 + 0.5) * height;
            self.text(
                Vector2::new(rect.position.x + 18. * u, y + 5. * u),
                &title.into(),
                14.,
                alpha(INK, a),
                false,
                132. * u,
                false,
            );
            let at = Vector2::new(rect.position.x + 150. * u, y - 3. * u);
            let h = 6. * u;
            self.o.draw_rect(
                Rect2::new(at, Vector2::new(width, h)),
                alpha(Color::WHITE, 0.08 * a),
            );
            let first = now.at(i) as f32;
            let next = then.at(i) as f32;
            let base = first.min(next) * width;
            self.o
                .draw_rect(Rect2::new(at, Vector2::new(base, h)), alpha(INK, 0.85 * a));
            if (next - first).abs() > 0.002 {
                let area = Rect2::new(
                    at + Vector2::RIGHT * base,
                    Vector2::new((next - first).abs() * width, h),
                );
                self.o
                    .draw_rect(area, alpha(if next > first { GOOD } else { BAD }, a));
            }
            for q in [0.25, 0.5, 0.75] {
                let at = at + Vector2::RIGHT * width * q;
                self.o
                    .draw_line(at, at + Vector2::DOWN * h, alpha(Color::BLACK, 0.5 * a));
            }
        }
    }
    fn column(&mut self, view: &mut Obj) {
        let u = self.u;
        let a = self.a;
        let col = layout::column(view, self.size);
        let mount = mount(view);
        let ease = 1. - (1. - num(view, "_slot_t").clamp(0., 1.) as f32).powi(3);
        let fade = a * ease;
        let slide = (1. - ease) * 24. * u;
        self.text(
            col.position + Vector2::new(slide, 22. * u),
            &name(&mount).to_upper(),
            26.,
            alpha(INK, fade),
            true,
            -1.,
            false,
        );
        let selected = whole(view, "_slot");
        let count = mounts(view).len();
        self.text(
            col.position + Vector2::DOWN * 22. * u,
            &GString::from(&format!("{} / {count}", selected + 1)),
            14.,
            alpha(DIM, a),
            false,
            col.size.x,
            true,
        );
        for i in 0..count {
            let at = col.position + Vector2::new(5. + i as f32 * 16., 46.) * u;
            if i as i64 == selected {
                self.o.draw_circle(at, 4. * u, alpha(ACCENT, a));
            } else {
                self.o.draw_circle(at, 3. * u, alpha(FAINT, a));
            }
        }
        let options = options(view);
        let current = on(view, &mount);
        let glow = view.get("_row_glow").to::<Array<f64>>();
        let pending = view.get("_pending").to::<VarDictionary>().get(&mount);
        for (i, id) in options.iter_shared().enumerate() {
            let mut rect = layout::row_rect(view, i);
            rect.position.x += slide * (1. + i as f32 * 0.25);
            let glow = glow.get(i).unwrap_or(0.);
            let picked = i as i64 == whole(view, "_row");
            let ink = if picked || glow > 0.3 { INK } else { DIM };
            plate(
                &mut self.o,
                rect,
                alpha(PLATE.lerp(HI, glow), fade * (0.85 + glow as f32 * 0.15)),
                6. * u,
                0.,
            );
            if picked {
                self.o.draw_rect(
                    Rect2::new(
                        rect.position + Vector2::DOWN * 8. * u,
                        Vector2::new(4. * u, rect.size.y - 16. * u),
                    ),
                    alpha(ACCENT, fade),
                );
                plate(
                    &mut self.o,
                    rect,
                    alpha(Color::WHITE, 0.18 * fade),
                    6. * u,
                    1. * u,
                );
            }
            let area = Rect2::new(
                rect.position + Vector2::new(16., 6.) * u,
                Vector2::new(44. * u, rect.size.y - 12. * u),
            );
            let left = if icons::draw(&mut self.o, &id, area, alpha(ink, fade)) {
                70.
            } else {
                20.
            };
            self.text(
                rect.position + Vector2::new(left * u, rect.size.y * 0.5 + 7. * u),
                &label(view, &id),
                19.,
                alpha(ink, fade),
                picked,
                rect.size.x - (130. + left) * u,
                false,
            );
            let tag = if pending.as_ref().is_some_and(|v| *v == id.to_variant()) {
                Some(("EQUIPPING", DIM))
            } else if current == id {
                Some(if id.is_empty() {
                    ("CURRENT", FAINT)
                } else {
                    ("EQUIPPED", ACCENT)
                })
            } else {
                None
            };
            if let Some((word, col)) = tag {
                let tag = GString::from(word);
                let w = self.width(&tag, 11., true) + 16. * u;
                let area = Rect2::new(
                    Vector2::new(rect.end().x - w - 14. * u, rect.center().y - 11. * u),
                    Vector2::new(w, 22. * u),
                );
                plate(&mut self.o, area, alpha(col, fade), 4. * u, 1.2 * u);
                self.text(
                    area.position + Vector2::new(8., 15.5) * u,
                    &tag,
                    11.,
                    alpha(col, fade),
                    true,
                    -1.,
                    false,
                );
            }
            if let Some(zoom) = zoom(&id) {
                let right = rect.end().x - if tag.is_some() { 130. * u } else { 18. * u };
                self.text(
                    Vector2::new(right - 60. * u, rect.center().y + 6. * u),
                    &zoom,
                    14.,
                    alpha(DIM, fade),
                    false,
                    60. * u,
                    true,
                );
            }
        }
        let mut y = layout::row_rect(view, options.len()).position.y + 14. * u;
        let shown = view.get("_shown").to::<VarArray>();
        let id = shown.at(1).to::<StringName>();
        let mut lines = view
            .get("_studio_lines")
            .to::<VarArray>()
            .duplicate_shallow();
        if lines.is_empty() && id != current {
            lines.push(
                &varray![
                    if id.is_empty() {
                        "Removes the attachment"
                    } else {
                        "No stat change"
                    },
                    "",
                    true
                ]
                .to_variant(),
            );
        }
        for line in lines.iter_shared() {
            if y > col.end().y {
                break;
            }
            let fields = line.to::<VarArray>();
            let colour = if fields.at(2).booleanize() { GOOD } else { BAD };
            let delta = fields.at(1).stringify();
            self.text(
                Vector2::new(col.position.x + 4. * u, y),
                &delta,
                15.,
                alpha(colour, fade),
                true,
                -1.,
                false,
            );
            self.text(
                Vector2::new(col.position.x + 64. * u, y),
                &fields.at(0).stringify(),
                15.,
                alpha(if delta.is_empty() { colour } else { DIM }, fade),
                false,
                -1.,
                false,
            );
            y += 24. * u;
        }
    }
}
fn zoom(id: &StringName) -> Option<GString> {
    let entry = crate::gs_weapon::aw_dress::entry(id);
    let zoom = entry
        .get("zoom")
        .map_or(0., |v| crate::game_frame::float(&v));
    if zoom <= 0. {
        return None;
    }
    let times = 1. / zoom;
    Some(GString::from(&if (times - times.round()).abs() < 0.15 {
        format!("{}x", times.round() as i64)
    } else {
        format!("{times:.1}x")
    }))
}
pub(super) fn overlay(view: &mut Obj) {
    let Some(base) = obj(view, "_base") else {
        return;
    };
    let Some(o) = child(view, "_overlay") else {
        return;
    };
    let size = view.clone().cast::<Control>().get_size();
    let u = size.y / 900.;
    let a = num(view, "_open_t") as f32;
    let mut p = Paint {
        o,
        plain: view.get("_font").to(),
        bold: view.get("_font_bold").to(),
        size,
        u,
        a,
    };
    let name = base.get("display_name").to::<GString>();
    let title = if name.is_empty() {
        base.get("id").stringify().capitalize()
    } else {
        name
    };
    p.text(
        Vector2::new(40., 52.) * u,
        &"GUNSMITH".into(),
        13.,
        alpha(ACCENT, a),
        true,
        -1.,
        false,
    );
    p.text(
        Vector2::new(40., 92.) * u,
        &title.to_upper(),
        36.,
        alpha(INK, a),
        true,
        -1.,
        false,
    );
    p.hints(flag(view, "_pad"));
    p.chips(view);
    p.column(view);
    p.stats(view);
}
