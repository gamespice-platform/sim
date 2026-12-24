//! A remote body's present, kept from frame to frame: what the script would hand the held gate and the anim gate
//! again, for a body whose gun, tag and rules have not changed since the script last presented it. Only what the
//! snapshot moves (velocity, mode, angles, crouch) is read anew each frame. Numbers and flags only: the nodes and the
//! gates are the caller's.

use crate::gate::GateIn;
use crate::render::HeldIn;

/// Values of `GSFpsState._f` a row reads, and how many the block must hold at least.
const VELOCITY: usize = 3;
const MODE: usize = 9;
const YAW: usize = 12;
const WALL_RUN_TIME: usize = 22;
const CROUCH: usize = 30;
pub const STATE_LEN: usize = CROUCH + 1;

/// Numbers a row is armed with, in the order of [method RowNums::read].
pub const ROW_NUMS: usize = 8;

/// The clip steps; the body has work after its figure (both as `RestGate` says them); its gun is told again; its tag is
/// looked at.
pub const WORK_STEPS: i64 = 1;
pub const WORK_TAIL: i64 = 2;
pub const WORK_TELL: i64 = 4;
pub const WORK_TAG: i64 = 8;

/// What the script last presented a body with, the same until it says otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RowNums {
    /// The body's own turn and lean on top of its drawn yaw, degrees.
    pub body_yaw: f64,
    pub roll: f64,
    /// The held gun's state bits, fire sequence and charge.
    pub held_state: i64,
    pub seq: i64,
    pub charge: f64,
    pub windup: f64,
    /// The least game time between two clip steps, as the crowd thins it.
    pub min_dt: f64,
    /// The tag epoch the body's tag is quiet in, -1 for a tag that is not.
    pub tag_epoch: i64,
}

impl RowNums {
    pub fn read(v: &[f64; ROW_NUMS]) -> Self {
        Self {
            body_yaw: v[0],
            roll: v[1],
            held_state: v[2] as i64,
            seq: v[3] as i64,
            charge: v[4],
            windup: v[5],
            min_dt: v[6],
            tag_epoch: v[7] as i64,
        }
    }

    /// The crowd's new [member min_dt], NaN for none.
    pub fn thin(&mut self, min_dt: f64) {
        if !min_dt.is_nan() {
            self.min_dt = min_dt;
        }
    }

    pub fn held(&self) -> HeldIn {
        HeldIn {
            remote: true,
            same: true,
            state: self.held_state,
            seq: self.seq,
            charge: self.charge,
        }
    }

    /// The yaw `_pose_body` turns the mesh to, degrees.
    pub fn turn(&self, drawn: &DrawnRow) -> f64 {
        drawn.yaw + self.body_yaw
    }

    pub fn gate(&self, drawn: &DrawnRow, delta: f64) -> GateIn {
        GateIn {
            min_dt: self.min_dt,
            key: [
                drawn.yaw as f32,
                drawn.pitch as f32,
                drawn.crouch as f32,
                drawn.mode as f32,
            ],
            seq: self.seq,
            windup: self.windup,
            velocity: drawn.velocity,
            alive: true,
            delta,
        }
    }

    /// Whether the tag is looked at in a frame of [param epoch], -1 when no tag is left quiet in it.
    pub fn tag_due(&self, epoch: i64) -> bool {
        epoch < 0 || self.tag_epoch != epoch
    }
}

/// What a row reads of the state the body is drawn from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawnRow {
    pub velocity: [f32; 3],
    pub mode: i64,
    pub yaw: f64,
    pub pitch: f64,
    pub crouch: f64,
}

impl DrawnRow {
    /// From the state's number block and its pitch; `None` for a short block and for a body on a wall, whose lean the
    /// script advances.
    pub fn read(f: &[f64], pitch: f64) -> Option<Self> {
        if f.len() < STATE_LEN || f[WALL_RUN_TIME] >= 0.0 {
            return None;
        }
        Some(Self {
            velocity: [
                f[VELOCITY] as f32,
                f[VELOCITY + 1] as f32,
                f[VELOCITY + 2] as f32,
            ],
            mode: f[MODE] as i64,
            yaw: f[YAW],
            pitch,
            crouch: f[CROUCH],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block() -> [f64; STATE_LEN] {
        let mut f = [0.0; STATE_LEN];
        f[3..6].copy_from_slice(&[1.5, -2.0, 0.1]);
        f[MODE] = 2.0;
        f[YAW] = 91.25;
        f[WALL_RUN_TIME] = -1.0;
        f[CROUCH] = 0.5;
        f
    }

    #[test]
    fn a_row_answers_both_gates_from_the_live_state() {
        let row = RowNums::read(&[0.25, 0.5, 8.0, 41.0, 0.75, 0.3, 0.05, 6.0]);
        let drawn = DrawnRow::read(&block(), -12.0).unwrap();
        assert_eq!(row.turn(&drawn), 91.5);
        let held = row.held();
        assert!(held.remote && held.same);
        assert_eq!((held.state, held.seq, held.charge), (8, 41, 0.75));
        let gate = row.gate(&drawn, 0.016);
        assert_eq!(gate.key, [91.25, -12.0, 0.5, 2.0]);
        assert_eq!(gate.velocity, [1.5, -2.0, 0.1_f64 as f32]);
        assert_eq!((gate.seq, gate.windup), (41, 0.3));
        assert_eq!((gate.min_dt, gate.delta, gate.alive), (0.05, 0.016, true));
    }

    #[test]
    fn a_wall_runner_and_a_short_block_are_the_scripts() {
        let mut f = block();
        assert!(DrawnRow::read(&f[..STATE_LEN - 1], 0.0).is_none());
        f[WALL_RUN_TIME] = 0.0;
        assert!(DrawnRow::read(&f, 0.0).is_none());
    }

    #[test]
    fn thinning_keeps_the_last_number_and_a_tag_is_quiet_in_its_own_epoch_only() {
        let mut row = RowNums {
            min_dt: 0.05,
            tag_epoch: 3,
            ..Default::default()
        };
        row.thin(f64::NAN);
        assert_eq!(row.min_dt, 0.05);
        row.thin(0.1);
        assert_eq!(row.min_dt, 0.1);
        assert!(!row.tag_due(3));
        assert!(row.tag_due(4) && row.tag_due(-1));
        row.tag_epoch = -1;
        assert!(row.tag_due(3));
    }
}
