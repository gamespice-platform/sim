//! `GSSimDisasters`: the natural-disasters addon's server tick, every running event over every loose body in one call
//! (`gs_sim_disasters`). People come back as rows, since a push or a hurt goes through the game's own hooks.

use crate::ribbons::v;
use godot::builtin::AnyArray;
use godot::classes::{RandomNumberGenerator, RigidBody3D};
use godot::prelude::*;
use gs_sim_disasters::{Funnel, Quake, Wind, blast};
use gs_sim_math::Vec3;
use std::collections::HashSet;

enum Field {
    Wind(Wind),
    Funnel(Funnel),
    Quake(Quake, Gd<RandomNumberGenerator>),
}

struct Names {
    immune: StringName,
    share: StringName,
}

impl Names {
    fn new() -> Self {
        Self {
            immune: "disaster_immune".into(),
            share: "disaster_wind_scale".into(),
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDisasters {
    fields: Vec<Field>,
    shoves: PackedVector3Array,
    #[init(val = Names::new())]
    names: Names,
    impulses: i64,
}

fn out(p: Vec3) -> Vector3 {
    Vector3::new(p.x, p.y, p.z)
}

/// The bodies of a list with where they are; freed ones and anything else are passed over.
fn standing(bodies: &AnyArray, in_tree: bool) -> Vec<(Gd<RigidBody3D>, Vec3)> {
    bodies
        .iter_shared()
        .filter_map(|b| b.try_to::<Gd<RigidBody3D>>().ok())
        .filter(|b| !in_tree || b.is_inside_tree())
        .map(|b| {
            let at = v(b.get_global_position());
            (b, at)
        })
        .collect()
}

fn collect(node: &Gd<Node>, seen: &mut HashSet<InstanceId>, found: &mut Vec<Gd<RigidBody3D>>) {
    for child in node.get_children().iter_shared() {
        if let Ok(body) = child.clone().try_cast::<RigidBody3D>()
            && seen.insert(body.instance_id())
        {
            found.push(body);
        }
        collect(&child, seen, found);
    }
}

impl GSSimDisasters {
    fn add(&mut self, field: Field) -> i64 {
        self.fields.push(field);
        self.fields.len() as i64 - 1
    }

    /// The manager's `impulse_body`.
    fn give(&mut self, body: &mut Gd<RigidBody3D>, impulse: Vec3, offset: Vec3) {
        if body.has_meta(&self.names.immune) {
            return;
        }
        body.set_sleeping(false);
        body.apply_impulse_ex(out(impulse))
            .position(out(offset))
            .done();
        self.impulses += 1;
    }

    /// The wind's `disaster_wind_scale` of a body.
    fn share(&self, body: &Gd<RigidBody3D>) -> f64 {
        if !body.has_meta(&self.names.share) {
            return 1.0;
        }
        body.get_meta(&self.names.share)
            .try_to_relaxed::<f64>()
            .unwrap_or(1.0)
    }

    fn impulse(
        &self,
        field: &mut Field,
        body: &Gd<RigidBody3D>,
        at: Vec3,
        dt: f64,
    ) -> Option<Vec3> {
        match field {
            Field::Wind(wind) => {
                let air = wind.at(at);
                (air != Vec3::default()).then(|| {
                    let velocity = v(body.get_linear_velocity());
                    let mass = f64::from(body.get_mass());
                    wind.impulse(air, velocity, mass, self.share(body), dt)
                })
            }
            Field::Funnel(funnel) => {
                let flow = funnel.flow(at);
                let taken = flow != Vec3::default()
                    && f64::from(body.get_linear_velocity().length()) <= funnel.speed_cap;
                taken.then(|| flow.scale(f64::from(body.get_mass())).scale(dt))
            }
            Field::Quake(quake, rng) => {
                let falloff = quake.falloff(at);
                (falloff > 0.0).then(|| {
                    quake.kick(falloff, f64::from(body.get_mass()), |lo, hi| {
                        rng.randf_range(lo, hi)
                    })
                })
            }
        }
    }
}

#[godot_api]
impl GSSimDisasters {
    /// Forgets the events of the last batch.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimDisasters.clear");
        self.fields.clear();
    }

    /// A wind or blizzard: its strength now (`full`, before the rim's fade) and the two push cvars. Answers its slot.
    #[func]
    fn add_wind(
        &mut self,
        origin: Vector3,
        radius: f64,
        full: Vector3,
        gain: f64,
        cap: f64,
    ) -> i64 {
        crate::calls::hit("GSSimDisasters.add_wind");
        self.add(Field::Wind(Wind {
            origin: v(origin),
            radius,
            full: v(full),
            gain,
            cap,
        }))
    }

    /// A tornado at `centre`. `tuning` is its intensity, envelope, body speed cap, player strength and player lift.
    #[func]
    fn add_tornado(&mut self, centre: Vector3, radius: f64, tuning: PackedFloat64Array) -> i64 {
        crate::calls::hit("GSSimDisasters.add_tornado");
        let at = |i| tuning.get(i).unwrap_or_default();
        self.add(Field::Funnel(Funnel {
            centre: v(centre),
            radius,
            intensity: at(0),
            envelope: at(1),
            speed_cap: at(2),
            strength: at(3),
            lift: at(4),
        }))
    }

    /// One jolt of an earthquake, its directions drawn from the event's own `rng`.
    #[func]
    fn add_quake(
        &mut self,
        origin: Vector3,
        radius: f64,
        intensity: f64,
        envelope: f64,
        rng: Gd<RandomNumberGenerator>,
    ) -> i64 {
        crate::calls::hit("GSSimDisasters.add_quake");
        let quake = Quake {
            origin: v(origin),
            radius,
            intensity,
            envelope,
        };
        self.add(Field::Quake(quake, rng))
    }

    /// Every added event over every body, in the order they were added. `in_tree` passes over bodies outside the tree.
    #[func]
    fn push_bodies(&mut self, bodies: AnyArray, in_tree: bool, delta: f64) {
        crate::calls::hit("GSSimDisasters.push_bodies");
        let mut bodies = standing(&bodies, in_tree);
        let mut fields = std::mem::take(&mut self.fields);
        for field in &mut fields {
            for (body, at) in &mut bodies {
                if let Some(impulse) = self.impulse(field, body, *at, delta) {
                    self.give(body, impulse, Vec3::default());
                }
            }
        }
        self.fields = fields;
    }

    /// Which of `players` the event in `slot` moves; [method shoves] has the velocity of each.
    #[func]
    fn reach_players(&mut self, slot: i64, players: AnyArray, delta: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimDisasters.reach_players");
        let mut reached = Vec::new();
        let mut shoves = Vec::new();
        let field = usize::try_from(slot)
            .ok()
            .and_then(|i| self.fields.get_mut(i));
        if let Some(field) = field {
            for (i, player) in players.iter_shared().enumerate() {
                let Ok(player) = player.try_to::<Gd<Node3D>>() else {
                    continue;
                };
                let at = v(player.get_global_position());
                let shove = match field {
                    Field::Wind(wind) => {
                        let air = wind.at(at);
                        (air != Vec3::default()).then(|| Wind::shove(air, delta))
                    }
                    Field::Funnel(funnel) => {
                        let flow = funnel.flow(at);
                        (flow != Vec3::default()).then(|| funnel.shove(flow, delta))
                    }
                    Field::Quake(quake, rng) => {
                        let falloff = quake.falloff(at);
                        (falloff > 0.0)
                            .then(|| quake.stumble(falloff, |lo, hi| rng.randf_range(lo, hi)))
                    }
                };
                if let Some(shove) = shove {
                    reached.push(i as i32);
                    shoves.push(out(shove));
                }
            }
        }
        self.shoves = PackedVector3Array::from(shoves);
        PackedInt32Array::from(reached)
    }

    /// The velocities of the last [method reach_players], one for each player it named.
    #[func]
    fn shoves(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimDisasters.shoves");
        self.shoves.clone()
    }

    /// Lightning at `strike` throws every body within `reach`.
    #[func]
    fn blast(
        &mut self,
        bodies: AnyArray,
        in_tree: bool,
        strike: Vector3,
        reach: f64,
        intensity: f64,
    ) {
        crate::calls::hit("GSSimDisasters.blast");
        let strike = v(strike);
        for (mut body, at) in standing(&bodies, in_tree) {
            let mass = f64::from(body.get_mass());
            if let Some(impulse) = blast(strike, reach, intensity, at, mass) {
                self.give(&mut body, impulse, strike - at);
            }
        }
    }

    /// The bodies a disaster may move: `grouped`, then every other one under `host`, without the frozen and the immune.
    #[func]
    fn loose_bodies(&self, host: Gd<Node>, grouped: AnyArray) -> Array<Gd<RigidBody3D>> {
        crate::calls::hit("GSSimDisasters.loose_bodies");
        let mut found: Vec<Gd<RigidBody3D>> = grouped
            .iter_shared()
            .filter_map(|b| b.try_to().ok())
            .collect();
        let mut seen = found.iter().map(|b| b.instance_id()).collect();
        collect(&host, &mut seen, &mut found);
        found
            .into_iter()
            .filter(|b| !b.has_meta(&self.names.immune) && !b.is_freeze_enabled())
            .collect()
    }

    /// Impulses given here since this was made.
    #[func]
    fn impulses(&self) -> i64 {
        crate::calls::hit("GSSimDisasters.impulses");
        self.impulses
    }
}
