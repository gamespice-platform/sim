//! The sleeper: sits and cries until somebody comes too close, hunts whoever she blames, then flees.

use godot::prelude::*;

use super::brains::{anim, flat};
use super::mutants::Special;
use crate::gs_npc_ai::tactics;
use crate::names::{held, read};

const FLAG_STARTLED: i64 = 8;
/// `GSNpcAiConditions.HEAR_COMBAT`.
const HEAR_COMBAT: i64 = 1 << 7;

pub(super) fn decide(s: &Special, delta: f64) {
    let z = s.z;
    let state = z.state();
    if state == "sitting" {
        let full = z.tune("startle_seconds", 3.0);
        s.pose(anim::CRY);
        fill(s, delta);
        let meter: f64 = z.get(&s.m.meter);
        s.flag(FLAG_STARTLED, meter > full * 0.5);
        if meter >= full {
            z.put(&s.m.quarry, most_blamed(s));
            z.go("rising");
        }
    } else if state == "rising" {
        s.pose(anim::RAGE);
        s.flag(FLAG_STARTLED, true);
        let at = z.survivor_at(&z.get(&s.m.quarry));
        if at != Vector3::INF {
            z.face(at - z.here());
        }
        if z.in_state_for() > 1.0 {
            z.go("hunting");
        }
    } else if state == "hunting" {
        hunt(s);
    } else if state == "fleeing" {
        flee(s);
    }
}

fn hunt(s: &Special) {
    let z = s.z;
    let quarry: StringName = z.get(&s.m.quarry);
    if !z.survivor_is(&quarry, "alive") {
        z.go("fleeing");
        return;
    }
    z.put(&z.k.forced, quarry.clone());
    z.melee_chase(z.move_speed());
    if !z.survivor_is(&quarry, "down") {
        return;
    }
    let since: f64 = z.get(&s.m.quarry_down_at);
    if since < 0.0 {
        z.put(&s.m.quarry_down_at, z.now());
    } else if z.now() - since > 4.0 {
        z.go("fleeing");
    }
}

fn flee(s: &Special) {
    let z = s.z;
    z.put(&z.k.forced, StringName::default());
    let here = z.here();
    let at = z.survivor_at(&z.get(&s.m.quarry));
    let away = if at == Vector3::INF {
        s.facing()
    } else {
        flat(here - at)
    };
    let to = z.snap_to_nav(here + super::mutants::norm(away) * 10.0);
    s.walk(to, z.move_speed(), 1.0, anim::RUN);
    if z.in_state_for() > z.tune("flee_seconds", 10.0)
        && let Some(mut spawner) = s.spawner()
    {
        let id = z.npc.get(&s.m.instance_id);
        spawner.call("remove", &[id, StringName::from("reclaimed").to_variant()]);
    }
}

/// Fills her meter with whoever is near and whoever shoots close by; it drains when nobody is.
fn fill(s: &Special, delta: f64) {
    let z = s.z;
    let near = z.tune("startle_near", 7.0);
    let mut meter: f64 = z.get(&s.m.meter);
    let mut blame: VarDictionary = z.get(&s.m.blame);
    let mut anyone = false;
    for key in z.survivors().keys_array().iter_shared() {
        let id = key.try_to::<StringName>().unwrap_or_default();
        let gap = s.gap(&id);
        if gap > near {
            continue;
        }
        anyone = true;
        let haste = if runs(s, &id) { 1.8 } else { 1.0 };
        let more = (1.0 - gap / near) * haste * 1.3 * delta;
        meter += more;
        let before = blame
            .get(&key)
            .and_then(|value| value.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.0);
        blame.set(&key, before + more);
    }
    if hears_combat(s) {
        let seen = tactics::last_seen(&z.b);
        if seen != Vector3::INF && seen.distance_to(z.here()) < 12.0 {
            meter += 0.6 * delta * 4.0;
        }
    }
    if !anyone {
        meter = (meter - 0.4 * delta).max(0.0);
    }
    z.put(&s.m.meter, meter);
}

fn hears_combat(s: &Special) -> bool {
    let k = s.z.k;
    held::<Object>(&s.z.b, &k.context)
        .and_then(|context| held::<Object>(&context, &k.conditions))
        .is_some_and(|heard| read::<i64>(&heard, &k.bits) & HEAR_COMBAT != 0)
}

fn runs(s: &Special, id: &StringName) -> bool {
    s.player(id)
        .and_then(|player| held::<Object>(&player, &s.m.controller))
        .and_then(|controller| held::<Object>(&controller, &s.m.state))
        .and_then(|mut state| {
            state
                .call("horizontal_speed", &[])
                .try_to_relaxed::<f64>()
                .ok()
        })
        .is_some_and(|speed| speed > 3.5)
}

fn most_blamed(s: &Special) -> StringName {
    let z = s.z;
    let blame: VarDictionary = z.get(&s.m.blame);
    let mut best = StringName::default();
    let mut most = -1.0;
    for (key, value) in blame.iter_shared() {
        let id = key.try_to::<StringName>().unwrap_or_default();
        let share = value.try_to_relaxed::<f64>().unwrap_or(0.0);
        if share > most && z.survivor_is(&id, "alive") {
            most = share;
            best = id;
        }
    }
    if best.is_empty() {
        best = z
            .survivors()
            .keys_array()
            .get(0)
            .and_then(|id| id.try_to().ok())
            .unwrap_or_default();
    }
    best
}
