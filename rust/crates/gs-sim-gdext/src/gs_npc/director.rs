//! What a brain asks its director (a `GSNpcSpawner`): where a candidate is, and the next point of a path. A director of
//! another class, or one that overrides the method, is asked in script.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::gs_npc_ai::npc;
use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    candidate_position,
    path_toward,
    now,
    clock = "_now",
    perception = "_perception",
    rows,
    packed,
    index = "_index",
    positions,
    known = "_candidate_positions",
    nav,
    data,
    adjacency = "_adjacency",
    repath_drift,
    repath_interval,
    repath_drift_ratio,
    repath_interval_per_m,
    points,
    point_index = "index",
    arrive_radius,
    arrive_before = "_arrive_before",
    rough_until,
    computed_at,
    goal_at_compute,
    partial,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const CANDIDATE: u32 = 1;
const PATH: u32 = 1 << 1;
const NOW: u32 = 1 << 2;

static SPAWNER: Stock = Stock::new(
    "gs_npc_spawner.gd",
    &["candidate_position", "path_toward", "now"],
);

/// What a path that is not there reads as.
pub(crate) const NOWHERE: Vector3 = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);

fn asked(director: &Gd<Object>, method: &StringName, args: &[Variant]) -> Variant {
    if director.has_method(method) {
        director.clone().call(method, args)
    } else {
        Variant::nil()
    }
}

/// `director.now()`; `None` when it keeps no clock.
pub(crate) fn now(director: &Gd<Object>) -> Option<f64> {
    KEYS.with(|k| {
        if SPAWNER.own(director) & NOW == 0 && director.has_method(&k.now) {
            return Some(read(director, &k.clock));
        }
        asked(director, &k.now, &[]).try_to_relaxed().ok()
    })
}

/// Where candidate `id` was when the list was last set, or `None`.
pub(crate) fn candidate(director: &Gd<Object>, id: &StringName) -> Option<Vector3> {
    if id.is_empty() {
        return None;
    }
    KEYS.with(|k| {
        if !director.has_method(&k.candidate_position) {
            return None;
        }
        if SPAWNER.own(director) & CANDIDATE != 0 {
            let args = [id.to_variant(), NOWHERE.to_variant()];
            let found = director.clone().call(&k.candidate_position, &args);
            return found.try_to::<Vector3>().ok().filter(|at| at.is_finite());
        }
        let perception = held::<Object>(director, &k.perception)?;
        if !read::<bool>(&perception, &k.rows) {
            let known = director.get(&k.known).try_to::<AnyDictionary>().ok()?;
            return known.get(&id.to_variant())?.try_to().ok();
        }
        let packed = held::<Object>(&perception, &k.packed)?;
        let index = packed.get(&k.index).try_to::<AnyDictionary>().ok()?;
        let at: i64 = index.get(&id.to_variant())?.try_to().ok()?;
        let positions: PackedVector3Array = read(&packed, &k.positions);
        positions.get(usize::try_from(at).ok()?)
    })
}

/// The next point `npc` walks toward to reach `goal`. A search is the director's; between searches its answer is walked here.
/// `None` when the director finds no paths.
pub(crate) fn path_toward(
    director: &Gd<Object>,
    npc: &Gd<Object>,
    path: &Gd<Object>,
    goal: Vector3,
) -> Option<Vector3> {
    KEYS.with(|k| {
        if !director.has_method(&k.path_toward) {
            return None;
        }
        if SPAWNER.own(director) & PATH == 0 {
            if !has_nav(k, director) || !npc::is_alive(npc) {
                return Some(goal);
            }
            let here = npc::position(npc);
            if !due(k, director, path, here, goal) {
                return Some(walk(k, path, here, goal));
            }
        }
        let args = [npc.to_variant(), path.to_variant(), goal.to_variant()];
        director.clone().call(&k.path_toward, &args).try_to().ok()
    })
}

/// `GSNpcSpawner.has_nav`.
pub(super) fn finds_paths(director: &Gd<Object>) -> bool {
    KEYS.with(|k| has_nav(k, director))
}

fn has_nav(k: &Keys, director: &Gd<Object>) -> bool {
    held::<Object>(director, &k.nav).is_some_and(|nav| {
        held::<Object>(&nav, &k.data).is_some() && nav.get(&k.adjacency).booleanize()
    })
}

/// `GSNpcPath.needs_repath` at the spawner's settings.
fn due(k: &Keys, director: &Gd<Object>, path: &Gd<Object>, here: Vector3, goal: Vector3) -> bool {
    let points: PackedVector3Array = read(path, &k.points);
    if points.is_empty()
        || (read::<i64>(path, &k.point_index) >= points.len() as i64
            && !read::<bool>(path, &k.partial))
    {
        return true;
    }
    let gap = f64::from(here.distance_to(goal));
    let drift = read::<f64>(director, &k.repath_drift)
        .max(read::<f64>(director, &k.repath_drift_ratio).max(0.0) * gap);
    let interval = read::<f64>(director, &k.repath_interval)
        .max(read::<f64>(director, &k.repath_interval_per_m).max(0.0) * gap);
    let now = now(director).unwrap_or(0.0);
    (interval > 0.0 && now - read::<f64>(path, &k.computed_at) >= interval)
        || (drift > 0.0 && f64::from(goal.distance_to(read(path, &k.goal_at_compute))) > drift)
}

/// `GSNpcPath.advance`.
fn walk(k: &Keys, path: &Gd<Object>, here: Vector3, goal: Vector3) -> Vector3 {
    let points: PackedVector3Array = read(path, &k.points);
    let reach: f64 = read(path, &k.arrive_radius);
    let from: i64 = read(path, &k.point_index);
    let mut at = usize::try_from(from).unwrap_or(0);
    let next = loop {
        let Some(point) = points.get(at) else {
            break goal;
        };
        let to = point - here;
        if f64::from(Vector3::new(to.x, 0.0, to.z).length()) > reach {
            break point;
        }
        at += 1;
    };
    if at as i64 != from {
        write(&mut path.clone(), &k.point_index, at as i64);
    }
    next
}

/// `GSNpcPath.is_finished`.
pub(crate) fn finished(path: &Gd<Object>) -> bool {
    KEYS.with(|k| {
        let points: PackedVector3Array = read(path, &k.points);
        points.is_empty() || read::<i64>(path, &k.point_index) >= points.len() as i64
    })
}

/// The path's place, when it was found and its arrive radius.
pub(crate) fn progress(path: &Gd<Object>) -> (i64, f64, f64) {
    KEYS.with(|k| {
        (
            read(path, &k.point_index),
            read(path, &k.computed_at),
            read(path, &k.arrive_radius),
        )
    })
}

/// `GSNpcPath.go_rough`: the next searches are unsmoothed, with a tighter arrive radius.
pub(crate) fn go_rough(path: &Gd<Object>, until: f64) {
    KEYS.with(|k| {
        let mut path = path.clone();
        let reach: f64 = read(&path, &k.arrive_radius);
        if read::<f64>(&path, &k.arrive_before) < 0.0 {
            write(&mut path, &k.arrive_before, reach);
        }
        write(&mut path, &k.arrive_radius, reach.min(0.5));
        write(&mut path, &k.rough_until, until);
        write(&mut path, &k.points, PackedVector3Array::new());
        write(&mut path, &k.point_index, 0i64);
    })
}
