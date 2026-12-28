//! What a round goes through and bounces off: `GSPenetration`, scaled by the manager, with its material tables.

use godot::prelude::*;
use gs_sim_weapon::bullet::{Pen, V3, dot, grazing_deg};

use super::{Keys, Obj, PENS, dictionary};
use crate::names::{held, read};

pub(super) struct Pierce {
    pub(super) pen: Pen,
    materials: VarDictionary,
    default_resistance: f64,
    zones: VarDictionary,
    sheets: VarDictionary,
    /// The materials a round can bounce off.
    off: PackedStringArray,
}

/// A table's number for a name, whichever kind of text its keys are.
fn look(of: &VarDictionary, name: &StringName, missing: f64) -> f64 {
    of.get(name)
        .or_else(|| of.get(&GString::from(name)))
        .and_then(|v| {
            v.try_to::<f64>()
                .ok()
                .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
        })
        .unwrap_or(missing)
}

/// `GSHitzone.coarse`.
fn coarse(name: &StringName) -> StringName {
    match name.to_string().as_str() {
        "neck" | "stomach" => "chest".into(),
        "hand" => "arm".into(),
        "foot" | "knee" => "leg".into(),
        _ => name.clone(),
    }
}

impl Pierce {
    /// Whether the round's class has rules of its own.
    pub(super) fn scripted(k: &Keys, manager: &Obj, shot: &Obj) -> bool {
        read::<bool>(manager, &k.penetration_enabled)
            && held::<Object>(shot, &k.penetration).is_some_and(|p| PENS.own(&p) != 0)
    }

    /// `None` when the round goes through nothing and bounces off nothing.
    pub(super) fn of(k: &Keys, manager: &Obj, shot: &Obj) -> Option<Self> {
        if !read::<bool>(manager, &k.penetration_enabled) {
            return None;
        }
        let of = held::<Object>(shot, &k.penetration)?;
        let max_passes: i64 = read(&of, &k.max_passes);
        let power = read::<f64>(&of, &k.power).max(0.0);
        let power = power * read::<f64>(manager, &k.penetration_scale);
        if power <= 0.0 || max_passes <= 0 {
            return None;
        }
        Some(Self {
            pen: Pen {
                power,
                max_depth: read(&of, &k.max_depth),
                body_cost: read(&of, &k.body_cost),
                speed: read(&of, &k.speed),
                reference_speed: read(&of, &k.reference_speed),
                min_damage: read(&of, &k.min_damage),
                max_passes,
                ricochet_angle: read(&of, &k.ricochet_angle),
                ricochet_keep: read(&of, &k.ricochet_keep),
                max_ricochets: read(&of, &k.max_ricochets),
                ricochet_enabled: read(manager, &k.ricochet_enabled),
                players: read(manager, &k.penetration_players),
                zones: Vec::new(),
            },
            materials: dictionary(&of, &k.materials),
            default_resistance: read(&of, &k.default_resistance),
            zones: dictionary(&of, &k.body_zones),
            sheets: dictionary(manager, &k.sheet_thickness),
            off: read(&of, &k.ricochet_materials),
        })
    }

    /// Whether the round can bounce at all.
    pub(super) fn turns(&self) -> bool {
        self.pen.ricochet_enabled
            && self.pen.ricochet_angle > 0.0
            && self.pen.max_ricochets > 0
            && !self.off.is_empty()
    }

    pub(super) fn wall_cost(&self, thickness: f64, material: &StringName, left: f64) -> f64 {
        let resistance = look(&self.materials, material, self.default_resistance).max(0.0);
        thickness * resistance * self.pen.speed_factor(left)
    }

    pub(super) fn body_cost(&self, group: &StringName, hitzones: bool, left: f64) -> f64 {
        let zone = if hitzones {
            look(&self.zones, group, 1.0)
        } else {
            look(&self.zones, &coarse(group), 1.0)
        };
        self.pen.body_cost * zone * self.pen.speed_factor(left)
    }

    /// How thick a one-sided face of the material counts, 0 when it stops the round.
    pub(super) fn sheet(&self, material: &StringName) -> f64 {
        look(&self.sheets, material, 0.0)
    }

    /// The grazing angle when the round bounces off here.
    pub(super) fn bounces_off(
        &self,
        material: &StringName,
        normal: V3,
        dir: V3,
        bounces: i64,
    ) -> Option<f64> {
        if !self.turns() || bounces >= self.pen.max_ricochets || dot(normal, normal) < 0.25 {
            return None;
        }
        let angle = grazing_deg(dir, normal);
        (angle <= self.pen.ricochet_angle && self.off.contains(&GString::from(material)))
            .then_some(angle)
    }
}
