//! `GSSimNpcPaths`: a due path searched for, or queued with the tick's others, and `GSNpcPath`'s own methods.
//!
//! The search itself is the spawner's `GSNpcNavGraph`, asked by name because a game may bring its own graph.

use godot::prelude::*;

use super::director;
use crate::names::{held, names, read, write};

names!(Keys {
    pathing = "_pathing",
    pending = "_pending",
    paths = "_paths",
    queries = "_queries",
    goals = "_goals",
    filters = "_filters",
    query_class = "_query_class",
    filter_class = "_filter_class",
    nav,
    limits,
    spawn_snap_radius,
    allow_partial_paths,
    smooth_paths,
    smooth_horizon,
    deferred_paths,
    path_workers,
    find_path,
    find_smooth_path,
    last_partial,
    def,
    id,
    nav_exclude_flags,
    exclude_flags,
    filter,
    from,
    to,
    snap_radius,
    allow_partial,
    smooth,
    horizon,
    new,
    append,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Finds `path` a way from `here` to `goal`, now or with the tick's other searches.
pub(super) fn search(
    spawner: &Gd<Object>,
    npc: &Gd<Object>,
    path: &Gd<Object>,
    here: Vector3,
    goal: Vector3,
) {
    KEYS.with(|k| {
        let now = director::now(spawner).unwrap_or(0.0);
        let pathing = held::<Object>(spawner, &k.pathing);
        let snap =
            held::<Object>(spawner, &k.limits).map_or(-1.0, |l| read(&l, &k.spawn_snap_radius));
        let later = read::<bool>(spawner, &k.deferred_paths)
            || crate::workers::resolve(read(spawner, &k.path_workers)) > 0;
        if later && let Some(pathing) = pathing {
            queue(k, spawner, &pathing, npc, path, (here, goal), snap, now);
            return;
        }
        let Some(mut nav) = held::<Object>(spawner, &k.nav) else {
            return;
        };
        let filter = pathing.map_or_else(Variant::nil, |p| filter_for(k, &p, npc));
        nav.set(&k.filter, &filter);
        #[cfg(feature = "navbuild")]
        if let Some(points) = super::search::single(
            &mut nav,
            here,
            goal,
            snap,
            read(spawner, &k.allow_partial_paths),
            read(spawner, &k.smooth_paths) && !director::is_rough(path, now),
            read(spawner, &k.smooth_horizon),
        ) {
            let partial = read(&nav, &k.last_partial);
            director::set_points(path, points, now, goal, partial);
            return;
        }
        let mut args = vec![
            here.to_variant(),
            goal.to_variant(),
            snap.to_variant(),
            spawner.get(&k.allow_partial_paths),
        ];
        let found = if read(spawner, &k.smooth_paths) && !director::is_rough(path, now) {
            args.push(spawner.get(&k.smooth_horizon));
            nav.call(&k.find_smooth_path, &args)
        } else {
            nav.call(&k.find_path, &args)
        };
        let partial = read(&nav, &k.last_partial);
        director::set_points(path, found.try_to().unwrap_or_default(), now, goal, partial);
    });
}

/// One search for `GSSimNpcSpawnerTick`'s answers; a path that waits for one already asks no second.
#[allow(clippy::too_many_arguments)]
fn queue(
    k: &Keys,
    spawner: &Gd<Object>,
    pathing: &Gd<Object>,
    npc: &Gd<Object>,
    path: &Gd<Object>,
    (from, to): (Vector3, Vector3),
    snap: f64,
    now: f64,
) {
    let mut pending: VarDictionary = read(pathing, &k.pending);
    let key = path.instance_id().to_i64();
    if pending.contains_key(key) {
        return;
    }
    #[cfg(feature = "navbuild")]
    let mut query = super::search::GSSimNavPathQuery::new_gd().upcast::<Object>();
    #[cfg(not(feature = "navbuild"))]
    let Some(mut query) = made(pathing, &k.query_class, k) else {
        return;
    };
    pending.set(key, true);
    write(&mut query, &k.from, from);
    write(&mut query, &k.to, to);
    query.set(&k.filter, &filter_for(k, pathing, npc));
    write(&mut query, &k.snap_radius, snap);
    query.set(&k.allow_partial, &spawner.get(&k.allow_partial_paths));
    let smooth = read(spawner, &k.smooth_paths) && !director::is_rough(path, now);
    write(&mut query, &k.smooth, smooth);
    query.set(&k.horizon, &spawner.get(&k.smooth_horizon));
    pathing.get(&k.paths).call(&k.append, &[path.to_variant()]);
    pathing
        .get(&k.queries)
        .call(&k.append, &[query.to_variant()]);
    let mut goals: PackedVector3Array = read(pathing, &k.goals);
    goals.push(to);
    write(&mut pathing.clone(), &k.goals, goals);
}

/// A new object of the script class `pathing` holds under `class`.
fn made(pathing: &Gd<Object>, class: &StringName, k: &Keys) -> Option<Gd<Object>> {
    held::<Object>(pathing, class)?
        .call(&k.new, &[])
        .try_to()
        .ok()
}

/// What `npc`'s definition may not walk on, made once for each definition; null when it may walk on everything.
fn filter_for(k: &Keys, pathing: &Gd<Object>, npc: &Gd<Object>) -> Variant {
    let Some(def) = held::<Object>(npc, &k.def) else {
        return Variant::nil();
    };
    let flags: i64 = read(&def, &k.nav_exclude_flags);
    if flags == 0 {
        return Variant::nil();
    }
    let mut filters: VarDictionary = read(pathing, &k.filters);
    let id = def.get(&k.id);
    if let Some(known) = filters.get(&id) {
        return known;
    }
    let Some(mut filter) = made(pathing, &k.filter_class, k) else {
        return Variant::nil();
    };
    write(&mut filter, &k.exclude_flags, flags);
    let filter = filter.to_variant();
    filters.set(&id, &filter);
    filter
}

/// `GSNpcSpawner.path_toward` and what a `GSNpcPath` does with itself, for script.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcPaths {}

#[godot_api]
impl GSSimNpcPaths {
    /// The next point [param npc] walks toward to reach [param goal]; the goal itself while there is no way to it.
    #[func]
    fn path_toward(
        &self,
        spawner: Gd<Object>,
        npc: Option<Gd<Object>>,
        path: Option<Gd<Object>>,
        goal: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcPaths.path_toward");
        match (npc, path) {
            (Some(npc), Some(path)) => director::spawner_path(&spawner, &npc, &path, goal),
            _ => goal,
        }
    }

    /// Passes every waypoint [param position] has reached; the current one, or [param fallback] past the last.
    #[func]
    fn advance(&self, path: Gd<Object>, position: Vector3, fallback: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNpcPaths.advance");
        director::advance(&path, position, fallback)
    }

    #[func]
    fn needs_repath(
        &self,
        path: Gd<Object>,
        now: f64,
        goal: Vector3,
        interval: f64,
        drift: f64,
    ) -> bool {
        crate::calls::hit("GSSimNpcPaths.needs_repath");
        director::needs_repath(&path, now, goal, interval, drift)
    }

    #[func]
    fn set_points(&self, path: Gd<Object>, points: PackedVector3Array, now: f64, goal: Vector3) {
        crate::calls::hit("GSSimNpcPaths.set_points");
        director::set_points(&path, points, now, goal, false);
    }

    /// Unsmoothed searches and a tight arrive radius until [param until], on the spawner's clock.
    #[func]
    fn go_rough(&self, path: Gd<Object>, until: f64) {
        crate::calls::hit("GSSimNpcPaths.go_rough");
        director::go_rough(&path, until);
    }

    #[func]
    fn is_rough(&self, path: Gd<Object>, now: f64) -> bool {
        crate::calls::hit("GSSimNpcPaths.is_rough");
        director::is_rough(&path, now)
    }
}
