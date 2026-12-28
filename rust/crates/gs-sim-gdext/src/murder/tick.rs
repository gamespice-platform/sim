//! `GSSimMurderTick`: what `MmGame`'s tick asks of everybody in the round, one call a question however many are in it.
//!
//! Each call walks the players, writes what is only state (which keys were held, how long until a weapon is ready) and
//! answers the few it found something for; the game's rules run on those alone.

use super::gather::{CROUCHED, GROUND, HEIGHT, MURDERER, Obj, RADIUS};
use crate::door_state::GSSimDoorState;
use crate::roster_tick::{field, put};
use crate::unlag::GSSimUnlagRing;
use godot::builtin::AnyDictionary;
use godot::classes::Geometry3D;
use godot::prelude::*;
use gs_sim_brain::num::lerpf;

/// Flat distance under which a stab needs no aim, how far above or below it reaches, and where on a body it lands.
const TOUCHING: f64 = 0.45;
const STAB_RISE: f32 = 1.4;
const CHEST: f32 = 1.1;
/// How far above or below a dropped gun somebody may stand to take it.
const PICKUP_RISE: f32 = 1.2;
/// Marks in [method GSSimMurderTick.weapons]'s answer.
const HOLSTER: i64 = 1;
const ATTACK: i64 = 2;

struct Names {
    alive: StringName,
    attack_was_held: StringName,
    controller: StringName,
    crouch_fraction: StringName,
    entity_id: StringName,
    flashlight: StringName,
    flashlight_ready: StringName,
    gun_banned: StringName,
    has_gun: StringName,
    has_modifier: StringName,
    health: StringName,
    held_until: StringName,
    holster_was_held: StringName,
    mode: StringName,
    position: StringName,
    push_all: StringName,
    radius: StringName,
    ready_at: StringName,
    ready_in: StringName,
    remove_modifier: StringName,
    stand_all: StringName,
    stand_height: StringName,
    state: StringName,
    tunables: StringName,
    use_was_held: StringName,
    velocity: StringName,
    wants_attack: StringName,
    wants_holster: StringName,
    wants_use: StringName,
    watching: StringName,
}

impl Default for Names {
    fn default() -> Self {
        let n = |s: &str| StringName::from(s);
        Self {
            alive: n("alive"),
            attack_was_held: n("attack_was_held"),
            controller: n("controller"),
            crouch_fraction: n("crouch_fraction"),
            entity_id: n("entity_id"),
            flashlight: n("flashlight"),
            flashlight_ready: n("flashlight_ready"),
            gun_banned: n("gun_banned"),
            has_gun: n("has_gun"),
            has_modifier: n("has_modifier"),
            health: n("health"),
            held_until: n("held_until"),
            holster_was_held: n("holster_was_held"),
            mode: n("mode"),
            position: n("position"),
            push_all: n("push_all"),
            radius: n("radius"),
            ready_at: n("ready_at"),
            ready_in: n("ready_in"),
            remove_modifier: n("remove_modifier"),
            stand_all: n("stand_all"),
            stand_height: n("stand_height"),
            state: n("state"),
            tunables: n("tunables"),
            use_was_held: n("use_was_held"),
            velocity: n("velocity"),
            wants_attack: n("wants_attack"),
            wants_holster: n("wants_holster"),
            wants_use: n("wants_use"),
            watching: n("watching"),
        }
    }
}

impl Names {
    fn on(&self, player: &Obj, name: &StringName) -> bool {
        field(player, name).unwrap_or(false)
    }

    /// Alive (or without a health to lose) and not only watching.
    fn plays(&self, player: &Obj) -> bool {
        let alive = field::<Obj>(player, &self.health)
            .is_none_or(|health| field(&health, &self.alive).unwrap_or(false));
        alive && !self.on(player, &self.watching)
    }

    fn controller(&self, player: &Obj) -> Option<Obj> {
        field(player, &self.controller)
    }

    fn state(&self, player: &Obj) -> Option<Obj> {
        field(&self.controller(player)?, &self.state)
    }

    fn feet(&self, player: &Obj) -> Option<Vector3> {
        field(&self.state(player)?, &self.position)
    }

    fn tunable(&self, player: &Obj, name: &StringName) -> Option<f64> {
        let tunables: Obj = field(&self.controller(player)?, &self.tunables)?;
        field(&tunables, name)
    }

    fn height(&self, player: &Obj) -> f64 {
        self.tunable(player, &self.stand_height).unwrap_or(HEIGHT)
    }
}

/// Whose side `id` is on, 0 for none.
fn side(sides: &AnyDictionary, id: &Variant) -> i64 {
    sides
        .get(id)
        .and_then(|v| v.try_to::<i64>().ok())
        .unwrap_or(0)
}

/// Everybody, by id.
fn everyone(players: &AnyDictionary) -> impl Iterator<Item = (Variant, Obj)> + '_ {
    players
        .iter_shared()
        .filter_map(|(id, player)| Some((id, player.try_to::<Obj>().ok()?)))
}

/// Questions the tick asks of the whole round.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMurderTick {
    n: Names,
    feet: Vec<Vector3>,
    velocities: Vec<Vector3>,
    radii: Vec<f64>,
    heights: Vec<f64>,
    grounded: Vec<Vector3>,
}

#[godot_api]
impl GSSimMurderTick {
    /// Lets go of everybody whose hold ran out by [param now]: the modifier [param hold] comes off.
    #[func]
    fn holds(&self, players: AnyDictionary, now: f64, hold: StringName) {
        crate::calls::hit("GSSimMurderTick.holds");
        for (_, mut player) in everyone(&players) {
            let until: f64 = field(&player, &self.n.held_until).unwrap_or(-1.0);
            if until < 0.0 || now < until {
                continue;
            }
            put(&mut player, &self.n.held_until, -1.0);
            if let Some(mut controller) = self.n.controller(&player) {
                controller.call(&self.n.remove_modifier, &[hold.to_variant()]);
            }
        }
    }

    /// Takes everybody's use key and answers who pressed it this tick and is free to: alive, playing, not held.
    #[func]
    fn uses(&self, players: AnyDictionary, hold: StringName) -> VarArray {
        crate::calls::hit("GSSimMurderTick.uses");
        let mut out = VarArray::new();
        for (id, mut player) in everyone(&players) {
            let wants = self.n.on(&player, &self.n.wants_use);
            let held = self.n.on(&player, &self.n.use_was_held);
            if wants == held {
                continue;
            }
            put(&mut player, &self.n.use_was_held, wants);
            if !wants || !self.n.plays(&player) {
                continue;
            }
            let stuck = self.n.controller(&player).is_some_and(|mut controller| {
                controller
                    .call(&self.n.has_modifier, &[hold.to_variant()])
                    .booleanize()
            });
            if !stuck {
                out.push(&id);
            }
        }
        out
    }

    /// Whether door [param index], moving between [param from] and [param to] open, would go through anybody.
    #[func]
    fn blocked(
        &self,
        players: AnyDictionary,
        doors: Gd<GSSimDoorState>,
        index: i64,
        from: f64,
        to: f64,
        flip: bool,
    ) -> bool {
        crate::calls::hit("GSSimMurderTick.blocked");
        let doors = doors.bind();
        let Some(door) = usize::try_from(index)
            .ok()
            .and_then(|i| doors.doors().get(i))
        else {
            return false;
        };
        everyone(&players)
            .filter(|(_, player)| self.n.plays(player))
            .any(|(_, player)| {
                self.n.feet(&player).is_some_and(|feet| {
                    let height = self.n.height(&player);
                    door.spec
                        .sweeps(super::gather::v3(feet), RADIUS, height, from, to, flip)
                })
            })
    }

    /// Everybody pushes the loose toys of [param toys] they walk into, and weighs [param mass] on those they stand on.
    #[func]
    fn toys(&mut self, players: AnyDictionary, mut toys: Gd<Object>, mass: f64) {
        crate::calls::hit("GSSimMurderTick.toys");
        self.feet.clear();
        self.velocities.clear();
        self.radii.clear();
        self.heights.clear();
        self.grounded.clear();
        for (_, player) in everyone(&players) {
            if !self.n.plays(&player) {
                continue;
            }
            let Some(state) = self.n.state(&player) else {
                continue;
            };
            let feet: Vector3 = field(&state, &self.n.position).unwrap_or_default();
            self.feet.push(feet);
            self.velocities
                .push(field(&state, &self.n.velocity).unwrap_or_default());
            self.radii.push(RADIUS);
            self.heights.push(self.n.height(&player));
            if field(&state, &self.n.mode) == Some(GROUND) {
                self.grounded.push(feet);
            }
        }
        let (stand, push) = (self.n.stand_all.clone(), self.n.push_all.clone());
        if !self.grounded.is_empty() {
            let feet = PackedVector3Array::from(self.grounded.as_slice());
            toys.call(&stand, &[feet.to_variant(), mass.to_variant()]);
        }
        if !self.feet.is_empty() {
            let rows = [
                PackedVector3Array::from(self.feet.as_slice()).to_variant(),
                PackedVector3Array::from(self.velocities.as_slice()).to_variant(),
                PackedFloat64Array::from(self.radii.as_slice()).to_variant(),
                PackedFloat64Array::from(self.heights.as_slice()).to_variant(),
            ];
            toys.call(&push, &rows);
        }
    }

    /// Whether anybody's flashlight still waits for its start state; everybody's does when [param anew].
    #[func]
    fn unlit(&self, players: AnyDictionary, anew: bool) -> bool {
        crate::calls::hit("GSSimMurderTick.unlit");
        let mut found = false;
        for (_, mut player) in everyone(&players) {
            if anew {
                put(&mut player, &self.n.flashlight_ready, false);
            }
            found |= anew || !self.n.on(&player, &self.n.flashlight_ready);
        }
        found
    }

    /// Gives every waiting flashlight its start state.
    #[func]
    fn light(&self, players: AnyDictionary, on: bool) {
        crate::calls::hit("GSSimMurderTick.light");
        for (_, mut player) in everyone(&players) {
            if !self.n.on(&player, &self.n.flashlight_ready) {
                put(&mut player, &self.n.flashlight_ready, true);
                put(&mut player, &self.n.flashlight, on);
            }
        }
    }

    /// Who stands below [param floor].
    #[func]
    fn fallen(&self, players: AnyDictionary, floor: f64) -> VarArray {
        crate::calls::hit("GSSimMurderTick.fallen");
        let mut out = VarArray::new();
        for (id, player) in everyone(&players) {
            let low = self
                .n
                .feet(&player)
                .is_some_and(|feet| f64::from(feet.y) < floor);
            if low && self.n.plays(&player) {
                out.push(&id);
            }
        }
        out
    }

    /// Takes everybody's holster and attack keys and how long until their weapon is ready at [param now]. Answers
    /// `[id, marks, ...]` for whoever pressed one this tick while [param live]: 1 a murderer's holster, 2 an attack.
    #[func]
    fn weapons(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        now: f64,
        live: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimMurderTick.weapons");
        let mut out = VarArray::new();
        for (id, mut player) in everyone(&players) {
            let mut edge = |wants: &StringName, was: &StringName| {
                let (wants, held) = (self.n.on(&player, wants), self.n.on(&player, was));
                if wants != held {
                    put(&mut player, was, wants);
                }
                wants && !held
            };
            let holster = edge(&self.n.wants_holster, &self.n.holster_was_held);
            let attack = edge(&self.n.wants_attack, &self.n.attack_was_held);
            let ready_at: f64 = field(&player, &self.n.ready_at).unwrap_or(0.0);
            let left = (ready_at - now).max(0.0);
            if field(&player, &self.n.ready_in) != Some(left) {
                put(&mut player, &self.n.ready_in, left);
            }
            if !live || !(holster || attack) || !self.n.plays(&player) {
                continue;
            }
            let mut marks = 0;
            if holster && side(&sides, &id) == MURDERER {
                marks |= HOLSTER;
            }
            if attack {
                marks |= ATTACK;
            }
            if marks != 0 {
                out.push(&id);
                out.push(&marks.to_variant());
            }
        }
        out
    }

    /// Whom each dropped gun goes to, `[drop, id, ...]`: the first who may take one within [param range] of it. Nobody
    /// takes two.
    #[func]
    fn pickups(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        drops: AnyDictionary,
        range: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimMurderTick.pickups");
        let mut out = VarArray::new();
        let mut takers: Vec<(Variant, Vector3)> = everyone(&players)
            .filter(|(id, player)| {
                !self.n.on(player, &self.n.has_gun)
                    && !self.n.on(player, &self.n.gun_banned)
                    && side(&sides, id) != MURDERER
                    && self.n.plays(player)
            })
            .filter_map(|(id, player)| Some((id, self.n.feet(&player)?)))
            .collect();
        for (drop, row) in drops.iter_shared() {
            let Some(at) = row
                .try_to::<AnyDictionary>()
                .ok()
                .and_then(|row| row.get("at"))
                .and_then(|at| at.try_to::<Vector3>().ok())
            else {
                continue;
            };
            let near = takers.iter().position(|(_, feet)| {
                let flat = Vector2::new(feet.x - at.x, feet.z - at.z).length();
                f64::from(flat) <= range && (feet.y - at.y).abs() <= PICKUP_RISE
            });
            if let Some(taker) = near {
                out.push(&drop);
                out.push(&takers.remove(taker).0);
            }
        }
        out
    }

    /// Everybody a stomp may land on, as gs-game's `GSStomp.find` reads them.
    #[func]
    fn hulls(&self, players: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimMurderTick.hulls");
        let mut out = VarArray::new();
        for (_, player) in everyone(&players) {
            let Some(feet) = self.n.feet(&player) else {
                continue;
            };
            if !self.n.plays(&player) {
                continue;
            }
            let mut row = VarDictionary::new();
            row.set("id", field::<i64>(&player, &self.n.entity_id).unwrap_or(0));
            row.set("feet", feet);
            row.set("height", self.n.height(&player));
            row.set(
                "radius",
                self.n.tunable(&player, &self.n.radius).unwrap_or(RADIUS),
            );
            row.set("team", -1i64);
            out.push(&row.to_variant());
        }
        out
    }

    /// The nearest person a stab from [param eye] along [param aim] reaches, null for nobody. [param cut] is the reach
    /// and the cosine of the cone; [param at] the tick to judge people at (below 0 where they stand); [param harmed] and
    /// [param clear] are the game's own answers, asked only of somebody the blade would reach.
    #[func]
    fn stabbed(
        &self,
        people: VarArray,
        by: Gd<Object>,
        eye: Vector3,
        aim: Vector3,
        cut: Vector2,
    ) -> Variant {
        crate::calls::hit("GSSimMurderTick.stabbed");
        let Some(round) = Round::read(&people) else {
            return Variant::nil();
        };
        let (reach, cone) = (f64::from(cut.x), cut.y);
        let flat = flat(aim);
        let mut best = Variant::nil();
        let mut nearest = f64::INFINITY;
        for (id, player) in everyone(&round.players) {
            if player == by || side(&round.sides, &id) == MURDERER || !self.n.plays(&player) {
                continue;
            }
            let Some(feet) = self.stood(&round, &player) else {
                continue;
            };
            let chest = feet + Vector3::new(0.0, CHEST, 0.0);
            let offset = chest - eye;
            let distance = f64::from(Vector2::new(offset.x, offset.z).length());
            if distance > reach || offset.y.abs() > STAB_RISE || distance >= nearest {
                continue;
            }
            if distance > TOUCHING && flat.dot(self::flat(offset)) < cone {
                continue;
            }
            if round.harmed(&id) && round.clear(eye, chest) {
                best = player.to_variant();
                nearest = distance;
            }
        }
        best
    }

    /// The first person a shot from [param eye] along [param aim] meets within [param limit], null for nobody.
    /// [param size] is how tall a standing person is to a shot, and how wide.
    #[func]
    fn shot(
        &self,
        people: VarArray,
        by: Gd<Object>,
        eye: Vector3,
        aim: Vector3,
        limit: f64,
        size: Vector2,
    ) -> Variant {
        crate::calls::hit("GSSimMurderTick.shot");
        let Some(round) = Round::read(&people) else {
            return Variant::nil();
        };
        let mut best = Variant::nil();
        let mut nearest = limit;
        for (id, player) in everyone(&round.players) {
            if player == by || !self.n.plays(&player) {
                continue;
            }
            let Some(feet) = self.stood(&round, &player) else {
                continue;
            };
            let crouch = self
                .n
                .state(&player)
                .and_then(|state| field(&state, &self.n.crouch_fraction))
                .unwrap_or(0.0);
            let height = lerpf(f64::from(size.x), CROUCHED, crouch);
            let Some(along) = ray_capsule(eye, aim, feet, height as f32, size.y) else {
                continue;
            };
            if along < nearest && round.harmed(&id) {
                best = player.to_variant();
                nearest = along;
            }
        }
        best
    }
}

impl GSSimMurderTick {
    /// Where somebody was at the tick being judged.
    fn stood(&self, round: &Round, player: &Obj) -> Option<Vector3> {
        let then = match &round.ring {
            Some(ring) if round.at >= 0.0 => {
                let id: i64 = field(player, &self.n.entity_id)?;
                let at = ring.bind().rings.position_at(id, round.at);
                at.map(|p| Vector3::new(p[0], p[1], p[2]))
            }
            _ => None,
        };
        then.or_else(|| self.n.feet(player))
    }
}

/// Who is in the round and what the game answers of them: `[players, sides, ring or null, tick, harmed, clear]`.
struct Round {
    players: AnyDictionary,
    sides: AnyDictionary,
    ring: Option<Gd<GSSimUnlagRing>>,
    at: f64,
    harmed: Callable,
    clear: Callable,
}

impl Round {
    fn read(row: &VarArray) -> Option<Self> {
        let read = Some(Self {
            players: row.get(0)?.try_to().ok()?,
            sides: row.get(1)?.try_to().ok()?,
            ring: row.get(2)?.try_to().ok(),
            at: row.get(3)?.try_to().ok()?,
            harmed: row.get(4)?.try_to().ok()?,
            clear: row.get(5)?.try_to().ok()?,
        });
        if read.is_none() {
            godot_error!("GSSimMurderTick: not a round: {row}");
        }
        read
    }

    fn harmed(&self, id: &Variant) -> bool {
        self.harmed.call(std::slice::from_ref(id)).booleanize()
    }

    fn clear(&self, from: Vector3, to: Vector3) -> bool {
        self.clear
            .call(&[from.to_variant(), to.to_variant()])
            .booleanize()
    }
}

fn flat(v: Vector3) -> Vector3 {
    Vector3::new(v.x, 0.0, v.z)
        .try_normalized()
        .unwrap_or(Vector3::ZERO)
}

/// How far along `dir` a ray meets somebody standing at `feet`; `None` for a miss.
fn ray_capsule(
    from: Vector3,
    dir: Vector3,
    feet: Vector3,
    height: f32,
    radius: f32,
) -> Option<f64> {
    let top = feet + Vector3::new(0.0, height, 0.0);
    let closest = Geometry3D::singleton().get_closest_points_between_segments(
        from,
        from + dir * 1000.0,
        feet,
        top,
    );
    let (on_ray, on_axis) = (closest.get(0)?, closest.get(1)?);
    if on_ray.distance_to(on_axis) > radius {
        return None;
    }
    Some((f64::from((on_ray - from).dot(dir)) - f64::from(radius) * 0.5).max(0.0))
}
