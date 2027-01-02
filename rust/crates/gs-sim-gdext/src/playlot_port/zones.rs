//! `GSSimPlaylotGrenades`, the native half of `playlot_grenades.gd`: who stands in a flash, a smoke or a fire, what
//! stands between them, what a pulse does to them, and what the blast leaves behind.
//!
//! The script keeps the settings (`zones`, `projectiles`, `senses`), the rows it is asked about and the signals. The
//! zones call back into this object, so nothing here holds a bind across a call out.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::{Node, Node3D};
use godot::prelude::*;

use super::blasts::{GSSimPlaylotProjectiles, hurt, is_player, open_line, reached, space};
use super::{child, number};
use crate::gs_weapon::grenade::GSSimGrenade;

type Obj = Gd<Object>;

/// Owner ids start high so they never equal a victim's index, which the blast reads as "the thrower".
const OWNER_BASE: i64 = 1_000_000;

/// `GSUtilityZones.Fx`.
const SMOKE: i64 = 0;
const FIRE: i64 = 1;
const BLIND: i64 = 2;

/// Where a player is hurt and sees from, over the feet.
const EYE: f32 = 0.9;

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimPlaylotGrenades {
    base: Base<Node>,
    /// Who the last question found; a victim's id is an index into it, good until the next one.
    bodies: Vec<Gd<Node3D>>,
    owners: Vec<StringName>,
    /// The blast going off, which counts as a region while it does.
    blast: Option<(Vector3, f64)>,
    /// What that blast left, for the wire: the effect and its seconds.
    last: Option<(i64, f64)>,
}

#[godot_api]
impl GSSimPlaylotGrenades {
    /// `GSUtilityZones.victims`: everyone in a fire or in the blast going off.
    #[func(gd_self)]
    fn zone_victims(this: Gd<Self>) -> VarArray {
        crate::calls::hit("GSSimPlaylotGrenades.zone_victims");
        let host: Obj = this.clone().upcast();
        let mut out = VarArray::new();
        let mut bodies: Vec<Gd<Node3D>> = Vec::new();
        if let Some(layer) = layer(&host) {
            let mut regions: Vec<(Vector3, f64)> = rows(&host, "_regions")
                .iter_shared()
                .filter_map(|row| {
                    Some((
                        row.get("position")?.try_to().ok()?,
                        number(&row.get("radius")?)?,
                    ))
                })
                .collect();
            regions.extend(this.bind().blast);
            for (at, radius) in regions {
                for body in reached(&layer, at, radius) {
                    if bodies.contains(&body) {
                        continue;
                    }
                    let feet = body.get_global_position();
                    let up = if is_player(&body) { EYE } else { 0.0 };
                    #[allow(clippy::cast_possible_wrap)] // a handful of bodies
                    let id = bodies.len() as i64;
                    let mut row = VarDictionary::new();
                    row.set("id", id);
                    row.set("position", feet);
                    row.set("eye", feet + Vector3::UP * up);
                    row.set("forward", -body.get_global_basis().col_c());
                    out.push(&row.to_variant());
                    bodies.push(body);
                }
            }
        }
        this.clone().bind_mut().bodies = bodies;
        out
    }

    /// `GSUtilityZones.los`. Only static geometry blocks sight, so a flash is not stopped by the crate it is about to
    /// throw.
    #[func(gd_self)]
    fn zone_sees(this: Gd<Self>, from: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimPlaylotGrenades.zone_sees");
        if from == to {
            return true;
        }
        layer(&this.upcast())
            .and_then(|layer| space(&layer))
            .is_none_or(|space| open_line(&space, from, to))
    }

    /// `GSUtilityZones.damage`, through the layer's own hurt, so an armed NPC, a player's arena health and a breakable
    /// prop all take a pulse.
    #[func(gd_self)]
    fn zone_damage(
        this: Gd<Self>,
        attacker: i64,
        victim: i64,
        amount: f64,
        _kind: Variant,
        _weapon: StringName,
    ) {
        crate::calls::hit("GSSimPlaylotGrenades.zone_damage");
        let (body, owner) = {
            let held = this.bind();
            let body = usize::try_from(victim)
                .ok()
                .and_then(|at| held.bodies.get(at).cloned());
            let owner = usize::try_from(attacker - OWNER_BASE)
                .ok()
                .and_then(|at| held.owners.get(at).cloned());
            (body, owner)
        };
        let (Some(body), Some(owner)) = (body.filter(|body| body.is_instance_valid()), owner)
        else {
            return;
        };
        let game = layer(&this.upcast()).and_then(|layer| child(&layer.upcast(), "game"));
        hurt(game.as_ref(), &body, amount, &owner, 0.0, None);
    }

    /// `GSUtilityZones.effect`: blinds whoever a flash caught; keeps a cloud or a fire and tells who draws it.
    #[func(gd_self)]
    fn zone_effect(this: Gd<Self>, info: VarDictionary) {
        crate::calls::hit("GSSimPlaylotGrenades.zone_effect");
        let real = |key: &str| info.get(key).and_then(|v| number(&v));
        let whole = |key: &str| info.get(key).and_then(|v| v.try_to_relaxed::<i64>().ok());
        let seconds = real("seconds").unwrap_or(0.0);
        let mut host: Obj = this.clone().upcast();
        match whole("fx") {
            Some(BLIND) => {
                let body = whole("victim")
                    .and_then(|at| usize::try_from(at).ok())
                    .and_then(|at| this.bind().bodies.get(at).cloned())
                    .filter(|body| body.is_instance_valid());
                let Some(mut body) = body else {
                    return;
                };
                if body.has_method("blind_npc") {
                    body.call("blind_npc", &[seconds.to_variant()]);
                }
                if is_player(&body) {
                    let id = StringName::from(&body.get("player_id").stringify());
                    let strength = real("strength").unwrap_or(1.0);
                    host.emit_signal("blinded", vslice![id, seconds, strength]);
                }
            }
            Some(fx @ (SMOKE | FIRE)) => {
                this.clone().bind_mut().last = Some((fx, seconds));
                let at = info
                    .get("position")
                    .and_then(|v| v.try_to::<Vector3>().ok())
                    .unwrap_or_default();
                let radius = real("radius").unwrap_or(0.0);
                if fx == SMOKE {
                    block_sight(&host, at, radius, seconds);
                } else {
                    let mut region = VarDictionary::new();
                    region.set("position", at);
                    region.set("radius", radius);
                    region.set("left", seconds);
                    rows(&host, "_regions").push(&region);
                }
                host.emit_signal("effect", vslice![info]);
            }
            _ => {}
        }
    }
}

/// Sets off the utility grenade `g` at its position. The effect a smoke or a fire leaves and its seconds, else nothing.
pub(super) fn detonate(
    grenades: &Gd<GSSimPlaylotGrenades>,
    mut g: Obj,
    def: Obj,
    owner: &StringName,
    radius: f64,
) -> Option<(i64, f64)> {
    let host: Obj = grenades.clone().upcast();
    let mut zones = child(&host, "zones")?;
    let layer: Obj = layer(&host)?.upcast();
    zones.set("rules", &layer.get("rules"));
    let at = g.get("position").try_to::<Vector3>().unwrap_or_default();
    let index = {
        let mut grenades = grenades.clone();
        let mut held = grenades.bind_mut();
        held.last = None;
        held.blast = Some((at, radius));
        held.owner_index(owner)
    };
    g.set("owner_entity", &index.to_variant());
    let _events = GSSimGrenade::detonate(zones, g, def);
    let mut grenades = grenades.clone();
    let mut held = grenades.bind_mut();
    held.blast = None;
    held.last.take()
}

impl GSSimPlaylotGrenades {
    fn owner_index(&mut self, owner: &StringName) -> i64 {
        let at = self
            .owners
            .iter()
            .position(|known| known == owner)
            .unwrap_or_else(|| {
                self.owners.push(owner.clone());
                self.owners.len() - 1
            });
        #[allow(clippy::cast_possible_wrap)] // one per thrower
        let at = at as i64;
        OWNER_BASE + at
    }
}

fn layer(host: &Obj) -> Option<Gd<GSSimPlaylotProjectiles>> {
    child(host, "projectiles")?.try_cast().ok()
}

fn rows(host: &Obj, name: &str) -> Array<VarDictionary> {
    host.get(name).try_to().unwrap_or_default()
}

/// Zombies and NPCs stop seeing through a cloud (hearing passes) until it ends. Until removed: the senses' own clock is
/// only set when an NPC decides.
fn block_sight(host: &Obj, at: Vector3, radius: f64, seconds: f64) {
    let Some(mut senses) =
        child(host, "senses").filter(|senses| senses.has_method("add_sight_blocker"))
    else {
        return;
    };
    let id = senses.call("add_sight_blocker", vslice![at + Vector3::UP, radius]);
    let mut blocker = VarDictionary::new();
    blocker.set("id", &id);
    blocker.set("left", seconds);
    rows(host, "_blockers").push(&blocker);
}
