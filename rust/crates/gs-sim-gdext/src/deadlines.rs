//! `GSSimDeadlines`: expiry ticks the script pushes on write, so a per-tick expiry walk is one call.

use godot::builtin::{AnyArray, AnyDictionary};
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
    pub(crate) fn set_due(&mut self, key: i64, due: i64) {
        crate::calls::hit("GSSimDeadlines.set_due");
        self.held.set(key, due);
    }

    /// Files `loading[key]`'s due time: its `until`, or the sooner `grace_until` while it is not `covered`.
    #[func]
    fn file(&mut self, loading: VarDictionary, key: i64) {
        crate::calls::hit("GSSimDeadlines.file");
        let Some(entry) = loading
            .get(key)
            .and_then(|e| e.try_to::<VarDictionary>().ok())
        else {
            return;
        };
        let ms = |name: &str| {
            entry
                .get(name)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or(0)
        };
        let mut at = ms("until");
        if !entry.get("covered").is_some_and(|v| v.booleanize()) {
            at = at.min(ms("grace_until"));
        }
        self.held.set(key, at);
    }

    /// A seat starts loading at [param now]: its row in [param loading], filed.
    #[func]
    fn start(
        &mut self,
        mut loading: VarDictionary,
        key: i64,
        covered: bool,
        now: i64,
        timeout_ms: i64,
        grace_ms: i64,
    ) {
        crate::calls::hit("GSSimDeadlines.start");
        let mut entry = VarDictionary::new();
        entry.set("until", now + timeout_ms);
        entry.set("covered", covered);
        entry.set("grace_until", now + grace_ms);
        loading.set(key, &entry);
        self.file(loading, key);
    }

    /// Settles the loading seats that are due at [param now]: `owner._timed_out(key)` past `until`, else
    /// `owner._finish_loading(key, why)` for one that never covered again.
    #[func(gd_self)]
    pub(crate) fn poll(this: Gd<Self>, mut owner: Gd<Object>, loading: VarDictionary, now: i64) {
        crate::calls::hit("GSSimDeadlines.poll");
        if loading.is_empty() {
            return;
        }
        let due: Vec<i64> = this.bind().held.due(now).collect();
        // No borrow is held across the owner's calls: they clear keys here.
        let mut solver = this.clone();
        for key in due {
            let Some(entry) = loading
                .get(key)
                .and_then(|e| e.try_to::<VarDictionary>().ok())
            else {
                solver.bind_mut().held.clear(key);
                continue;
            };
            let ms = |name: &str| {
                entry
                    .get(name)
                    .and_then(|v| v.try_to_relaxed::<i64>().ok())
                    .unwrap_or(0)
            };
            if now >= ms("until") {
                owner.call("_timed_out", &[key.to_variant()]);
            } else if !entry.get("covered").is_some_and(|v| v.booleanize())
                && now >= ms("grace_until")
            {
                owner.call(
                    "_finish_loading",
                    &[key.to_variant(), "did not re-cover".to_variant()],
                );
            }
        }
    }

    #[func]
    pub(crate) fn clear(&mut self, key: i64) {
        crate::calls::hit("GSSimDeadlines.clear");
        self.held.clear(key);
    }

    #[func]
    pub(crate) fn reset(&mut self) {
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
    fn rows_due(&self, rows: AnyArray, key: GString, plus: GString, now: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimDeadlines.rows_due");
        rows.iter_shared()
            .enumerate()
            .filter(|(_, row)| over(row, &key, &plus, now))
            .map(|(at, _)| at as i32)
            .collect()
    }

    /// The keys of [param rows] whose value's time under [param key] has come at [param now].
    #[func]
    fn keys_due(&self, rows: AnyDictionary, key: GString, now: f64) -> VarArray {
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
    pub(crate) fn due(&self, tick: i64) -> PackedInt64Array {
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

    /// [method advance], telling [param to] the [param names] entry of each key that fell due.
    #[func(gd_self)]
    pub(crate) fn tell(mut this: Gd<Self>, delta: f64, to: Callable, names: AnyArray) {
        crate::calls::hit("GSSimDeadlines.tell");
        // No borrow is held across the calls: they may file new waits here.
        let due = this.bind_mut().advance(delta);
        for &key in due.as_slice() {
            if let Some(name) = names.get(key as usize) {
                to.call(&[name]);
            }
        }
    }
}

/// What `row` (a Dictionary or an Object) holds under `key`, as a time.
fn time(row: &Variant, key: &GString) -> Option<f64> {
    if let Ok(row) = row.try_to::<VarDictionary>() {
        return row.get(key)?.try_to_relaxed().ok();
    }
    let row = row.try_to::<Gd<Object>>().ok()?;
    row.get(&StringName::from(key)).try_to_relaxed().ok()
}

/// Whether `row`'s time (under `key`, plus what it holds under `plus` unless that is empty) has come at `now`; a
/// negative time never does.
pub(crate) fn over(row: &Variant, key: &GString, plus: &GString, now: f64) -> bool {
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
