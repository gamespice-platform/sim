//! `GSSimDeadlines`: expiry ticks the script pushes on write, so a per-tick expiry walk is one call.

use godot::prelude::*;
use gs_sim_timer::deadlines::Deadlines;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeadlines {
    held: Deadlines,
    /// Nanoseconds [method advance] has run, only while a key is held.
    clock: i64,
}

#[godot_api]
impl GSSimDeadlines {
    /// Sets or moves [param key]'s due tick; a held key keeps its place in the order.
    #[func]
    fn set_due(&mut self, key: i64, due: i64) {
        crate::calls::hit("GSSimDeadlines.set_due");
        self.held.set(key, due);
    }

    #[func]
    fn clear(&mut self, key: i64) {
        crate::calls::hit("GSSimDeadlines.clear");
        self.held.clear(key);
    }

    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimDeadlines.reset");
        self.held.reset();
    }

    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimDeadlines.size");
        self.held.len() as i64
    }

    /// The places in [param rows] whose time under [param key] (plus [param plus], when named) has come at [param now].
    #[func]
    fn rows_due(&self, rows: VarArray, key: GString, plus: GString, now: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimDeadlines.rows_due");
        rows.iter_shared()
            .enumerate()
            .filter(|(_, row)| over(row, &key, &plus, now))
            .map(|(at, _)| at as i32)
            .collect()
    }

    /// The keys of [param rows] whose value's time under [param key] has come at [param now].
    #[func]
    fn keys_due(&self, rows: VarDictionary, key: GString, now: f64) -> VarArray {
        crate::calls::hit("GSSimDeadlines.keys_due");
        let mut out = VarArray::new();
        for (id, row) in rows.iter_shared() {
            if over(&row, &key, &GString::new(), now) {
                out.push(&id);
            }
        }
        out
    }

    /// The keys due at [param tick] or before, in first-set order. They stay held until cleared.
    #[func]
    fn due(&self, tick: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimDeadlines.due");
        self.held.due(tick).collect()
    }

    /// [param key] falls due [param seconds] from now on the clock [method advance] runs.
    #[func]
    fn wait(&mut self, key: i64, seconds: f64) {
        crate::calls::hit("GSSimDeadlines.wait");
        self.held.set(key, self.clock + nanos(seconds));
    }

    /// Runs the clock by [param delta] seconds: the keys that fell due, in first-set order, which are held no longer.
    #[func]
    fn advance(&mut self, delta: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimDeadlines.advance");
        if self.held.is_empty() {
            return PackedInt64Array::new();
        }
        self.clock += nanos(delta);
        self.held.take_due(self.clock).into()
    }
}

/// What `row` (a Dictionary or an Object) holds under `key`, as a time.
fn time(row: &Variant, key: &GString) -> Option<f64> {
    if let Ok(row) = row.try_to::<VarDictionary>() {
        return row.get(key)?.try_to().ok();
    }
    let row = row.try_to::<Gd<Object>>().ok()?;
    row.get(&StringName::from(key)).try_to().ok()
}

/// Whether `row`'s time (under `key`, plus what it holds under `plus` unless that is empty) has come at `now`; a
/// negative time never does.
fn over(row: &Variant, key: &GString, plus: &GString, now: f64) -> bool {
    let extra = if plus.is_empty() {
        0.0
    } else {
        time(row, plus).unwrap_or(0.0)
    };
    time(row, key).is_some_and(|at| at >= 0.0 && at + extra <= now)
}

fn nanos(seconds: f64) -> i64 {
    (seconds * 1e9).round() as i64
}
