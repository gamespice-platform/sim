//! `GSCombatManager._apply_splash`: the bodies around where the first pellet landed, nearest first.

use godot::prelude::*;
use gs_sim_damage::{Damage, Group, splash_at};
use gs_sim_weapon::bullet::WorldTrace;

use super::{Desk, Flight, Keys, Obj, Space, entry, type_of, v3, vec, vector};
use crate::names::{held, read, write};

impl Desk {
    /// Every box is plain here: `shot` asked before a round that bursts set out.
    pub(super) fn splash(&mut self, k: &Keys, shot: &Obj, flight: &Flight, space: &mut Space) {
        let Some(centre) = read::<Array<Vector3>>(shot, &k.impacts).get(0) else {
            return;
        };
        let radius: f64 = read(shot, &k.splash_radius);
        let power: f64 = read(shot, &k.splash_damage);
        let scale: f64 = read(&self.config, &k.damage_scale);
        let kind = held::<Object>(shot, &k.splash_type).or_else(|| flight.kind.clone());
        self.pure.types = kind.iter().map(|t| type_of(k, t)).collect();

        let spared = if read(shot, &k.splash_hurts_owner) {
            None
        } else {
            entry(&self.sets, flight.attacker).map(|s| s.instance_id())
        };
        if let Some(observer) = &self.sphere_observer {
            observer.call(&[centre.to_variant(), radius.to_variant()]);
        }
        space.reset();
        for (distance, set, closest) in self.caught(k, centre, radius, spared, space) {
            let victim = self.entity_of(k, set);
            let amount = splash_at(power, radius, distance) * scale;
            if victim == 0 || amount <= 0.0 {
                continue;
            }
            let Some(mut damage) = self.new_damage(k) else {
                return;
            };
            let direction = (closest - centre).try_normalized().unwrap_or(Vector3::ZERO);
            write(&mut damage, &k.attacker, flight.attacker);
            write(&mut damage, &k.victim, victim);
            write(&mut damage, &k.base_amount, amount);
            write(&mut damage, &k.amount, amount);
            write(&mut damage, &k.kind, kind.clone());
            write(&mut damage, &k.hit_group, &StringName::from("generic"));
            write(&mut damage, &k.point, closest);
            write(&mut damage, &k.direction, direction);
            // The splash's own falloff already spent the distance.
            write(&mut damage, &k.distance, 0.0);
            write(&mut damage, &k.weapon_id, &flight.weapon);
            write(&mut damage, &k.tick, flight.tick);
            let row = Damage {
                group: Group::GENERIC,
                point: vec(closest),
                direction: vec(direction),
                distance: 0.0,
                tick: flight.tick,
                weapon: Some(0),
                ..Damage::new(
                    flight.attacker,
                    victim,
                    amount,
                    kind.is_some().then_some(0),
                )
            };
            let context: VarDictionary = read(&damage, &k.context);
            self.finish(k, shot, damage, context, row, Vec::new());
        }
    }

    /// `GSTrace.sphere_overlap` with a line of sight: distance, set and nearest point, nearest first.
    fn caught(
        &mut self,
        k: &Keys,
        centre: Vector3,
        radius: f64,
        spared: Option<InstanceId>,
        space: &mut Space,
    ) -> Vec<(f64, usize, Vector3)> {
        let mut out = Vec::new();
        for at in 0..self.bodies.sets.len() {
            let set = &self.bodies.sets[at];
            let bounds = vector(set.centre);
            if spared == Some(self.bodies.nodes[at].instance_id())
                || f64::from(bounds.distance_to(centre)) > set.radius + radius
                || !self.bodies.touches(k, at, v3(centre), radius)
            {
                continue;
            }
            let mut best = f32::INFINITY;
            let mut closest = bounds;
            for hitbox in self.bodies.sets[at].boxes.iter().filter(|b| b.enabled) {
                let point = vector(hitbox.closest_point(v3(centre)));
                let far = point.distance_squared_to(centre);
                if far < best {
                    best = far;
                    closest = point;
                }
            }
            let offset = closest - centre;
            let distance = f64::from(offset.length());
            let seen = distance <= 0.0001
                || space
                    .ray(v3(centre), v3(offset / distance as f32), distance)
                    .is_none();
            if seen {
                out.push((distance, at, closest));
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }
}
