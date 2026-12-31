//! The players' last-active column (fc_activity_lane.gd): the roster noted in one go, and the notes gs-match's idle
//! check could misjudge written into its records first.

use godot::prelude::*;

use super::bot_commands::count_at;
use super::{as_object, float, int, object};
use crate::fc_near;
use crate::server_tick::GSSimServerTick;

/// `GSMatch.State.LIVE`, by its script's own number.
fn live(matched: &Gd<Object>) -> Option<i64> {
    let states = matched.get("State");
    (!states.is_nil()).then(|| int(&states.call("get", &["LIVE".to_variant()])))
}

/// `ids[i]` active at `tick` for each of `rows` that is not -1, on a `stride` offset by the id.
pub(super) fn note(
    game: &Gd<Object>,
    lane: &mut Gd<Object>,
    ids: &Variant,
    rows: PackedInt32Array,
    tick: i64,
    stride: i64,
) {
    let Ok(mut native) = lane.get("_native").try_to::<Gd<GSSimServerTick>>() else {
        return;
    };
    let Ok(ids) = ids.try_to::<godot::builtin::AnyArray>() else {
        return;
    };
    let ids: PackedInt64Array = ids.iter_shared().map(|id| int(&id)).collect();
    let rows = if stride > 1 {
        fc_near::on_stride(ids.as_slice(), rows, tick, stride)
    } else {
        rows
    };
    native.bind_mut().activity_note(ids, rows, tick);
    if let Some(mut phases) = object(game, "FcNativePhases") {
        let players = int(&phases.get("PLAYERS"));
        count_at(&mut phases, "native_calls", players, 1);
    }
    lane.set("_now", &tick.to_variant());
    lane.set("_pending", &true.to_variant());
}

/// Before gs-match's idle check.
pub(super) fn hand_over(lane: &mut Gd<Object>, matched: &Gd<Object>, tick: i64) {
    let (Ok(mut native), Some(config)) = (
        lane.get("_native").try_to::<Gd<GSSimServerTick>>(),
        object(matched, "config"),
    ) else {
        return;
    };
    let idle = float(&config.get("idle_seconds"));
    if idle <= 0.0 || live(matched) != Some(int(&matched.get("state"))) {
        return;
    }
    let threshold = (idle * int(&config.get("tick_rate")) as f64) as i64;
    lane.set("_now", &tick.to_variant());
    let pairs = native.bind_mut().activity_due(tick, threshold);
    let Some(mut board) = object(matched, "scoreboard") else {
        return;
    };
    static BOARD: crate::stock::Stock = crate::stock::Stock::new("gs_scoreboard.gd", &["find"]);
    let records = if BOARD.extends(&board) && BOARD.own(&board) == 0 {
        board
            .get("_records")
            .try_to::<godot::builtin::AnyDictionary>()
            .ok()
    } else {
        None
    };
    for pair in pairs.as_slice().as_chunks::<2>().0 {
        let id = pair[0].to_string();
        let found = if let Some(records) = &records {
            records.get(&id.to_variant()).unwrap_or_default()
        } else {
            board.call("find", &[id.to_variant()])
        };
        let Some(mut record) = as_object(&found) else {
            continue;
        };
        let last = int(&record.get("last_active_tick"));
        // Later than now: stamped before a restart, which the next note overwrites.
        if last < pair[1] || last > tick {
            record.set("last_active_tick", &pair[1].to_variant());
        }
    }
}
