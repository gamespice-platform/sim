//! One weapon's numbers, sent once by the game.

use gs_sim_weapon::lerpf;
use gs_sim_weapon::shot::Recoil;

/// `GSWeaponDef.Fire`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Semi,
    Auto,
    Burst,
    Charge,
    Hold,
}

impl Mode {
    pub fn of(code: i64) -> Option<Self> {
        Some(match code {
            0 => Self::Semi,
            1 => Self::Auto,
            2 => Self::Burst,
            3 => Self::Charge,
            4 => Self::Hold,
            _ => return None,
        })
    }

    pub fn code(self) -> i64 {
        self as i64
    }
}

/// Which stock behaviour a weapon runs, with the tuning only that behaviour reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Action {
    #[default]
    Hitscan,
    Melee {
        arc_degrees: f64,
        rays: i64,
    },
    Projectile {
        projectile: i32,
    },
    Thrown {
        projectile: i32,
        fuse_ticks: i64,
        cook_speed: bool,
    },
    Beam {
        ramp_ticks: i64,
        ramp_from: f64,
    },
    /// A script behaviour with no native twin: its uses are answered as [`crate::Kind::Script`].
    Script,
}

/// The `GSWeaponBallistics` fields a use copies out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ballistics {
    pub damage: f64,
    pub min_charge_damage: f64,
    pub damage_type: i32,
    pub max_range: f64,
    pub pellets: i64,
    pub fixed_pattern: bool,
    pub speed: f64,
    pub min_speed: f64,
    pub gravity_scale: f64,
    pub radius: f64,
    pub life_ticks: i64,
    pub splash_radius: f64,
    pub splash_damage: f64,
    pub splash_type: i32,
    pub splash_hurts_owner: bool,
}

impl Ballistics {
    /// `damage_at`.
    pub fn damage_at(&self, charge: f64) -> f64 {
        self.damage * lerpf(self.min_charge_damage, 1.0, charge.clamp(0.0, 1.0))
    }

    /// `speed_at`.
    pub fn speed_at(&self, charge: f64) -> f64 {
        lerpf(self.min_speed, self.speed, charge.clamp(0.0, 1.0))
    }
}

/// How a use kicks. With `pattern` the row's rules run whole; without it the kick is `pitch`, `yaw`. Those two are the
/// ballistics' own either way, and `row.pitch`, `row.yaw` are they times the rules' `vertical`, `horizontal`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecoilRow {
    pub pattern: bool,
    pub row: Recoil,
    pub pitch: f64,
    pub yaw: f64,
    pub vertical: f64,
    pub horizontal: f64,
}

/// `GSWeaponDef`, with names interned by the caller (`id`, `ammo`: 0 or more; `ammo` -1 = no ammo type).
#[derive(Clone, Debug)]
pub struct Def {
    pub id: i32,
    pub slot: i64,
    /// Ticks per second the tick counts below are written in.
    pub authored_rate: i64,
    /// `allowed_fire_modes()`; never empty.
    pub modes: Vec<Mode>,
    /// The def's own `fire_mode`: what decides `is_charged()`.
    pub mode: Mode,
    pub ammo: i32,
    pub cost: i64,
    pub magazine: i64,
    pub reserve: i64,
    pub reserve_max: i64,
    pub infinite_reserve: bool,
    pub auto_reload: bool,
    pub reload_per_round: bool,
    pub use_interval_ticks: i64,
    pub fire_buffer_seconds: f64,
    pub burst_count: i64,
    pub burst_interval_ticks: i64,
    pub charge_ticks: i64,
    pub min_charge: f64,
    pub charge_requires_min: bool,
    /// Seconds after which a held charge lets itself go; 0 for no limit.
    pub charge_hold_seconds: f64,
    pub reload_ticks: i64,
    pub reload_start_ticks: i64,
    pub deploy_ticks: i64,
    pub holster_ticks: i64,
    pub weight: f64,
    pub action: Action,
    pub ballistics: Ballistics,
    pub tuning: gs_sim_weapon::Tuning,
    pub recoil: Option<RecoilRow>,
}

impl Def {
    /// `ticks_for` at `rate` ticks per second.
    pub fn ticks(&self, authored: i64, rate: i64) -> i64 {
        ticks_at(authored, self.authored_rate, rate)
    }

    pub fn uses_ammo(&self) -> bool {
        self.ammo >= 0 && self.cost > 0
    }

    pub fn uses_magazine(&self) -> bool {
        self.magazine > 0
    }

    /// Reloads take nothing from a pool.
    pub fn endless(&self) -> bool {
        self.infinite_reserve || self.ammo < 0
    }

    pub fn reserve_cap(&self) -> i64 {
        if self.reserve_max > 0 {
            self.reserve_max
        } else {
            self.reserve
        }
    }

    pub fn mode_at(&self, index: i64) -> Mode {
        let last = self.modes.len().saturating_sub(1) as i64;
        self.modes
            .get(index.clamp(0, last) as usize)
            .copied()
            .unwrap_or(self.mode)
    }

    /// `charge_at`: how drawn a charge held for `held` ticks is.
    pub fn charge_at(&self, held: i64, rate: i64) -> f64 {
        let full = self.ticks(self.charge_ticks, rate);
        if full <= 0 {
            return 1.0;
        }
        (held as f64 / full as f64).clamp(0.0, 1.0)
    }

    /// `max_hold_ticks`: ticks after which a held charge fires itself, 0 for no limit.
    pub fn max_hold(&self, rate: i64) -> i64 {
        let seconds = self.charge_hold_seconds;
        if self.mode != Mode::Charge || !seconds.is_finite() || seconds <= 0.0 {
            return 0;
        }
        let ticks = ((seconds * rate as f64).ceil() as i64).max(1);
        if !self.charge_requires_min {
            return ticks;
        }
        let draw = self.ticks(self.charge_ticks, rate) as f64;
        ticks.max((self.min_charge * draw - 0.001).ceil() as i64)
    }
}

/// A tick count written at `authored` ticks per second, at `rate`.
pub fn ticks_at(ticks: i64, authored: i64, rate: i64) -> i64 {
    if ticks <= 0 || authored == 0 || rate <= 0 || rate == authored {
        return ticks;
    }
    ((ticks as f64 * rate as f64 / authored as f64).round() as i64).max(1)
}
