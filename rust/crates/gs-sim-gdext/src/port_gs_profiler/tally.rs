//! `GSProfilerNetCost`'s store: bytes per message class and direction, added to once a packet. Main thread only.

use std::cell::RefCell;
use std::collections::BTreeMap;

use godot::prelude::*;

#[derive(Clone, Copy, Default)]
struct Sum {
    bytes: i64,
    messages: i64,
    largest: i64,
}

#[derive(Default)]
struct Tally {
    on: bool,
    /// In, then out.
    classes: BTreeMap<String, [Sum; 2]>,
}

thread_local! {
    static TALLY: RefCell<Tally> = RefCell::default();
}

/// Counts one message of `bytes` sent (`out`) or received for `class`, while a recording runs.
pub(crate) fn packet(class: &StringName, out: bool, bytes: i64) {
    TALLY.with_borrow_mut(|tally| {
        if !tally.on {
            return;
        }
        let row = tally.classes.entry(class.to_string()).or_default();
        let sum = &mut row[usize::from(out)];
        sum.bytes += bytes;
        sum.messages += 1;
        sum.largest = sum.largest.max(bytes);
    });
}

/// The script's way in; `GSProfilerNetCost` calls these.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetCost {}

#[godot_api]
impl GSSimNetCost {
    /// Starts counting from zero.
    #[func]
    fn begin() {
        crate::calls::hit("GSSimNetCost.begin");
        TALLY.with_borrow_mut(|tally| {
            tally.on = true;
            tally.classes.clear();
        });
    }

    #[func]
    fn end() {
        crate::calls::hit("GSSimNetCost.end");
        TALLY.with_borrow_mut(|tally| tally.on = false);
    }

    /// One message from a script that sends its own.
    #[func]
    fn add(class: StringName, out: bool, bytes: i64) {
        crate::calls::hit("GSSimNetCost.add");
        packet(&class, out, bytes);
    }

    /// [{class, dir "in"|"out", bytes, messages, bytes_per_s, messages_per_s, max_bytes}], biggest first.
    #[func]
    fn rows(seconds: f64) -> VarArray {
        crate::calls::hit("GSSimNetCost.rows");
        let seconds = seconds.max(0.001);
        let mut found = Vec::new();
        TALLY.with_borrow(|tally| {
            for (class, sums) in &tally.classes {
                for (dir, sum) in ["in", "out"].into_iter().zip(sums) {
                    if sum.messages > 0 {
                        found.push((class.clone(), dir, *sum));
                    }
                }
            }
        });
        found.sort_by_key(|(_, _, sum)| std::cmp::Reverse(sum.bytes));
        let mut out = VarArray::new();
        for (class, dir, sum) in found {
            let mut row = VarDictionary::new();
            row.set("class", class.as_str());
            row.set("dir", dir);
            row.set("bytes", sum.bytes);
            row.set("messages", sum.messages);
            row.set("bytes_per_s", sum.bytes as f64 / seconds);
            row.set("messages_per_s", sum.messages as f64 / seconds);
            row.set("max_bytes", sum.largest);
            out.push(&row.to_variant());
        }
        out
    }
}
