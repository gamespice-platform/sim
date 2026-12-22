//! `GSObjectiveDef`, `GSObjectiveArea` and the part of `GSObjectiveRules` the kinds read.

use gs_sim_math::{Vec3, maxf};

/// `GSObjectiveDef.Kind`, same numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Capture = 0,
    Bomb = 1,
    Payload = 2,
    Flag = 3,
    Rescue = 4,
    Holdout = 5,
}

/// `GSObjectiveArea.Shape`, same numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    Sphere = 0,
    #[default]
    Cylinder = 1,
    Box = 2,
    Everywhere = 3,
}

#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub shape: Shape,
    pub centre: Vec3,
    pub radius: f64,
    pub half_height: f64,
    pub half_extents: Vec3,
}

impl Default for Area {
    fn default() -> Self {
        Self {
            shape: Shape::Cylinder,
            centre: Vec3::default(),
            radius: 4.0,
            half_height: 2.5,
            half_extents: Vec3::new(4.0, 2.5, 4.0),
        }
    }
}

impl Area {
    pub fn contains(&self, p: Vec3) -> bool {
        match self.shape {
            Shape::Everywhere => true,
            Shape::Sphere => {
                f64::from((p - self.centre).length_squared()) <= self.radius * self.radius
            }
            Shape::Cylinder => {
                // The script reads the components as floats and subtracts them there.
                if (f64::from(p.y) - f64::from(self.centre.y)).abs() > self.half_height {
                    return false;
                }
                let dx = f64::from(p.x) - f64::from(self.centre.x);
                let dz = f64::from(p.z) - f64::from(self.centre.z);
                dx * dx + dz * dz <= self.radius * self.radius
            }
            Shape::Box => {
                let d = p - self.centre;
                d.x.abs() <= self.half_extents.x
                    && d.y.abs() <= self.half_extents.y
                    && d.z.abs() <= self.half_extents.z
            }
        }
    }
}

/// The fields of `GSObjectiveDef` a kind reads, under the same names. A def the script's `validate` refused is not
/// handed here.
#[derive(Clone, Debug)]
pub struct Def {
    pub kind: Kind,
    pub area: Option<Area>,
    pub initial_team: i64,
    pub capturable_by: Vec<i64>,
    /// Per team: the places in the set it must own first. `None` is an id the set does not have, which refuses.
    pub requires_owned: Vec<(i64, Vec<Option<usize>>)>,
    pub wins_round: bool,
    pub capture_ticks: i64,
    pub capture_required_to_start: i64,
    pub capture_required: i64,
    pub capture_scales_with_players: bool,
    pub bomb_plant_ticks: i64,
    pub bomb_fuse_ticks: i64,
    pub bomb_defuse_ticks: i64,
    pub bomb_defuse_kit_ticks: i64,
    pub bomb_defuse_radius: f64,
    pub bomb_pickup_radius: f64,
    pub payload_path: Vec<Vec3>,
    pub payload_gradient: Vec<i64>,
    pub payload_checkpoints: Vec<f64>,
    pub payload_speed: f64,
    pub payload_push_radius: f64,
    pub payload_recede_ticks: i64,
    pub flag_capture_area: Option<Area>,
    pub flag_return_ticks: i64,
    pub flag_touch_returns: bool,
    pub flag_requires_own_at_home: bool,
    pub flag_touch_radius: f64,
    pub flag_capture_at_own_stand: bool,
    pub flag_pickup_delay_ticks: i64,
    pub rescue_followers: usize,
    pub rescue_starts: Vec<Vec3>,
    pub rescue_area: Option<Area>,
    pub rescue_touch_radius: f64,
    pub rescue_follow_distance: f64,
    pub rescue_required: i64,
    pub holdout_ticks: i64,
    pub holdout_requires_presence: bool,
    /// The place of the objective `holdout_owner_of` names, when the set has it.
    pub holdout_owner: Option<usize>,
    /// Whether `holdout_owner_of` names one at all.
    pub holdout_has_owner_of: bool,
    pub holdout_all_teams: bool,
}

impl Default for Def {
    fn default() -> Self {
        Self {
            kind: Kind::Capture,
            area: None,
            initial_team: 0,
            capturable_by: Vec::new(),
            requires_owned: Vec::new(),
            wins_round: false,
            capture_ticks: 480,
            capture_required_to_start: 1,
            capture_required: 1,
            capture_scales_with_players: true,
            bomb_plant_ticks: 192,
            bomb_fuse_ticks: 2880,
            bomb_defuse_ticks: 640,
            bomb_defuse_kit_ticks: 320,
            bomb_defuse_radius: 2.0,
            bomb_pickup_radius: 1.5,
            payload_path: Vec::new(),
            payload_gradient: Vec::new(),
            payload_checkpoints: Vec::new(),
            payload_speed: 0.03,
            payload_push_radius: 3.0,
            payload_recede_ticks: 1920,
            flag_capture_area: None,
            flag_return_ticks: 960,
            flag_touch_returns: true,
            flag_requires_own_at_home: false,
            flag_touch_radius: 1.5,
            flag_capture_at_own_stand: false,
            flag_pickup_delay_ticks: 0,
            rescue_followers: 0,
            rescue_starts: Vec::new(),
            rescue_area: None,
            rescue_touch_radius: 2.0,
            rescue_follow_distance: 2.0,
            rescue_required: 0,
            holdout_ticks: 10800,
            holdout_requires_presence: false,
            holdout_owner: None,
            holdout_has_owner_of: false,
            holdout_all_teams: false,
        }
    }
}

impl Def {
    pub fn may_be_taken_by(&self, team: i64) -> bool {
        if self.capturable_by.is_empty() {
            return team > 0;
        }
        self.capturable_by.contains(&team)
    }

    /// The side a bomb, a payload or a rescue belongs to.
    pub fn side(&self) -> i64 {
        self.capturable_by
            .first()
            .copied()
            .unwrap_or(self.initial_team)
    }

    fn segments(&self) -> impl Iterator<Item = (Vec3, Vec3, f64)> + '_ {
        self.payload_path
            .windows(2)
            .map(|w| (w[0], w[1], f64::from(w[0].distance_to(w[1]))))
    }

    pub fn path_length(&self) -> f64 {
        self.segments().fold(0.0, |total, s| total + s.2)
    }

    /// 0 level, 1 up, -1 down.
    pub fn gradient_at(&self, distance: f64) -> i64 {
        let mut travelled = 0.0;
        let count = self.payload_path.len().saturating_sub(1);
        for (i, (_, _, seg)) in self.segments().enumerate() {
            if distance <= travelled + seg || i + 1 == count {
                return self.payload_gradient.get(i).map_or(0, |g| g.signum());
            }
            travelled += seg;
        }
        0
    }

    pub fn point_at(&self, distance: f64) -> Vec3 {
        let Some(&last) = self.payload_path.last() else {
            return Vec3::default();
        };
        if self.payload_path.len() == 1 {
            return last;
        }
        let mut left = maxf(distance, 0.0);
        for (a, b, seg) in self.segments() {
            if seg <= 0.0 {
                continue;
            }
            if left <= seg {
                let w = (left / seg) as f32;
                return Vec3::new(
                    a.x + w * (b.x - a.x),
                    a.y + w * (b.y - a.y),
                    a.z + w * (b.z - a.z),
                );
            }
            left -= seg;
        }
        last
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Rules {
    /// 0 a block breaks the capture, 1 it pauses it.
    pub block_style: i64,
    pub deteriorate_ticks: i64,
    pub overtime_decay_multiplier: f64,
    pub block_credit_fraction: f64,
    pub capture_recovery_ticks: i64,
    pub payload_speed_one: f64,
    pub payload_speed_two: f64,
    pub payload_speed_three: f64,
    pub payload_recede_speed: f64,
    pub payload_recede_overtime_ticks: i64,
    pub payload_defenders_block: bool,
    pub live: bool,
    pub overtime: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            block_style: 1,
            deteriorate_ticks: 5760,
            overtime_decay_multiplier: 6.0,
            block_credit_fraction: 0.5,
            capture_recovery_ticks: 0,
            payload_speed_one: 0.55,
            payload_speed_two: 0.77,
            payload_speed_three: 1.0,
            payload_recede_speed: 0.1,
            payload_recede_overtime_ticks: 320,
            payload_defenders_block: true,
            live: false,
            overtime: false,
        }
    }
}

impl Rules {
    pub fn decay_per_tick(&self, total: f64) -> f64 {
        let mut per = total / self.deteriorate_ticks.max(1) as f64;
        if self.overtime {
            per *= self.overtime_decay_multiplier;
        }
        per
    }

    pub fn payload_fraction(&self, pushers: i64) -> f64 {
        match pushers {
            ..=0 => 0.0,
            1 => self.payload_speed_one,
            2 => self.payload_speed_two,
            _ => self.payload_speed_three,
        }
    }
}
