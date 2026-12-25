//! The history behind a connection overlay's graphs and the rectangles they are drawn as (gs-menu `GSMenuNetStat`):
//! one [`Bucket`] a bar, stacked by channel or by where the frame went, the ping across them.
//!
//! Script order and precision: script floats are `f64`, whatever sat in a `Vector2`, a `Rect2` or a packed float
//! array went through `f32`.

use std::collections::VecDeque;

/// Milliseconds the frame strip holds.
const TOP_MS: f64 = 50.0;

/// What moved, and the slowest frame, while one bar was open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bucket {
    /// Bytes a channel.
    pub arrived: Vec<i64>,
    pub departed: Vec<i64>,
    pub packets_in: i64,
    pub packets_out: i64,
    /// The slowest frame, microseconds: wall, physics, script, render.
    pub parts: [i32; 4],
    /// Milliseconds, below 0 unknown.
    pub rtt: f64,
    /// Whether the ping was measured in this bucket rather than held.
    pub fresh: bool,
}

/// A filled rectangle: x, y, width, height, and its colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub rect: [f32; 4],
    pub colour: [f32; 4],
}

/// Where a graph is drawn: its rectangle, a bar's width and the step from one bar to the next.
#[derive(Clone, Copy, Debug)]
pub struct Plot {
    pub rect: [f32; 4],
    pub bar: f64,
    pub step: f64,
}

/// How a channel graph is coloured.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    pub bands: &'a [[f32; 4]],
    pub alpha: f64,
    /// The cap of a bar the scale does not hold.
    pub cap: [f32; 4],
    /// Whether a bar that fits gets a lit top.
    pub lit: bool,
}

/// The sums over the last buckets and what the scales are read from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Figures {
    pub bytes_in: i64,
    pub bytes_out: i64,
    pub packets_in: i64,
    pub packets_out: i64,
    /// The 90th percentile of every bucket's bytes a second.
    pub usual_in: f64,
    pub usual_out: f64,
    pub peak_rtt: f64,
}

#[derive(Clone, Debug, Default)]
pub struct History {
    buckets: VecDeque<Bucket>,
}

impl Plot {
    fn end_x(&self) -> f64 {
        f64::from(self.rect[0] + self.rect[2])
    }

    fn end_y(&self) -> f64 {
        f64::from(self.rect[1] + self.rect[3])
    }

    fn top(&self) -> f64 {
        f64::from(self.rect[1])
    }

    fn height(&self) -> f64 {
        f64::from(self.rect[3])
    }

    fn cap(&self, x: f64, colour: [f32; 4]) -> Bar {
        bar([x - 0.5, self.top(), self.bar + 1.0, 2.0], colour)
    }

    /// Stacks `heights` from the bottom, never past the top: the pixels drawn, and whether a band was cut off
    /// (`GSStackedColumn.draw`).
    fn stack(
        &self,
        x: f64,
        heights: impl Iterator<Item = f32>,
        bands: &[[f32; 4]],
        alpha: f64,
        out: &mut Vec<Bar>,
    ) -> (f64, bool) {
        let room = self.height();
        let mut left = room;
        let mut cut = false;
        for (band, height) in heights.enumerate() {
            let mut h = f64::from(height);
            if h <= 0.0 {
                continue;
            }
            if h > left {
                h = left;
                cut = true;
            }
            if h <= 0.0 {
                break;
            }
            let colour = bands
                .get(band % bands.len().max(1))
                .copied()
                .unwrap_or([1.0; 4]);
            out.push(bar(
                [x, self.end_y() - (room - left) - h, self.bar, h],
                faded(colour, f64::from(colour[3]) * alpha),
            ));
            left -= h;
        }
        (f64::from((room - left) as f32), cut)
    }
}

fn bar(rect: [f64; 4], colour: [f32; 4]) -> Bar {
    Bar {
        rect: rect.map(|v| v as f32),
        colour,
    }
}

fn faded(colour: [f32; 4], alpha: f64) -> [f32; 4] {
    [colour[0], colour[1], colour[2], alpha as f32]
}

/// The value nine tenths of the way up `values`.
fn usual(values: &mut [f32]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_unstable_by(f32::total_cmp);
    f64::from(values[((values.len() - 1) as f64 * 0.9) as usize])
}

impl History {
    pub fn len(&self) -> usize {
        self.buckets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buckets.is_empty()
    }

    pub fn clear(&mut self) {
        self.buckets.clear();
    }

    /// Adds the newest bucket and drops the oldest past `capacity`.
    pub fn push(&mut self, bucket: Bucket, capacity: usize) {
        self.buckets.push_back(bucket);
        while self.buckets.len() > capacity {
            self.buckets.pop_front();
        }
    }

    /// The sums of the last `window` buckets, and what the scales read from all of them.
    pub fn figures(&self, window: usize, bucket_sec: f64) -> Figures {
        let mut out = Figures::default();
        let from = self.buckets.len().saturating_sub(window);
        let mut ins = Vec::with_capacity(self.buckets.len());
        let mut outs = Vec::with_capacity(self.buckets.len());
        for (i, bucket) in self.buckets.iter().enumerate() {
            let arrived: i64 = bucket.arrived.iter().sum();
            let departed: i64 = bucket.departed.iter().sum();
            if i >= from {
                out.bytes_in += arrived;
                out.bytes_out += departed;
                out.packets_in += bucket.packets_in;
                out.packets_out += bucket.packets_out;
            }
            ins.push((arrived as f64 / bucket_sec) as f32);
            outs.push((departed as f64 / bucket_sec) as f32);
            out.peak_rtt = out.peak_rtt.max(bucket.rtt);
        }
        out.usual_in = usual(&mut ins);
        out.usual_out = usual(&mut outs);
        out
    }

    /// The left edge of bar `i`: the newest is on the right.
    fn x(&self, plot: &Plot, i: usize) -> f64 {
        plot.end_x() - (self.buckets.len() - i) as f64 * plot.step
    }

    /// Bytes by channel, `full` bytes a second to the graph's height.
    pub fn channels(
        &self,
        departed: bool,
        plot: &Plot,
        full: f64,
        bucket_sec: f64,
        look: &Look,
    ) -> Vec<Bar> {
        let mut out = Vec::with_capacity(self.buckets.len() * 3);
        for (i, bucket) in self.buckets.iter().enumerate() {
            let bytes = if departed {
                &bucket.departed
            } else {
                &bucket.arrived
            };
            let x = self.x(plot, i);
            let heights = bytes
                .iter()
                .map(|&n| (n as f64 / bucket_sec / full * plot.height()) as f32);
            let (drawn, cut) = plot.stack(x, heights, look.bands, look.alpha, &mut out);
            if cut {
                out.push(plot.cap(x, look.cap));
            } else if look.lit && drawn > 1.0 {
                out.push(bar(
                    [x, plot.end_y() - drawn, plot.bar, 1.0],
                    faded(look.cap, 0.4 * look.alpha),
                ));
            }
        }
        out
    }

    /// Each bucket's slowest frame by part, the wait on top in its grade: `grades` holds good, fair and poor.
    pub fn frames(&self, plot: &Plot, bands: &[[f32; 4]], grades: &[[f32; 4]; 3]) -> Vec<Bar> {
        let mut out = Vec::with_capacity(self.buckets.len() * 4);
        let px = plot.height() / TOP_MS;
        for (i, bucket) in self.buckets.iter().enumerate() {
            let ms = f64::from(bucket.parts[0]) / 1000.0;
            if ms <= 0.0 {
                continue;
            }
            let x = self.x(plot, i);
            let heights = bucket.parts[1..]
                .iter()
                .map(|&us| (f64::from(us) / 1000.0 * px) as f32);
            let (stacked, _) = plot.stack(x, heights, bands, 0.85, &mut out);
            let base = plot.end_y() - stacked;
            let wait = (ms * px).min(plot.height()) - (plot.end_y() - base);
            let grade = if ms <= 17.5 {
                grades[0]
            } else if ms <= 34.0 {
                grades[1]
            } else {
                grades[2]
            };
            if wait > 0.0 {
                out.push(bar([x, base - wait, plot.bar, wait], faded(grade, 0.45)));
            }
            if ms > TOP_MS {
                out.push(plot.cap(x, grades[2]));
            }
        }
        out
    }

    /// The ping line's points, `full` milliseconds to the graph's height, and whether each was measured.
    pub fn ping(&self, plot: &Plot, full: f64) -> Vec<([f32; 2], bool)> {
        self.buckets
            .iter()
            .enumerate()
            .filter(|(_, bucket)| bucket.rtt >= 0.0)
            .map(|(i, bucket)| {
                let x = self.x(plot, i) + plot.bar * 0.5;
                let y = plot.end_y() - (bucket.rtt / full).clamp(0.0, 1.0) * plot.height();
                ([x as f32, y as f32], bucket.fresh)
            })
            .collect()
    }
}

/// The area under a ping line, a bar a point.
pub fn under(points: &[([f32; 2], bool)], plot: &Plot, colour: [f32; 4]) -> Vec<Bar> {
    points
        .iter()
        .map(|&([x, y], _)| {
            let (x, y) = (f64::from(x), f64::from(y));
            bar(
                [x - plot.bar * 0.5, y, plot.bar, plot.end_y() - y],
                faded(colour, 0.28),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 0.5];
    const WHITE: [f32; 4] = [1.0; 4];
    const PLOT: Plot = Plot {
        rect: [0.0, 10.0, 100.0, 40.0],
        bar: 3.0,
        step: 4.0,
    };

    fn traffic(arrived: &[i64]) -> Bucket {
        Bucket {
            arrived: arrived.to_vec(),
            rtt: -1.0,
            ..Bucket::default()
        }
    }

    fn look(lit: bool) -> Look<'static> {
        Look {
            bands: &[RED, GREEN],
            alpha: 0.5,
            cap: WHITE,
            lit,
        }
    }

    #[test]
    fn bands_stack_from_the_bottom_with_a_lit_top() {
        let mut history = History::default();
        history.push(traffic(&[10, 0, 20]), 8);
        let bars = history.channels(false, &PLOT, 40.0, 1.0, &look(true));
        assert_eq!(bars.len(), 3);
        assert_eq!(bars[0].rect, [96.0, 40.0, 3.0, 10.0]);
        assert_eq!(bars[1].rect, [96.0, 20.0, 3.0, 20.0]);
        assert_eq!(bars[1].colour, [1.0, 0.0, 0.0, 0.5]);
        assert_eq!(bars[2].rect, [96.0, 20.0, 3.0, 1.0]);
        assert_eq!(bars[2].colour[3], 0.2);
        assert_eq!(
            history
                .channels(false, &PLOT, 40.0, 1.0, &look(false))
                .len(),
            2
        );
    }

    #[test]
    fn a_bar_past_the_scale_is_cut_and_capped() {
        let mut history = History::default();
        history.push(traffic(&[30, 30, 30]), 8);
        let bars = history.channels(false, &PLOT, 40.0, 1.0, &look(true));
        assert_eq!(bars.len(), 3);
        assert_eq!(bars[1].rect, [96.0, 10.0, 3.0, 10.0]);
        assert_eq!(bars[2].rect, [95.5, 10.0, 4.0, 2.0]);
    }

    #[test]
    fn the_oldest_goes_and_the_figures_follow() {
        let mut history = History::default();
        for n in 1..=12 {
            history.push(
                Bucket {
                    packets_in: 1,
                    rtt: n as f64,
                    ..traffic(&[n, n])
                },
                10,
            );
        }
        assert_eq!(history.len(), 10);
        let figures = history.figures(2, 0.5);
        assert_eq!(figures.bytes_in, 46);
        assert_eq!(figures.packets_in, 2);
        assert_eq!(figures.usual_in, 44.0);
        assert_eq!(figures.peak_rtt, 12.0);
        history.clear();
        assert_eq!(history.figures(20, 0.5), Figures::default());
    }

    #[test]
    fn a_frame_is_its_parts_and_the_wait() {
        let mut history = History::default();
        let frame = |parts| Bucket {
            parts,
            ..Bucket::default()
        };
        history.push(frame([0; 4]), 8);
        history.push(frame([20_000, 5_000, 5_000, 0]), 8);
        history.push(frame([60_000, 0, 0, 0]), 8);
        let grades = [RED, GREEN, WHITE];
        let bars = history.frames(&PLOT, &[RED], &grades);
        assert_eq!(bars.len(), 5);
        assert_eq!(bars[2].rect, [92.0, 34.0, 3.0, 8.0]);
        assert_eq!(bars[2].colour, [0.0, 1.0, 0.0, 0.45]);
        assert_eq!(bars[3].rect, [96.0, 10.0, 3.0, 40.0]);
        assert_eq!(bars[4].rect, [95.5, 10.0, 4.0, 2.0]);
    }

    #[test]
    fn the_ping_line_skips_what_is_unknown() {
        let mut history = History::default();
        history.push(traffic(&[]), 8);
        history.push(
            Bucket {
                rtt: 50.0,
                fresh: true,
                ..Bucket::default()
            },
            8,
        );
        let points = history.ping(&PLOT, 100.0);
        assert_eq!(points, vec![([97.5, 30.0], true)]);
        let area = under(&points, &PLOT, RED);
        assert_eq!(area[0].rect, [96.0, 30.0, 3.0, 20.0]);
        assert_eq!(area[0].colour[3], 0.28);
    }
}
