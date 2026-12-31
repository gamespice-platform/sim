//! `GSSimStatGraph`: the bars behind a connection overlay, kept here and drawn one batch a graph.

use godot::classes::RenderingServer;
use godot::prelude::*;
use gs_sim_present::stat_graph::{Bar, Bucket, History, Look, Plot, under};

fn rgba(c: Color) -> [f32; 4] {
    [c.r, c.g, c.b, c.a]
}

fn all(colours: &PackedColorArray) -> Vec<[f32; 4]> {
    colours.as_slice().iter().map(|&c| rgba(c)).collect()
}

fn plot(rect: Rect2, bar: f64, step: f64) -> Plot {
    Plot {
        rect: [rect.position.x, rect.position.y, rect.size.x, rect.size.y],
        bar,
        step,
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimStatGraph {
    history: History,
    /// The measured points of the last [method ping].
    measured: Vec<Vector2>,
    /// What the last call drew, for [method drawn].
    bars: Vec<Bar>,
}

impl GSSimStatGraph {
    fn draw(&mut self, item: Rid, bars: Vec<Bar>) {
        self.bars = bars;
        if self.bars.is_empty() || item.is_invalid() {
            return;
        }
        let count = self.bars.len();
        let mut points = Vec::with_capacity(count * 4);
        let mut shades = Vec::with_capacity(count * 4);
        let mut corners = Vec::with_capacity(count * 6);
        for bar in &self.bars {
            let [x, y, w, h] = bar.rect;
            let [r, g, b, a] = bar.colour;
            let first = points.len() as i32;
            points.extend([
                Vector2::new(x, y),
                Vector2::new(x + w, y),
                Vector2::new(x + w, y + h),
                Vector2::new(x, y + h),
            ]);
            shades.extend([Color::from_rgba(r, g, b, a); 4]);
            corners.extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
        }
        RenderingServer::singleton().canvas_item_add_triangle_array(
            item,
            &PackedInt32Array::from(&corners[..]),
            &PackedVector2Array::from(&points[..]),
            &PackedColorArray::from(&shades[..]),
        );
    }
}

#[godot_api]
impl GSSimStatGraph {
    /// Forgets every bucket.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimStatGraph.clear");
        self.history.clear();
    }

    /// How many buckets are held.
    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimStatGraph.size");
        self.history.len() as i64
    }

    /// Closes a bucket: bytes by channel each way, [param packets] in and out, the slowest frame's
    /// [param parts] (wall, physics, script, render, microseconds), the ping (below 0 unknown) and whether
    /// it was measured in this bucket. The oldest go past [param capacity].
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push(
        &mut self,
        arrived: PackedInt64Array,
        departed: PackedInt64Array,
        packets: Vector2i,
        parts: PackedInt32Array,
        rtt: f64,
        fresh: bool,
        capacity: i64,
    ) {
        crate::calls::hit("GSSimStatGraph.push");
        let mut slowest = [0; 4];
        for (to, from) in slowest.iter_mut().zip(parts.as_slice()) {
            *to = *from;
        }
        let bucket = Bucket {
            arrived: arrived.to_vec(),
            departed: departed.to_vec(),
            packets_in: i64::from(packets.x),
            packets_out: i64::from(packets.y),
            parts: slowest,
            rtt,
            fresh,
        };
        self.history.push(bucket, capacity.max(0) as usize);
    }

    /// Over the last [param window] buckets the bytes in and out and the packets in and out; over all of them
    /// the 90th percentile of the bytes a second in and out, and the highest ping.
    #[func]
    pub(crate) fn figures(&self, window: i64, bucket_sec: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimStatGraph.figures");
        let f = self.history.figures(window.max(0) as usize, bucket_sec);
        PackedFloat64Array::from(&[
            f.bytes_in as f64,
            f.bytes_out as f64,
            f.packets_in as f64,
            f.packets_out as f64,
            f.usual_in,
            f.usual_out,
            f.peak_rtt,
        ])
    }

    /// Draws the arrivals (or the departures) by channel in [param rect] on the canvas item [param item], for a
    /// `_draw`: [param full] bytes a second to the height, a [param cap] on a bar past it, and with [param lit] a
    /// lit top on the others.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn channels(
        &mut self,
        item: Rid,
        departed: bool,
        rect: Rect2,
        bar: f64,
        step: f64,
        full: f64,
        bucket_sec: f64,
        colours: PackedColorArray,
        alpha: f64,
        cap: Color,
        lit: bool,
    ) {
        crate::calls::hit("GSSimStatGraph.channels");
        let bands = all(&colours);
        let look = Look {
            bands: &bands,
            alpha,
            cap: rgba(cap),
            lit,
        };
        let bars = self
            .history
            .channels(departed, &plot(rect, bar, step), full, bucket_sec, &look);
        self.draw(item, bars);
    }

    /// Draws each bucket's slowest frame by part, the wait on top in one of [param grades] (good, fair, poor).
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frames(
        &mut self,
        item: Rid,
        rect: Rect2,
        bar: f64,
        step: f64,
        colours: PackedColorArray,
        grades: PackedColorArray,
    ) {
        crate::calls::hit("GSSimStatGraph.frames");
        let grades = all(&grades);
        let [good, fair, poor] = grades[..] else {
            godot_error!("GSSimStatGraph.frames: three grades, not {}", grades.len());
            return;
        };
        let bars = self
            .history
            .frames(&plot(rect, bar, step), &all(&colours), &[good, fair, poor]);
        self.draw(item, bars);
    }

    /// The ping line's points, [param full] milliseconds to the height; with [param filled] the area under it is
    /// drawn in [param colour].
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ping(
        &mut self,
        item: Rid,
        rect: Rect2,
        bar: f64,
        step: f64,
        full: f64,
        colour: Color,
        filled: bool,
    ) -> PackedVector2Array {
        crate::calls::hit("GSSimStatGraph.ping");
        let at = plot(rect, bar, step);
        let points = self.history.ping(&at, full);
        self.measured.clear();
        self.measured.extend(
            points
                .iter()
                .filter(|(_, fresh)| *fresh)
                .map(|([x, y], _)| Vector2::new(*x, *y)),
        );
        let bars = if filled {
            under(&points, &at, rgba(colour))
        } else {
            Vec::new()
        };
        self.draw(item, bars);
        points
            .iter()
            .map(|([x, y], _)| Vector2::new(*x, *y))
            .collect()
    }

    /// Draws a dot on every point of the last [method ping] that was measured, and returns them.
    #[func]
    pub(crate) fn dots(&self, item: Rid, radius: f64, colour: Color) -> PackedVector2Array {
        crate::calls::hit("GSSimStatGraph.dots");
        if !item.is_invalid() {
            let mut server = RenderingServer::singleton();
            for &at in &self.measured {
                server.canvas_item_add_circle(item, at, radius as f32, colour);
            }
        }
        PackedVector2Array::from(&self.measured[..])
    }

    /// The rectangles of the last graph drawn, eight floats each: x, y, width, height, red, green, blue, alpha.
    /// For a check.
    #[func]
    fn drawn(&self) -> PackedFloat32Array {
        crate::calls::hit("GSSimStatGraph.drawn");
        self.bars
            .iter()
            .flat_map(|bar| bar.rect.into_iter().chain(bar.colour))
            .collect()
    }
}
