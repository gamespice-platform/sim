//! The surf ride recorder's work on the tick and the frame: following the map and the bots' mesh, and
//! stepping the harvest of a recorded key. Loading and committing a key wait on the store, so the script
//! starts those.

use godot::prelude::*;

use super::object;

/// Fatal Contact's `fc_surf_rides.gd`, per tick and per frame.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcRides {}

#[godot_api]
impl GSSimFcRides {
    /// Once a tick, before the players' loop: follows the map and the mesh, then answers whether the
    /// rides record.
    #[func]
    fn begin_tick(&self, mut rides: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFcRides.begin_tick");
        if object(&rides, "recorder").is_none() {
            return false;
        }
        follow(&mut rides);
        if !rides.call("is_on", &[]).booleanize() {
            return false;
        }
        if let Some(mut nav) = object(&rides, "nav")
            && nav.get("_poly_index").is_nil()
        {
            // The watch reads the mesh's islands from the index the mesh makes at its first question.
            nav.call("island_at", &[Vector3::ZERO.to_variant()]);
        }
        true
    }

    /// Every frame: the recorder writes its queue; a key with new recordings is replayed a slice at a time.
    #[func]
    fn process(&self, mut rides: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcRides.process");
        let Some(mut recorder) = object(&rides, "recorder") else {
            return;
        };
        recorder.call("process", &[delta.to_variant()]);
        if let Some(mut job) = object(&rides, "_job") {
            if !job.call("is_settled", &[]).booleanize() {
                job.call("step", &[]);
            } else if !rides.get("_busy").booleanize() {
                rides.call("_commit_job", &[]);
            }
        } else if !rides.get("_dirty").call("is_empty", &[]).booleanize()
            && !rides.get("_busy").booleanize()
            && recorder.call("queued", &[]).try_to::<i64>().unwrap_or(0) == 0
            && rides.call("is_on", &[]).booleanize()
        {
            rides.call("_start_job", &[]);
        }
    }
}

/// The game's map and the bots' mesh, and the recorded rides handed to the bots once the surf cache is linked.
fn follow(rides: &mut Gd<Object>) {
    let Some(game) = object(rides, "game") else {
        return;
    };
    let Some(map) = object(&game, "map") else {
        return;
    };
    let records = object(rides, "recorder")
        .and_then(|recorder| object(&recorder, "config"))
        .is_some_and(|config| config.get("record").booleanize());
    if !map.has_method("is_imported")
        || !map.clone().call("is_imported", &[]).booleanize()
        || !records
    {
        return;
    }
    let Some(mut world) = super::as_object(&rides.call("_world", &[])) else {
        return;
    };
    let Some(mut mesh) = super::as_object(&world.call("nav_for_rides", &[])) else {
        return;
    };
    let same = |name: &str, other: &Gd<Object>| {
        object(rides, name).is_some_and(|held| held.instance_id() == other.instance_id())
    };
    if !same("nav", &mesh) || !same("map", &map) {
        rides.call("set_map", &[map.to_variant(), mesh.to_variant()]);
    }
    // warm() is false while the edge search is still sliced, when the surf is not loaded yet.
    if mesh.call("is_ready", &[]).booleanize()
        && !rides.get("_attached").booleanize()
        && world.call("warm", &[]).booleanize()
    {
        rides.set("_attached", &true.to_variant());
        if let Some(mut surf) = super::as_object(&world.call("surf_for_map", &[])) {
            surf.set("rides", &rides.to_variant());
            rides.call("attach_surf", &[surf.to_variant()]);
        }
    }
}
