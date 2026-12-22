//! One damage on its way to a victim.

use crate::groups::Group;
use gs_sim_math::Vec3;

/// Why a damage did nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    NoType,
    /// The victim is immune to the damage's type.
    Immune,
    SelfOff,
    FriendlyOff,
    /// Less than the rules' minimum, which is named.
    BelowMinimum(f64),
    /// A game's own rule refused it.
    ByGame,
    NoHealth,
    AlreadyDead,
    Invulnerable,
    SpawnProtected,
}

impl Refused {
    /// The script's own words for it.
    #[must_use]
    pub fn reason(self, type_name: &str, victim: i64) -> String {
        match self {
            Self::NoType => "no damage type".into(),
            Self::Immune => format!("immune to {type_name}"),
            Self::SelfOff => "self damage is off".into(),
            Self::FriendlyOff => "friendly fire is off".into(),
            Self::BelowMinimum(least) => format!("below the minimum of {least:.1}"),
            Self::ByGame => "refused by the game".into(),
            Self::NoHealth => format!("no health registered for victim {victim}"),
            Self::AlreadyDead => "victim is already dead".into(),
            Self::Invulnerable => "victim is invulnerable".into(),
            Self::SpawnProtected => "spawn protection".into(),
        }
    }
}

/// `GSDamage`, with names as indices.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Damage {
    /// Entity ids; 0 is nobody.
    pub attacker: i64,
    pub victim: i64,
    pub amount: f64,
    /// Index into [`crate::Resolver::types`].
    pub kind: Option<usize>,
    pub group: Group,
    pub point: Vec3,
    pub direction: Vec3,
    pub distance: f64,
    /// Index into [`crate::Resolver::weapons`].
    pub weapon: Option<usize>,
    pub tick: i64,
    pub critical: bool,
    /// Team rules do not apply (`context.ignores_teams`).
    pub ignores_teams: bool,
    /// Bodies the round went through first.
    pub penetrated: i64,
    pub wallbang: bool,
    pub ricochet: bool,
    /// The victim of the damage this one answers, 0 for a damage of its own.
    pub reflected_from: i64,
    pub refused: Option<Refused>,
    pub armour_absorbed: f64,
    pub health_lost: f64,
    pub lethal: bool,
}

impl Damage {
    #[must_use]
    pub fn new(attacker: i64, victim: i64, amount: f64, kind: Option<usize>) -> Self {
        Self {
            attacker,
            victim,
            amount,
            kind,
            ..Self::default()
        }
    }

    /// Multiplies the amount; a factor of about one changes nothing, as in script.
    pub fn scale_by(&mut self, factor: f64) {
        if !crate::is_equal_approx(factor, 1.0) {
            self.amount *= factor;
        }
    }

    pub fn refuse(&mut self, why: Refused) {
        self.refused = Some(why);
        self.amount = 0.0;
    }

    #[must_use]
    pub fn is_self_inflicted(&self) -> bool {
        self.attacker == self.victim && self.attacker != 0
    }

    #[must_use]
    pub fn is_headshot(&self) -> bool {
        self.group == Group::HEAD
    }
}
