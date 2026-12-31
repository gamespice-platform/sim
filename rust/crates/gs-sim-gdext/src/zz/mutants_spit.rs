//! The specials that work from afar: spitter, bloater, screamer, strangler and the oil monster.

use godot::prelude::*;

use super::brains::{SPACING, anim, flat, flat_gap};
use super::brains_special::{claw_if_close, hidden_spot_near, hunted, lead, ready_to_strike};
use super::mutants::{DRIVE_ABILITY, Special, launch_to, norm, up};
use crate::names::{held, read};

const FALL: f64 = 18.0;

pub(super) fn spitter(s: &Special, victim: &StringName) {
    let z = s.z;
    let reach = z.tune("spit_range", 28.0);
    let gap = s.gap(victim);
    let from = z.here() + up(1.7);
    let at = z.survivor_at(victim);
    let to = at + up(0.5);
    if z.state() == "spit" {
        s.pose(anim::SPIT);
        z.face(to - from);
        if s.due(&s.m.spit_at) {
            let speed = z.tune("spit_speed", 15.0);
            let aim = lead(z, victim, gap / speed);
            s.projectile(
                "spit",
                from,
                launch_to(from, aim, speed, FALL),
                z.tune("acid_damage", 6.0),
            );
            s.cool_down(z.tune("spit_cooldown", 18.0));
        }
        if z.in_state_for() > 0.9 {
            s.begin_retreat(4.0);
        }
        return;
    }
    let cooled = s.cooled();
    if cooled
        && (z.tune("spit_min", 6.0)..=reach).contains(&gap)
        && s.reacted()
        && z.line_clear(from, to + up(1.0))
    {
        z.put(&s.m.spit_at, z.now() + 0.45);
        z.go("spit");
        return;
    }
    let speed = z.move_speed();
    if !cooled {
        if !claw_if_close(z, speed, 2.0) {
            hide_or_wait(s, victim, 14.0, reach, anim::RUN);
        }
        return;
    }
    s.walk(
        spot_or(s, victim, 10.0, reach - 4.0, false, at),
        speed,
        1.0,
        anim::RUN,
    );
}

/// Goes out of sight, or stands where it is without a hiding place.
fn hide_or_wait(s: &Special, victim: &StringName, near: f64, far: f64, pose: i64) {
    let away = hidden_spot_near(s.z, victim, near, far, false);
    if away == Vector3::INF {
        s.pose(anim::IDLE);
    } else {
        s.walk(away, s.z.move_speed(), 1.0, pose);
    }
}

fn spot_or(
    s: &Special,
    victim: &StringName,
    near: f64,
    far: f64,
    line: bool,
    otherwise: Vector3,
) -> Vector3 {
    let spot = hidden_spot_near(s.z, victim, near, far, line);
    if spot == Vector3::INF {
        otherwise
    } else {
        spot
    }
}

pub(super) fn spitter_driven(s: &Special, pressed: i64) -> bool {
    let z = s.z;
    if z.state() == "spit" {
        s.pose(anim::SPIT);
        s.turn_to_player();
        if s.due(&s.m.spit_at) {
            let from = z.here() + up(1.7);
            let to = s.driven_target(from, z.tune("driven_spit_range", 14.0));
            let throw = launch_to(from, to, z.tune("spit_speed", 15.0), FALL);
            s.projectile("spit", from, throw, z.tune("acid_damage", 6.0));
            s.cool_down(z.tune("spit_cooldown", 18.0));
        }
        if z.in_state_for() <= 0.9 {
            return true;
        }
        z.go("approach");
    }
    if pressed & DRIVE_ABILITY == 0 || !s.cooled() {
        return false;
    }
    z.put(&s.m.spit_at, z.now() + 0.45);
    z.go("spit");
    true
}

/// Everyone the bloater would drench from here.
fn in_cone(s: &Special, reach: f64) -> Vec<StringName> {
    let z = s.z;
    let here = z.here();
    let facing = s.facing();
    let edge = (z.tune("vomit_half_angle", 28.0) + 15.0).to_radians().cos();
    hunted(z)
        .into_iter()
        .filter(|(_, at)| {
            let to = flat(*at - here);
            let far = f64::from(to.length());
            far <= reach
                && (far <= 0.5 || f64::from(facing.dot(norm(to))) >= edge)
                && z.line_clear(here + up(1.5), *at + up(1.2))
        })
        .map(|(id, _)| id)
        .collect()
}

pub(super) fn bloater(s: &Special, victim: &StringName) {
    let z = s.z;
    let reach = z.tune("vomit_range", 5.0);
    if z.state() == "vomit" {
        s.pose(anim::VOMIT);
        if s.due(&s.m.vomit_at) {
            let seconds = z.tune("bile_seconds", 15.0);
            for id in in_cone(s, reach + 0.5) {
                super::mutants::actions::bile(s, &id, seconds);
            }
        }
        if z.in_state_for() > 1.4 {
            s.cool_down(z.tune("vomit_cooldown", 20.0));
            z.go("approach");
        }
        return;
    }
    let cooled = s.cooled();
    if cooled && s.reacted() {
        let caught = in_cone(s, reach);
        if caught.len() >= 2 || (caught.len() == 1 && s.gap(&caught[0]) < 3.0) {
            z.put(&s.m.vomit_at, z.now() + 0.4);
            z.go("vomit");
            return;
        }
    }
    let speed = z.move_speed();
    if !cooled {
        if !claw_if_close(z, speed, 2.0) {
            hide_or_wait(s, victim, 8.0, 18.0, anim::WALK);
        }
        return;
    }
    let at = z.survivor_at(victim);
    if s.gap(victim) < reach * 1.4 {
        s.walk(at, speed, 0.8, anim::WALK);
        return;
    }
    let spot = hidden_spot_near(z, victim, 2.5, 9.0, false);
    if spot == Vector3::INF {
        s.walk(at, speed, 0.8, anim::WALK);
    } else if flat_gap(z.here(), spot) > 1.2 {
        s.walk(spot, speed, 0.8, anim::WALK);
    } else {
        s.pose(anim::IDLE);
        z.go("lurk");
        if z.in_state_for() > 10.0 {
            z.go_to(at, speed, 0.8);
        }
    }
}

pub(super) fn screamer(s: &Special, victim: &StringName) {
    let z = s.z;
    let reach = z.tune("scream_range", 35.0);
    let nearest = z.tune("scream_min", 9.0);
    let gap = s.gap(victim);
    let eye = z.here() + up(1.8);
    let at = z.survivor_at(victim);
    let target = at + up(1.4);
    if z.state() == "scream" {
        s.pose(anim::SCREAM);
        z.face(target - eye);
        let seconds = z.tune("scream_seconds", 1.6);
        if !z.get::<bool>(&s.m.heard) && z.in_state_for() >= seconds * 0.5 {
            z.put(&s.m.heard, true);
            let mob = z.tune("scream_mob", 10.0) as i64;
            if let Some(mut horde) = z.horde.clone() {
                #[cfg(all(feature = "npc_director", feature = "senses"))]
                crate::zz_horde_tick::alerts::scream(&mut horde, &z.npc, victim, mob);
                #[cfg(not(all(feature = "npc_director", feature = "senses")))]
                horde.call(&s.m.scream, vslice![z.npc, victim, mob]);
            }
            s.cool_down(z.tune("scream_cooldown", 20.0));
        }
        if z.in_state_for() >= seconds {
            s.begin_retreat(5.0);
        }
        return;
    }
    let cooled = s.cooled();
    if cooled && s.reacted() && (nearest..=reach).contains(&gap) && z.line_clear(eye, target) {
        z.put(&s.m.heard, false);
        z.go("scream");
        return;
    }
    let speed = z.move_speed();
    if claw_if_close(z, speed, 2.0) {
        return;
    }
    let to = spot_or(s, victim, nearest + 4.0, reach - 6.0, cooled, at);
    s.walk(to, speed, 1.0, anim::RUN);
}

/// How far along the way out a survivor is, which the strangler counts against them.
pub(super) fn ahead_on_the_way(s: &Special, at: Vector3) -> f64 {
    let flow =
        s.z.horde
            .as_ref()
            .and_then(|horde| held::<Object>(horde, &s.m.director))
            .and_then(|director| held::<Object>(&director, &s.m.flow));
    let Some(mut flow) = flow else {
        return 0.0;
    };
    #[cfg(feature = "npc_director")]
    {
        static FLOW: crate::stock::Stock =
            crate::stock::Stock::new("gs_npc_director_flow.gd", &["has_route", "flow_of"]);
        if FLOW.extends(&flow) && FLOW.own(&flow) == 0 {
            let points = flow.get("points").to::<PackedVector3Array>();
            if points.len() < 2 {
                return 0.;
            }
            return crate::npc_director::route_flow(&points, &[at])
                .get(0)
                .unwrap_or_default()
                * 0.4;
        }
    }
    if !flow.call("has_route", &[]).booleanize() {
        return 0.0;
    }
    flow.call("flow_of", &[at.to_variant()])
        .try_to_relaxed::<f64>()
        .map_or(0.0, |along| along * 0.4)
}

pub(super) fn strangler(s: &Special, victim: &StringName) {
    let z = s.z;
    let reach = z.tune("tongue_range", 24.0);
    let gap = s.gap(victim);
    let from = z.here() + up(1.7);
    let at = z.survivor_at(victim);
    let to = at + up(1.2);
    let speed = z.move_speed();
    let state = z.state();
    if state == "tongue" {
        s.pose(anim::TONGUE);
        z.face(to - from);
        if z.now() >= z.get::<f64>(&s.m.tongue_hits_at) {
            if z.line_clear(from, to) && gap <= reach + 2.0 && s.pin(victim, "choke") {
                z.go("pulling");
            } else {
                s.cool_down(4.0);
                z.go("relocate");
            }
        }
        return;
    }
    if state == "aim" {
        s.pose(anim::IDLE);
        z.face(to - from);
        if gap > reach || !z.line_clear(from, to) {
            z.go("approach");
        } else if z.in_state_for() > 0.45 && s.reacted() && ready_to_strike(z, victim) {
            z.put(
                &s.m.tongue_hits_at,
                z.now() + gap / z.tune("tongue_speed", 30.0),
            );
            z.go("tongue");
        }
        return;
    }
    if state == "relocate" {
        let away = hidden_spot_near(z, victim, 14.0, reach - 2.0, false);
        if away == Vector3::INF || flat_gap(z.here(), away) < 1.5 || z.in_state_for() > 6.0 {
            z.go("approach");
        } else {
            s.walk(away, speed, 1.0, anim::RUN);
        }
        return;
    }
    if !s.cooled() {
        if !claw_if_close(z, speed, 2.5) {
            hide_or_wait(s, victim, 16.0, reach, anim::RUN);
        }
        return;
    }
    if (5.0..=reach).contains(&gap) && z.line_clear(from, to) {
        z.go("aim");
        return;
    }
    s.walk(
        spot_or(s, victim, 10.0, reach - 2.0, true, at),
        speed,
        1.0,
        anim::RUN,
    );
}

/// Pulls, and lets go when something has stood in the way for a while.
pub(super) fn strangler_holding(s: &Special) {
    let z = s.z;
    s.pose(anim::TONGUE);
    let at = z.survivor_at(&s.pinned());
    if at == Vector3::INF {
        return;
    }
    let here = z.here();
    z.face(at - here);
    let now = z.now();
    let lost: f64 = z.get(&s.m.line_lost_since);
    if z.line_clear(here + up(1.7), at + up(1.0)) {
        z.put(&s.m.line_lost_since, -1.0);
    } else if lost < 0.0 {
        z.put(&s.m.line_lost_since, now);
    } else if now - lost > 1.2 {
        s.unpin();
    }
}

/// Someone down whom the oil monster could swallow.
pub(super) fn edible(s: &Special, id: &StringName) -> bool {
    let z = s.z;
    z.tune("eat_enabled", 1.0) > 0.0
        && z.survivor_is(id, "down")
        && !z.survivor_is(id, "pinned")
        && health(s, id) <= z.tune("eat_health_below", 0.5)
}

fn health(s: &Special, id: &StringName) -> f64 {
    s.z.survivor(id)
        .and_then(|facts| facts.get("health")?.try_to_relaxed().ok())
        .unwrap_or(0.0)
}

pub(super) fn oil_monster(s: &Special, victim: &StringName) {
    let z = s.z;
    let here = z.here();
    let at = z.survivor_at(victim);
    let gap = s.gap(victim);
    let level = (at.y - here.y).abs();
    let cooled = s.cooled();
    let spitting = z.state() == "spit";
    if cooled
        && edible(s, victim)
        && at != Vector3::INF
        && gap <= z.tune("eat_reach", 2.2)
        && level <= 1.6
        && s.pin(victim, "eat")
    {
        z.put(&s.m.eat_victim, victim.clone());
        z.put(&s.m.eat_taken, 0.0);
        z.put(&s.m.eat_at, z.now());
        z.face(at - here);
        z.go("eat");
        return;
    }
    let from = here + up(1.6);
    let to = at + up(0.8);
    if spitting {
        s.pose(anim::SPIT);
        z.face(to - from);
        if s.due(&s.m.spit_at) {
            let speed = z.tune("spit_speed", 16.0);
            let aim = lead(z, victim, gap / speed) + up(0.8);
            s.projectile(
                "goo_spit",
                from,
                launch_to(from, aim, speed, FALL),
                z.tune("spit_damage", 8.0),
            );
            s.cool_down(z.tune("spit_cooldown", 7.0));
        }
        if z.in_state_for() > 1.0 {
            z.go("approach");
        }
        return;
    }
    if cooled
        && (z.tune("spit_min", 5.0)..=z.tune("spit_range", 26.0)).contains(&gap)
        && s.reacted()
        && z.line_clear(from, to)
    {
        z.put(&s.m.spit_at, z.now() + z.tune("spit_windup", 0.5));
        z.go("spit");
        return;
    }
    if at == Vector3::INF {
        return;
    }
    if gap <= z.tune("reach", 2.0) && level < 1.6 {
        z.halt();
        z.face(at - here);
        s.swing_pose();
        z.swing_at(victim);
    } else if !z.swinging() {
        z.chase_to(at, z.move_speed(), SPACING);
        z.anim(anim::WALK);
    }
}

pub(super) fn oil_monster_holding(s: &Special) {
    let z = s.z;
    if z.state() != "eat" {
        s.pose(anim::PIN);
        return;
    }
    s.pose(anim::EAT);
    let victim: StringName = z.get(&s.m.eat_victim);
    let at = z.survivor_at(&victim);
    if at != Vector3::INF {
        z.face(at - z.here());
    }
    if z.get::<f64>(&s.m.eat_taken) >= z.tune("eat_interrupt_damage", 150.0) {
        s.unpin();
        return;
    }
    if z.now() - z.get::<f64>(&s.m.eat_at) < meal_seconds(s) {
        return;
    }
    super::mutants::actions::eaten(s, &victim);
    z.put(&s.m.eat_victim, StringName::default());
    z.put(&s.m.eat_taken, 0.0);
    s.cool_down(z.tune("eat_cooldown", 4.0));
    z.go("approach");
}

/// How long the four parts of a meal take.
fn meal_seconds(s: &Special) -> f64 {
    let meta: VarDictionary = held::<Object>(&s.z.npc, &s.z.k.def)
        .map_or_else(VarDictionary::new, |def| read(&def, &s.m.meta));
    [
        ("eat_grab_seconds", 0.6),
        ("eat_lift_seconds", 0.8),
        ("eat_bite_seconds", 2.4),
        ("eat_swallow_seconds", 1.0),
    ]
    .iter()
    .map(|(key, stock)| {
        meta.get(*key)
            .and_then(|value| value.try_to_relaxed::<f64>().ok())
            .unwrap_or(*stock)
    })
    .sum()
}

/// The trail a moving oil monster leaves.
pub(super) fn leak(s: &Special) {
    if s.z.state() == "spit" || flat(s.body::<Vector3>(&s.m.velocity)).length() <= 0.3 {
        return;
    }
    super::mutants::actions::trail(s);
}
