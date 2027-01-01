//! The specials that come straight on: ram, riot and brute.

use godot::prelude::*;
use gs_sim_npcai::chance;

use super::brains::{anim, flat, flat_gap};
use super::brains_special::{hidden_spot_near, hunted, lead, ready_to_strike};
use super::mutants::{DRIVE_ABILITY, Special, launch_to, norm, up};
use crate::names::{held, read};

const FLAG_ENRAGED: i64 = 2;
/// The stock swing's moments, and how much slower the brute's are.
const SWING_WINDUP: f64 = 0.32;
const SWING_RECOVER: f64 = 0.55;
const SLOWER: f64 = 1.6;
const ROCK_FALL: f64 = 18.0;

pub(super) fn ram(s: &Special, victim: &StringName, delta: f64) {
    let z = s.z;
    let here = z.here();
    let state = z.state();
    if state == "windup" {
        s.pose(anim::RAGE);
        z.face(z.get(&s.m.direction));
        if z.in_state_for() >= 0.55 {
            z.put(&s.m.charge_from, here);
            z.put(&s.m.last_at, here);
            z.get::<Array<StringName>>(&s.m.knocked).clear();
            z.go("charge");
        }
        return;
    }
    if state == "charge" {
        charge(s, delta);
        return;
    }
    if state == "stunned" {
        s.pose(anim::STAGGER);
        if z.in_state_for() > 1.2 {
            z.go("approach");
        }
        return;
    }
    let gap = s.gap(victim);
    let at = z.survivor_at(victim);
    if s.cooled()
        && (z.tune("charge_min", 6.0)..=z.tune("charge_range", 26.0)).contains(&gap)
        && s.reacted()
        && z.line_clear(here + up(1.0), at + up(1.0))
        && walkable(s, here, at)
        && ready_to_strike(z, victim)
    {
        let ahead = lead(z, victim, gap / z.tune("charge_speed", 14.0) * 0.6);
        z.put(&s.m.direction, norm(flat(ahead - here)));
        z.go("windup");
        return;
    }
    let speed = z.move_speed();
    if gap < 2.5 {
        z.melee_chase(speed);
        return;
    }
    let spot = hidden_spot_near(z, victim, 8.0, 18.0, false);
    let to = if spot == Vector3::INF { at } else { spot };
    s.walk(to, speed, 1.0, anim::RUN);
}

/// Nothing to fall down or climb between two places.
fn walkable(s: &Special, a: Vector3, b: Vector3) -> bool {
    let nav = s
        .spawner()
        .and_then(|spawner| held::<Object>(&spawner, &s.z.k.nav));
    nav.is_none_or(|mut nav| {
        #[cfg(feature = "navbuild")]
        if let Some(straight) = crate::navline::GSSimNavLine::straight(&nav, a, b) {
            return straight;
        }
        nav.call("can_walk_straight", &[a.to_variant(), b.to_variant()])
            .booleanize()
    })
}

/// One step of the ram's charge: it carries the first survivor it meets and knocks the others aside.
pub(super) fn charge(s: &Special, delta: f64) {
    let z = s.z;
    let speed = z.tune("charge_speed", 14.0);
    let impact = z.tune("impact_damage", 10.0);
    let way: Vector3 = z.get(&s.m.direction);
    let here = z.here();
    s.set_body(&s.m.wish, way * speed as f32);
    let mut carrying = !s.pinned().is_empty();
    z.anim(if carrying { anim::CARRY } else { anim::CHARGE });
    let mut knocked: Array<StringName> = z.get(&s.m.knocked);
    let front = here + way * 0.6;
    for (id, at) in hunted(z) {
        if knocked.contains(&id) || flat_gap(front, at) > 1.5 || (at.y - here.y).abs() > 1.5 {
            continue;
        }
        knocked.push(&id);
        let free = z.survivor_is(&id, "up") && !z.survivor_is(&id, "pinned");
        if !carrying && free && s.pin(&id, "carry") {
            carrying = true;
            s.melee(&id, impact);
        } else {
            s.knock(&id, here - way, impact);
        }
    }
    let moved = f64::from(here.distance_to(z.get(&s.m.last_at)));
    z.put(&s.m.last_at, here);
    let blocked = z.in_state_for() > 0.25 && moved < speed * delta * 0.35;
    if !blocked && z.in_state_for() < z.tune("charge_seconds", 2.6) {
        return;
    }
    z.halt();
    s.cool_down(z.tune("charge_cooldown", 12.0));
    let carried = s.pinned();
    if carried.is_empty() {
        z.go(if blocked { "stunned" } else { "approach" });
        return;
    }
    if blocked {
        s.knock(&carried, here + way, impact);
    }
    z.go("pummel");
}

pub(super) fn ram_driven(s: &Special, delta: f64, pressed: i64) -> bool {
    let z = s.z;
    let state = z.state();
    if state == "windup" || state == "charge" || state == "stunned" {
        ram(s, &z.get(&s.m.victim), delta);
        return true;
    }
    if pressed & DRIVE_ABILITY == 0 || !s.cooled() {
        return false;
    }
    z.put(&s.m.direction, s.driven_forward());
    z.go("windup");
    true
}

pub(super) fn riot(s: &Special, victim: &StringName) {
    let z = s.z;
    z.put(&z.k.forced, victim.clone());
    let chasing = z.melee_chase(z.move_speed());
    z.put(&z.k.forced, StringName::default());
    if !chasing {
        s.pose(anim::BLOCK);
    } else if [anim::RUN, anim::WALK].contains(&s.body::<i64>(&z.k.anim)) {
        z.anim(anim::BLOCK);
    }
    let shooter: StringName = z.get(&s.m.shooter);
    if shooter.is_empty() || z.now() - z.get::<f64>(&s.m.shot_at) >= 2.0 || z.swinging() {
        return;
    }
    let at = z.survivor_at(&shooter);
    if at != Vector3::INF {
        z.face(at - z.here());
    }
}

/// The survivor who hurt it most lately, else the nearest.
pub(super) fn choose(s: &Special) -> StringName {
    let z = s.z;
    let delta: f64 =
        held::<Object>(&z.b, &z.k.context).map_or(0.0, |context| read(&context, &z.k.delta));
    let fades = (-delta / 4.0).exp();
    let mut grudge: VarDictionary = z.get(&s.m.grudge);
    let mut best = StringName::default();
    let mut most = 30.0;
    let held: Vec<(Variant, Variant)> = grudge.iter_shared().collect();
    for (key, value) in held {
        let id = key.try_to_relaxed::<StringName>().unwrap_or_default();
        if !z.survivor_is(&id, "alive") {
            grudge.remove(&key);
            continue;
        }
        let left = value.try_to_relaxed::<f64>().unwrap_or(0.0) * fades;
        grudge.set(&key, left);
        if left > most {
            most = left;
            best = id;
        }
    }
    if !best.is_empty() {
        return best;
    }
    let here = z.here();
    hunted(z)
        .into_iter()
        .min_by(|a, b| flat_gap(here, a.1).total_cmp(&flat_gap(here, b.1)))
        .map(|(id, _)| id)
        .unwrap_or_default()
}

fn rock(s: &Special, from: Vector3, to: Vector3) {
    let z = s.z;
    let throw = launch_to(from, to, z.tune("rock_speed", 24.0), ROCK_FALL);
    s.projectile("rock", from, throw, z.tune("rock_damage", 24.0));
    s.cool_down(z.tune("rock_cooldown", 9.0));
}

pub(super) fn brute(s: &Special, victim: &StringName) {
    let z = s.z;
    let here = z.here();
    let now = z.now();
    let at = z.survivor_at(victim);
    let gap = s.gap(victim);
    let level = (at.y - here.y).abs();
    let frustrated =
        now - z.get::<f64>(&s.m.last_hit_survivor) > z.tune("frustration_seconds", 25.0);
    s.flag(FLAG_ENRAGED, frustrated);
    if z.state() == "throw" {
        s.pose(anim::THROW);
        let target: StringName = z.get(&s.m.throw_target);
        let target_at = z.survivor_at(&target);
        if target_at != Vector3::INF {
            z.face(target_at - here);
        }
        if s.due(&s.m.throw_at) && target_at != Vector3::INF {
            let seconds = s.gap(&target) / z.tune("rock_speed", 24.0);
            rock(s, here + up(3.0), lead(z, &target, seconds) + up(1.0));
        }
        if z.in_state_for() > 2.0 {
            z.go("approach");
        }
        return;
    }
    if gap <= z.tune("reach", 2.4) + 0.3 && level < 2.0 {
        z.halt();
        z.face(at - here);
        s.swing_pose();
        if !z.swinging() && z.swing_at(victim) {
            z.put(&s.m.last_hit_survivor, now);
        }
        return;
    }
    let in_range = (z.tune("rock_min", 9.0)..=z.tune("rock_range", 40.0)).contains(&gap);
    let unreachable = level > 1.8;
    if s.cooled()
        && s.reacted()
        && (in_range || unreachable)
        && z.line_clear(here + up(2.8), at + up(1.2))
        && (gap > 18.0 || unreachable || chance::unit(read(&z.npc, &s.m.seed), now as i64) < 0.02)
    {
        z.put(&s.m.throw_target, victim.clone());
        z.put(&s.m.throw_at, now + 1.5);
        z.go("throw");
        return;
    }
    let speed = z.move_speed() * if frustrated { 1.18 } else { 1.0 };
    s.walk(at, speed, 1.6, anim::RUN);
}

pub(super) fn brute_driven(s: &Special, pressed: i64) -> bool {
    let z = s.z;
    if z.state() == "throw" {
        s.pose(anim::THROW);
        s.turn_to_player();
        if s.due(&s.m.throw_at) {
            let from = z.here() + up(3.0);
            rock(s, from, s.driven_target(from, z.tune("rock_range", 40.0)));
        }
        if z.in_state_for() <= 2.0 {
            return true;
        }
        z.go("approach");
    }
    if pressed & DRIVE_ABILITY == 0 || !s.cooled() {
        return false;
    }
    z.put(&s.m.throw_at, z.now() + 1.5);
    z.go("throw");
    true
}

/// The brute's swing: slower than a common's, and it sends everyone in front of it flying.
pub(super) fn advance_swing(s: &Special) {
    let z = s.z;
    if !z.swinging() {
        return;
    }
    let now = z.now();
    let since = now - z.get::<f64>(&s.m.swing_at);
    if !z.get::<bool>(&s.m.swing_landed) && since >= SWING_WINDUP * SLOWER {
        z.put(&s.m.swing_landed, true);
        let here = z.here();
        let facing = s.facing();
        let reach = z.tune("reach", 2.4) + 0.6;
        let damage = z.tune("damage", 24.0);
        for (id, at) in hunted(z) {
            let to = flat(at - here);
            let far = f64::from(to.length());
            if far > reach || (far > 0.4 && facing.dot(norm(to)) < 0.2) {
                continue;
            }
            s.knock(&id, here, damage);
            z.put(&s.m.last_hit_survivor, now);
        }
    }
    let whole = (SWING_WINDUP + SWING_RECOVER) * SLOWER;
    if since >= whole {
        z.put(&s.m.swing_at, f64::INFINITY);
        let rest = (z.tune("attack_interval", 1.45) - whole).max(0.0);
        z.put(&s.m.next_swing, now + rest);
    }
}
