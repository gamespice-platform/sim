use super::*;

struct Columns<'a> {
    view: &'a mut Control,
    font: Gd<Font>,
    px: i32,
    left: f32,
    right: f32,
    ascent: f32,
    dim: Color,
}
impl Columns<'_> {
    fn line(&mut self, y: f32) {
        self.view
            .draw_line_ex(
                Vector2::new(self.left, y),
                Vector2::new(self.right, y),
                Color::from_rgba(1., 1., 1., 0.15),
            )
            .width(1.)
            .done();
    }
    fn label(&mut self, y: f32, text: &GString, colour: Color) {
        self.view
            .draw_string_ex(&self.font, Vector2::new(self.left, y + self.ascent), text)
            .font_size(self.px)
            .modulate(colour)
            .done();
    }
    fn value(&mut self, y: f32, right: f32, text: &GString, colour: Color) {
        if text.is_empty() {
            return;
        }
        let x = right - width(&self.font, text, self.px);
        self.view
            .draw_string_ex(&self.font, Vector2::new(x, y + self.ascent), text)
            .font_size(self.px)
            .modulate(colour)
            .done();
    }
}
fn tint(array: &Array<Color>, index: usize, default: Color) -> Color {
    array.get(index).unwrap_or(default)
}
pub(super) fn layout(view: &mut Control, draw: bool) -> Vector2 {
    let count = integer(view, "section_count");
    if count <= 0 {
        return Vector2::ZERO;
    }
    let font = font(view);
    let scale = view.get_theme_default_base_scale();
    let px = ((integer(view, "font_size") as f32 * scale).round() as i32).max(8);
    let line = font.as_ref().map_or(px as f32, |f| height(f, px));
    let gap = number(view, "row_spacing") * scale;
    let pad = view.get("padding").to::<Vector2>() * scale;
    let max = integer(view, "max_rows");
    let rows = count.min(max);
    let footer = view.get("_footer_left").to::<PackedStringArray>();
    let mut h = rows as f32 * line + (rows - 1).max(0) as f32 * gap;
    if !footer.is_empty() {
        h += footer.len() as f32 * line + 4. * scale;
    }
    let plate = Vector2::new(number(view, "panel_width") * scale, h + pad.y * 2.);
    let Some(font) = font.filter(|_| draw) else {
        return plate;
    };
    let origin = Vector2::new(
        number(view, "margin_left") * scale,
        (view.get_size().y - plate.y) * 0.5,
    );
    let panel = colour(view, "panel_colour");
    if panel.a > 0. {
        let radius = number(view, "panel_radius");
        box_at(
            view,
            "_plate",
            Rect2::new(origin, plate),
            radius,
            panel,
            Color::TRANSPARENT_WHITE,
            0,
        );
    }
    let left = origin.x + pad.x;
    let right = origin.x + plate.x - pad.x;
    let delta_right = right - width(&font, &GString::from("00:00.000"), px) - 6. * scale;
    let mut y = origin.y + pad.y;
    let current = integer(view, "_current");
    let slots = (max - 1).clamp(1, (count - 1).max(1));
    let first = if slots >= count - 1 {
        1
    } else {
        (current - 1).clamp(1, count - slots)
    };
    let windowed = count > max;
    let neutral = colour(view, "neutral_colour");
    let selected = colour(view, "current_row_colour");
    let times = view.get("_time_text").to::<PackedStringArray>();
    let deltas = view.get("_delta_text").to::<PackedStringArray>();
    let time_col = view.get("_time_col").to::<Array<Color>>();
    let delta_col = view.get("_delta_col").to::<Array<Color>>();
    let mut cols = Columns {
        ascent: font.get_ascent_ex().font_size(px).done(),
        dim: colour(view, "dim_colour"),
        view,
        font,
        px,
        left,
        right,
    };
    for i in 0..rows {
        let finish = windowed && i == rows - 1;
        let section = if finish { count } else { first + i };
        if finish && first + slots < count {
            cols.line(y - gap * 0.5);
        }
        if section == current {
            cols.view.draw_rect(
                Rect2::new(
                    Vector2::new(left - 3. * scale, y),
                    Vector2::new(right - left + 6. * scale, line),
                ),
                selected,
            );
        }
        let label = if section >= count {
            GString::from("Finish")
        } else {
            GString::from(format!("Stage {section}").as_str())
        };
        cols.label(
            y,
            &label,
            if section <= current {
                neutral
            } else {
                cols.dim
            },
        );
        let index = section as usize;
        if let Some(text) = deltas.get(index) {
            cols.value(y, delta_right, &text, tint(&delta_col, index, cols.dim));
        }
        if let Some(text) = times.get(index) {
            cols.value(y, right, &text, tint(&time_col, index, cols.dim));
        }
        y += line + gap;
    }
    if !footer.is_empty() {
        y += 4. * scale - gap;
        cols.line(y - 2. * scale);
        let values = cols.view.get("_footer_right").to::<PackedStringArray>();
        let colours = cols.view.get("_footer_col").to::<Array<Color>>();
        for (i, label) in footer.as_slice().iter().enumerate() {
            cols.label(y, label, cols.dim);
            if let Some(value) = values.get(i) {
                cols.value(y, right, &value, tint(&colours, i, cols.dim));
            }
            y += line;
        }
    }
    plate
}
