//! The mutant: walks, flies on its pack, dives, and works a gun on each shoulder that zaps or throws props.

use godot::classes::RigidBody3D;
use godot::prelude::*;
use gs_sim_npcai::chance;

use super::brains::{SPACING, anim, flat, flat_gap};
use super::brains_special::hunted;
use super::mutants::{Act, GRAVITY, Special, choose, launch_to, norm, up};
use crate::names::{held, names, read, write};

const GUNS: [&str; 2] = ["gunL", "gunR"];
const GUN_LEFT: i64 = 1;
const GUN_RIGHT: i64 = 2;
const PACK: i64 = 4;

names!(Hover {
    acceleration,
    burn_rate,
    climb_speed,
    cruise_height,
    descent_speed,
    fuel,
    fuel_max,
    health_fraction,
    max_speed,
    regen_rate,
    relight_share,
    state,
    velocity,
});
thread_local! {
    static HOVER: Hover = Hover::default();
}

/// `GSNpcHover.State`.
mod hover {
    pub(super) const GROUNDED: i64 = 0;
    pub(super) const LIFT: i64 = 1;
    pub(super) const CRUISE: i64 = 2;
    pub(super) const HOVER: i64 = 3;
    pub(super) const LAND: i64 = 4;
    pub(super) const DISABLED: i64 = 5;
}

/// `GSNpcHover.step`: burns or fills the pack, moves its state on and answers the velocity it flies at.
fn step(
    pack: &mut Gd<Object>,
    delta: f64,
    here: Vector3,
    goal: Vector3,
    ground: f64,
    wants: bool,
) -> Vector3 {
    HOVER.with(|h| {
        let mut state: i64 = read(pack, &h.state);
        if state == hover::DISABLED {
            write(pack, &h.velocity, Vector3::ZERO);
            return Vector3::ZERO;
        }
        let number = |pack: &Gd<Object>, name: &StringName| read::<f64>(pack, name);
        let height = f64::from(here.y) - ground;
        let full = number(pack, &h.fuel_max);
        let cruise = number(pack, &h.cruise_height);
        let climb = number(pack, &h.climb_speed);
        let descent = number(pack, &h.descent_speed);
        let mut fuel = number(pack, &h.fuel);
        fuel = if state == hover::GROUNDED {
            (fuel + number(pack, &h.regen_rate) * delta).min(full)
        } else {
            (fuel - number(pack, &h.burn_rate) * delta).max(0.0)
        };
        let gives_up = !wants || fuel <= 0.0;
        let along = flat(goal - here);
        let far = f64::from(along.length());
        state = match state {
            hover::GROUNDED if wants && fuel >= full * number(pack, &h.relight_share) => {
                hover::LIFT
            }
            hover::LIFT | hover::CRUISE | hover::HOVER if gives_up => hover::LAND,
            hover::LIFT if height >= cruise - 0.5 => hover::CRUISE,
            hover::CRUISE | hover::HOVER if far < 1.5 => hover::HOVER,
            hover::CRUISE | hover::HOVER => hover::CRUISE,
            hover::LAND if height <= 0.3 => hover::GROUNDED,
            hover::LAND if wants && fuel > full * 0.3 && height > 2.0 => hover::LIFT,
            same => same,
        };
        let want = match state {
            hover::LIFT => up(climb as f32),
            hover::CRUISE | hover::HOVER => {
                let speed = number(pack, &h.max_speed).min(far * 2.0);
                let rise = ((cruise - height) * 2.0).max(-descent).min(climb);
                norm(along) * speed as f32 + up(rise as f32)
            }
            hover::LAND => up(-descent as f32),
            _ => Vector3::ZERO,
        };
        let by = number(pack, &h.acceleration) * delta;
        let velocity = read::<Vector3>(pack, &h.velocity).move_toward(want, by as f32);
        write(pack, &h.state, state);
        write(pack, &h.fuel, fuel);
        write(pack, &h.velocity, velocity);
        velocity
    })
}

fn pack_of(s: &Special) -> Option<Gd<Object>> {
    held(&s.z.b, &s.m.hover)
}

fn pack_state(pack: Option<&Gd<Object>>) -> i64 {
    pack.map_or(hover::DISABLED, |pack| HOVER.with(|h| read(pack, &h.state)))
}

pub(super) fn decide(s: &Special, delta: f64) {
    let z = s.z;
    let gone = watch_parts(s);
    let health: f64 = HOVER.with(|h| read(&z.npc, &h.health_fraction));
    let angry = health < z.tune("angry_health", 0.4)
        || gone != 0
        || z.now() < z.get::<f64>(&s.m.enraged_until);
    z.put(&s.m.angry, angry);
    let victim = choose(z, Act::Mutant);
    z.put(&s.m.victim, victim.clone());
    if victim.is_empty() {
        s.set_body(&s.m.hovering, false);
        if !z.melee_chase(z.move_speed()) {
            s.pose(anim::IDLE);
        }
        return;
    }
    let at = z.survivor_at(&victim);
    if at == Vector3::INF {
        return;
    }
    advance_props(s);
    let state = z.state();
    if state == "recover" {
        s.pose(anim::SLAM);
        if z.now() >= z.get::<f64>(&s.m.recover_until) {
            z.go("walk");
        }
    } else if state == "charge" {
        charge(s, at, delta);
    } else if state == "dive" {
        dive(s);
    } else {
        if state == "fly" {
            fly(s, at, delta, angry);
        } else {
            walk(s, &victim, at, angry);
        }
        work_guns(s, &victim, at, gone);
    }
}

/// Which guns and whether the pack were shot off (bits); what just went stops working.
fn watch_parts(s: &Special) -> i64 {
    let z = s.z;
    let mut limbs = z
        .body
        .as_ref()
        .and_then(|body| held::<Object>(body, &s.m.limbs));
    let mut severed = |part: &str| {
        limbs.as_mut().is_some_and(|limbs| {
            static LIMBS: crate::stock::Stock =
                crate::stock::Stock::new("gs_npc_limbs.gd", &["is_severed"]);
            let key = StringName::from(part);
            if LIMBS.extends(limbs) && LIMBS.own(limbs) == 0 {
                return limbs
                    .get("_gone")
                    .to::<godot::builtin::AnyDictionary>()
                    .contains_key(&key.to_variant());
            }
            limbs.call(&s.m.is_severed, vslice![key]).booleanize()
        })
    };
    let mut gone = 0;
    for (slot, bit) in [GUN_LEFT, GUN_RIGHT].into_iter().enumerate() {
        if severed(GUNS[slot]) {
            gone |= bit;
            if let Some(gun) = z.get::<Array<VarDictionary>>(&s.m.guns).get(slot) {
                release(s, gun);
            }
        }
    }
    if severed("pack") {
        gone |= PACK;
        if let Some(mut pack) = pack_of(s)
            && pack_state(Some(&pack)) != hover::DISABLED
        {
            HOVER.with(|h| {
                write(&mut pack, &h.state, hover::DISABLED);
                write(&mut pack, &h.velocity, Vector3::ZERO);
            });
            s.set_body(&s.m.hovering, false);
            s.set_body(&s.m.hover_velocity, Vector3::ZERO);
            let state = z.state();
            if state == "fly" || state == "charge" || state == "dive" {
                z.go("walk");
            }
        }
    }
    z.put(&s.m.known_parts, gone);
    gone
}

fn walk(s: &Special, victim: &StringName, at: Vector3, angry: bool) {
    let z = s.z;
    s.set_body(&s.m.hovering, false);
    let here = z.here();
    let now = z.now();
    let gap = flat_gap(here, at);
    let ready = now >= z.get::<f64>(&s.m.flight_ready_at)
        && pack_of(s).is_some_and(|pack| {
            pack_state(Some(&pack)) != hover::DISABLED
                && HOVER.with(|h| {
                    let full: f64 = read(&pack, &h.fuel_max);
                    read::<f64>(&pack, &h.fuel) >= full * read::<f64>(&pack, &h.relight_share)
                })
        });
    let far = gap > z.tune("fly_from", 14.0) || at.y - here.y > 3.0;
    if ready && (far || (angry && now >= z.get::<f64>(&s.m.dive_cool_until))) {
        z.put(&s.m.flight_until, now + z.tune("fly_time", 9.0));
        z.go("fly");
        return;
    }
    if gap <= z.tune("reach", 1.8) && (at.y - here.y).abs() < 1.6 {
        z.halt();
        z.face(at - here);
        s.swing_pose();
        z.swing_at(victim);
    } else if !z.swinging() {
        z.chase_to(at, z.move_speed(), SPACING);
        if s.body::<i64>(&z.k.anim) != anim::ZAP {
            z.anim(anim::WALK);
        }
    }
}

/// The height of the ground under `at`.
fn ground(s: &Special, at: Vector3) -> f64 {
    let hit = s.ray(at + up(0.5), at - up(60.0));
    f64::from(if hit == Vector3::INF {
        at.y - 60.0
    } else {
        hit.y
    })
}

/// How high to cruise so that it clears what stands between here and `goal`.
fn clearance(s: &Special, here: Vector3, goal: Vector3, base: f64) -> f64 {
    let cruise = s.z.tune("cruise_height", 7.0);
    let top = [0.33, 0.66, 1.0]
        .into_iter()
        .map(|part| ground(s, here.lerp(goal, part)))
        .fold(base, f64::max);
    (top - base + cruise).max(cruise).min(40.0)
}

fn fly(s: &Special, at: Vector3, delta: f64, angry: bool) {
    let z = s.z;
    let Some(mut pack) = pack_of(s) else {
        z.go("walk");
        return;
    };
    let here = z.here();
    let now = z.now();
    let to = flat(at - here);
    let standoff = if angry {
        0.0
    } else {
        z.tune("standoff", 11.0) as f32
    };
    let goal = if to.length() <= standoff {
        at
    } else {
        here + norm(to) * (to.length() - standoff)
    };
    let floor = ground(s, here);
    let more = if angry {
        z.tune("charge_height", 12.0) - z.tune("cruise_height", 7.0)
    } else {
        0.0
    };
    let height = clearance(s, here, goal, floor) + more;
    HOVER.with(|h| {
        write(&mut pack, &h.burn_rate, 1.0);
        write(&mut pack, &h.cruise_height, height);
    });
    let wants = now < z.get::<f64>(&s.m.flight_until) && pack_state(Some(&pack)) != hover::DISABLED;
    let velocity = step(&mut pack, delta, here, goal, floor, wants);
    let state = pack_state(Some(&pack));
    s.set_body(&s.m.hovering, (hover::LIFT..=hover::LAND).contains(&state));
    s.set_body(&s.m.hover_velocity, velocity);
    s.set_body(&s.m.wish, Vector3::ZERO);
    z.face(to);
    z.anim(anim::FLY);
    if angry
        && (state == hover::CRUISE || state == hover::HOVER)
        && now >= z.get::<f64>(&s.m.dive_cool_until)
        && f64::from(here.y) - floor > 6.0
    {
        z.go("charge");
    } else if state == hover::GROUNDED && !wants {
        s.set_body(&s.m.hovering, false);
        z.put(&s.m.flight_ready_at, now + z.tune("fly_rest", 4.0));
        z.go("walk");
    }
}

fn charge(s: &Special, at: Vector3, delta: f64) {
    let z = s.z;
    z.anim(anim::CHARGE_UP);
    s.set_body(&s.m.wish, Vector3::ZERO);
    let velocity: Vector3 = s.body(&s.m.hover_velocity);
    s.set_body(
        &s.m.hover_velocity,
        velocity.move_toward(up(1.5), (12.0 * delta) as f32),
    );
    z.face(at - z.here());
    z.put(&s.m.target_at, at);
    if z.in_state_for() >= z.tune("charge_time", 1.4) {
        z.go("dive");
    }
}

fn dive(s: &Special) {
    let z = s.z;
    z.anim(anim::DIVE);
    let here = z.here();
    let to = z.get::<Vector3>(&s.m.target_at) - here;
    s.set_body(
        &s.m.hover_velocity,
        norm(to) * z.tune("dive_speed", 26.0) as f32,
    );
    let since = z.in_state_for();
    let low = to.length() < 1.6 || f64::from(here.y) - ground(s, here) < 1.4;
    let stuck = since > 0.3 && s.body::<Vector3>(&s.m.velocity).length() < 2.0;
    if !low && !stuck && since <= 4.0 {
        return;
    }
    s.set_body(&s.m.hover_velocity, Vector3::ZERO);
    s.set_body(&s.m.hovering, false);
    if let Some(mut pack) = pack_of(s) {
        HOVER.with(|h| {
            write(&mut pack, &h.state, hover::GROUNDED);
            write(&mut pack, &h.fuel, 0.0);
        });
    }
    super::mutants::actions::slam(
        s,
        here,
        z.tune("slam_radius", 7.0),
        z.tune("slam_damage", 30.0),
    );
    z.put(&s.m.recover_until, z.now() + z.tune("slam_recover", 3.0));
    z.put(&s.m.dive_cool_until, z.now() + z.tune("dive_cooldown", 8.0));
    z.go("recover");
}

/// A place on the body, mirrored for the second gun.
fn on_body(s: &Special, slot: usize, at: Vector3) -> Vector3 {
    let side = if slot == 0 { 1.0 } else { -1.0 };
    let place = Vector3::new(at.x * side, at.y, at.z);
    s.z.body
        .as_ref()
        .map_or(Vector3::ZERO, |body| body.get_global_transform() * place)
}

fn muzzle(s: &Special, slot: usize) -> Vector3 {
    on_body(s, slot, Vector3::new(0.8, 2.1, -0.4))
}

fn hold_point(s: &Special, slot: usize) -> Vector3 {
    on_body(s, slot, Vector3::new(0.9, 2.7, -1.2))
}

fn number(of: &VarDictionary, key: &str) -> f64 {
    of.get(key)
        .and_then(|value| value.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0)
}

fn name(of: &VarDictionary, key: &str) -> StringName {
    of.get(key)
        .and_then(|value| value.try_to_relaxed::<StringName>().ok())
        .unwrap_or_default()
}

/// The prop a gun or a throw holds; none for one that is gone.
fn prop(of: &VarDictionary) -> Option<Gd<RigidBody3D>> {
    of.get("prop")?.try_to::<Gd<RigidBody3D>>().ok()
}

fn set_mode(gun: &mut VarDictionary, mode: &str) {
    gun.set("mode", &StringName::from(mode));
}

fn beam(s: &Special, kind: &str, from: Vector3, to: Vector3) {
    super::mutants::actions::beam(s, kind, from, to);
}

fn release(s: &Special, mut gun: VarDictionary) {
    let mode = name(&gun, "mode");
    if !mode.is_empty() && mode != "idle" {
        gun.set("ready_at", s.z.now() + 2.0);
    }
    set_mode(&mut gun, "idle");
    gun.set("prop", &Variant::nil());
}

fn work_guns(s: &Special, victim: &StringName, at: Vector3, gone: i64) {
    let z = s.z;
    if z.state() == "recover" || z.swinging() {
        return;
    }
    let guns: Array<VarDictionary> = z.get(&s.m.guns);
    for slot in 0..GUNS.len() {
        if gone & (1 << slot) != 0 {
            continue;
        }
        let Some(gun) = guns.get(slot) else {
            continue;
        };
        let mode = name(&gun, "mode");
        if mode == "pull" {
            pull(s, slot, gun);
        } else if mode == "hold" {
            hold(s, slot, gun, victim, at);
        } else if z.now() >= number(&gun, "ready_at") {
            choose_use(s, slot, gun, &guns, victim, at);
        }
    }
}

fn roll(s: &Special) -> f64 {
    chance::unit(read(&s.z.npc, &s.m.seed), (s.z.now() * 10.0) as i64 + 17)
}

fn choose_use(
    s: &Special,
    slot: usize,
    mut gun: VarDictionary,
    guns: &Array<VarDictionary>,
    victim: &StringName,
    at: Vector3,
) {
    let z = s.z;
    let now = z.now();
    let from = muzzle(s, slot);
    let chest = at + up(1.1);
    if !z.line_clear(from, chest) {
        gun.set("ready_at", now + 0.6);
        return;
    }
    let gap = f64::from(from.distance_to(chest));
    let roll = roll(s);
    if roll < z.tune("prop_chance", 0.5)
        && gap <= z.tune("throw_range", 30.0)
        && let Some(found) = loose_prop(s, guns)
    {
        set_mode(&mut gun, "pull");
        gun.set("prop", &found);
        gun.set("until", now + z.tune("pull_time", 3.0));
        z.anim(anim::ZAP);
        return;
    }
    if gap <= z.tune("zap_range", 24.0) {
        beam(s, "beam_zap", from, chest);
        s.melee(victim, z.tune("zap_damage", 4.0));
        gun.set(
            "ready_at",
            now + z.tune("zap_interval", 2.5) * (0.8 + 0.4 * roll),
        );
        z.anim(anim::ZAP);
    } else {
        gun.set("ready_at", now + 1.0);
    }
}

/// A prop near enough and light enough that no gun has and that is not in the air.
fn loose_prop(s: &Special, guns: &Array<VarDictionary>) -> Option<Gd<RigidBody3D>> {
    let z = s.z;
    let thrown: Array<VarDictionary> = z.get(&s.m.thrown);
    let taken: VarArray = guns
        .iter_shared()
        .chain(thrown.iter_shared())
        .filter_map(|of| prop(&of))
        .map(|body| body.to_variant())
        .collect();
    super::mutants::actions::prop(
        s,
        z.here() + up(1.0),
        z.tune("prop_range", 14.0),
        z.tune("prop_mass", 40.0),
        &taken,
    )
}

fn pull(s: &Special, slot: usize, mut gun: VarDictionary) {
    let z = s.z;
    let now = z.now();
    let Some(mut body) = prop(&gun).filter(|_| now <= number(&gun, "until")) else {
        release(s, gun);
        return;
    };
    let place = body.get_global_position();
    let to = hold_point(s, slot) - place;
    let far = to.length();
    body.set_sleeping(false);
    body.set_linear_velocity(norm(to) * (z.tune("pull_speed", 14.0) as f32).min(far * 6.0 + 2.0));
    if now - number(&gun, "beam_at") > 0.2 {
        gun.set("beam_at", now);
        beam(s, "beam_pull", muzzle(s, slot), place);
    }
    if far < 0.9 {
        set_mode(&mut gun, "hold");
        gun.set("until", now + z.tune("hold_time", 1.0));
    }
}

fn hold(s: &Special, slot: usize, mut gun: VarDictionary, victim: &StringName, at: Vector3) {
    let z = s.z;
    let now = z.now();
    let Some(mut body) = prop(&gun) else {
        release(s, gun);
        return;
    };
    let place = body.get_global_position();
    body.set_sleeping(false);
    if now < number(&gun, "until") {
        body.set_linear_velocity((hold_point(s, slot) - place) * 8.0);
        return;
    }
    let throw = launch_to(place, at + up(1.1), z.tune("throw_speed", 22.0), GRAVITY);
    body.set_linear_velocity(throw);
    let mut flight = VarDictionary::new();
    flight.set("prop", &body);
    flight.set("until", now + 3.0);
    flight.set("victim", &victim.clone());
    z.get::<Array<VarDictionary>>(&s.m.thrown).push(&flight);
    set_mode(&mut gun, "idle");
    gun.set("prop", &Variant::nil());
    gun.set("ready_at", now + z.tune("throw_interval", 4.0));
}

/// Props in the air: one that hits a survivor hurts them once.
fn advance_props(s: &Special) {
    let z = s.z;
    let mut thrown: Array<VarDictionary> = z.get(&s.m.thrown);
    if thrown.is_empty() {
        return;
    }
    let now = z.now();
    let reach = z.tune("prop_hit_radius", 1.4);
    let living = hunted(z);
    for index in (0..thrown.len()).rev() {
        let flight = thrown.at(index);
        let Some(body) = prop(&flight).filter(|_| now <= number(&flight, "until")) else {
            thrown.remove(index);
            continue;
        };
        if body.get_linear_velocity().length() <= 4.0 {
            continue;
        }
        let place = body.get_global_position();
        let struck = living
            .iter()
            .find(|(_, at)| f64::from(place.distance_to(*at + up(1.0))) < reach);
        if let Some((id, _)) = struck {
            s.melee(id, z.tune("throw_damage", 8.0));
            thrown.remove(index);
        }
    }
}
