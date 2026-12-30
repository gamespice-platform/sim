//! `GSSimAudioEar`: what a client's frame tells its audio about the listener: where they stand, who walks near them, and
//! whether a roof is over them (`GSAmbienceRoof`, `GSAmbienceDirector.follow_roof`). The state stays on the scripts'
//! properties, so the same step runs whether a script or a game's Rust frame asks for it.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

use crate::audio::GSSimAudioSteps;
use crate::names::{alive, held, names, read, read_dict, write};
use crate::room_rays::GSSimRoomRays;

type Obj = Gd<Object>;
type Space = Option<Gd<PhysicsDirectSpaceState3D>>;

names! {
    Keys {
        manager, listener_position, steps, native = "_native", bodies = "_bodies", keep, height, interval, mask,
        enter_hits, leave_misses, roofed, query = "_query", clock = "_clock", run = "_run", ambient, rules, indoor,
        roof = "_roof", indoors = "_indoors", step, enclosure
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The listener stands at `at`; `audio` holds the `GSAudioManager`.
pub(crate) fn listen(audio: &Obj, at: Vector3) {
    KEYS.with(|k| {
        if let Some(mut manager) = alive::<Object>(audio, &k.manager) {
            write(&mut manager, &k.listener_position, at);
        }
    });
}

/// `bodies` step, everyone else stops. The script is asked only when somebody came or went.
pub(crate) fn walkers(audio: &Obj, bodies: &AnyArray, opts: impl FnOnce() -> AnyDictionary) {
    KEYS.with(|k| {
        let Some(mut steps) = alive::<Object>(audio, &k.steps) else {
            return;
        };
        let same = held::<GSSimAudioSteps>(&steps, &k.native)
            .is_some_and(|n| n.bind().follows(bodies, &read_dict(&steps, &k.bodies)));
        if !same {
            steps.call(&k.keep, &[bodies.to_variant(), opts().to_variant()]);
        }
    });
}

/// One step of a `GSAmbienceRoof`; true when `roofed` changed.
pub(crate) fn roof_step(roof: &mut Obj, delta: f64, at: Vector3, space: &Space) -> bool {
    KEYS.with(|k| {
        let clock = read::<f64>(roof, &k.clock) + delta;
        if clock < read::<f64>(roof, &k.interval) {
            write(roof, &k.clock, clock);
            return false;
        }
        write(roof, &k.clock, 0.0_f64);
        let query = held::<PhysicsRayQueryParameters3D>(roof, &k.query);
        let hit = match (query, space.clone()) {
            (Some(mut query), Some(mut space)) => {
                query.set_from(at);
                query.set_to(at + Vector3::UP * read::<f64>(roof, &k.height) as f32);
                query.set_collision_mask(read::<i64>(roof, &k.mask) as u32);
                !space.intersect_ray(&query).is_empty()
            }
            _ => false,
        };
        roof_feed(roof, hit)
    })
}

/// One ray's answer to a `GSAmbienceRoof`; true when `roofed` changed.
fn roof_feed(roof: &mut Obj, hit: bool) -> bool {
    KEYS.with(|k| {
        let was = read::<i64>(roof, &k.run);
        let mut run = 0;
        let mut turned = false;
        if hit != read::<bool>(roof, &k.roofed) {
            run = was + 1;
            let need = if hit { &k.enter_hits } else { &k.leave_misses };
            if run >= read::<i64>(roof, need) {
                run = 0;
                turned = true;
            }
        }
        if run != was {
            write(roof, &k.run, run);
        }
        if turned {
            write(roof, &k.roofed, hit);
        }
        turned
    })
}

/// A `GSAmbienceDirector`'s frame: under a roof its layer crosses to the indoor mood and back.
pub(crate) fn follow_roof(director: &Obj, delta: f64, eye: Vector3, space: &Space, mask: i64) {
    KEYS.with(|k| {
        let (Some(mut ambient), Some(mut roof)) = (
            alive::<Object>(director, &k.ambient),
            held::<Object>(director, &k.roof),
        ) else {
            return;
        };
        let follows = held::<Object>(director, &k.rules)
            .is_some_and(|rules| read::<f64>(&rules, &k.indoor) >= 0.5);
        if !follows {
            if read::<bool>(&roof, &k.roofed) {
                write(&mut roof, &k.roofed, false);
                write(&mut ambient, &k.indoors, false);
            }
            return;
        }
        write(&mut roof, &k.mask, mask);
        if roof_step(&mut roof, delta, eye, space) {
            write(&mut ambient, &k.indoors, read::<bool>(&roof, &k.roofed));
        }
    });
}

/// A `GSAudioEnclosure`'s frame. Its script makes the rays with the first step.
pub(crate) fn enclosure(room: &mut Obj, delta: f64, eye: Vector3, space: &Space) {
    KEYS.with(|k| match held::<GSSimRoomRays>(room, &k.native) {
        Some(mut rays) => rays
            .bind_mut()
            .probe_room(room.clone(), delta, space.clone(), eye),
        None => {
            room.call(
                &k.step,
                &[delta.to_variant(), eye.to_variant(), space.to_variant()],
            );
        }
    });
}

/// The room round the listener for a holder of an `enclosure` (a game's shot sounds); nothing without a world.
pub(crate) fn enclosure_of(shots: &Obj, delta: f64, eye: Vector3, space: &Space) {
    let room = KEYS.with(|k| alive::<Object>(shots, &k.enclosure));
    if let Some(mut room) = room.filter(|_| space.is_some()) {
        enclosure(&mut room, delta, eye, space);
    }
}

/// The steps for a script that drives a roof itself.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAudioEar {}

#[godot_api]
impl GSSimAudioEar {
    /// `GSAmbienceRoof.step`.
    #[func]
    fn roof_step(&self, mut roof: Gd<Object>, delta: f64, at: Vector3, space: Space) -> bool {
        crate::calls::hit("GSSimAudioEar.roof_step");
        roof_step(&mut roof, delta, at, &space)
    }

    /// `GSAmbienceRoof.feed`.
    #[func]
    fn roof_feed(&self, mut roof: Gd<Object>, hit: bool) -> bool {
        crate::calls::hit("GSSimAudioEar.roof_feed");
        roof_feed(&mut roof, hit)
    }

    /// `GSAmbienceDirector.follow_roof`.
    #[func]
    fn follow_roof(&self, director: Gd<Object>, delta: f64, eye: Vector3, space: Space, mask: i64) {
        crate::calls::hit("GSSimAudioEar.follow_roof");
        follow_roof(&director, delta, eye, &space, mask);
    }
}
