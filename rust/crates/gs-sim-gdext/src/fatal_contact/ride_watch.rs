//! `GSSimFcRideWatch`: who is riding from one island of a surf map to another, while the server records rides
//! (`fc_surf_rides.gd`). Every player's place before the tick is noted in one call; after a player's turn
//! `GSSimFcWholeTurn` has a ride begun, sampled, dropped or ended here.
//!
//! The recordings stay GameSpice Bot Record's: the script is told of a ride's begin, drop and end, and a sample goes
//! straight into the episode's `GSSimDemoTake`. No borrow is held across a script call.

#[cfg(feature = "demo_take")]
use crate::demo_take::GSSimDemoTake;
use crate::names::{held, names, read};
use crate::navpoly::GSSimNavPoly;
use crate::roster_tick::vec3;
#[cfg(feature = "demo_take")]
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_math::Vec3;
use std::cell::RefCell;
use std::collections::HashMap;

type Obj = Gd<Object>;

/// `GSFpsStateColumns`: where the velocity and the mode are, and `GSFpsState.Mode.GROUND`.
const VELOCITY: usize = 3;
const MODE: usize = 9;
const GROUND: i64 = 0;
/// `GSFpsCommand.BUTTON_JUMP`.
const JUMP: i64 = 1;
/// A step further than this in one tick is a teleport, and ends the recording, metres.
const JUMPED: f64 = 6.0;
/// A recorded ride shorter than this, metres, is a hop between neighbouring floors.
const MIN_RIDE_METRES: f64 = 40.0;
/// How long a rider stays on one island before the ride ends there, seconds: a rider crossing a ledge or skidding over
/// a rim on the way down is not there that long.
const SETTLE_SECONDS: f64 = 0.3;
/// Rising faster than this, m/s, off the ground is still in the air, however close a floor is.
const AIRBORNE_RISE: f64 = 0.5;
/// `fc_surf.gd`'s `FALL_OUT_DEPTH`, `RIDE_SECONDS` and `LANDED_FALL`.
const FALL_OUT_DEPTH: f64 = 10.0;
const RIDE_SECONDS: f64 = 30.0;
const LANDED_FALL: f64 = 3.0;
/// How far above or below an island still counts as over it, and as landed on it, metres.
const NEAR: f64 = 1.0;
const DOWN: f64 = 0.6;

names!(Keys {
    // The rides'.
    recorder, nav, map, tick_rate, _poly_index, bounds, pits, canonical,
    pit_box = "box",
    // The recorder's.
    _active, take, sample,
    // A player's.
    controller, state, health, alive, bot, duplicate_state, duplicate,
    // What `GSFpsState.copy_from` copies.
    _f, pitch, surface, modifiers, ground_ticks, stamina, stamina_exhausted, stamina_delay_left, sprinting, tick,
    // A command's.
    yaw, buttons, stick = "move",
});

/// A recorder whose class samples in its own way is asked for every sample.
#[cfg(feature = "demo_take")]
static RECORDER: Stock = Stock::new("gs_bot_demo_recorder.gd", &["sample"]);

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// A state's values as `GSFpsState.copy_from` takes them, so a ride can begin from the tick before.
struct Kept {
    f: PackedFloat64Array,
    rest: Vec<Variant>,
}

impl Kept {
    fn names(k: &Keys) -> [&StringName; 9] {
        [
            &k.pitch,
            &k.surface,
            &k.modifiers,
            &k.ground_ticks,
            &k.stamina,
            &k.stamina_exhausted,
            &k.stamina_delay_left,
            &k.sprinting,
            &k.tick,
        ]
    }

    fn of(state: &Obj, f: PackedFloat64Array, k: &Keys) -> Self {
        let mut rest: Vec<Variant> = Self::names(k).iter().map(|&name| state.get(name)).collect();
        // The state's own list goes on changing.
        rest[2] = rest[2].call(&k.duplicate, &[]);
        Self { f, rest }
    }

    /// A new state of `state`'s script holding these values.
    fn state(&self, state: &Obj, k: &Keys) -> Option<Obj> {
        #[cfg(feature = "surf_cache")]
        let mut made: Obj = crate::surf_sim::duplicate(&state.to_variant())
            .try_to()
            .ok()?;
        #[cfg(not(feature = "surf_cache"))]
        let mut made: Obj = state.clone().call(&k.duplicate_state, &[]).try_to().ok()?;
        made.set(&k._f, &self.f.to_variant());
        for (name, value) in Self::names(k).into_iter().zip(&self.rest) {
            made.set(name, value);
        }
        Some(made)
    }
}

/// One player's place in the stretch of play being watched.
struct Track {
    island: i64,
    riding: bool,
    from_island: i64,
    from: Vector3,
    last: Option<Vector3>,
    pre: [f32; 6],
    kept: Option<Kept>,
    ticks: i64,
    /// The island the rider is coming to rest on and for how many ticks, while a ride ends.
    landing: i64,
    settled: i64,
    #[cfg(feature = "demo_take")]
    take: Option<Gd<GSSimDemoTake>>,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            island: -1,
            riding: false,
            from_island: -1,
            from: Vector3::ZERO,
            last: None,
            pre: [0.0; 6],
            kept: None,
            ticks: 0,
            landing: -1,
            settled: 0,
            #[cfg(feature = "demo_take")]
            take: None,
        }
    }
}

/// A player after its turn.
struct Now {
    at: Vector3,
    velocity: Vector3,
    grounded: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub(crate) struct GSSimFcRideWatch {
    tracks: RefCell<HashMap<i64, Track>>,
    /// Island -> the island that names its floor, as the rides' `canonical` answered.
    floors: RefCell<HashMap<i64, i64>>,
}

#[godot_api]
impl GSSimFcRideWatch {
    /// Notes where each of [param ids] in [param players] stands before the tick, which is what its command is judged
    /// from. Bots are never recorded.
    #[func]
    pub(crate) fn before(&self, ids: AnyArray, players: AnyDictionary) {
        crate::calls::hit("GSSimFcRideWatch.before");
        KEYS.with(|k| {
            let mut tracks = self.tracks.borrow_mut();
            for id in ids.iter_shared() {
                let Some(player) = players.get(&id).and_then(|p| p.try_to::<Obj>().ok()) else {
                    continue;
                };
                if player.has_meta(&k.bot) {
                    continue;
                }
                let (Ok(id), Some((state, f))) = (id.try_to::<i64>(), state_of(&player, k)) else {
                    continue;
                };
                let track = tracks.entry(id).or_default();
                for (to, from) in track.pre.iter_mut().zip(f.as_slice()) {
                    *to = *from as f32;
                }
                // A ride begins only from an island the player stood on.
                if !track.riding && track.island >= 0 {
                    track.kept = Some(Kept::of(&state, f, k));
                }
            }
        });
    }

    /// Forgets every player and floor: another map.
    #[func]
    fn clear(&self) {
        crate::calls::hit("GSSimFcRideWatch.clear");
        self.tracks.borrow_mut().clear();
        self.floors.borrow_mut().clear();
    }

    /// How many players are watched.
    #[func]
    fn open(&self) -> i64 {
        crate::calls::hit("GSSimFcRideWatch.open");
        self.tracks.borrow().len() as i64
    }
}

impl GSSimFcRideWatch {
    /// After `player` simulated `command` on `tick`: begins, samples, ends or drops its ride. `rides` is
    /// `fc_surf_rides.gd`, on a tick its `begin_tick` answered true.
    pub(crate) fn turn(
        &self,
        rides: &mut Obj,
        id: i64,
        player: &Obj,
        command: &Variant,
        tick: i64,
    ) {
        KEYS.with(|k| {
            // Out of the map while the script is asked, so a call that clears the watch finds nothing borrowed.
            let track = self.tracks.borrow_mut().remove(&id);
            if player.has_meta(&k.bot) {
                return;
            }
            let mut track = track.unwrap_or_default();
            let _ = self.follow(rides, id, player, command, tick, &mut track, k);
            self.tracks.borrow_mut().insert(id, track);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn follow(
        &self,
        rides: &mut Obj,
        id: i64,
        player: &Obj,
        command: &Variant,
        tick: i64,
        track: &mut Track,
        k: &Keys,
    ) -> Option<()> {
        let (state, f) = state_of(player, k)?;
        let c = f.as_slice();
        let now = Now {
            at: vec3(c, 0),
            velocity: vec3(c, VELOCITY),
            grounded: c[MODE] as i64 == GROUND,
        };
        let alive = held::<Object>(player, &k.health).is_some_and(|h| read(&h, &k.alive));
        if !alive
            || track
                .last
                .is_some_and(|last| f64::from(now.at.distance_to(last)) > JUMPED)
        {
            drop_ride(rides, id, track, "moved or died", k);
            track.island = -1;
        }
        track.last = Some(now.at);
        let index = held::<GSSimNavPoly>(&held::<Object>(rides, &k.nav)?, &k._poly_index)?;
        if track.riding {
            return self.extend(rides, id, command, tick, track, &now, &index, k);
        }
        let here = i64::from(index.bind().island_within(v3(now.at), NEAR));
        if now.grounded && here >= 0 {
            track.island = self.canonical(rides, here, k);
        } else if !now.grounded && track.island >= 0 && here < 0 {
            // From the standing state before this tick, so the run-off is in the recording and a bot replaying it starts
            // on the ground too.
            let from = track
                .kept
                .take()
                .and_then(|kept| kept.state(&state, k))
                .unwrap_or(state);
            let native = crate::fc_tick::rides::native(rides)?;
            if !native
                .bind()
                .ride_began(rides.clone(), id, from.to_variant())
            {
                return Some(());
            }
            track.riding = true;
            track.from_island = track.island;
            track.from = Vector3::new(track.pre[0], track.pre[1], track.pre[2]);
            track.ticks = 0;
            track.landing = -1;
            track.settled = 0;
            #[cfg(feature = "demo_take")]
            {
                track.take = take_of(rides, id, k);
            }
            return self.extend(rides, id, command, tick, track, &now, &index, k);
        }
        Some(())
    }

    #[allow(clippy::too_many_arguments)]
    fn extend(
        &self,
        rides: &mut Obj,
        id: i64,
        command: &Variant,
        tick: i64,
        track: &mut Track,
        now: &Now,
        index: &Gd<GSSimNavPoly>,
        k: &Keys,
    ) -> Option<()> {
        track.ticks += 1;
        sample(rides, id, command, tick, track, k)?;
        let map = held::<Object>(rides, &k.map)?;
        let tick_rate: f64 = read(rides, &k.tick_rate);
        let bounds: Aabb = read(&map, &k.bounds);
        let lost = f64::from(now.at.y) < f64::from(bounds.position.y) - FALL_OUT_DEPTH
            || track.ticks as f64 / tick_rate > RIDE_SECONDS
            || in_pit(&map, now.at, k);
        if lost {
            drop_ride(rides, id, track, "fell, pit or timed out", k);
            return Some(());
        }
        // Standing, or nearly: a slope the motor slides down is a landing too. Every floor on the way is asked about, so
        // the rider must also be over the island seen from above, not rising, and still there SETTLE_SECONDS on.
        let rise = f64::from(now.velocity.y);
        let near = now.grounded || (rise > -LANDED_FALL && rise < AIRBORNE_RISE);
        let down = {
            let index = index.bind();
            let down = if near {
                index.island_within(v3(now.at), DOWN)
            } else {
                -1
            };
            if down >= 0 && index.on_island(down, now.at, DOWN) {
                i64::from(down)
            } else {
                -1
            }
        };
        if down < 0 {
            track.settled = 0;
            return Some(());
        }
        let to = self.canonical(rides, down, k);
        if to != track.landing {
            track.landing = to;
            track.settled = 0;
        }
        track.settled += 1;
        if track.settled < (SETTLE_SECONDS * tick_rate).ceil() as i64 {
            return Some(());
        }
        track.landing = -1;
        track.settled = 0;
        close(track);
        let far = f64::from(track.from.distance_to(now.at)) >= MIN_RIDE_METRES;
        let native = crate::fc_tick::rides::native(rides)?;
        native
            .bind()
            .ride_ended(rides.clone(), id, track.from_island, to, far);
        track.island = to;
        Some(())
    }

    /// The island that names `island`'s floor, asked of the rides once.
    fn canonical(&self, rides: &mut Obj, island: i64, _k: &Keys) -> i64 {
        if let Some(&known) = self.floors.borrow().get(&island) {
            return known;
        }
        let named = crate::fc_tick::rides::canonical(rides, island);
        self.floors.borrow_mut().insert(island, named);
        named
    }
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// A player's motor state and its columns.
fn state_of(player: &Obj, k: &Keys) -> Option<(Obj, PackedFloat64Array)> {
    let state = held::<Object>(&held::<Object>(player, &k.controller)?, &k.state)?;
    let f: PackedFloat64Array = state.get(&k._f).try_to().ok()?;
    (f.len() > MODE).then_some((state, f))
}

fn close(track: &mut Track) {
    track.riding = false;
    #[cfg(feature = "demo_take")]
    {
        track.take = None;
    }
}

fn drop_ride(rides: &mut Obj, id: i64, track: &mut Track, reason: &str, k: &Keys) {
    if track.riding {
        close(track);
        if let Some(native) = crate::fc_tick::rides::native(rides) {
            native.bind().ride_dropped(rides.clone(), id, reason.into());
        }
    }
}

/// The native episode the recorder opened for `id`; `None` when it samples in its own way.
#[cfg(feature = "demo_take")]
fn take_of(rides: &Obj, id: i64, k: &Keys) -> Option<Gd<GSSimDemoTake>> {
    take_in(&held::<Object>(rides, &k.recorder)?, &id.to_variant())
}

/// The native episode `recorder` has open for `subject`; `None` when it samples in its own way.
#[cfg(feature = "demo_take")]
pub(super) fn take_in(recorder: &Obj, subject: &Variant) -> Option<Gd<GSSimDemoTake>> {
    if RECORDER.own(recorder) != 0 {
        return None;
    }
    KEYS.with(|k| {
        let active = recorder.get(&k._active).try_to::<AnyDictionary>().ok()?;
        held(&active.get(subject)?.try_to::<Obj>().ok()?, &k.take)
    })
}

/// One tick of the ride: where the player was and how fast, and the command the server applied.
fn sample(
    rides: &Obj,
    id: i64,
    command: &Variant,
    tick: i64,
    track: &mut Track,
    k: &Keys,
) -> Option<()> {
    let command: Obj = command.try_to().ok()?;
    let stick: Vector2 = read(&command, &k.stick);
    let jump = read::<i64>(&command, &k.buttons) & JUMP != 0;
    let observation = PackedFloat32Array::from(track.pre);
    let action = PackedFloat32Array::from([
        read::<f64>(&command, &k.yaw) as f32,
        stick.x,
        stick.y,
        if jump { 1.0 } else { 0.0 },
    ]);
    #[cfg(feature = "demo_take")]
    if let Some(take) = track.take.as_mut() {
        take.bind_mut().offer(observation, action, tick);
        return Some(());
    }
    let mut recorder = held::<Object>(rides, &k.recorder)?;
    let args = [
        id.to_variant(),
        observation.to_variant(),
        action.to_variant(),
        tick.to_variant(),
    ];
    recorder.call(&k.sample, &args);
    Some(())
}

/// Whether `at` is in one of the map's pits. `AABB.has_point`: both faces count.
fn in_pit(map: &Obj, at: Vector3, k: &Keys) -> bool {
    let Ok(pits) = map.get(&k.pits).try_to::<AnyArray>() else {
        return false;
    };
    pits.iter_shared().any(|pit| {
        let pit = crate::any_dict::element(&pit);
        pit.get(&k.pit_box)
            .and_then(|b| b.try_to::<Aabb>().ok())
            .is_some_and(|b| {
                let (lo, hi) = (b.position, b.position + b.size);
                at.x >= lo.x
                    && at.y >= lo.y
                    && at.z >= lo.z
                    && at.x <= hi.x
                    && at.y <= hi.y
                    && at.z <= hi.z
            })
    })
}
