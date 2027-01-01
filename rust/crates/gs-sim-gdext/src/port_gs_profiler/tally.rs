//! `GSProfilerNetCost`'s store: bytes per message class and direction, added to once a packet. Main thread only.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use godot::prelude::*;

use crate::names::names;

names!(Keys {
    net_cls = "_net_cls",
    net_cost,
    enabled,
    add,
    resource_path,
});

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
    static KEYS: Keys = Keys::default();
    /// The stock `GSGameProfiler` and `GSProfilerNetCost` scripts last seen.
    static STOCK: [Cell<Option<InstanceId>>; 2] = const { [Cell::new(None), Cell::new(None)] };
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

/// Whether `script` is the stock one of its kind: 0 the game's profiler, 1 the network table.
fn stock(k: &Keys, script: &Gd<Object>, kind: usize) -> bool {
    let id = Some(script.instance_id());
    if STOCK.with(|seen| seen[kind].get() == id) {
        return true;
    }
    let file = ["/gs_game_profiler.gd", "/gs_profiler_net_cost.gd"][kind];
    let path = script.get(&k.resource_path).stringify().to_string();
    let same = path.ends_with(file);
    if same {
        STOCK.with(|seen| seen[kind].set(id));
    }
    same
}

/// `GSGameProfiler.net_cost` for a game link's own messages. `profiler` is that script; another profiler or table than
/// the stock ones has its own method called.
#[allow(dead_code)]
pub(crate) fn cost(profiler: &mut Gd<Object>, class: &StringName, out: bool, bytes: i64) {
    KEYS.with(|k| {
        let args = || {
            [
                class.to_variant(),
                i64::from(out).to_variant(),
                bytes.to_variant(),
            ]
        };
        let table = profiler.get(&k.net_cls);
        if table.is_nil() {
            if stock(k, profiler, 0) {
                packet(class, out, bytes);
            } else {
                profiler.call(&k.net_cost, &args());
            }
        } else if let Ok(mut table) = table.try_to::<Gd<Object>>() {
            if stock(k, &table, 1) {
                packet(class, out, bytes);
            } else if table.get(&k.enabled).booleanize() {
                table.call(&k.add, &args());
            }
        }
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
