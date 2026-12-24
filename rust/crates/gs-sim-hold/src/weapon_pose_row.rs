//! The rows fc-weapons sends for a weapon pose ([`crate::weapon_pose`]): the tuning once, the state and the
//! posture every frame.

use gs_sim_math::Vec3;

/// Floats `advance` hands back, in the order of `State::read`.
pub const STATE: usize = 30;
/// Floats in a whole row: the state, then the posture.
pub const ROW: usize = STATE + 35;
/// Floats in a tunables row.
pub const TUNABLES: usize = 36 + 5 * 3;

/// Reads a row front to back.
struct Reader<'a> {
    row: &'a [f64],
    at: usize,
}

impl Reader<'_> {
    fn f(&mut self) -> f64 {
        let v = self.row[self.at];
        self.at += 1;
        v
    }

    fn v(&mut self) -> Vec3 {
        let (x, y, z) = (self.f(), self.f(), self.f());
        Vec3::new(x as f32, y as f32, z as f32)
    }
}

/// `AwWeaponPoseTunables`, the fields these passes read, in the row's order.
#[derive(Clone, Debug, Default)]
pub struct Tunables {
    pub sway_amount: f64,
    pub sway_reference: f64,
    pub sway_response: f64,
    pub sway_roll: f64,
    pub strafe_reference: f64,
    pub strafe_response: f64,
    pub strafe_roll: f64,
    pub strafe_yaw: f64,
    pub strafe_slide: f64,
    pub bob_amount: f64,
    pub bob_lateral: f64,
    pub bob_reference: f64,
    pub bob_walk_curve: f64,
    pub bob_pitch: f64,
    pub bob_roll: f64,
    pub bob_per_metre: f64,
    pub bob_max_rate: f64,
    pub bob_response: f64,
    pub kick_max: f64,
    pub kick_response: f64,
    pub kick_rate_ref: f64,
    pub kick_rate_max: f64,
    pub inspect_seconds: f64,
    pub inspect_cancel_seconds: f64,
    pub sprint_bob: f64,
    pub sprint_bob_roll: f64,
    pub ready_breath: f64,
    pub windup_start: f64,
    pub windup_in_seconds: f64,
    pub windup_hold_seconds: f64,
    pub windup_out_seconds: f64,
    pub charge_pull: f64,
    pub strain_shake: f64,
    pub strain_shake_degrees: f64,
    pub charge_release: f64,
    pub landing_response: f64,
    pub sprint_offset: Vec3,
    pub sprint_rotation: Vec3,
    pub ready_offset: Vec3,
    pub ready_rotation: Vec3,
    pub sprint_pump: Vec3,
}

/// What `advance` moves on.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub sway_x: f64,
    pub sway_y: f64,
    pub roll: f64,
    pub bob_distance: f64,
    pub breath_time: f64,
    pub strafe: f64,
    pub bob_amount: f64,
    pub ready_w: f64,
    pub run_shown: f64,
    pub kick: f64,
    pub kick_v: f64,
    pub kick_rot: Vec3,
    pub kick_rot_v: Vec3,
    pub extra_pitch: f64,
    pub extra_pitch_v: f64,
    pub extra_back: f64,
    pub extra_back_v: f64,
    pub inspect: f64,
    pub inspect_weight: f64,
    pub charge: f64,
    pub strain_time: f64,
    pub landing: f64,
    pub action: f64,
    pub windup_f: f64,
    pub windup_w: f64,
    pub windup_hold: f64,
}

/// What the script sets and these passes only read. `tilt`, `yaw`, `aimed` and
/// `response` are the strafe rules with the gun's own values already chosen.
#[derive(Clone, Debug, Default)]
pub struct Posture {
    pub deploy: f64,
    pub holstering: bool,
    pub reload: f64,
    pub charge_target: f64,
    pub strain: f64,
    pub action_seconds: f64,
    pub aim: f64,
    pub sprint: f64,
    pub windup_target: f64,
    pub weight: f64,
    pub fire_interval: f64,
    pub feel: f64,
    pub breathing: bool,
    pub aim_sway_scale: f64,
    pub lens_share: f64,
    pub aim_shift: Vec3,
    pub pivot: Vec3,
    pub tilt: f64,
    pub yaw: f64,
    pub aimed: f64,
    pub response: f64,
    pub sway: f64,
    pub bob: f64,
    pub landing: f64,
    pub aim_steadiness: f64,
    pub ads_kick: f64,
    pub ads_strafe: f64,
    pub ads_bob: f64,
    pub scope_sway: f64,
    pub scope_shake: f64,
    pub kick: f64,
}

impl Tunables {
    /// A tunables row, or nothing when it is not [`TUNABLES`] long.
    pub fn from_row(row: &[f64]) -> Option<Self> {
        (row.len() == TUNABLES).then(|| Self::read(&mut Reader { row, at: 0 }))
    }

    /// Reads the fields off a row, in their declared order.
    fn read(r: &mut Reader) -> Self {
        Self {
            sway_amount: r.f(),
            sway_reference: r.f(),
            sway_response: r.f(),
            sway_roll: r.f(),
            strafe_reference: r.f(),
            strafe_response: r.f(),
            strafe_roll: r.f(),
            strafe_yaw: r.f(),
            strafe_slide: r.f(),
            bob_amount: r.f(),
            bob_lateral: r.f(),
            bob_reference: r.f(),
            bob_walk_curve: r.f(),
            bob_pitch: r.f(),
            bob_roll: r.f(),
            bob_per_metre: r.f(),
            bob_max_rate: r.f(),
            bob_response: r.f(),
            kick_max: r.f(),
            kick_response: r.f(),
            kick_rate_ref: r.f(),
            kick_rate_max: r.f(),
            inspect_seconds: r.f(),
            inspect_cancel_seconds: r.f(),
            sprint_bob: r.f(),
            sprint_bob_roll: r.f(),
            ready_breath: r.f(),
            windup_start: r.f(),
            windup_in_seconds: r.f(),
            windup_hold_seconds: r.f(),
            windup_out_seconds: r.f(),
            charge_pull: r.f(),
            strain_shake: r.f(),
            strain_shake_degrees: r.f(),
            charge_release: r.f(),
            landing_response: r.f(),
            sprint_offset: r.v(),
            sprint_rotation: r.v(),
            ready_offset: r.v(),
            ready_rotation: r.v(),
            sprint_pump: r.v(),
        }
    }
}

impl State {
    /// Reads the fields off a row, in their declared order.
    fn read(r: &mut Reader) -> Self {
        Self {
            sway_x: r.f(),
            sway_y: r.f(),
            roll: r.f(),
            bob_distance: r.f(),
            breath_time: r.f(),
            strafe: r.f(),
            bob_amount: r.f(),
            ready_w: r.f(),
            run_shown: r.f(),
            kick: r.f(),
            kick_v: r.f(),
            kick_rot: r.v(),
            kick_rot_v: r.v(),
            extra_pitch: r.f(),
            extra_pitch_v: r.f(),
            extra_back: r.f(),
            extra_back_v: r.f(),
            inspect: r.f(),
            inspect_weight: r.f(),
            charge: r.f(),
            strain_time: r.f(),
            landing: r.f(),
            action: r.f(),
            windup_f: r.f(),
            windup_w: r.f(),
            windup_hold: r.f(),
        }
    }

    /// The state as `advance` hands it back.
    pub fn row(&self) -> [f64; STATE] {
        [
            self.sway_x,
            self.sway_y,
            self.roll,
            self.bob_distance,
            self.breath_time,
            self.strafe,
            self.bob_amount,
            self.ready_w,
            self.run_shown,
            self.kick,
            self.kick_v,
            f64::from(self.kick_rot.x),
            f64::from(self.kick_rot.y),
            f64::from(self.kick_rot.z),
            f64::from(self.kick_rot_v.x),
            f64::from(self.kick_rot_v.y),
            f64::from(self.kick_rot_v.z),
            self.extra_pitch,
            self.extra_pitch_v,
            self.extra_back,
            self.extra_back_v,
            self.inspect,
            self.inspect_weight,
            self.charge,
            self.strain_time,
            self.landing,
            self.action,
            self.windup_f,
            self.windup_w,
            self.windup_hold,
        ]
    }
}

impl Posture {
    /// Reads the fields off a row, in their declared order.
    fn read(r: &mut Reader) -> Self {
        Self {
            deploy: r.f(),
            holstering: r.f() != 0.0,
            reload: r.f(),
            charge_target: r.f(),
            strain: r.f(),
            action_seconds: r.f(),
            aim: r.f(),
            sprint: r.f(),
            windup_target: r.f(),
            weight: r.f(),
            fire_interval: r.f(),
            feel: r.f(),
            breathing: r.f() != 0.0,
            aim_sway_scale: r.f(),
            lens_share: r.f(),
            aim_shift: r.v(),
            pivot: r.v(),
            tilt: r.f(),
            yaw: r.f(),
            aimed: r.f(),
            response: r.f(),
            sway: r.f(),
            bob: r.f(),
            landing: r.f(),
            aim_steadiness: r.f(),
            ads_kick: r.f(),
            ads_strafe: r.f(),
            ads_bob: r.f(),
            scope_sway: r.f(),
            scope_shake: r.f(),
            kick: r.f(),
        }
    }
}

/// A whole row split, or nothing when it is not [`ROW`] long.
pub fn from_row(row: &[f64]) -> Option<(State, Posture)> {
    (row.len() == ROW).then(|| {
        let mut r = Reader { row, at: 0 };
        (State::read(&mut r), Posture::read(&mut r))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_reads_back_in_its_own_order() {
        let row: Vec<f64> = (0..ROW).map(|i| i as f64).collect();
        let (s, p) = from_row(&row).unwrap();
        assert_eq!(s.row().as_slice(), &row[..STATE]);
        assert_eq!(p.kick, (ROW - 1) as f64);
        assert!(from_row(&row[1..]).is_none());
        assert!(Tunables::from_row(&row).is_none());
    }
}
