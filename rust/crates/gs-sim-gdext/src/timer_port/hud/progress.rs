//! Only refresh the moving labels between section boundaries.
use super::*;

fn fmt(seconds: f64) -> GString {
    if seconds.is_nan() || seconds <= 0. {
        return GString::from("-");
    }
    GString::from(time(seconds, false).as_str())
}
pub(super) fn delta(seconds: f64) -> GString {
    let text = time(seconds, true);
    if seconds.abs() >= 60. {
        return GString::from(text.as_str());
    }
    let rest = &text[3..];
    let rest = if rest.starts_with('0') && !rest.starts_with("0.") {
        &rest[1..]
    } else {
        rest
    };
    GString::from(format!("{}{rest}", &text[..1]).as_str())
}
fn put(view: &mut Control, key: &str, value: impl ToGodot) {
    view.set(key, &value.to_variant());
}
struct Run {
    status: i64,
    elapsed: f64,
    splits: VarDictionary,
    offset: f64,
    rate: f64,
}
impl Run {
    fn line(&self, k: usize, total: usize) -> f64 {
        if k == 0 {
            return 0.;
        }
        if k >= total {
            return if self.status == 3 { self.elapsed } else { -1. };
        }
        self.splits.get(k as i64).map_or(-1., |v| {
            ((crate::game_frame::float(&v) - self.offset) * self.rate).max(0.)
        })
    }
}
struct Cells {
    comparison: PackedFloat64Array,
    best: PackedFloat64Array,
    delta: PackedStringArray,
    delta_col: Array<Color>,
    times: PackedStringArray,
    time_col: Array<Color>,
    dim: Color,
    neutral: Color,
    behind: Color,
    ahead: Color,
    gold: Color,
}
impl Cells {
    fn new(view: &Control) -> Self {
        Self {
            comparison: view.get("_snap_cmp").to(),
            best: view.get("_snap_best").to(),
            delta: view.get("_delta_text").to(),
            delta_col: view.get("_delta_col").to(),
            times: view.get("_time_text").to(),
            time_col: view.get("_time_col").to(),
            dim: colour(view, "dim_colour"),
            neutral: colour(view, "neutral_colour"),
            behind: colour(view, "behind_colour"),
            ahead: colour(view, "ahead_colour"),
            gold: colour(view, "gold_colour"),
        }
    }
    fn live(&mut self, run: &Run, k: usize) {
        let cmp = self.comparison.as_slice()[k];
        let late = run.status == 1 && cmp > 0. && run.elapsed > cmp;
        self.delta[k] = if late {
            delta(run.elapsed - cmp)
        } else {
            GString::new()
        };
        self.delta_col
            .set(k, if late { self.behind } else { self.dim });
    }
    fn row(&mut self, run: &Run, k: usize, current: usize, total: usize) {
        let cmp = self.comparison.as_slice()[k];
        let cumulative = run.line(k, total);
        if cumulative < 0. {
            self.times[k] = fmt(cmp);
            self.time_col.set(k, self.dim);
            self.delta[k] = GString::new();
            self.delta_col.set(k, self.dim);
            if k == current {
                self.live(run, k);
            }
            return;
        }
        self.times[k] = fmt(cumulative);
        self.time_col.set(k, self.neutral);
        if cmp <= 0. {
            self.delta[k] = GString::from("-");
            self.delta_col.set(k, self.dim);
            return;
        }
        let diff = cumulative - cmp;
        let prev = run.line(k - 1, total);
        let ink = if prev >= 0.
            && prev <= cumulative
            && self.best.as_slice()[k] > 0.
            && cumulative - prev < self.best.as_slice()[k]
        {
            self.gold
        } else if diff == 0. {
            self.neutral
        } else if diff < 0. {
            self.ahead
        } else {
            self.behind
        };
        self.delta[k] = delta(diff);
        self.delta_col.set(k, ink);
    }
    fn footer(
        &self,
        view: &mut Control,
        run: &Run,
        current: usize,
        total: usize,
        structural: bool,
    ) {
        let best = self.best.as_slice()[current];
        let prev = run.line(current - 1, total);
        let live = if run.status == 1 && prev >= 0. {
            run.elapsed - prev
        } else {
            -1.
        };
        let segment = GString::from(format!("{} / {}", fmt(live), fmt(best)).as_str());
        let ink = if live >= 0. && best > 0. && live > best {
            self.behind
        } else {
            self.neutral
        };
        if !structural {
            let i = integer(view, "_seg_idx");
            if i >= 0 {
                let mut values = view.get("_footer_right").to::<PackedStringArray>();
                let mut colours = view.get("_footer_col").to::<Array<Color>>();
                values[i as usize] = segment;
                colours.set(i as usize, ink);
                put(view, "_footer_right", values);
            }
            return;
        }
        let mut names = PackedStringArray::new();
        let mut values = PackedStringArray::new();
        let mut colours = Array::<Color>::new();
        let mut add = |name: GString, value: GString, ink: Color| {
            names.push(&name);
            values.push(&value);
            colours.push(ink);
        };
        let reference = crate::game_frame::float(&view.get("comparison_total"));
        if flag(view, "show_comparison") {
            add(
                view.get("comparison_name").to(),
                fmt(reference),
                self.neutral,
            );
        }
        let best = view.get("_best").to::<PackedFloat64Array>();
        let values_best = &best.as_slice()[1..];
        let sum = if values_best.iter().all(|v| *v > 0.) {
            values_best.iter().sum()
        } else {
            -1.
        };
        if flag(view, "show_sum_of_best") {
            add(GString::from("Sum of best"), fmt(sum), self.neutral);
        }
        if flag(view, "show_possible_save") {
            let known = sum >= 0. && reference > 0.;
            add(
                GString::from("Possible save"),
                fmt(if known { reference - sum } else { -1. }),
                if known { self.ahead } else { self.dim },
            );
        }
        let mut index = -1;
        if flag(view, "show_segment") {
            index = i64::from(flag(view, "show_comparison"))
                + i64::from(flag(view, "show_sum_of_best"))
                + i64::from(flag(view, "show_possible_save"));
            add(GString::from("Segment"), segment, ink);
        }
        put(view, "_seg_idx", index);
        put(view, "_footer_left", names);
        put(view, "_footer_right", values);
        put(view, "_footer_col", colours);
    }
}
pub(super) fn refresh(view: &mut Gd<Control>, force: bool) {
    let total = integer(view, "section_count");
    if total <= 0 {
        return;
    }
    let host = view.clone().upcast::<Object>();
    let mut source = obj(&host, "run");
    let id = source.as_ref().map_or(0, |r| r.instance_id().to_i64());
    let status = source.as_ref().map_or(-1, |r| r.get("status").to::<i64>());
    let stage = source.as_ref().map_or(0, |r| r.get("stage").to::<i64>());
    let elapsed = source.as_mut().map_or(0., clock::reading);
    let splits = source
        .as_ref()
        .map_or_else(VarDictionary::new, |r| r.get("splits").to());
    let current = if status == 3 {
        total
    } else {
        (stage + 1).min(total)
    };
    let fresh = id != integer(view, "_sig_run")
        || stage < integer(view, "_sig_stage")
        || (status == 1 && matches!(integer(view, "_sig_status"), 0 | 3));
    let version = integer(view, "_version");
    let structural = force
        || fresh
        || stage != integer(view, "_sig_stage")
        || status != integer(view, "_sig_status")
        || version != integer(view, "_sig_version")
        || splits.len() as i64 != integer(view, "_sig_splits");
    let live = if status == 1 {
        (elapsed * 100.) as i64
    } else {
        0
    };
    if !structural && live == integer(view, "_sig_live") {
        return;
    }
    if fresh {
        // Through the array type: a Variant copy would share the script's array.
        let cmp = view.get("_cmp").to::<PackedFloat64Array>();
        let best = view.get("_best").to::<PackedFloat64Array>();
        put(view, "_snap_cmp", cmp);
        put(view, "_snap_best", best);
    }
    if structural {
        put(view, "_sig_run", id);
        put(view, "_sig_stage", stage);
        put(view, "_sig_status", status);
        put(view, "_sig_version", version);
        put(view, "_sig_splits", splits.len() as i64);
        put(view, "_current", current);
    }
    put(view, "_sig_live", live);
    let run = Run {
        status,
        elapsed,
        splits,
        offset: source.as_ref().map_or(0., |r| num(r, "start_offset")),
        rate: source
            .as_ref()
            .map_or(0., |r| num(r, "tick_interval") * num(r, "time_scale")),
    };
    let mut cells = Cells::new(view);
    let current = current as usize;
    let total = total as usize;
    if structural {
        for k in 1..=total {
            cells.row(&run, k, current, total);
        }
        put(view, "_time_text", cells.times.clone());
    } else if status != 3 {
        cells.live(&run, current);
    }
    cells.footer(view, &run, current, total, structural);
    put(view, "_delta_text", cells.delta);
    view.queue_redraw();
}
