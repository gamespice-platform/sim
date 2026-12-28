//! `GSSimSurfLegs`: a bot's legs on a surf map, for a tick. The walk to a teleport's centre, the choice of a ride, and the
//! ride under way over GameSpice Bot's `GSBotSurfRide`. Fatal Contact's `fc_surf.gd` keeps what happens once a ride
//! (`begin_ride`, `take_over`, `end_ride`); its `steer` is this class's.

use crate::navpoly::GSSimNavPoly;
use crate::roster_tick::{field, put};
use gs_sim_math::Vec3;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Time;
use godot::prelude::*;

type Obj = Gd<Object>;

/// Ids from here up are teleports in a route (`fc_surf.gd`'s `TELEPORT_BASE`).
const TELEPORT_BASE: i64 = 1000;
/// How near a teleport's landing a ride's start is for the ride to be that pad's (`PAD_REACH`), metres.
const PAD_REACH: f32 = 3.0;
/// `GSFpsState.Mode.GROUND`, and `GSBotSurfRide`'s statuses.
const GROUND: i64 = 0;
const RIDING: i64 = 0;
const FELL: i64 = 2;
const INF: Vector3 = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n).trim_start_matches("r#"))),* }
            }
        }
    };
}

names! {
    // The surf pilot, an edge and a ride.
    teleports, edges, _pads, nav, _poly_index, steer_usec, steer_ticks, linked, from, recording, steer,
    begin_ride, take_over, end_ride,
    // The bot, its state and its mind.
    controller, state, health, alive, position, mode, ride, door, door_until, teleported, brain, roam_target, roam,
    // Its intent.
    fire, yaw, r#move,
}

/// The legs' names, made once by whoever steers.
pub(crate) struct Legs {
    k: Names,
}

impl Legs {
    pub(crate) fn new() -> Self {
        Self { k: Names::new() }
    }

    /// `fc_surf.gd`'s `steer`: `None` when an object is not what the game hands over, before anything was changed.
    pub(crate) fn steer(
        &self,
        surf: &mut Obj,
        bot: &Obj,
        mind: &mut Obj,
        intent: &mut Obj,
        tick: i64,
        tick_rate: f64,
    ) -> Option<()> {
        let k = &self.k;
        let state: Option<Obj> = field::<Obj>(bot, &k.controller).and_then(|c| field(&c, &k.state));
        let health: Obj = field(bot, &k.health)?;
        let alive = state.is_some() && field::<bool>(&health, &k.alive)?;
        let at: Vector3 = match &state {
            Some(s) => field(s, &k.position)?,
            None => INF,
        };
        if mind.get(&k.ride).is_nil() {
            if state.is_some() {
                self.door(surf, mind, intent, at, tick, tick_rate)?;
            }
            let mut id: i64 = field(intent, &k.ride)?;
            if id < 0 && field::<bool>(mind, &k.teleported)? {
                id = self.pad_ride(surf, at)?;
            }
            let edges: AnyArray = field(surf, &k.edges)?;
            if id < 0 || id >= edges.len() as i64 || !alive {
                return Some(());
            }
            let edge: Obj = edges.at(id as usize).try_to().ok()?;
            if !field::<bool>(&edge, &k.linked)? {
                return Some(());
            }
            surf.call(
                &k.begin_ride,
                &[
                    bot.to_variant(),
                    mind.to_variant(),
                    id.to_variant(),
                    tick.to_variant(),
                    tick_rate.to_variant(),
                ],
            );
        }
        let mut ride: Obj = field(mind, &k.ride)?;
        if let Some(s) = &state
            && ride.has_meta(&k.recording)
            && field::<i64>(s, &k.mode)? != GROUND
            && self.off_islands(surf, at)
        {
            surf.call(&k.take_over, &[ride.to_variant()]);
        }
        let mut status = FELL;
        if let Some(s) = state
            && alive
        {
            let clock = Time::singleton();
            let began = clock.get_ticks_usec();
            status = ride
                .call(&k.steer, &[s.to_variant(), intent.to_variant(), tick.to_variant()])
                .try_to()
                .unwrap_or(FELL);
            let spent = (clock.get_ticks_usec() - began) as i64;
            crate::roster_tick::add(surf, &k.steer_usec, spent);
            crate::roster_tick::add(surf, &k.steer_ticks, 1);
        }
        if status != RIDING {
            surf.call(
                &k.end_ride,
                &[mind.to_variant(), ride.to_variant(), status.to_variant()],
            );
        }
        Some(())
    }

    /// Whether `at`, a rider's place, is above no island of the bake.
    fn off_islands(&self, surf: &Obj, at: Vector3) -> bool {
        field::<Obj>(surf, &self.k.nav)
            .and_then(|nav| field::<Gd<GSSimNavPoly>>(&nav, &self.k._poly_index))
            .is_none_or(|index| index.bind().island_at(Vec3::new(at.x, at.y, at.z)) < 0)
    }

    /// The ride starting on the teleport pad at `at`, or -1. A pad's push throws a player down the ramp before a walked
    /// route reaches the ride's corner, so a bot a teleport put there takes the ride.
    fn pad_ride(&self, surf: &Obj, at: Vector3) -> Option<i64> {
        let k = &self.k;
        let pads: AnyDictionary = field(surf, &k._pads)?;
        let edges: AnyArray = field(surf, &k.edges)?;
        for (_, id) in pads.iter_shared() {
            let id: i64 = id.try_to().ok()?;
            let edge: Obj = edges.get(usize::try_from(id).ok()?)?.try_to().ok()?;
            if (at - field::<Vector3>(&edge, &k.from)?).length() < PAD_REACH {
                return Some(id);
            }
        }
        Some(-1)
    }

    /// A teleport door is a pit about a metre wide. The brain passes a route's door corner at 1 m and heads on past the
    /// pit, and a roamer whose waypoint is the door counts it reached at 2 m. Such a bot walks to the door's centre until
    /// the teleport takes it, or for a second.
    fn door(
        &self,
        surf: &Obj,
        mind: &mut Obj,
        intent: &mut Obj,
        at: Vector3,
        tick: i64,
        tick_rate: f64,
    ) -> Option<()> {
        let k = &self.k;
        let mut door: Vector3 = field(mind, &k.door)?;
        let mut until: i64 = field(mind, &k.door_until)?;
        let teleports: AnyDictionary = field(surf, &k.teleports)?;
        let id: i64 = field(intent, &k.ride)?;
        let found = if id >= TELEPORT_BASE && teleports.contains_key(&id.to_variant()) {
            Some(entrance(&teleports.get(&id.to_variant())?)?)
        } else if door == INF
            && !teleports.is_empty()
            && !field::<bool>(intent, &k.fire)?
            && field::<StringName>(intent, &k.state)? == k.roam
        {
            match field::<Obj>(mind, &k.brain) {
                Some(mut brain) => {
                    let target: Vector3 = brain.call(&k.roam_target, &[]).try_to().ok()?;
                    let mut met = None;
                    for (_, row) in teleports.iter_shared() {
                        let near = entrance(&row)?;
                        if target != INF
                            && f64::from(flat(target, near).length()) < 0.2
                            && (f64::from(target.y) - f64::from(near.y)).abs() < 1.0
                            && flat(near, at).length() < 3.0
                        {
                            met = Some(near);
                            break;
                        }
                    }
                    met
                }
                None => None,
            }
        } else {
            None
        };
        if let Some(near) = found {
            door = near;
            until = tick + tick_rate as i64;
            put(mind, &k.door, door);
            put(mind, &k.door_until, until);
        }
        if door == INF {
            return Some(());
        }
        let way = flat(door, at);
        let length = way.length();
        if field::<bool>(mind, &k.teleported)?
            || tick >= until
            || f64::from(length) < 0.15
            || (f64::from(door.y) - f64::from(at.y)).abs() > 2.0
        {
            put(mind, &k.door, INF);
            return Some(());
        }
        let (sin, cos) = field::<f64>(intent, &k.yaw)?.to_radians().sin_cos();
        let (sin, cos) = (sin as f32, cos as f32);
        let dir = way / length;
        let mut stick = Vector2::new(
            dir.x * cos + dir.y * -sin,
            dir.x * -sin + dir.y * -cos,
        );
        let reach = stick.length();
        if reach > 1.0 {
            stick /= reach;
        }
        put(intent, &k.r#move, stick);
        Some(())
    }
}

/// Where a teleport's row (its door first) is entered.
fn entrance(row: &Variant) -> Option<Vector3> {
    row.try_to::<AnyArray>().ok()?.get(0)?.try_to().ok()
}

/// The way from `b` to `a`, seen from above.
fn flat(a: Vector3, b: Vector3) -> Vector2 {
    Vector2::new(
        (f64::from(a.x) - f64::from(b.x)) as f32,
        (f64::from(a.z) - f64::from(b.z)) as f32,
    )
}

/// What `fc_surf.gd`'s `steer` calls for one bot; the bots of a tick are steered in `GSSimRosterBots.push`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSurfLegs {
    #[init(val = Legs::new())]
    legs: Legs,
}

#[godot_api]
impl GSSimSurfLegs {
    /// The legs of [param bot] for [param tick]: its route's ride begun, ridden or ended, or the walk into a teleport's
    /// door, written into [param intent]. [param surf] is the map's pilot, [param mind] the bot's.
    #[func]
    fn steer(
        &self,
        mut surf: Gd<Object>,
        bot: Gd<Object>,
        mut mind: Gd<Object>,
        mut intent: Gd<Object>,
        tick: i64,
        tick_rate: f64,
    ) {
        crate::calls::hit("GSSimSurfLegs.steer");
        let _ = self
            .legs
            .steer(&mut surf, &bot, &mut mind, &mut intent, tick, tick_rate);
    }
}
