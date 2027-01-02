//! Thrown grenades in flight, the fire and smoke they leave and who they blinded (GameSpice Weapon's `GSGrenade`,
//! `GSUtilityZones` and `GSBlindLedger`): one call per object and tick. The host's trace, victims and damage rules stay
//! callables.

use crate::names::{names, read, write};
use godot::builtin::AnyDictionary;
use godot::prelude::*;

names!(Keys {
    // a grenade
    position,
    velocity,
    fuse,
    spawn,
    stuck,
    gravity,
    explode_on_impact,
    sticks,
    bounces,
    rules,
    // its rules
    bounce,
    friction,
    rest_speed,
    max_bounces,
    damping,
    // a hit
    normal,
    // the zones and a victim
    victims,
    damage,
    _fires,
    _smokes,
    left,
    pulse,
    radius,
    dps,
    owner,
    id,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn float(d: &VarDictionary, key: &StringName) -> f64 {
    let v = d.get(key).unwrap_or_default();
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|n| n as f64))
        .unwrap_or(0.0)
}

fn int(d: &VarDictionary, key: &StringName) -> i64 {
    float(d, key) as i64
}

fn vector(d: &VarDictionary, key: &StringName) -> Vector3 {
    d.get(key).and_then(|v| v.try_to().ok()).unwrap_or_default()
}

/// Takes [param delta] off the seconds left; false once they are over.
fn lasts(zone: &mut VarDictionary, delta: f64, k: &Keys) -> bool {
    let left = float(zone, &k.left) - delta;
    zone.set(&k.left, left);
    left > 0.0
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimGrenade {}

#[godot_api]
impl GSSimGrenade {
    /// `GSGrenade.step`: a tick of gravity, drag, bounce, stick and fuse. True once it went off. [param trace] is
    /// `(from, to) -> {}` for clear air or `{position, normal}` for a hit.
    #[func]
    fn step(&self, mut grenade: Gd<Object>, trace: Callable, tick_rate: i64) -> bool {
        crate::calls::hit("GSSimGrenade.step");
        KEYS.with(|k| {
            let g = &mut grenade;
            let mut fuse: i64 = read(g, &k.fuse);
            if fuse <= 0 {
                let spawn = g
                    .get(&k.spawn)
                    .try_to::<Option<Gd<Object>>>()
                    .ok()
                    .flatten();
                if spawn.is_some_and(|s| {
                    crate::fps_state::read::<Vector3>(&s, "velocity") == Vector3::ZERO
                }) {
                    return true;
                }
            }
            fuse -= 1;
            write(g, &k.fuse, fuse);
            if read(g, &k.stuck) {
                return fuse <= 0;
            }
            let Some(rules) = g
                .get(&k.rules)
                .try_to::<Option<Gd<Object>>>()
                .ok()
                .flatten()
            else {
                return fuse <= 0;
            };
            let rule = |key: &StringName| read::<f64>(&rules, key);
            let dt = 1.0 / tick_rate.max(1) as f64;
            let from: Vector3 = read(g, &k.position);
            let mut v: Vector3 = read(g, &k.velocity);
            v.y = (v.y as f64 - read::<f64>(g, &k.gravity) * dt) as f32;
            v *= (-rule(&k.damping) * dt).exp() as f32;
            let to = from + v * dt as f32;
            let hit = crate::any_dict::element(&trace.call(&[from.to_variant(), to.to_variant()]));
            if hit.is_empty() {
                write(g, &k.position, to);
                write(g, &k.velocity, v);
                return fuse <= 0;
            }
            let mut at = vector(&hit, &k.position);
            let bounces = read::<i64>(g, &k.bounces) + 1;
            write(g, &k.bounces, bounces);
            let bursts: bool = read(g, &k.explode_on_impact);
            if !bursts {
                if read(g, &k.sticks) {
                    write(g, &k.stuck, true);
                    v = Vector3::ZERO;
                } else {
                    let normal = vector(&hit, &k.normal);
                    let into = normal * v.dot(normal);
                    v = (v - into) * rule(&k.friction) as f32 - into * rule(&k.bounce) as f32;
                    at += normal * 0.02;
                    let most = rule(&k.max_bounces);
                    if (v.length() as f64) < rule(&k.rest_speed)
                        || (most >= 1.0 && bounces >= most as i64)
                    {
                        v = Vector3::ZERO;
                    }
                }
            }
            write(g, &k.position, at);
            write(g, &k.velocity, v);
            bursts || fuse <= 0
        })
    }

    /// `GSUtilityZones.tick` without its ledger: smokes and fires age and end, and a fire hurts who stands in it every
    /// [param pulse] seconds, up to [param height] above or below it. The damage is called once every zone is written,
    /// so the host may clear them from it.
    #[func]
    pub(crate) fn zones(
        &self,
        zones: Gd<Object>,
        delta: f64,
        pulse: f64,
        height: f64,
        kind: StringName,
    ) {
        crate::calls::hit("GSSimGrenade.zones");
        KEYS.with(|k| {
            if let Ok(mut smokes) = zones.get(&k._smokes).try_to::<Array<VarDictionary>>() {
                for i in (0..smokes.len()).rev() {
                    if !lasts(&mut smokes.at(i), delta, k) {
                        smokes.remove(i);
                    }
                }
            }
            let Ok(mut fires) = zones.get(&k._fires).try_to::<Array<VarDictionary>>() else {
                return;
            };
            let mut burning = Vec::new();
            for i in (0..fires.len()).rev() {
                let mut zone = fires.at(i);
                let mut next = float(&zone, &k.pulse) - delta;
                if next <= 0.0 {
                    next = pulse;
                    burning.push(zone.clone());
                }
                zone.set(&k.pulse, next);
                if !lasts(&mut zone, delta, k) {
                    fires.remove(i);
                }
            }
            if burning.is_empty() {
                return;
            }
            let call = |key: &StringName| {
                zones
                    .get(key)
                    .try_to::<Callable>()
                    .ok()
                    .filter(Callable::is_valid)
            };
            let (Some(victims), Some(damage)) = (call(&k.victims), call(&k.damage)) else {
                return;
            };
            for zone in &burning {
                let at = vector(zone, &k.position);
                let radius = float(zone, &k.radius);
                let amount = float(zone, &k.dps) * pulse;
                let near = super::grenade_effects::victims(&victims);
                for v in near.iter_shared() {
                    let v = crate::any_dict::element(&v);
                    let feet = vector(&v, &k.position);
                    let away = Vector2::new(feet.x - at.x, feet.z - at.z).length() as f64;
                    if away >= radius || (feet.y as f64 - at.y as f64).abs() > height {
                        continue;
                    }
                    super::grenade_effects::damage(
                        &damage,
                        int(zone, &k.owner),
                        int(&v, &k.id),
                        amount,
                        &kind.to_variant(),
                        &StringName::default(),
                    );
                }
            }
        });
    }

    /// `GSBlindLedger.tick`: drops who sees again at [param now] from both dictionaries.
    #[func]
    pub(crate) fn see_again(&self, ends: AnyDictionary, strengths: AnyDictionary, now: f64) {
        crate::calls::hit("GSSimGrenade.see_again");
        let over: Vec<Variant> = crate::any_dict::read(ends.clone())
            .iter_shared()
            .filter(|(_, end)| end.try_to_relaxed::<f64>().is_ok_and(|end| end <= now))
            .map(|(victim, _)| victim)
            .collect();
        if over.is_empty() {
            return;
        }
        for d in [ends, strengths] {
            crate::any_dict::edit(d, |d| {
                for victim in &over {
                    d.remove(victim);
                }
            });
        }
    }
}
