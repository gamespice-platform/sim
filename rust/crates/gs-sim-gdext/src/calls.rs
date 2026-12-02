//! `GSSimCalls`: how many times scripts called each `#[func]` of this library, for finding many tiny calls a frame.
//!
//! Every `#[func]` starts with [`hit`] (tools/native_calls.py adds the line and its `--check` fails on a missing one).
//! Off by default: then a call costs one relaxed atomic load. On, a call takes an uncontended mutex and bumps its name's
//! count; [`GSSimCalls::take`] hands the counts over and starts again. GameSpice Profiler reads them per frame.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use godot::prelude::*;

static ON: AtomicBool = AtomicBool::new(false);
static COUNTS: Mutex<Option<HashMap<&'static str, i64>>> = Mutex::new(None);

/// Counts one call of `name` ("Class.method") while counting is on.
#[inline(always)]
pub fn hit(name: &'static str) {
    if ON.load(Ordering::Relaxed) {
        count(name);
    }
}

#[cold]
#[inline(never)]
fn count(name: &'static str) {
    let mut guard = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    *guard
        .get_or_insert_with(HashMap::new)
        .entry(name)
        .or_insert(0) += 1;
}

/// The counts since the last take, emptied.
fn drain() -> Vec<(&'static str, i64)> {
    let mut guard = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<(&'static str, i64)> = guard
        .as_mut()
        .map(|m| m.drain().collect())
        .unwrap_or_default();
    out.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    out
}

/// Static switch and reader of the per-method call counts (process-wide, every thread).
#[derive(GodotClass)]
#[class(base = Object, no_init)]
pub struct GSSimCalls;

#[godot_api]
impl GSSimCalls {
    /// Starts (true) or stops (false) counting. Stopping keeps the counts until [method take].
    #[func]
    fn set_enabled(on: bool) {
        ON.store(on, Ordering::Relaxed);
    }

    /// Whether calls are being counted.
    #[func]
    fn enabled() -> bool {
        ON.load(Ordering::Relaxed)
    }

    /// "Class.method" to the number of calls since the last take, most called first; the counts start again from zero.
    #[func]
    fn take() -> VarDictionary {
        let mut d = VarDictionary::new();
        for (name, n) in drain() {
            d.set(name, n);
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_while_on_and_take_empties() {
        hit("A.off");
        ON.store(true, Ordering::Relaxed);
        hit("A.b");
        hit("A.b");
        hit("A.c");
        ON.store(false, Ordering::Relaxed);
        hit("A.b");
        let got = drain();
        assert_eq!(got, vec![("A.b", 2), ("A.c", 1)]);
        assert!(drain().is_empty());
    }
}
