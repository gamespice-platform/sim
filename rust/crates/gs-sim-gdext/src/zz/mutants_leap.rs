//! The specials that throw themselves at a survivor: leaper, rider and crawler.

use std::f64::consts::TAU;

use godot::prelude::*;
use gs_sim_npcai::chance;

use super::brains::{anim, flat};
use super::brains_special::{hidden_spot_near, hunted, lead, ready_to_strike};
use super::mutants::{DRIVE_ABILITY, GRAVITY, Special, launch_to, norm, up};
use crate::gs_npc_ai::npc;
use crate::names::{held, read};

/// The first free survivor within `reach` of the body in flight is taken, `lift` above their feet.
fn catch(s: &Special, reach: f32, lift: f32, how: &str, then: &str) -> bool {
    let z = s.z;
    let here = z.here();
    for (id, at) in hunted(z) {
        let free = z.survivor_is(&id, "up") && !z.survivor_is(&id, "pinned");
        if free && (at + up(lift)).distance_to(here) < reach && s.pin(&id, how) {
            land_on(s, then);
            return true;
        }
    }
    false
}

fn land_on(s: &Special, then: &str) {
    s.set_body(&s.m.flying, false);
    s.set_body(&s.m.velocity, Vector3::ZERO);
    s.z.go(then);
}

fn pounce_catch(s: &Special) -> bool {
    catch(s, 1.4, 0.0, "pounce", "pinned")
}

fn pounce_to(s: &Special, target: Vector3) {
    let z = s.z;
    s.leap(launch_to(
        z.here(),
        target,
        z.tune("pounce_speed", 16.0),
        GRAVITY,
    ));
    z.anim(anim::LEAP);
    z.put(&s.m.launched_at, z.now());
    s.cool_down(1.5);
    z.go("pounce");
}

pub(super) fn leaper(s: &Special, victim: &StringName) {
    let z = s.z;
    let near = z.tune("pounce_min", 4.0);
    let far = z.tune("pounce_max", 22.0);
    let gap = s.gap(victim);
    let here = z.here();
    let at = z.survivor_at(victim);
    let state = z.state();
    if state == "pounce" {
        z.anim(anim::LEAP);
        if s.body::<bool>(&s.m.flying) {
            pounce_catch(s);
        } else if z.now() - z.get::<f64>(&s.m.launched_at) > 0.2 {
            z.go("recover");
        }
        return;
    }
    if state == "recover" {
        s.pose(anim::CROUCH);
        if z.in_state_for() > 1.0 {
            z.go("approach");
        }
        return;
    }
    let clear = || z.line_clear(here + up(1.0), at + up(1.0));
    if state == "coil" {
        s.pose(anim::CROUCH);
        z.face(at - here);
        if gap < near * 0.6 || gap > far * 1.15 {
            z.go("approach");
        } else if z.in_state_for() > 0.6
            && s.cooled()
            && s.reacted()
            && ready_to_strike(z, victim)
            && clear()
        {
            let seconds = f64::from(here.distance_to(at)) / z.tune("pounce_speed", 16.0);
            pounce_to(s, lead(z, victim, seconds) + up(0.6));
        }
        return;
    }
    if (near..=far).contains(&gap) && z.in_state_for() > 0.3 && clear() {
        z.go("coil");
        return;
    }
    let spot = hidden_spot_near(z, victim, near + 2.0, far - 4.0, false);
    let to = if spot == Vector3::INF { at } else { spot };
    let (speed, pose) = if gap < far * 1.5 {
        (z.tune("stalk_speed", 3.2), anim::CROUCH)
    } else {
        (z.move_speed(), anim::RUN)
    };
    s.walk(to, speed, 1.0, pose);
}

pub(super) fn leaper_driven(s: &Special, pressed: i64) -> bool {
    let z = s.z;
    let state = z.state();
    if state == "pounce" {
        z.anim(anim::LEAP);
        if s.body::<bool>(&s.m.flying) {
            pounce_catch(s);
            return true;
        }
        if z.now() - z.get::<f64>(&s.m.launched_at) <= 0.2 {
            return true;
        }
        z.go("recover");
    }
    if z.state() == "recover" {
        s.pose(anim::CROUCH);
        if z.in_state_for() <= 1.0 {
            return true;
        }
        z.go("approach");
    }
    if pressed & DRIVE_ABILITY == 0 || !s.cooled() || !s.on_floor() {
        return false;
    }
    let range = z.tune("driven_pounce_range", 12.0) as f32;
    pounce_to(s, z.here() + s.driven_forward() * range + up(0.6));
    true
}

fn ride_leap(s: &Special, target: Vector3, speed: f64) {
    let z = s.z;
    s.leap(launch_to(z.here(), target, speed, GRAVITY));
    z.put(&s.m.leapt_at, z.now());
    z.go("leap");
}

pub(super) fn rider(s: &Special, victim: &StringName) {
    let z = s.z;
    let reach = z.tune("leap_range", 6.0);
    let gap = s.gap(victim);
    let here = z.here();
    let at = z.survivor_at(victim);
    if z.state() == "leap" {
        z.anim(anim::LEAP);
        if s.body::<bool>(&s.m.flying) {
            if at != Vector3::INF && at.distance_to(here) < 1.5 && s.pin(victim, "ride") {
                land_on(s, "riding");
            }
        } else if z.now() - z.get::<f64>(&s.m.leapt_at) > 0.25 {
            s.cool_down(1.2);
            z.go("approach");
        }
        return;
    }
    if s.cooled()
        && (1.2..=reach).contains(&gap)
        && s.reacted()
        && ready_to_strike(z, victim)
        && z.line_clear(here + up(0.8), at + up(1.0))
    {
        let speed = z.tune("leap_speed", 11.0);
        ride_leap(s, lead(z, victim, gap / speed) + up(1.4), speed);
        return;
    }
    let spot = hidden_spot_near(z, victim, 3.0, 9.0, false);
    let to = if spot != Vector3::INF && gap > reach {
        spot
    } else {
        at
    };
    let pose = if gap < 14.0 { anim::CROUCH } else { anim::RUN };
    s.walk(to, z.move_speed(), 0.9, pose);
}

pub(super) fn rider_driven(s: &Special, pressed: i64) -> bool {
    let z = s.z;
    if z.state() == "leap" {
        z.anim(anim::LEAP);
        if s.body::<bool>(&s.m.flying) {
            catch(s, 1.5, 1.0, "ride", "riding");
            return true;
        }
        if z.now() - z.get::<f64>(&s.m.leapt_at) <= 0.25 {
            return true;
        }
        s.cool_down(1.2);
        z.go("approach");
    }
    if pressed & DRIVE_ABILITY == 0 || !s.cooled() || !s.on_floor() {
        return false;
    }
    let range = z.tune("driven_leap_range", 6.0) as f32;
    let target = z.here() + s.driven_forward() * range + up(1.4);
    ride_leap(s, target, z.tune("leap_speed", 11.0));
    true
}

/// `ZzGame.nearest_hazard`; a game that answers it itself is asked.
fn hazard_near(s: &Special, mut game: Gd<Object>, at: Vector3, radius: f64) -> Vector3 {
    #[cfg(all(feature = "survivors", feature = "brain", feature = "interp"))]
    {
        use crate::stock::Stock;
        static GAME: Stock = Stock::new("zz_game.gd", &["nearest_hazard"]);
        if GAME.extends(&game) && GAME.own(&game) == 0 {
            return held::<Object>(&game, &s.m.hazards).map_or(Vector3::INF, |hazards| {
                let areas = crate::names::read_dict(&hazards, &s.m.areas);
                crate::zz_team::GSSimZzTeam::nearest_hazard(areas, "heal".into(), at, radius)
            });
        }
    }
    game.call(
        &s.m.nearest_hazard,
        &[at.to_variant(), radius.to_variant()],
    )
    .try_to()
    .unwrap_or(Vector3::INF)
}

/// Steers the survivor it rides: away from the others, towards commons and hazards, or where its player says.
pub(super) fn rider_holding(s: &Special) {
    let z = s.z;
    z.anim(anim::PIN);
    let speed = z.tune("ride_speed", 3.4);
    if let Some(mut drive) = held::<Object>(&z.b, &s.m.drive)
        && read::<bool>(&drive, &z.k.active)
    {
        let wish = drive
            .call("wish_velocity", &[speed.to_variant()])
            .try_to::<Vector3>()
            .unwrap_or(Vector3::ZERO);
        let wish = flat(wish);
        s.set_body(&s.m.wish, wish);
        if wish != Vector3::ZERO {
            z.face(wish);
        }
        return;
    }
    let ridden = s.pinned();
    let at = z.survivor_at(&ridden);
    if at == Vector3::INF {
        return;
    }
    let mut pull = Vector3::ZERO;
    for (id, other) in hunted(z) {
        if id != ridden {
            let away = flat(at - other);
            pull += norm(away) * (12.0 / away.length().max(0.5));
        }
    }
    if let Some(crowd) = commons_near(s, at, 18.0) {
        pull += norm(flat(crowd - at)) * 0.8;
    }
    let hazard = s
        .game()
        .map_or(Vector3::INF, |game| hazard_near(s, game, at, 15.0));
    if hazard != Vector3::INF {
        pull += norm(flat(hazard - at)) * 1.5;
    }
    let turn = chance::unit(read(&z.npc, &s.m.seed), (z.now() * 2.0) as i64) * TAU;
    pull += Vector3::new(turn.cos() as f32, 0.0, turn.sin() as f32) * 0.6;
    if pull.length() < 0.01 {
        s.set_body(&s.m.wish, Vector3::ZERO);
        return;
    }
    let steer = norm(pull);
    let ahead = flat(z.snap_to_nav(at + steer * 2.0) - at);
    let way = if ahead.length() > 0.2 {
        norm(ahead)
    } else {
        steer
    };
    s.set_body(&s.m.wish, way * speed as f32);
    z.face(way);
}

/// The middle of the common infected around `at`.
fn commons_near(s: &Special, at: Vector3, radius: f32) -> Option<Vector3> {
    let npcs: VarDictionary = read(&s.spawner()?, &s.m.npcs);
    let mut sum = Vector3::ZERO;
    let mut count = 0;
    for value in npcs.values_array().iter_shared() {
        let Ok(other) = value.try_to::<Gd<Object>>() else {
            continue;
        };
        if !npc::is_alive(&other) {
            continue;
        }
        let place = npc::position(&other);
        let common = || {
            held::<Object>(&other, &s.z.k.def).is_some_and(|def| {
                let id: StringName = read(&def, &s.m.id);
                id == "common"
            })
        };
        if place.distance_squared_to(at) <= radius * radius && common() {
            sum += place;
            count += 1;
        }
    }
    (count > 0).then(|| sum / count as f32)
}

pub(super) fn crawler(s: &Special, victim: &StringName) {
    let z = s.z;
    let reach = z.tune("grab_reach", 1.5);
    let gap = s.gap(victim);
    let at = z.survivor_at(victim);
    let state = z.state();
    if state == "recover" {
        s.pose(anim::CRAWL);
        if z.in_state_for() > 1.2 {
            z.go("approach");
        }
        return;
    }
    if state == "lunge" {
        s.walk(at, z.tune("lunge_speed", 4.5), 0.3, anim::GRAB);
        if gap <= reach && s.pin(victim, "grab") {
            z.halt();
            z.go("holding");
        } else if z.in_state_for() > 1.2 {
            s.cool_down(1.5);
            z.go("recover");
        }
        return;
    }
    if s.cooled() && s.reacted() && gap <= reach + 1.6 && z.survivor_is(victim, "up") {
        z.go("lunge");
        return;
    }
    s.walk(at, z.move_speed(), 0.6, anim::CRAWL);
}
