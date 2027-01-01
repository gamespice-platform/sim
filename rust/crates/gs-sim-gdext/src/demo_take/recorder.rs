//! The server recorder owns a take from admission through the bounded write queue.
//! The store is an extension point and may complete its write asynchronously.
use super::GSSimDemoTake;
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::classes::Time;
use godot::prelude::*;
type Obj = Gd<Object>;
static RECORDER: Stock = Stock::new(
    "gs_bot_demo_recorder.gd",
    &[
        "begin", "end", "cancel", "process", "queued", "sample", "is_on",
    ],
);
fn count(o: &Obj, key: &str) -> i64 {
    o.get(key).try_to().unwrap_or_default()
}
fn set(o: &mut Obj, key: &str, value: impl ToGodot) {
    o.set(key, &value.to_variant())
}
fn bump(o: &mut Obj, key: &str) {
    set(o, key, count(o, key) + 1)
}
fn dict(o: &Obj, key: &str) -> VarDictionary {
    o.get(key).try_to().unwrap_or_default()
}
fn queue(o: &Obj, key: &str) -> VarArray {
    o.get(key).try_to().unwrap_or_default()
}
fn string(o: &Obj, key: &str) -> GString {
    o.get(key).try_to_relaxed().unwrap_or_default()
}
fn total(o: &Obj, kind: &GString, key: &GString, field: &str) -> i64 {
    dict(o, field)
        .get(kind)
        .and_then(|row| row.try_to::<VarDictionary>().ok())
        .and_then(|row| row.get(key))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
fn full(o: &Obj, config: &Obj, kind: &GString, key: &GString) -> bool {
    total(o, kind, key, "_kept") + total(o, kind, key, "_counts") >= count(config, "cap")
}
fn allowed(o: &Obj, subject: &Variant) -> bool {
    let Ok(ask) = o.get("include_fn").try_to::<Callable>() else {
        return true;
    };
    if !ask.is_valid() {
        return true;
    }
    #[cfg(feature = "motor")]
    if ask.to_variant() == o.get("_include_stock")
        && let Some(mut game) = o
            .get("_player_game")
            .try_to::<Gd<godot::classes::WeakRef>>()
            .ok()
            .and_then(|ref_| ref_.get_ref().try_to::<Obj>().ok())
    {
        let id = subject.try_to::<Vector2i>().map_or_else(
            |_| subject.try_to().unwrap_or_default(),
            |pair| i64::from(pair.x),
        );
        return crate::fc_tick::who::player_of(&mut game, id)
            .is_some_and(|player| !player.has_meta("bot"));
    }
    ask.call(std::slice::from_ref(subject)).booleanize()
}

fn custom(o: &Obj, mask: u32) -> bool {
    !RECORDER.extends(o) || RECORDER.own(o) & mask != 0
}
fn successful(v: Variant) -> bool {
    v.try_to::<Obj>().is_ok_and(|o| o.get("ok").booleanize())
}

pub(crate) fn begin(
    o: &mut Obj,
    subject: Variant,
    kind: &str,
    key: &str,
    start: VarDictionary,
) -> bool {
    if custom(o, 1) {
        return successful(o.call("begin", vslice![subject, kind, key, start]));
    }
    open(o, subject, kind, key, start) == 0
}

fn open(o: &mut Obj, subject: Variant, kind: &str, key: &str, start: VarDictionary) -> i64 {
    let Some(config) = obj(o, "config") else {
        return 3;
    };
    if !o.get("is_server").booleanize() {
        return 1;
    }
    if !config.get("record").booleanize() {
        return 2;
    }
    if obj(o, "store").is_none() {
        return 3;
    }
    if !dict(o, "_schemas").contains_key(&GString::from(kind)) {
        return 4;
    }
    let kinds = string(&config, "kinds").to_string();
    if !kinds.trim().is_empty() && !kinds.split(',').any(|s| s.trim() == kind) {
        return 5;
    }
    let kind = GString::from(kind);
    let key = GString::from(key);
    let Some(schema) = dict(o, "_schemas")
        .get(&kind)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return 3;
    };
    if !allowed(o, &subject) {
        bump(o, "refused");
        return 6;
    }
    if !key.is_empty() && full(o, &config, &kind, &key) {
        bump(o, "capped");
        return 7;
    }
    let Some(mut class) = obj(o, "_active_type") else {
        return 3;
    };
    let Ok(mut active) = class.call("new", &[]).try_to::<Obj>() else {
        return 3;
    };
    let rate = num(&config, "rate");
    let limit = num(&config, "rate_max");
    let tick_rate = num(o, "tick_rate");
    let top = rate.max(if limit <= 0. { tick_rate } else { limit });
    let verified = total(o, &kind, &key, "_counts") as f64;
    let hz =
        rate + (top - rate) * (1. - verified / (count(&config, "target").max(1) as f64)).max(0.);
    let stride = ((tick_rate / hz.max(0.001)).round() as i64).max(1);
    let mut take = GSSimDemoTake::new_gd();
    let mask = dict(o, "_masks")
        .get_or_nil(&kind)
        .try_to()
        .unwrap_or_default();
    let width = dict(o, "_widths")
        .get_or_nil(&kind)
        .try_to()
        .unwrap_or_default();
    take.bind_mut().open(mask, width, stride);
    set(&mut active, "schema", schema);
    set(&mut active, "key", key);
    set(&mut active, "start", start.duplicate_deep());
    set(&mut active, "rate", hz);
    set(&mut active, "stride", stride);
    set(&mut active, "take", take);
    bump(o, "_ordinal");
    dict(o, "_active").set(&subject, &active.to_variant());
    0
}

pub(crate) fn cancel(o: &mut Obj, subject: Variant) {
    if custom(o, 4) {
        o.call("cancel", &[subject]);
    } else {
        dict(o, "_active").remove(&subject);
    }
}

pub(crate) fn end(o: &mut Obj, subject: Variant, outcome: &str, key: &str) -> bool {
    if custom(o, 2) {
        return successful(o.call("end", vslice![subject, outcome, key]));
    }
    close(o, subject, outcome, key) == 0
}

fn close(o: &mut Obj, subject: Variant, outcome: &str, key: &str) -> i64 {
    let Some(mut active) = dict(o, "_active")
        .remove(&subject)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return 8;
    };
    let Some(schema) = obj(&active, "schema") else {
        return 8;
    };
    let Some(config) = obj(o, "config") else {
        return 8;
    };
    let Ok(mut take) = active.get("take").try_to::<Gd<GSSimDemoTake>>() else {
        return 8;
    };
    let frames = take.bind_mut().finish();
    let allowed = schema
        .get("keep_outcomes")
        .try_to::<PackedStringArray>()
        .unwrap_or_default();
    if frames.is_empty()
        || (!allowed.is_empty()
            && !allowed
                .as_slice()
                .iter()
                .any(|s| s == &GString::from(outcome)))
    {
        return 9;
    }
    let kind = string(&schema, "kind");
    let final_key = if key.is_empty() {
        string(&active, "key")
    } else {
        GString::from(key)
    };
    if full(o, &config, &kind, &final_key) {
        bump(o, "capped");
        return 7;
    }
    let Some(mut class) = obj(o, "_episode_type") else {
        return 8;
    };
    let Ok(mut episode) = class.call("new", &[]).try_to::<Obj>() else {
        return 8;
    };
    set(&mut active, "frames", frames.clone());
    for name in ["map_id", "map_version"] {
        episode.set(name, &o.get(name));
    }
    episode.set("schema_id", &dict(o, "_ids").get_or_nil(&kind));
    set(&mut episode, "kind", kind.clone());
    set(&mut episode, "key", final_key.clone());
    episode.set("start", &active.get("start"));
    set(
        &mut episode,
        "rate",
        num(o, "tick_rate") / num(&active, "stride"),
    );
    set(&mut episode, "ticks", frames);
    episode.set("frame_size", &dict(o, "_sizes").get_or_nil(&kind));
    set(&mut episode, "outcome", GString::from(outcome));
    let date = Time::singleton().call("get_date_string_from_system", &[true.to_variant()]);
    episode.set("day", &date);
    let mut kept = dict(o, "_kept");
    let mut per = kept
        .get(&kind)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    per.set(&final_key, total(o, &kind, &final_key, "_kept") + 1);
    kept.set(&kind, &per.to_variant());
    enqueue(o, episode);
    bump(o, "recorded");
    0
}

fn bytes(episode: &Obj) -> i64 {
    256 + episode
        .get("ticks")
        .try_to::<PackedFloat32Array>()
        .map_or(0, |ticks| ticks.len() as i64 * 4)
}

fn enqueue(o: &mut Obj, episode: Obj) {
    let mut items = queue(o, "_queue");
    let mut size = count(o, "_queue_bytes") + bytes(&episode);
    items.push(&episode.to_variant());
    while size > 4 * 1024 * 1024 && items.len() > 1 {
        let Some(old) = items.pop_front().and_then(|v| v.try_to::<Obj>().ok()) else {
            break;
        };
        size -= bytes(&old);
        bump(o, "dropped");
        godot_warn!("Demo queue exceeded its cap. Dropped the oldest episode.");
    }
    set(o, "_queue_bytes", size);
}

pub(crate) fn queued(o: &mut Obj) -> i64 {
    if custom(o, 16) {
        return o.call("queued", &[]).try_to().unwrap_or_default();
    }
    (queue(o, "_batch").len() + queue(o, "_queue").len()) as i64
}

pub(crate) fn process(o: &mut Obj, delta: f64) {
    if custom(o, 8) {
        o.call("process", vslice![delta]);
        return;
    }
    tick(o, delta);
}

fn tick(o: &mut Obj, delta: f64) {
    let Some(config) = obj(o, "config") else {
        return;
    };
    let store = obj(o, "store");
    let on = if custom(o, 64) {
        o.call("is_on", &[]).booleanize()
    } else {
        o.get("is_server").booleanize() && config.get("record").booleanize() && store.is_some()
    };
    let flush = num(&config, "flush");
    if o.get("_was_on").booleanize() && !on {
        dict(o, "_active").clear();
        set(o, "_since_flush", flush);
    }
    set(o, "_was_on", on);
    let Some(mut store) = store else {
        return;
    };
    let mut since = num(o, "_since_flush") + delta;
    if since >= flush && !queue(o, "_queue").is_empty() && queue(o, "_batch").is_empty() {
        since = 0.;
        let batch_now = o.get("_queue");
        o.set("_batch", &batch_now);
        set(o, "_queue", VarArray::new());
        set(o, "_queue_bytes", 0i64);
    }
    set(o, "_since_flush", since);
    if queue(o, "_batch").is_empty() || o.get("_busy").booleanize() {
        return;
    }
    static MEMORY: Stock = Stock::new("gs_bot_demo_store_memory.gd", &["append"]);
    if MEMORY.extends(&store) && MEMORY.own(&store) == 0 {
        let started = Time::singleton().get_ticks_usec() as i64;
        let mut batch = queue(o, "_batch");
        let mut episodes = queue(&store, "episodes");
        let mut id = count(&store, "_next_id");
        let mut written = count(o, "written");
        while !batch.is_empty() {
            for _ in 0..8.min(batch.len()) {
                let Some(mut episode) = batch.pop_front().and_then(|v| v.try_to::<Obj>().ok())
                else {
                    continue;
                };
                set(&mut episode, "id", id);
                id += 1;
                episodes.push(&episode.to_variant());
                written += 1;
            }
            if Time::singleton().get_ticks_usec() as i64 - started >= count(o, "write_budget_usec")
            {
                break;
            }
        }
        set(&mut store, "_next_id", id);
        set(o, "written", written);
        return;
    }
    let write_some = count(o, "write_budget_usec");
    o.call("_write_some", vslice![write_some]);
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimDemoRecorder {}

#[godot_api]
impl GSSimDemoRecorder {
    /// Puts a finished episode in the write queue, dropping the oldest over the byte limit.
    #[func]
    fn enqueue_episode(mut recorder: Obj, episode: Obj) {
        enqueue(&mut recorder, episode);
    }

    #[func]
    fn begin(
        mut recorder: Obj,
        subject: Variant,
        kind: GString,
        key: GString,
        start: VarDictionary,
    ) -> i64 {
        open(
            &mut recorder,
            subject,
            &kind.to_string(),
            &key.to_string(),
            start,
        )
    }
    #[func]
    fn end(mut recorder: Obj, subject: Variant, outcome: GString, key: GString) -> i64 {
        close(
            &mut recorder,
            subject,
            &outcome.to_string(),
            &key.to_string(),
        )
    }
    #[func]
    fn process(mut recorder: Obj, delta: f64) {
        tick(&mut recorder, delta)
    }
    #[func]
    fn sample(
        mut recorder: Obj,
        subject: Variant,
        observation: PackedFloat32Array,
        action: PackedFloat32Array,
        tick: i64,
    ) -> bool {
        let Some(active) = dict(&recorder, "_active")
            .get(&subject)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            return false;
        };
        let Ok(mut take) = active.get("take").try_to::<Gd<GSSimDemoTake>>() else {
            return false;
        };
        let kept = take.bind_mut().offer(observation, action, tick);
        if kept < 0 {
            bump(&mut recorder, "bad_samples");
        }
        kept == 1
    }
}
