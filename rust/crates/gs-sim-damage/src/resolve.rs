//! From the amount a weapon authored to the amount a body takes.

use crate::damage::{Damage, Refused};
use crate::groups::{Group, GroupScales, coarse};
use gs_sim_seek::godot_string_hash;

/// `GSDamageType`.
#[derive(Clone, Debug, PartialEq)]
pub struct DamageType {
    pub name: String,
    pub falloff_start: f64,
    pub falloff_end: f64,
    pub falloff_floor: f64,
    pub armour_share: f64,
    pub armour_wear: f64,
    pub self_scale: f64,
    pub friendly_scale: f64,
    pub uses_hit_groups: bool,
    pub knockback_per_point: f64,
    pub lethal_is_final: bool,
}

impl Default for DamageType {
    fn default() -> Self {
        Self {
            name: "generic".into(),
            falloff_start: 0.0,
            falloff_end: 0.0,
            falloff_floor: 0.25,
            armour_share: 0.6,
            armour_wear: 1.0,
            self_scale: 0.5,
            friendly_scale: 1.0,
            uses_hit_groups: true,
            knockback_per_point: 0.0,
            lethal_is_final: true,
        }
    }
}

impl DamageType {
    /// What is left of a damage after `distance`.
    #[must_use]
    pub fn falloff(&self, distance: f64) -> f64 {
        if self.falloff_end <= 0.0
            || self.falloff_end <= self.falloff_start
            || distance <= self.falloff_start
        {
            return 1.0;
        }
        if distance >= self.falloff_end {
            return self.falloff_floor;
        }
        let along = (distance - self.falloff_start) / (self.falloff_end - self.falloff_start);
        1.0 + (self.falloff_floor - 1.0) * along
    }
}

/// `GSDamageRules`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Rules {
    pub friendly_fire: bool,
    pub friendly_scale: f64,
    /// Share of a team mate's loss the attacker takes too.
    pub friendly_reflect: f64,
    pub pass_through_team_mate_at_muzzle: bool,
    pub pass_through_team_mates: bool,
    pub self_damage: bool,
    pub hit_groups: bool,
    /// Fine zones have scales of their own; off, a zone counts as its coarse group.
    pub hitzones: bool,
    pub critical_headshots: bool,
    pub critical_chance: f64,
    pub critical_scale: f64,
    pub falloff: bool,
    /// 0 = no limit.
    pub minimum: f64,
    pub maximum: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            friendly_fire: false,
            friendly_scale: 1.0,
            friendly_reflect: 0.0,
            pass_through_team_mate_at_muzzle: true,
            pass_through_team_mates: false,
            self_damage: true,
            hit_groups: true,
            hitzones: false,
            critical_headshots: true,
            critical_chance: 0.0,
            critical_scale: 1.0,
            falloff: true,
            minimum: 0.0,
            maximum: 0.0,
        }
    }
}

/// What one victim takes no damage from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Immunity {
    pub all: bool,
    pub types: Vec<usize>,
}

/// Who is on which team; 0 is no team.
pub trait Sides {
    fn team_of(&self, entity: i64) -> i64;
    fn immunity(&self, _entity: i64) -> Option<&Immunity> {
        None
    }
}

/// `GSDamageResolver` with its rules, types and names.
#[derive(Clone, Debug, Default)]
pub struct Resolver {
    pub rules: Rules,
    pub groups: GroupScales,
    pub types: Vec<DamageType>,
    /// Weapon ids by index, as the critical roll hashes them.
    pub weapons: Vec<String>,
}

impl Resolver {
    /// `GSDamageResolver.are_team_mates`.
    #[must_use]
    pub fn are_team_mates(sides: &impl Sides, a: i64, b: i64) -> bool {
        if a == 0 || b == 0 || a == b {
            return false;
        }
        let (one, other) = (sides.team_of(a), sides.team_of(b));
        one != 0 && one == other
    }

    /// `GSDamageResolver.resolve` for a game without a rule of its own.
    pub fn resolve(&self, sides: &impl Sides, damage: &mut Damage) {
        self.before_adjust(sides, damage);
        self.after_adjust(damage);
    }

    /// Everything up to where the script offers the damage to the game (`adjust`).
    pub fn before_adjust(&self, sides: &impl Sides, damage: &mut Damage) {
        if damage.refused.is_some() {
            return;
        }
        let Some((at, kind)) = damage.kind.and_then(|k| Some((k, self.types.get(k)?))) else {
            damage.refuse(Refused::NoType);
            return;
        };
        if sides
            .immunity(damage.victim)
            .is_some_and(|i| i.all || i.types.contains(&at))
        {
            damage.refuse(Refused::Immune);
            return;
        }
        let rules = &self.rules;
        if damage.is_self_inflicted() {
            if !rules.self_damage || kind.self_scale <= 0.0 {
                damage.refuse(Refused::SelfOff);
                return;
            }
            damage.scale_by(kind.self_scale);
        } else if !damage.ignores_teams
            && Self::are_team_mates(sides, damage.attacker, damage.victim)
        {
            if !rules.friendly_fire {
                damage.refuse(Refused::FriendlyOff);
                return;
            }
            damage.scale_by(rules.friendly_scale * kind.friendly_scale);
        }
        if rules.falloff && damage.distance > 0.0 {
            damage.scale_by(kind.falloff(damage.distance));
        }
        if rules.hit_groups && kind.uses_hit_groups {
            let group = if rules.hitzones {
                damage.group
            } else {
                coarse(damage.group)
            };
            damage.scale_by(self.groups.of(group));
        }
        damage.critical = self.is_critical(damage);
        if damage.critical {
            damage.scale_by(rules.critical_scale);
        }
    }

    /// The limits, after the game had its say.
    pub fn after_adjust(&self, damage: &mut Damage) {
        if damage.refused.is_some() {
            return;
        }
        let rules = &self.rules;
        if rules.maximum > 0.0 && damage.amount > rules.maximum {
            damage.scale_by(rules.maximum / damage.amount);
        }
        if rules.minimum > 0.0 && damage.amount < rules.minimum {
            damage.refuse(Refused::BelowMinimum(rules.minimum));
        }
    }

    fn is_critical(&self, damage: &Damage) -> bool {
        if damage.is_self_inflicted() || damage.attacker == 0 {
            return false;
        }
        (self.rules.critical_headshots && damage.group == Group::HEAD)
            || (self.rules.critical_chance > 0.0 && self.roll(damage) < self.rules.critical_chance)
    }

    /// The same roll on every peer: a hash of who, whom, when and with what.
    fn roll(&self, damage: &Damage) -> f64 {
        let weapon = damage
            .weapon
            .and_then(|w| self.weapons.get(w))
            .map_or("", String::as_str);
        let told = format!(
            "{}|{}|{}|{weapon}",
            damage.attacker, damage.victim, damage.tick
        );
        f64::from(godot_string_hash(&told) & 0x00FF_FFFF) / f64::from(0x0100_0000)
    }

    /// What an attacker takes for hurting a team mate, once `damage` has been applied. It is not resolved again,
    /// and a reflected hit is not reflected again.
    #[must_use]
    pub fn reflection(&self, sides: &impl Sides, damage: &Damage) -> Option<Damage> {
        if self.rules.friendly_reflect <= 0.0
            || damage.refused.is_some()
            || damage.health_lost <= 0.0
            || damage.reflected_from != 0
            || !Self::are_team_mates(sides, damage.attacker, damage.victim)
        {
            return None;
        }
        Some(Damage {
            weapon: damage.weapon,
            tick: damage.tick,
            reflected_from: damage.victim,
            ..Damage::new(
                damage.victim,
                damage.attacker,
                damage.health_lost * self.rules.friendly_reflect,
                damage.kind,
            )
        })
    }
}
