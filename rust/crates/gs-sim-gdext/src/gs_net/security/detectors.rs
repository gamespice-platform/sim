//! `GSSimAntiCheatWatch`: what `GSAntiCheat` judges every move, command, shot, hit and aim of a player by. The node keeps
//! the settings, the guard and `_report`, which is called only when something was found.

use crate::names::{alive, names, read};
use godot::prelude::*;
use std::collections::HashMap;

names!(Keys {
    config,
    guard,
    movement_reference,
    peer_id,
    _report,
    enabled,
    watch_movement,
    max_horizontal_speed,
    max_vertical_speed,
    max_tick_distance,
    max_airborne_sec,
    reference_tolerance_m,
    watch_timing,
    max_time_ratio,
    timing_window_sec,
    watch_fire_rate,
    fire_interval_tolerance,
    reach_tolerance_m,
    watch_aim,
    snap_degrees,
    snap_on_target_degrees,
    trigger_reaction_ms,
    headshot_min_shots,
    headshot_ratio,
});

const SPEED: &str = "cheat.speed";
const TELEPORT: &str = "cheat.teleport";
const FLY: &str = "cheat.fly";
const TIMING: &str = "cheat.timing";
const FIRE_RATE: &str = "cheat.fire_rate";
const REACH: &str = "cheat.reach";
const COMMAND_SEQUENCE: &str = "cheat.command_sequence";
const AIM_SNAP: &str = "cheat.aim_snap";
const TRIGGERBOT: &str = "cheat.triggerbot";
const HEADSHOT_RATIO: &str = "cheat.headshot_ratio";

type Obj = Gd<Object>;

/// What is remembered of one player.
struct Track {
    /// Where the last tick left the player, and how fast; `None` before the first.
    last: Option<(Vector3, Vector3)>,
    airborne_sec: f64,
    claimed_sec: f64,
    timing_began_ms: i64,
    sequence: i64,
    shots: i64,
    headshots: i64,
    on_target_since_ms: i64,
    /// When each weapon last fired.
    fired_ms: HashMap<StringName, i64>,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            last: None,
            airborne_sec: 0.0,
            claimed_sec: 0.0,
            timing_began_ms: 0,
            sequence: -1,
            shots: 0,
            headshots: 0,
            on_target_since_ms: 0,
            fired_ms: HashMap::new(),
        }
    }
}

/// Every player's track and the largest values seen. Nothing is borrowed while a script runs: a listener of `detected`
/// may forget the player it is told about.
#[derive(GodotClass)]
#[class(base = RefCounted, init, tool)]
pub struct GSSimAntiCheatWatch {
    tracks: HashMap<i64, Track>,
    /// Largest values actually seen, for an operator setting thresholds.
    #[var(no_set)]
    peak_speed: f64,
    #[var(no_set)]
    peak_vertical: f64,
    #[var(no_set)]
    peak_tick_distance: f64,
    #[var(no_set)]
    #[init(val = 1.0)]
    peak_time_ratio: f64,
    k: Keys,
}

impl GSSimAntiCheatWatch {
    /// The settings, when they are on and there is a guard to tell.
    fn settings(&self, owner: &Obj) -> Option<Obj> {
        let config = alive::<Object>(owner, &self.k.config)?;
        if !read::<bool>(&config, &self.k.enabled) {
            return None;
        }
        alive::<Object>(owner, &self.k.guard)?;
        Some(config)
    }

    fn track(&mut self, peer: i64) -> &mut Track {
        self.tracks.entry(peer).or_default()
    }
}

fn ticks() -> i64 {
    godot::classes::Time::singleton().get_ticks_msec() as i64
}

/// Tells the node, whose `_report` counts it, emits `detected` and passes it to the guard.
fn report(
    owner: &mut Obj,
    name: &StringName,
    session: &Obj,
    kind: &str,
    magnitude: f64,
    detail: VarDictionary,
) {
    owner.call(
        name,
        vslice![*session, StringName::from(kind), magnitude, detail],
    );
}

#[godot_api]
impl GSSimAntiCheatWatch {
    /// Whether the node is set up to judge anything.
    #[func]
    fn running(&self, owner: Obj) -> bool {
        crate::calls::hit("GSSimAntiCheatWatch.running");
        self.settings(&owner).is_some()
    }

    /// How many players are tracked.
    #[func]
    fn tracking(&self) -> i64 {
        crate::calls::hit("GSSimAntiCheatWatch.tracking");
        self.tracks.len() as i64
    }

    #[func]
    fn forget(&mut self, session: Option<Obj>) {
        crate::calls::hit("GSSimAntiCheatWatch.forget");
        if let Some(session) = session {
            self.tracks.remove(&read::<i64>(&session, &self.k.peer_id));
        }
    }

    /// One simulated tick of a player's movement.
    #[allow(clippy::too_many_arguments)]
    #[func(gd_self)]
    fn observe_move(
        mut this: Gd<Self>,
        mut owner: Obj,
        session: Option<Obj>,
        position: Vector3,
        velocity: Vector3,
        on_ground: bool,
        delta: f64,
        command: Variant,
    ) {
        crate::calls::hit("GSSimAntiCheatWatch.observe_move");
        let Some(session) = session else { return };
        let (peer, before, reference, tolerance, top_speed, top_rise, top_step, top_air, told) = {
            let me = this.bind();
            let Some(config) = me.settings(&owner) else {
                return;
            };
            if !read::<bool>(&config, &me.k.watch_movement) || delta <= 0.0 {
                return;
            }
            let peer: i64 = read(&session, &me.k.peer_id);
            (
                peer,
                me.tracks.get(&peer).and_then(|t| t.last),
                owner
                    .get(&me.k.movement_reference)
                    .try_to::<Callable>()
                    .ok()
                    .filter(Callable::is_valid),
                read::<f64>(&config, &me.k.reference_tolerance_m),
                read::<f64>(&config, &me.k.max_horizontal_speed),
                read::<f64>(&config, &me.k.max_vertical_speed),
                read::<f64>(&config, &me.k.max_tick_distance),
                read::<f64>(&config, &me.k.max_airborne_sec),
                me.k._report.clone(),
            )
        };
        this.bind_mut().track(peer).last = Some((position, velocity));

        // The unbypassable check, when the game can supply it: run the movement again and compare. The rest is the
        // envelope to fall back on.
        if let (Some(reference), Some((from, from_velocity))) = (reference, before) {
            let expected = reference.call(vslice![session, from, from_velocity, command, delta]);
            if let Ok(expected) = expected.try_to::<Vector3>() {
                let drift = (position - expected).length() as f64;
                if drift > tolerance {
                    let detail = vdict! { "drift_m" => drift, "tolerance_m" => tolerance };
                    report(&mut owner, &told, &session, SPEED, drift, detail);
                }
            }
        }

        let horizontal = Vector2::new(velocity.x, velocity.z).length() as f64;
        let rise = velocity.y as f64;
        let moved = before.map(|(from, _)| (position - from).length() as f64);
        {
            let mut me = this.bind_mut();
            me.peak_speed = me.peak_speed.max(horizontal);
            me.peak_vertical = me.peak_vertical.max(rise);
            me.peak_tick_distance = me.peak_tick_distance.max(moved.unwrap_or(0.0));
        }
        if top_speed > 0.0 && horizontal > top_speed {
            let detail = vdict! { "speed" => horizontal, "limit" => top_speed };
            report(&mut owner, &told, &session, SPEED, horizontal, detail);
        }
        if top_rise > 0.0 && rise > top_rise {
            let detail = vdict! { "rise" => rise, "limit" => top_rise };
            report(&mut owner, &told, &session, FLY, rise, detail);
        }
        if let Some(moved) = moved.filter(|&moved| top_step > 0.0 && moved > top_step) {
            let detail = vdict! { "metres" => moved, "limit" => top_step };
            report(&mut owner, &told, &session, TELEPORT, moved, detail);
        }

        let flown = {
            let mut me = this.bind_mut();
            let track = me.track(peer);
            track.airborne_sec = if on_ground {
                0.0
            } else {
                track.airborne_sec + delta
            };
            let flown = track.airborne_sec;
            let over = !on_ground && top_air > 0.0 && flown > top_air;
            if over {
                // From zero again, or every later tick of one long jump reports and walks an escalation ladder.
                track.airborne_sec = 0.0;
            }
            over.then_some(flown)
        };
        if let Some(flown) = flown {
            let detail = vdict! { "airborne_sec" => flown };
            report(&mut owner, &told, &session, FLY, flown, detail);
        }
    }

    /// One command of a client, whose `client_delta` is the simulated time it claims.
    #[func(gd_self)]
    fn observe_command(
        mut this: Gd<Self>,
        mut owner: Obj,
        session: Option<Obj>,
        client_delta: f64,
        sequence: i64,
    ) {
        crate::calls::hit("GSSimAntiCheatWatch.observe_command");
        let Some(session) = session else { return };
        let (peer, window, limit, told) = {
            let me = this.bind();
            let Some(config) = me.settings(&owner) else {
                return;
            };
            if !read::<bool>(&config, &me.k.watch_timing) {
                return;
            }
            (
                read::<i64>(&session, &me.k.peer_id),
                read::<f64>(&config, &me.k.timing_window_sec),
                read::<f64>(&config, &me.k.max_time_ratio),
                me.k._report.clone(),
            )
        };
        let now = ticks();

        if sequence >= 0 {
            let last = std::mem::replace(&mut this.bind_mut().track(peer).sequence, sequence);
            if last >= 0 && sequence <= last {
                // Some of this is ordinary packet loss, so it is counted rather than acted on.
                let detail = vdict! { "got" => sequence, "last" => last };
                report(&mut owner, &told, &session, COMMAND_SEQUENCE, 1.0, detail);
            }
        }

        let ratio = {
            let mut me = this.bind_mut();
            let track = me.track(peer);
            track.claimed_sec += client_delta;
            if track.timing_began_ms <= 0 {
                track.timing_began_ms = now;
                return;
            }
            let elapsed = (now - track.timing_began_ms) as f64 / 1000.0;
            if elapsed < window {
                return;
            }
            let ratio = track.claimed_sec / elapsed.max(0.001);
            track.claimed_sec = 0.0;
            track.timing_began_ms = now;
            me.peak_time_ratio = me.peak_time_ratio.max(ratio);
            ratio
        };
        if ratio > limit {
            let detail = vdict! { "ratio" => ratio, "limit" => limit };
            report(&mut owner, &told, &session, TIMING, ratio, detail);
        }
    }

    /// One shot of a weapon that allows one every `cycle_time_sec`.
    #[func(gd_self)]
    fn observe_shot(
        mut this: Gd<Self>,
        mut owner: Obj,
        session: Option<Obj>,
        weapon_id: StringName,
        cycle_time_sec: f64,
    ) {
        crate::calls::hit("GSSimAntiCheatWatch.observe_shot");
        let Some(session) = session else { return };
        let (peer, tolerance, told) = {
            let me = this.bind();
            let Some(config) = me.settings(&owner) else {
                return;
            };
            if !read::<bool>(&config, &me.k.watch_fire_rate) {
                return;
            }
            (
                read::<i64>(&session, &me.k.peer_id),
                read::<f64>(&config, &me.k.fire_interval_tolerance),
                me.k._report.clone(),
            )
        };
        let now = ticks();
        let last = {
            let mut me = this.bind_mut();
            let track = me.track(peer);
            track.shots += 1;
            track.fired_ms.insert(weapon_id.clone(), now).unwrap_or(0)
        };
        if last <= 0 || cycle_time_sec <= 0.0 {
            return;
        }
        let interval = (now - last) as f64 / 1000.0;
        let allowed = cycle_time_sec * tolerance;
        if interval < allowed {
            let detail = vdict! {
                "interval_sec" => interval,
                "weapon" => &GString::from(&weapon_id),
                "allowed_sec" => allowed,
            };
            report(&mut owner, &told, &session, FIRE_RATE, 1.0, detail);
        }
    }

    /// One hit: whether the weapon reaches that far, and how many of the player's shots are headshots.
    #[func(gd_self)]
    fn observe_hit(
        mut this: Gd<Self>,
        mut owner: Obj,
        session: Option<Obj>,
        distance_m: f64,
        weapon_range_m: f64,
        headshot: bool,
    ) {
        crate::calls::hit("GSSimAntiCheatWatch.observe_hit");
        let Some(session) = session else { return };
        let (peer, slack, min_shots, top_ratio, told) = {
            let me = this.bind();
            let Some(config) = me.settings(&owner) else {
                return;
            };
            (
                read::<i64>(&session, &me.k.peer_id),
                read::<f64>(&config, &me.k.reach_tolerance_m),
                read::<i64>(&config, &me.k.headshot_min_shots),
                read::<f64>(&config, &me.k.headshot_ratio),
                me.k._report.clone(),
            )
        };
        this.bind_mut().track(peer).headshots += headshot as i64;
        if weapon_range_m > 0.0 && distance_m > weapon_range_m + slack {
            let detail = vdict! { "distance_m" => distance_m, "range_m" => weapon_range_m };
            report(&mut owner, &told, &session, REACH, distance_m, detail);
        }

        let (shots, ratio) = {
            let mut me = this.bind_mut();
            let track = me.track(peer);
            let shots = track.shots;
            if shots < min_shots {
                return;
            }
            let ratio = track.headshots as f64 / shots as f64;
            // Written so that no shots at all (not a number) reports, as it always did.
            if ratio < top_ratio {
                return;
            }
            // From zero again, or every later shot reports once the ratio is over.
            track.shots = 0;
            track.headshots = 0;
            (shots, ratio)
        };
        let detail = vdict! { "ratio" => ratio, "shots" => shots };
        report(&mut owner, &told, &session, HEADSHOT_RATIO, 1.0, detail);
    }

    /// A turn of the view, and how far off the nearest enemy it ended. Degrees.
    #[func(gd_self)]
    fn observe_aim(
        mut this: Gd<Self>,
        mut owner: Obj,
        session: Option<Obj>,
        delta_degrees: f64,
        to_target_degrees: f64,
    ) {
        crate::calls::hit("GSSimAntiCheatWatch.observe_aim");
        let Some(session) = session else { return };
        let (peer, snap, near, told) = {
            let me = this.bind();
            let Some(config) = me.settings(&owner) else {
                return;
            };
            if !read::<bool>(&config, &me.k.watch_aim) {
                return;
            }
            (
                read::<i64>(&session, &me.k.peer_id),
                read::<f64>(&config, &me.k.snap_degrees),
                read::<f64>(&config, &me.k.snap_on_target_degrees),
                me.k._report.clone(),
            )
        };
        let on_target = to_target_degrees <= near;
        if delta_degrees >= snap && on_target {
            let detail = vdict! { "degrees" => delta_degrees, "off_target" => to_target_degrees };
            report(&mut owner, &told, &session, AIM_SNAP, 1.0, detail);
        }
        let mut me = this.bind_mut();
        let track = me.track(peer);
        if !on_target {
            track.on_target_since_ms = 0;
        } else if track.on_target_since_ms <= 0 {
            track.on_target_since_ms = ticks();
        }
    }

    /// A shot, judged by how long the crosshair had been on target.
    #[func(gd_self)]
    fn observe_trigger(mut this: Gd<Self>, mut owner: Obj, session: Option<Obj>) {
        crate::calls::hit("GSSimAntiCheatWatch.observe_trigger");
        let Some(session) = session else { return };
        let (peer, limit, told) = {
            let me = this.bind();
            let Some(config) = me.settings(&owner) else {
                return;
            };
            if !read::<bool>(&config, &me.k.watch_aim) {
                return;
            }
            (
                read::<i64>(&session, &me.k.peer_id),
                read::<f64>(&config, &me.k.trigger_reaction_ms),
                me.k._report.clone(),
            )
        };
        let since = this.bind_mut().track(peer).on_target_since_ms;
        if since <= 0 {
            return;
        }
        let reaction = (ticks() - since) as f64;
        if reaction <= limit {
            let detail = vdict! { "reaction_ms" => reaction, "limit_ms" => limit };
            report(&mut owner, &told, &session, TRIGGERBOT, 1.0, detail);
        }
    }
}
