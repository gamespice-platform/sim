//! The surf ride recorder's work on the tick and the frame: following the map and the bots' mesh, and
//! stepping the harvest of a recorded key. Loading and committing a key wait on the store, so the script
//! starts those.

use godot::prelude::*;

use super::object;
use crate::net_glue::int;

/// Fatal Contact's `fc_surf_rides.gd`, per tick and per frame.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcRides {
    /// `FcBots.world_for`, set by the script's `setup`.
    #[var]
    #[init(val = Callable::invalid())]
    world_for: Callable,
}

#[godot_api]
impl GSSimFcRides {
    /// Once a tick, before the players' loop: follows the map and the mesh, then answers whether the
    /// rides record.
    #[func]
    pub(crate) fn begin_tick(&self, mut rides: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFcRides.begin_tick");
        if object(&rides, "recorder").is_none() {
            return false;
        }
        follow(self, &mut rides, &self.world_for);
        if !is_on(&rides) {
            return false;
        }
        if let Some(mut nav) = object(&rides, "nav")
            && nav.get("_poly_index").is_nil()
        {
            // The watch reads the mesh's islands from the index the mesh makes at its first question.
            #[cfg(all(feature = "navjoin", feature = "navpoly", feature = "navroute"))]
            crate::gs_bot::join::ensure_polys(&mut nav);
            #[cfg(not(all(feature = "navjoin", feature = "navpoly", feature = "navroute")))]
            nav.call("island_at", &[Vector3::ZERO.to_variant()]);
        }
        true
    }

    /// Every frame: the recorder writes its queue; a key with new recordings is replayed a slice at a time.
    #[func]
    pub(crate) fn process(&self, mut rides: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcRides.process");
        let Some(mut recorder) = object(&rides, "recorder") else {
            return;
        };
        #[cfg(feature = "demo_take")]
        crate::demo_take::recorder::process(&mut recorder, delta);
        #[cfg(not(feature = "demo_take"))]
        recorder.call("process", &[delta.to_variant()]);
        if let Some(mut job) = object(&rides, "_job") {
            let settled = job
                .get("state")
                .try_to::<i64>()
                .is_ok_and(|state| state >= 2);
            if !settled {
                #[cfg(all(feature = "brain", feature = "surf_cache"))]
                crate::gs_bot::harvest::step(&mut job);
                #[cfg(not(all(feature = "brain", feature = "surf_cache")))]
                job.call("step", &[]);
            } else if !rides.get("_busy").booleanize() {
                rides.call("_commit_job", &[]);
            }
        } else if !rides.get("_dirty").call("is_empty", &[]).booleanize()
            && !rides.get("_busy").booleanize()
            && queued(&mut recorder) == 0
            && is_on(&rides)
        {
            rides.call("_start_job", &[]);
        }
    }

    /// Before any of `ids` simulates a tick: where each stands.
    #[func]
    pub(crate) fn before_all(&self, rides: Gd<Object>, ids: Variant, players: Variant) {
        crate::calls::hit("GSSimFcRides.before_all");
        #[cfg(all(feature = "players", feature = "present"))]
        if let Some(watch) = object(&rides, "watch").and_then(|w| {
            w.try_cast::<crate::fatal_contact::ride_watch::GSSimFcRideWatch>()
                .ok()
        }) && let (Ok(ids), Ok(players)) = (ids.try_to(), players.try_to())
        {
            watch.bind().before(ids, players);
        }
    }

    /// Keys the recorder and the book to `map`, with its mesh.
    #[func]
    pub(crate) fn set_map(&self, mut rides: Gd<Object>, mut map: Gd<Object>, nav: Variant) {
        crate::calls::hit("GSSimFcRides.set_map");
        rides.set("map", &map.to_variant());
        rides.set("nav", &nav);
        if let Some(mut watch) = object(&rides, "watch") {
            watch.call("clear", &[]);
        }
        for name in [
            "_courses",
            "_floors",
            "_edge_keys",
            "_edge_courses",
            "_dirty",
        ] {
            rides.get(name).call("clear", &[]);
        }
        rides.set("_attached", &false.to_variant());
        rides.set("_sim", &Variant::nil());
        let id = map.get("id").stringify();
        let version = if map.has_method("effective_content_version") {
            map.call("effective_content_version", &[]).stringify()
        } else {
            GString::from("0")
        };
        for name in ["recorder", "book"] {
            if let Some(mut keyed) = object(&rides, name) {
                keyed.call("set_map", &[id.to_variant(), version.to_variant()]);
            }
        }
    }

    /// Lets go of everything that points back at the script, so it frees when the game does.
    #[func]
    fn release(&self, mut rides: Gd<Object>) {
        crate::calls::hit("GSSimFcRides.release");
        if let Some(mut recorder) = object(&rides, "recorder") {
            recorder.set("include_fn", &Callable::invalid().to_variant());
        }
        if let Some(mut sim) = object(&rides, "_sim") {
            sim.set("oracle", &Callable::invalid().to_variant());
        }
        if let Some(mut watch) = object(&rides, "watch") {
            watch.call("clear", &[]);
        }
        rides.get("_courses").call("clear", &[]);
        for name in [
            "_job",
            "harvest",
            "_sim",
            "_replay_course",
            "book",
            "recorder",
            "store",
            "game",
            "nav",
            "map",
        ] {
            rides.set(name, &Variant::nil());
        }
    }

    /// Player `id` left an island from the state `from`: whether its ride is being recorded.
    #[func]
    pub(crate) fn ride_began(&self, mut rides: Gd<Object>, id: i64, from: Variant) -> bool {
        crate::calls::hit("GSSimFcRides.ride_began");
        let Some(mut recorder) = object(&rides, "recorder") else {
            return false;
        };
        let start = encode_state(&from);
        #[cfg(feature = "demo_take")]
        let begun = crate::demo_take::recorder::begin(
            &mut recorder,
            id.to_variant(),
            "ride",
            "",
            start.try_to().unwrap_or_default(),
        );
        #[cfg(not(feature = "demo_take"))]
        let begun = ok(&recorder.call(
            "begin",
            &[id.to_variant(), "ride".to_variant(), "".to_variant(), start],
        ));
        if !begun {
            return false;
        }
        count(&mut rides, "begun");
        true
    }

    /// Player `id`'s ride came to nothing.
    #[func]
    pub(crate) fn ride_dropped(&self, mut rides: Gd<Object>, id: i64, reason: GString) {
        crate::calls::hit("GSSimFcRides.ride_dropped");
        cancel(&rides, id);
        discard(&mut rides, reason);
    }

    /// Player `id` came to rest on floor `to` after a ride from floor `from`.
    #[func]
    pub(crate) fn ride_ended(&self, mut rides: Gd<Object>, id: i64, from: i64, to: i64, far: bool) {
        crate::calls::hit("GSSimFcRides.ride_ended");
        if to == from || !far {
            cancel(&rides, id);
            let reason = if to == from { "same floor" } else { "short" };
            discard(&mut rides, GString::from(reason));
            return;
        }
        let Some(mut recorder) = object(&rides, "recorder") else {
            return;
        };
        let key = GString::from(&format!("{from}>{to}"));
        #[cfg(feature = "demo_take")]
        let ended = crate::demo_take::recorder::end(
            &mut recorder,
            id.to_variant(),
            "landed",
            &key.to_string(),
        );
        #[cfg(not(feature = "demo_take"))]
        let ended = ok(&recorder.call(
            "end",
            &[id.to_variant(), "landed".to_variant(), key.to_variant()],
        ));
        if ended {
            count(&mut rides, "kept");
            rides
                .get("_dirty")
                .call("set", &[key.to_variant(), true.to_variant()]);
        } else {
            discard(&mut rides, GString::from("not kept"));
        }
    }
}

/// `fc_surf_rides.gd`'s `is_on`: the server records and the bots' mesh has landed.
fn is_on(rides: &Gd<Object>) -> bool {
    object(rides, "recorder").is_some_and(|recorder| super::recording(&recorder))
        && object(rides, "watch").is_some()
        && object(rides, "nav").is_some_and(|nav| mesh_ready(&nav))
}

/// `GSBotNav.is_ready`: the mesh is not held back, not settling and on the server, which it is asked until it is.
pub(super) fn mesh_ready(nav: &Gd<Object>) -> bool {
    #[cfg(all(feature = "navpoly", feature = "navroute"))]
    {
        crate::gs_bot::navigation::ready(nav)
    }
    #[cfg(not(all(feature = "navpoly", feature = "navroute")))]
    {
        !nav.get("held").booleanize()
            && !nav.get("_settling").booleanize()
            && (nav.get("_synced").booleanize() || nav.clone().call("is_ready", &[]).booleanize())
    }
}

/// Whether a `GSResult` succeeded.
fn queued(recorder: &mut Gd<Object>) -> i64 {
    #[cfg(feature = "demo_take")]
    return crate::demo_take::recorder::queued(recorder);
    #[cfg(not(feature = "demo_take"))]
    recorder
        .call("queued", &[])
        .try_to_relaxed::<i64>()
        .unwrap_or(0)
}

#[cfg(not(feature = "demo_take"))]
fn ok(result: &Variant) -> bool {
    super::as_object(result).is_some_and(|result| result.get("ok").booleanize())
}

fn count(rides: &mut Gd<Object>, name: &str) {
    let held = rides.get(name).try_to_relaxed::<i64>().unwrap_or(0);
    rides.set(name, &(held + 1).to_variant());
}

fn cancel(rides: &Gd<Object>, id: i64) {
    if let Some(mut recorder) = object(rides, "recorder") {
        #[cfg(feature = "demo_take")]
        crate::demo_take::recorder::cancel(&mut recorder, id.to_variant());
        #[cfg(not(feature = "demo_take"))]
        recorder.call("cancel", &[id.to_variant()]);
    }
}

fn discard(rides: &mut Gd<Object>, reason: GString) {
    count(rides, "discarded");
    let why = rides.get("why_not");
    let key = reason.to_variant();
    let held = why
        .call("get", &[key.clone(), 0.to_variant()])
        .try_to_relaxed::<i64>()
        .unwrap_or(0);
    why.call("set", &[key, (held + 1).to_variant()]);
}

/// The game's map and the bots' mesh, and the recorded rides handed to the bots once the surf cache is linked.
fn follow(driver: &GSSimFcRides, rides: &mut Gd<Object>, world_for: &Callable) {
    let Some(game) = object(rides, "game") else {
        return;
    };
    let Some(map) = object(&game, "map") else {
        return;
    };
    let records = object(rides, "recorder")
        .and_then(|recorder| object(&recorder, "config"))
        .is_some_and(|config| config.get("record").booleanize());
    // `FcMap.is_imported`.
    let manifest = map.get("manifest_path").stringify();
    if !records || !map.has_method("is_imported") || manifest.is_empty() {
        return;
    }
    let Some(mut world) = super::world_of(&game, || world_for.call(&[game.to_variant()])) else {
        return;
    };
    // The world's own mesh once it is this map's; asked for it, the world starts the bake.
    let baked = object(&world, "_nav_map")
        .filter(|of| of.instance_id() == map.instance_id())
        .and_then(|_| object(&world, "_nav"));
    let ways =
        object(&world, "_ways").and_then(|w| w.try_cast::<super::bot_nav::GSSimFcBotNav>().ok());
    let asked = || {
        ways.as_ref()
            .and_then(|ways| ways.bind().nav(world.clone()))
    };
    let Some(mesh) = baked.or_else(asked) else {
        return;
    };
    let same = |name: &str, other: &Gd<Object>| {
        object(rides, name).is_some_and(|held| held.instance_id() == other.instance_id())
    };
    if !same("nav", &mesh) || !same("map", &map) {
        driver.set_map(rides.clone(), map.clone(), mesh.to_variant());
    }
    // warm() is false while the edge search is still sliced, when the surf is not loaded yet.
    if !rides.get("_attached").booleanize()
        && mesh_ready(&mesh)
        && ways.is_some_and(|ways| ways.bind().warm(world.clone()))
    {
        rides.set("_attached", &true.to_variant());
        if let Some(mut surf) = super::as_object(&super::bot_world::pilot(&mut world)) {
            surf.set("rides", &rides.to_variant());
            rides.call("attach_surf", &[surf.to_variant()]);
        }
    }
}

pub(crate) fn native(rides: &Gd<Object>) -> Option<Gd<GSSimFcRides>> {
    object(rides, "_native")?.try_cast().ok()
}

fn encode_state(from: &Variant) -> Variant {
    let Ok(state) = from.try_to::<Gd<Object>>() else {
        return Variant::nil();
    };
    let mut out = VarDictionary::new();
    for property in state.get_property_list().iter_shared() {
        let usage = property
            .get("usage")
            .and_then(|v| v.try_to::<i64>().ok())
            .unwrap_or_default();
        if usage & 4096 == 0 {
            continue;
        }
        let Some(name) = property
            .get("name")
            // A String in the engine's list, which a strict read as a StringName refuses.
            .and_then(|v| v.try_to_relaxed::<GString>().ok())
        else {
            continue;
        };
        if name.to_string().starts_with('_') {
            continue;
        }
        let value = state.get(&StringName::from(&name));
        let plain = if let Ok(v) = value.try_to::<Vector3>() {
            varray![v.x, v.y, v.z].to_variant()
        } else if let Ok(v) = value.try_to::<StringName>() {
            GString::from(&v).to_variant()
        } else if let Ok(array) = value.try_to::<godot::builtin::AnyArray>() {
            array
                .iter_shared()
                .filter_map(|v| v.try_to::<Vector2i>().ok())
                .map(|v| varray![v.x, v.y].to_variant())
                .collect::<VarArray>()
                .to_variant()
        } else {
            value
        };
        out.set(&name, &plain);
    }
    out.to_variant()
}

pub(crate) fn canonical(rides: &mut Gd<Object>, island: i64) -> i64 {
    static RIDES: crate::stock::Stock =
        crate::stock::Stock::new("fc_surf_rides.gd", &["canonical"]);
    if !RIDES.extends(rides) || RIDES.own(rides) != 0 {
        return rides
            .call("canonical", vslice![island])
            .try_to()
            .unwrap_or(island);
    }
    if island < 0 {
        return island;
    }
    let mut floors = crate::any_dict::element(&rides.get("_floors"));
    if let Some(named) = floors.get(island).and_then(|v| v.try_to::<i64>().ok()) {
        return named;
    }
    let Some(nav) = object(rides, "nav") else {
        return island;
    };
    let all = nav
        .get("_islands")
        .try_to::<Array<VarDictionary>>()
        .unwrap_or_default();
    let Some(bounds) = all
        .get(island as usize)
        .and_then(|row| row.get("bounds"))
        .and_then(|v| v.try_to::<Aabb>().ok())
    else {
        return island;
    };
    let reach = Vector3::new(1.5, 3., 1.5);
    let near = Aabb::new(bounds.position - reach, bounds.size + reach * 2.);
    let mut named = island;
    for row in all.iter_shared() {
        let index = int(&row.get_or_nil("index"));
        let Ok(other) = row.get_or_nil("bounds").try_to::<Aabb>() else {
            continue;
        };
        let y = other.position.y + other.size.y * 0.5;
        if index < named
            && (y - bounds.position.y - bounds.size.y * 0.5).abs() <= 3.
            && near.intersects(other.grow(0.01))
        {
            named = index;
        }
    }
    floors.set(island, named);
    named
}
