//! What `GSEntitySpawner` does for each entity it makes or loses: the weighted draw under the caps, the place, the factory
//! call and the books.

use godot::builtin::VariantType;
use godot::prelude::*;

use crate::names::{alive as living, names, read, read_array, write};

names! {
    Keys {
        pool, rng = "_rng", empty_reported = "_empty_reported", pool_empty, origin, radius, factory, index = "_index",
        spawn_total = "_spawn_total", alive = "_alive", alive_entry = "_alive_entry", positions = "_positions", watch,
        watch_kind, report, spawned, removed, clock = "_clock", due = "_due", respawn, respawn_delay, jitter, team_limit,
        class_limit, next_range_f, next_point_in_circle,
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn text(entry: &VarDictionary, key: &str) -> String {
    entry
        .get(key)
        .map_or_else(String::new, |v| v.stringify().to_string())
}

fn whole(entry: &VarDictionary, key: &str) -> i64 {
    entry
        .get(key)
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or(0)
}

/// `base` seconds, give or take the spawner's jitter.
pub(super) fn delay(s: &Gd<Object>, base: f64) -> f64 {
    KEYS.with(|k| {
        let jitter: f64 = read(s, &k.jitter);
        if jitter <= 0.0 {
            return base;
        }
        let Some(mut rng) = living::<Object>(s, &k.rng) else {
            return base;
        };
        let part = rng.call(
            &k.next_range_f,
            &[(-jitter).to_variant(), jitter.to_variant()],
        );
        (base * (1.0 + part.try_to_relaxed::<f64>().unwrap_or(0.0))).max(0.0)
    })
}

/// The living entries' team and class, read once for all of the pool.
struct Living {
    entries: Vec<(Variant, String, String)>,
    team_limit: i64,
    class_limit: i64,
}

impl Living {
    fn read(k: &Keys, s: &Gd<Object>) -> Self {
        let entries = read_array(s, &k.alive_entry)
            .iter_shared()
            .map(|entry| {
                let of = entry.try_to::<VarDictionary>().unwrap_or_default();
                (entry, text(&of, "team"), text(&of, "class"))
            })
            .collect();
        Self {
            entries,
            team_limit: read(s, &k.team_limit),
            class_limit: read(s, &k.class_limit),
        }
    }

    /// Whether drawing `entry` would break its own cap or the team or class limit.
    fn capped(&self, row: &Variant, entry: &VarDictionary) -> bool {
        let cap = whole(entry, "max_alive");
        if cap > 0 && self.entries.iter().filter(|e| e.0 == *row).count() as i64 >= cap {
            return true;
        }
        let team = text(entry, "team");
        if self.team_limit > 0
            && !team.is_empty()
            && self.entries.iter().filter(|e| e.1 == team).count() as i64 >= self.team_limit
        {
            return true;
        }
        let class = text(entry, "class");
        self.class_limit > 0
            && !class.is_empty()
            && self.entries.iter().filter(|e| e.2 == class).count() as i64 >= self.class_limit
    }
}

/// Draws one entry, has the factory make it and books it. Nothing when the pool is dry or the factory declines.
pub(super) fn spawn(s: &mut Gd<Object>, made: &VarArray) {
    KEYS.with(|k| spawn_with(k, s, made));
}

fn spawn_with(k: &Keys, s: &mut Gd<Object>, made: &VarArray) {
    let Some(mut rng) = living::<Object>(s, &k.rng) else {
        return;
    };
    let pool = read_array(s, &k.pool);
    let books = Living::read(k, s);
    let weights: Vec<f32> = pool
        .iter_shared()
        .map(|row| {
            let entry = row.try_to::<VarDictionary>().unwrap_or_default();
            if whole(&entry, "stock") == 0 || books.capped(&row, &entry) {
                return 0.0;
            }
            entry
                .get("weight")
                .and_then(|w| w.try_to_relaxed::<f64>().ok())
                .unwrap_or(0.0) as f32
        })
        .collect();
    let at = crate::random::stream::weighted(&mut rng, &weights);
    let Some(mut entry) = usize::try_from(at)
        .ok()
        .and_then(|at| pool.get(at))
        .and_then(|row| row.try_to::<VarDictionary>().ok())
    else {
        if !read::<bool>(s, &k.empty_reported) {
            write(s, &k.empty_reported, true);
            s.emit_signal(&k.pool_empty, &[]);
        }
        return;
    };
    let mut place: Vector3 = read(s, &k.origin);
    let radius: f64 = read(s, &k.radius);
    if radius > 0.0 {
        let off = rng.call(&k.next_point_in_circle, &[radius.to_variant()]);
        let off = off.try_to::<Vector2>().unwrap_or_default();
        place += Vector3::new(off.x, 0.0, off.y);
    }
    let Ok(factory) = s.get(&k.factory).try_to::<Callable>() else {
        return;
    };
    if !factory.is_valid() {
        return;
    }
    let what = entry.get("id").unwrap_or_default();
    let index: i64 = read(s, &k.index);
    let entity = factory.call(&[what.clone(), place.to_variant(), index.to_variant()]);
    if entity.is_nil() {
        return;
    }
    write(s, &k.index, index + 1);
    write(s, &k.spawn_total, read::<i64>(s, &k.spawn_total) + 1);
    let stock = whole(&entry, "stock");
    if stock > 0 {
        entry.set("stock", stock - 1);
    }
    // Both lists are plain arrays, shared with the script.
    for (list, value) in [(&k.alive, &entity), (&k.alive_entry, &entry.to_variant())] {
        if let Ok(mut list) = s.get(list).try_to::<VarArray>() {
            list.push(value);
        }
    }
    made.clone().push(&entity);
    if entity.get_type() == VariantType::OBJECT
        && let Ok(object) = entity.try_to::<Gd<Object>>()
    {
        let id = object.instance_id().to_i64().to_variant();
        if let Ok(mut places) = s.get(&k.positions).try_to::<VarDictionary>() {
            places.set(&id, place);
        }
        if let Some(mut watch) = living::<Object>(s, &k.watch)
            && watch.has_method(&k.report)
        {
            let kind = s.get(&k.watch_kind);
            watch.call(
                &k.report,
                &[id, place.to_variant(), kind, false.to_variant()],
            );
        }
    }
    s.emit_signal(&k.spawned, &[entity, what]);
}

/// The entity at `at` was freed behind the spawner's back: off the books, and its replacement is due after the delay.
pub(super) fn freed(s: &mut Gd<Object>, at: usize) {
    KEYS.with(|k| {
        for list in [&k.alive, &k.alive_entry] {
            if let Ok(mut list) = s.get(list).try_to::<VarArray>()
                && at < list.len()
            {
                list.remove(at);
            }
        }
        if s.get(&k.respawn).stringify() == GString::from("on_pickup") {
            let due = read::<f64>(s, &k.clock) + delay(s, read(s, &k.respawn_delay));
            if let Ok(mut list) = s.get(&k.due).try_to::<Array<f64>>() {
                list.push(due);
            }
        }
        let reason = StringName::from("freed").to_variant();
        s.emit_signal(&k.removed, &[Variant::nil(), reason]);
    });
}
