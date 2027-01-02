//! The overlay uses the same graph history for drawing and statistics.
use super::{Graph, Obj, dict, flag, float, graph, int, num, obj, set};
use godot::{
    classes::{Control, Font, StyleBoxFlat, ThemeDb},
    global::HorizontalAlignment,
    prelude::*,
};
const PAD: f32 = 10.;
const GAP: f32 = 6.;
const STRIP: f32 = 30.;
fn value(row: &VarDictionary, key: &str) -> f64 {
    float(&row.get_or_nil(key))
}
fn color(o: &Obj, key: &str) -> Color {
    o.get(key).try_to().unwrap_or(Color::WHITE)
}
fn alpha(mut c: Color, a: f32) -> Color {
    c.a = a;
    c
}
fn bytes(v: f64) -> String {
    if v < 1024. {
        format!("{} B", v.round() as i64)
    } else if v < 10240. {
        format!("{:.1} KB", v / 1024.)
    } else if v < 1048576. {
        format!("{:.0} KB", v / 1024.)
    } else {
        format!("{:.2} MB", v / 1048576.)
    }
}

struct Paint<'a> {
    panel: &'a mut Gd<Control>,
    o: Obj,
    font: Gd<Font>,
    size: i32,
    gutter: f32,
    level: i64,
    header: bool,
    solid: bool,
    graph: Graph,
    fig: VarDictionary,
    channels: PackedColorArray,
    bands: PackedColorArray,
    grades: PackedColorArray,
    text: Color,
    detail: Color,
    accent: Color,
    rule: Color,
    ink: Color,
}
pub(super) fn draw(panel: &mut Gd<Control>) {
    let mut o = panel.clone().upcast::<Object>();
    let Some(graph) = graph(&o) else {
        return;
    };
    let Some(font) = o
        .get("_paint_font")
        .try_to::<Gd<Font>>()
        .ok()
        .or_else(|| ThemeDb::singleton().get_fallback_font())
    else {
        return;
    };
    let kit = obj(&o, "kit");
    let Some(palette) = kit
        .as_ref()
        .and_then(|k| obj(k, "palette"))
        .or_else(|| obj(&o, "_stock_palette"))
    else {
        return;
    };
    let plate = color(&palette, "hud_plate");
    let edge = color(&palette, "hud_edge");
    let header = num(&palette, "header_bar") >= 0.5;
    let size =
        kit.as_ref().map_or(13, |kit| int(kit, "size_small")) as i32 - int(&o, "_shrink") as i32;
    let existing = o.get("_plate").try_to::<Gd<StyleBoxFlat>>().ok();
    let style = if let Some(style) = existing {
        style
    } else {
        let mut style = StyleBoxFlat::new_gd();
        style.set_bg_color(alpha(plate, plate.a.max(0.85)));
        style.set_border_color(edge);
        style.set_border_width_all(1);
        let radius = kit.as_ref().map_or(9, |kit| {
            if !header {
                int(kit, "radius_small")
            } else if num(&palette, "corner") >= 0. {
                int(&palette, "corner")
            } else {
                int(kit, "radius")
            }
        });
        style.set_corner_radius_all(radius as i32);
        if num(&palette, "ghost") >= 0.5 {
            style.set("border_width_bottom", &2i64.to_variant());
            style.set_shadow_color(Color::from_rgba(0., 0., 0., 0.45));
            style.set_shadow_size(12);
        }
        set(&mut o, "_plate", style.clone());
        style
    };
    let bounds = panel.get_size();
    panel.draw_style_box(&style, Rect2::new(Vector2::ZERO, bounds));
    let extras = dict(&palette, "extra");
    let theme = |name: &str, base: Color| {
        extras
            .get(name)
            .or_else(|| extras.get(&StringName::from(name)))
            .and_then(|v| {
                v.try_to::<Color>()
                    .ok()
                    .or_else(|| Color::from_html(&v.stringify()))
            })
            .unwrap_or(base)
    };
    let accent = theme("hud_accent", color(&palette, "accent"));
    let light = plate.luminance() > 0.5;
    let stock = ["6ea8fe", "5fd38d", "f2b45a", "c58af9"]
        .map(|hex| Color::from_html(&GString::from(hex)).unwrap_or(Color::WHITE));
    let tint = |c: Color| if light { c.darkened(0.45) } else { c };
    let count = o
        .get("channel_names")
        .try_to::<PackedStringArray>()
        .map_or(0, |a| a.len());
    let channels = (0..count)
        .map(|i| {
            let base = if i >= 4 {
                stock[i % 4].lightened(0.35)
            } else {
                stock[i]
            };
            theme(&format!("net_{i}"), tint(base))
        })
        .collect();
    let bands = ["net_physics", "net_script", "net_render"]
        .into_iter()
        .zip([stock[3], stock[0], stock[1]])
        .map(|(name, c)| theme(name, tint(c)))
        .collect();
    let grades = ["hud_ahead", "hud_highlight", "hud_behind"]
        .into_iter()
        .map(|key| color(&palette, key))
        .collect();
    let mut paint = Paint {
        panel,
        o: o.clone(),
        font,
        size,
        gutter: num(&o, "_widen") as f32 * 50.,
        level: int(&o, "level"),
        header,
        solid: o.get("style").stringify() == "solid",
        graph,
        fig: dict(&o, "_fig"),
        channels,
        bands,
        grades,
        text: color(&palette, "hud_text"),
        detail: color(&palette, "hud_detail"),
        accent,
        rule: alpha(edge, edge.a.max(0.16)),
        ink: color(&palette, "hud_ink"),
    };
    paint.all(bounds, num(&palette, "dense") >= 0.5);
}
impl Paint<'_> {
    fn width(&self, words: &str, size: i32) -> f32 {
        self.font.get_string_size_ex(words).font_size(size).done().x
    }
    #[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
    fn label(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        text: &str,
        size: i32,
        color: Color,
        align: HorizontalAlignment,
    ) {
        self.panel
            .draw_string_ex(&self.font, Vector2::new(x, y), text)
            .font_size(size)
            .modulate(color)
            .width(width)
            .alignment(align)
            .done();
    }
    fn cell(&mut self, x: f32, y: f32, width: f32, text: &str, color: Color, unit: &str) {
        let mut w = 0.;
        if !text.is_empty() {
            self.label(
                x,
                y,
                width,
                text,
                self.size,
                color,
                HorizontalAlignment::LEFT,
            );
            w = self.width(text, self.size);
        }
        if !unit.is_empty() {
            self.label(
                x + w,
                y,
                (width - w).max(0.),
                unit,
                self.size - 2,
                self.detail,
                HorizontalAlignment::LEFT,
            );
        }
    }
    fn line(&mut self, left: f32, right: f32, y: f32, color: Color) {
        self.panel
            .draw_line_ex(Vector2::new(left, y), Vector2::new(right, y), color)
            .width(1.)
            .done();
    }
    fn dashed(&mut self, rect: Rect2, y: f32, color: Color, length: f32) {
        let mut x = rect.position.x;
        let end = x + rect.size.x;
        while x < end {
            self.line(x, (x + length).min(end), y, color);
            x += length * 2.;
        }
    }
    fn grade(&self, best: bool, ok: bool) -> Color {
        self.grades[if best {
            0
        } else if ok {
            1
        } else {
            2
        }]
    }
    fn all(&mut self, size: Vector2, dense: bool) {
        let line = self.size as f32 + 6.;
        let width = size.x - 2. * PAD;
        let mut y = PAD + 2.;
        if self.header {
            let fs = self.size - 1;
            let title_y = PAD + fs as f32;
            self.label(
                PAD,
                title_y,
                width,
                "NET",
                fs,
                self.accent,
                HorizontalAlignment::LEFT,
            );
            let after = self.width("NET ", fs);
            let transport = self
                .fig
                .get_or_nil("transport")
                .try_to_relaxed::<GString>()
                .unwrap_or_default()
                .to_string();
            self.label(
                PAD + after,
                title_y,
                width - after,
                &transport,
                fs - 1,
                self.detail,
                HorizontalAlignment::LEFT,
            );
            self.line(1., size.x - 1., PAD + line, self.rule);
            y += line + GAP;
        }
        if flag(&self.o, "graph_shown") && self.level >= 2 {
            let gutter = self.gutter;
            let gx = PAD + gutter;
            let height = num(&self.o, "graph_height") as f32;
            let rect = |y, h| Rect2::new(Vector2::new(gx, y), Vector2::new(width - gutter, h));
            self.arrivals(rect(y, height));
            y += height + GAP;
            if self.level >= 3 {
                self.frame(
                    rect(y, STRIP),
                    "out",
                    &format!("{}/s", bytes(num(&self.o, "_out_scale"))),
                );
                self.bars(rect(y, STRIP), true, false);
                y += STRIP + GAP;
                self.frames(rect(y, STRIP));
                y += STRIP + GAP;
            }
            if dense {
                self.line(
                    PAD,
                    size.x - PAD,
                    y - GAP * 0.5,
                    alpha(self.rule, self.rule.a * 0.65),
                );
            }
        }
        self.rows(PAD, y + self.size as f32, width);
    }

    fn frame(&mut self, rect: Rect2, name: &str, scale: &str) {
        let x = rect.position.x;
        let y = rect.position.y;
        let h = rect.size.y;
        let right = x + rect.size.x;
        self.line(x, right, y, self.rule);
        if h >= 40. {
            self.dashed(rect, y + h * 0.5, alpha(self.rule, self.rule.a * 0.65), 2.);
        }
        self.line(x, right, y + h, alpha(self.detail, 0.4));
        let fs = self.size - 2;
        let lx = x - self.gutter;
        self.label(
            lx,
            y + fs as f32 + 1.,
            self.gutter - 6.,
            name,
            fs,
            self.text,
            HorizontalAlignment::LEFT,
        );
        let (sx, sy) = if h >= fs as f32 * 2. + 4. {
            (lx, y + fs as f32 * 2. + 3.)
        } else {
            (lx + self.width(&format!("{name} "), fs), y + fs as f32 + 1.)
        };
        self.label(
            sx,
            sy,
            self.gutter - 4.,
            scale,
            fs - 1,
            self.detail,
            HorizontalAlignment::LEFT,
        );
    }

    fn bars(&mut self, rect: Rect2, out: bool, websocket: bool) {
        let bar = if self.solid { 4. } else { 3. };
        let colors = if websocket {
            PackedColorArray::from(vec![self.accent; self.channels.len()])
        } else {
            self.channels.clone()
        };
        let scale = num(&self.o, if out { "_out_scale" } else { "_in_scale" });
        self.graph.bind_mut().channels(
            self.panel.get_canvas_item(),
            out,
            rect,
            bar,
            4.,
            scale,
            num(&self.o, "bucket_sec"),
            colors,
            if out { 0.75 } else { 0.9 },
            self.text,
            !self.solid,
        );
    }

    fn arrivals(&mut self, rect: Rect2) {
        self.frame(
            rect,
            "in",
            &format!("{}/s", bytes(num(&self.o, "_in_scale"))),
        );
        if !self.fig.get_or_nil("connected").booleanize() {
            self.label(
                rect.position.x,
                rect.position.y + rect.size.y * 0.5 + 5.,
                rect.size.x,
                "not connected",
                self.size,
                alpha(self.detail, 0.85),
                HorizontalAlignment::CENTER,
            );
            return;
        }
        self.bars(
            rect,
            false,
            self.fig.get_or_nil("transport").stringify() == "websocket",
        );
        let ping = value(&self.fig, "rtt");
        let color = if ping < 0. {
            self.detail
        } else {
            self.grade(ping < 80., ping < 160.)
        };
        let scale = num(&self.o, "_rtt_scale");
        let rid = self.panel.get_canvas_item();
        let points = self.graph.bind_mut().ping(
            rid,
            rect,
            if self.solid { 4. } else { 3. },
            4.,
            scale,
            color,
            self.solid,
        );
        let fs = self.size - 2;
        let lx = rect.position.x - self.gutter;
        let bottom = rect.position.y + rect.size.y;
        if rect.size.y >= fs as f32 * 4. + 8. {
            self.label(
                lx,
                bottom - fs as f32 - 4.,
                self.gutter - 6.,
                "ping",
                fs,
                color,
                HorizontalAlignment::LEFT,
            );
            let text = if ping < 0. {
                "—".to_owned()
            } else {
                format!("{} ms", ping.round() as i64)
            };
            self.label(
                lx,
                bottom - 3.,
                self.gutter - 4.,
                &text,
                fs - 1,
                alpha(color, 0.8),
                HorizontalAlignment::LEFT,
            );
        }
        if rect.size.y >= fs as f32 * 6. + 8. {
            self.label(
                lx,
                rect.position.y + (rect.size.y + fs as f32) * 0.5 - 1.,
                self.gutter - 6.,
                &format!("{} ms", (scale * 0.5).round() as i64),
                fs - 1,
                alpha(color, 0.7),
                HorizontalAlignment::RIGHT,
            );
        }
        if points.len() > 1 {
            for (tint, w) in [(alpha(self.ink, 0.5), 3.5), (color, 1.6)] {
                self.panel
                    .draw_polyline_ex(&points, tint)
                    .width(w)
                    .antialiased(true)
                    .done();
            }
        }
        self.graph.bind().dots(rid, 2.5, color);
        if let Some(point) = points.as_slice().last() {
            self.panel.draw_circle(*point, 3., color);
        }
    }

    fn frames(&mut self, rect: Rect2) {
        self.frame(rect, "frame", "50 ms");
        for (fps, color) in [(60., self.grades[0]), (30., self.grades[1])] {
            let y = rect.position.y + rect.size.y * (1. - 20. / fps);
            self.dashed(rect, y, alpha(color, 0.5), 3.);
        }
        self.graph.bind_mut().frames(
            self.panel.get_canvas_item(),
            rect,
            if self.solid { 4. } else { 3. },
            4.,
            self.bands.clone(),
            self.grades.clone(),
        );
    }

    fn frame_rows(&mut self, x: f32, mut y: f32, width: f32) -> f32 {
        let clock = crate::any_dict::element(&self.fig.get_or_nil("clock"));
        let n = |key| value(&clock, key);
        let w = width / 4.;
        let steps = format!(" phys ×{:.1}", n("steps"));
        for (i, (key, unit)) in [
            ("physics_ms", steps.as_str()),
            ("script_ms", " script"),
            ("render_ms", " render"),
            ("wait_ms", " ms wait"),
        ]
        .into_iter()
        .enumerate()
        {
            let color = self.bands.get(i).unwrap_or(self.text);
            self.cell(
                x + i as f32 * w,
                y,
                w,
                &format!("{:.1}", n(key)),
                color,
                unit,
            );
        }
        let lh = self.size as f32 + 6.;
        y += lh;
        let col = width / 3.;
        let f = |key: &str| value(&self.fig, key);
        let draws = format!("{}", f("draw_calls") as i64);
        let objects = format!(" draws  {} obj", f("objects") as i64);
        let pixels = format!("{:.1}M", f("pixels_3d") / 1e6);
        let primitives = format!(" px  {}k prims", (f("primitives") / 1000.).round() as i64);
        self.cell(x, y, col, &draws, self.text, &objects);
        self.cell(x + col, y, col, &pixels, self.text, &primitives);
        let hitches = n("hitches") as i64;
        self.cell(
            x + col * 2.,
            y,
            col,
            &hitches.to_string(),
            self.grade(hitches == 0, hitches < 5),
            &format!(" hitch/m ≤{:.0}ms", n("worst_ms")),
        );
        y + lh
    }
    fn rows(&mut self, x: f32, mut y: f32, width: f32) {
        let fig = self.fig.clone();
        let n = |key| value(&fig, key);
        let col = width / 3.;
        let lh = self.size as f32 + 6.;
        let fps = n("fps").round() as i64;
        self.cell(
            x,
            y,
            col,
            &fps.to_string(),
            self.grade(fps >= 55, fps >= 30),
            &format!(" fps  {:.1} ms", n("frame_ms")),
        );
        if !fig.get_or_nil("connected").booleanize() {
            self.cell(x + col, y, col * 2., "offline", self.detail, "");
            if self.level >= 3 {
                self.frame_rows(x, y + lh, width);
            }
            return;
        }
        let ping = n("rtt");
        if ping >= 0. {
            self.cell(
                x + col,
                y,
                col,
                &(ping.round() as i64).to_string(),
                self.grade(ping < 80., ping < 160.),
                &format!(" ms ±{}", n("jitter").round() as i64),
            );
        } else {
            self.cell(x + col, y, col, "—", self.detail, " ms");
        }
        let transport = fig.get_or_nil("transport").stringify().to_string();
        if !self.header {
            self.label(
                x,
                y,
                width,
                &transport,
                self.size - 2,
                self.detail,
                HorizontalAlignment::RIGHT,
            );
        }
        y += lh;
        self.cell(x, y, col, &bytes(n("in_rate")), self.text, "/s in");
        self.cell(x + col, y, col, &bytes(n("out_rate")), self.text, "/s out");
        let link = crate::any_dict::element(&fig.get_or_nil("link"));
        if link.contains_key("loss") {
            let loss = value(&link, "loss") * 100.;
            self.cell(
                x + col * 2.,
                y,
                col,
                &format!("{loss:.1}%"),
                self.grade(loss < 1., loss < 5.),
                " loss",
            );
        } else if link.contains_key("queued") {
            let queued = value(&link, "queued");
            self.cell(
                x + col * 2.,
                y,
                col,
                &bytes(queued),
                self.grade(queued < 4096., true),
                " queued",
            );
        }
        if self.level < 3 {
            return;
        }
        y += lh;
        self.cell(
            x,
            y,
            col,
            &(n("in_pps").round() as i64).to_string(),
            self.text,
            " pkt/s in",
        );
        self.cell(
            x + col,
            y,
            col,
            &(n("out_pps").round() as i64).to_string(),
            self.text,
            " pkt/s out",
        );
        self.cell(
            x + col * 2.,
            y,
            col,
            &bytes(n("largest")),
            self.text,
            " largest",
        );
        y = self.frame_rows(x, y + lh, width);
        let net = crate::any_dict::element(&fig.get_or_nil("net"));
        if !net.is_empty() {
            let per = value(&net, "replayed") / n("fps").max(1.);
            self.cell(
                x,
                y,
                col,
                &format!("{:.1}", value(&net, "snapshot_ms")),
                self.text,
                " ms/s snap",
            );
            self.cell(
                x + col,
                y,
                col,
                &format!("{per:.0}"),
                self.grade(per < 6., per < 15.),
                &format!(" resim/fr {:.0} ms/s", value(&net, "reconcile_ms")),
            );
            self.cell(
                x + col * 2.,
                y,
                col,
                &(value(&net, "lead") as i64).to_string(),
                self.text,
                &format!(" lead  {:.0} ms/s pred", value(&net, "predict_ms")),
            );
        } else {
            self.cell(x, y, width, "", self.detail, "prediction: not published");
        }
        y += lh;
        let remote = crate::any_dict::element(&fig.get_or_nil("remote"));
        if remote.contains_key("tick") {
            let tick = value(&remote, "tick");
            let fps = value(&remote, "fps");
            self.cell(x, y, col, &(tick as i64).to_string(), self.text, " tick");
            self.cell(
                x + col,
                y,
                col,
                &format!("{fps:.0}"),
                self.grade(fps >= tick * 0.9, true),
                " sv fps",
            );
            self.cell(
                x + col * 2.,
                y,
                col,
                &format!("±{:.1}", value(&remote, "var_ms")),
                self.text,
                " ms sv var",
            );
        } else {
            self.cell(x, y, width, "", self.detail, "server: not reported");
        }
        if flag(&self.o, "graph_shown") {
            self.legend(x, y + lh, width, transport == "websocket");
        }
    }

    fn legend(&mut self, mut x: f32, y: f32, width: f32, websocket: bool) {
        let fs = self.size - 2;
        let top = y - fs as f32 * 0.5 - 3.;
        let end = x + width + 12.;
        let names = self
            .o
            .get("channel_names")
            .try_to::<PackedStringArray>()
            .unwrap_or_default();
        if websocket {
            self.panel.draw_rect(
                Rect2::new(Vector2::new(x, top), Vector2::new(8., 8.)),
                self.accent,
            );
            x += 12.;
            let note = "in: one stream (WebSocket has no channels)   out:";
            self.label(x, y, -1., note, fs, self.detail, HorizontalAlignment::LEFT);
            x += self.width(note, fs) + 6.;
        }
        for (index, label) in names.as_slice().iter().take(4).enumerate() {
            let text = label.to_string();
            let span = if websocket {
                11.
            } else {
                24. + self.width(&text, fs)
            };
            if !websocket && x + span > end {
                break;
            }
            self.panel.draw_rect(
                Rect2::new(Vector2::new(x, top), Vector2::new(8., 8.)),
                self.channels[index],
            );
            if !websocket {
                self.label(
                    x + 12.,
                    y,
                    -1.,
                    &text,
                    fs,
                    self.detail,
                    HorizontalAlignment::LEFT,
                );
            }
            x += span;
        }
    }
}
