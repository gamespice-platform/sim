//! The timer batch owns slot lookup, row collection and quiet replay bookkeeping.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::turn::{flag, set, take_back, whole};
use crate::game_frame::{num, obj};
use crate::run_rows::GSSimRunRows;
use crate::runs::{FED_OVERFLOWED, FED_TRAIL_DONE, GSSimRunBook, GSSimRunFeed};
use crate::stock::Stock;
use godot::classes::{Engine, INode, Node, RefCounted};
use godot::prelude::*;
type Obj = Gd<Object>;
static MANAGER: Stock = Stock::new("gs_timer_manager.gd", &["tick_movers", "tick_player"]);
static BOOK: Stock = Stock::new(
    "gs_timer_book.gd",
    &["tick_movers", "tick", "_ready_for", "_attach"],
);
static RECORDER: Stock = Stock::new(
    "gs_timer_replay_recorder.gd",
    &["note_fed", "take_trail_done"],
);

#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimTimerManagerNode {
    base: Base<Node>,
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimTimerBookHost {
    base: Base<RefCounted>,
}

#[godot_api]
impl INode for GSSimTimerManagerNode {
    fn process(&mut self, delta: f64) {
        if Engine::singleton().is_editor_hint() {
            return;
        }
        let mut manager = self.to_gd().upcast::<Object>();
        if manager.get("store").is_nil() {
            return;
        }
        let elapsed = manager.get("_flush_elapsed").to::<f64>() + delta;
        if elapsed < manager.get("flush_seconds").to::<f64>() {
            manager.set("_flush_elapsed", &elapsed.to_variant());
            return;
        }
        manager.set("_flush_elapsed", &0.0f64.to_variant());
        manager.call("_flush_store", &[false.to_variant()]);
    }
}
#[godot_api]
impl GSSimTimerManagerNode {
    #[func(gd_self)]
    fn tick_movers(this: Gd<Self>) -> bool {
        let mut manager = this.upcast::<Object>();
        let mut book = manager.get("_book").to::<Obj>();
        if BOOK.extends(&book) && BOOK.own(&book) & 1 == 0 {
            return gather(&mut book, &mut manager);
        }
        book.call("tick_movers", &[manager.to_variant()])
            .booleanize()
    }
}

pub(crate) fn tick_movers(manager: &mut Obj) -> Option<bool> {
    if !MANAGER.extends(manager) || MANAGER.own(manager) & 1 != 0 {
        return None;
    }
    let mut book = manager.get("_book").to::<Obj>();
    if !BOOK.extends(&book) || BOOK.own(&book) & 1 != 0 {
        return None;
    }
    Some(gather(&mut book, manager))
}

fn ready(book: &mut Obj, manager: &Obj) -> bool {
    if BOOK.own(book) & 4 != 0 {
        return book
            .call("_ready_for", &[manager.to_variant()])
            .booleanize();
    }
    stock_ready(book, manager)
}

/// Whether `of` runs the addon's own script `file`, not one that extends it.
fn exact(of: &Obj, file: &str) -> bool {
    of.get_script()
        .is_some_and(|script| script.get_path().to_string().rsplit('/').next() == Some(file))
}

/// False leaves the players to the script: a manager of the game's own, or no zones.
fn stock_ready(book: &mut Obj, manager: &Obj) -> bool {
    if !exact(manager, "gs_timer_manager.gd") {
        return false;
    }
    let zones = manager.get("zones");
    if zones.is_nil() {
        return false;
    }
    if book.get("_zones") != zones {
        book.call("_build", &[manager.to_variant()]);
    }
    true
}

fn gather(book: &mut Obj, manager: &mut Obj) -> bool {
    let movers = book.get("movers").to::<godot::builtin::AnyDictionary>();
    if movers.is_empty() || !ready(book, manager) {
        return false;
    }
    let mut rows = book.get("_rows").to::<Gd<GSSimRunRows>>();
    if !rows.bind_mut().gather(movers, crate::any_dict::no_dict()) {
        return false;
    }
    let rows = rows.bind();
    let batch = Batch {
        ids: rows.ids(),
        positions: rows.positions(),
        velocities: rows.velocities(),
        angles: rows.angles(),
        states: rows.states(),
        buttons: rows.buttons(),
        replay_flags: rows.replay_flags(),
    };
    drop(rows);
    if BOOK.own(book) & 2 != 0 {
        return book
            .call(
                "tick",
                &[
                    manager.to_variant(),
                    batch.ids.to_variant(),
                    batch.positions.to_variant(),
                    batch.velocities.to_variant(),
                    batch.angles.to_variant(),
                    batch.states.to_variant(),
                    batch.buttons.to_variant(),
                    batch.replay_flags.to_variant(),
                ],
            )
            .booleanize();
    }
    run(book, manager, batch)
}
struct Batch {
    ids: Array<StringName>,
    positions: PackedVector3Array,
    velocities: PackedVector3Array,
    angles: PackedFloat64Array,
    states: PackedByteArray,
    buttons: PackedInt64Array,
    replay_flags: PackedInt64Array,
}
#[godot_api]
impl GSSimTimerBookHost {
    #[func(gd_self)]
    fn _ready_for(this: Gd<Self>, manager: Obj) -> bool {
        stock_ready(&mut this.upcast(), &manager)
    }

    #[func(gd_self)]
    fn _attach(this: Gd<Self>, manager: Obj, id: StringName, at: i64) {
        if let Ok(at) = usize::try_from(at) {
            attach(&mut this.upcast(), &manager, &id, at);
        }
    }

    #[func(gd_self)]
    fn tick_movers(this: Gd<Self>, mut manager: Obj) -> bool {
        gather(&mut this.upcast(), &mut manager)
    }

    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn tick(
        this: Gd<Self>,
        mut manager: Obj,
        ids: Array<StringName>,
        positions: PackedVector3Array,
        velocities: PackedVector3Array,
        angles: PackedFloat64Array,
        states: PackedByteArray,
        buttons: PackedInt64Array,
        replay_flags: PackedInt64Array,
    ) -> bool {
        let mut book = this.upcast::<Object>();
        ready(&mut book, &manager)
            && run(
                &mut book,
                &mut manager,
                Batch {
                    ids,
                    positions,
                    velocities,
                    angles,
                    states,
                    buttons,
                    replay_flags,
                },
            )
    }
}

fn slots(book: &mut Obj, ids: &Array<StringName>) -> PackedInt64Array {
    if book.get("_ids").to::<Array<StringName>>() == *ids {
        return book.get("_slots").to::<PackedInt64Array>();
    }
    let by_id = book.get("_slot_of").to::<godot::builtin::AnyDictionary>();
    let mut slots = PackedInt64Array::new();
    for id in ids.iter_shared() {
        slots.push(by_id.get(&id).map_or(-1, |v| v.to::<i64>()));
    }
    book.set("_ids", &ids.duplicate_shallow().to_variant());
    book.set("_slots", &slots.to_variant());
    slots
}

fn run(book: &mut Obj, manager: &mut Obj, batch: Batch) -> bool {
    let slots = slots(book, &batch.ids);
    let mut native = book.get("_native").to::<Gd<GSSimRunBook>>();
    let loud = native.bind_mut().tick(
        slots,
        batch.positions.clone(),
        batch.velocities.clone(),
        batch.angles.clone(),
        batch.states.clone(),
        batch.replay_flags.clone(),
        batch.buttons.clone(),
        manager.get("record_replays").booleanize(),
    );
    let fed = native.bind().fed();
    for &[index, flags] in fed.as_slice().as_chunks::<2>().0 {
        let id = batch.ids.at(index as usize);
        let Some(player) = manager
            .get("_players")
            .to::<godot::builtin::AnyDictionary>()
            .get(&id)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            continue;
        };
        let mut recorder = player.get("recorder").to::<Obj>();
        let done = fed_result(&mut recorder, flags);
        if done && !player.get("pending_replay_record").is_nil() {
            manager.call("write_pending_replay", &[player.to_variant()]);
        }
    }
    for &index in loud.as_slice() {
        let at = index as usize;
        let id = batch.ids.at(at);
        let state = batch.states.as_slice()[at];
        if MANAGER.own(manager) & 2 == 0 {
            super::turn::tick_player(
                manager,
                id.clone(),
                batch.positions.as_slice()[at],
                batch.velocities.as_slice()[at],
                state & 1 != 0,
                state & 2 != 0,
                batch.angles.as_slice()[at * 2],
                batch.angles.as_slice()[at * 2 + 1],
                batch.buttons.as_slice()[at],
                batch.replay_flags.as_slice()[at],
            );
        } else {
            manager.call(
                "tick_player",
                &[
                    id.to_variant(),
                    batch.positions.as_slice()[at].to_variant(),
                    batch.velocities.as_slice()[at].to_variant(),
                    (state & 1 != 0).to_variant(),
                    (state & 2 != 0).to_variant(),
                    batch.angles.as_slice()[at * 2].to_variant(),
                    batch.angles.as_slice()[at * 2 + 1].to_variant(),
                    batch.buttons.as_slice()[at].to_variant(),
                    batch.replay_flags.as_slice()[at].to_variant(),
                ],
            );
        }
        if BOOK.own(book) & 8 == 0 {
            attach(book, manager, &id, at);
        } else {
            book.call(
                "_attach",
                &[manager.to_variant(), id.to_variant(), index.to_variant()],
            );
        }
    }
    true
}

/// Hands a player back to the batch after a tick that announced something. Not done for one whose
/// timer, run, recorder or zones are the game's own: those take the long way every tick.
fn attach(book: &mut Obj, manager: &Obj, id: &StringName, at: usize) {
    let mut slots = book.get("_slots").to::<PackedInt64Array>();
    let zones = book.get("_zones");
    // A handler may have removed the player, or changed the map, inside the tick.
    if at >= slots.len() || zones.is_nil() || zones != manager.get("zones") {
        return;
    }
    let Some(player) = manager
        .get("_players")
        .to::<godot::builtin::AnyDictionary>()
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    let (Some(mut timer), Some(recorder), Some(sample)) = (
        obj(&player, "timer"),
        obj(&player, "recorder"),
        obj(&player, "sample"),
    ) else {
        return;
    };
    let (Some(run), Some(zone_index)) = (obj(&timer, "run"), obj(&timer, "index")) else {
        return;
    };
    if !exact(&recorder, "gs_timer_replay_recorder.gd")
        || !exact(&timer, "gs_timer.gd")
        || !exact(&run, "gs_timer_run.gd")
        || !exact(&sample, "gs_timer_sample.gd")
        || timer.get("zones") != zones
        || zone_index.get("_native").is_nil()
        || flag(&sample, "noclip")
    {
        return;
    }
    let Ok(feed) = recorder.get("_feed").try_to::<Gd<GSSimRunFeed>>() else {
        return;
    };
    let mut native = book.get("_native").to::<Gd<GSSimRunBook>>();
    let mut slot_of = book.get("_slot_of").to::<Dictionary<StringName, i64>>();
    let slot = match slot_of.get(id) {
        Some(slot) => slot,
        None => {
            let slot = native.bind_mut().open();
            slot_of.set(id, slot);
            slot
        }
    };
    slots[at] = slot;
    book.set("_slots", &slots.to_variant());

    let auto_restart = flag(&player, "auto_restart");
    // Asked again every second: a best can change, and so can a style's pause allowance.
    let refresh = if auto_restart || whole(&run, "status") == 2 {
        whole(&timer, "tick_rate")
    } else {
        0
    };
    let mut best = f64::INFINITY;
    if auto_restart && let Some(mut store) = obj(manager, "store") {
        let record = store.call(
            "peek_best",
            &[
                zones.to::<Obj>().get("map_id"),
                timer.get("track"),
                run.get("style_id"),
                id.to_variant(),
            ],
        );
        if let Ok(record) = record.try_to::<Obj>() {
            best = num(&record, "time");
        }
    }
    native.bind_mut().set_feed(slot, Some(feed));
    attach_row(&mut timer, run, &sample, native, slot, best, refresh);
}

/// A dictionary's integer keys.
fn keys(of: &Obj, name: &str) -> PackedInt64Array {
    of.get(name)
        .to::<godot::builtin::AnyDictionary>()
        .keys_array()
        .iter_shared()
        .map(|key| key.to::<i64>())
        .collect()
}

/// Leaves a timer and its run counting in row `slot` until something takes them back.
fn attach_row(
    timer: &mut Obj,
    mut run: Obj,
    sample: &Obj,
    mut native: Gd<GSSimRunBook>,
    slot: i64,
    best: f64,
    refresh: i64,
) {
    take_back(timer, false);
    let processed = whole(timer, "ticks_processed");
    let ints = [
        whole(&run, "status"),
        whole(timer, "track"),
        whole(&run, "ticks"),
        whole(&run, "paused_ticks"),
        whole(timer, "_pause_ticks"),
        whole(timer, "_ground_ticks"),
        whole(timer, "_last_ground_streak"),
        whole(timer, "_expect_teleport_ticks"),
        i64::from(flag(timer, "_was_in_start")),
        processed,
        refresh,
    ];
    let floats = [
        num(&run, "max_speed"),
        num(&run, "_speed_sum"),
        obj(timer, "style").map_or(0., |style| num(&style, "maximum_pause")),
        num(timer, "teleport_stop_distance"),
        1. / whole(timer, "tick_rate") as f64,
        num(&run, "tick_interval"),
        num(&run, "time_scale"),
        num(&run, "end_offset") - num(&run, "start_offset"),
        best,
    ];
    let attached = native.bind_mut().attach(
        slot,
        PackedInt64Array::from(ints),
        PackedFloat64Array::from(floats),
        keys(timer, "_inside"),
        keys(&run, "splits"),
        keys(&run, "validated"),
        sample.get("previous_position").to::<Vector3>(),
    );
    if !attached {
        return;
    }
    set(timer, "_book_from", processed);
    timer.set("_book", &native.to_variant());
    set(timer, "_book_slot", slot);
    timer.set("_book_sample", &sample.to_variant());
    run.set("_book", &native.to_variant());
    set(&mut run, "_slot", slot);
}

pub(super) fn fed_result(recorder: &mut Obj, flags: i64) -> bool {
    if RECORDER.extends(recorder) && RECORDER.own(recorder) == 0 {
        if flags & FED_TRAIL_DONE != 0 {
            recorder.set("_trail_done", &true.to_variant());
        }
        if flags & FED_OVERFLOWED != 0 {
            recorder.call("_warn_full", &[]);
        }
        let done = recorder.get("_trail_done").booleanize();
        if done {
            recorder.set("_trail_done", &false.to_variant());
        }
        done
    } else {
        recorder.call("note_fed", &[flags.to_variant()]);
        recorder.call("take_trail_done", &[]).booleanize()
    }
}
