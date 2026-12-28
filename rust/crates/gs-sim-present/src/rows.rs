//! A remote body's present, kept from frame to frame: what the script would hand the held gate and the anim gate
//! again, for a body whose gun, tag and rules have not changed since the script last presented it. Only what the
//! snapshot moves (velocity, mode, angles, crouch) is read anew each frame. Numbers and flags only: the nodes and the
//! gates are the caller's.

use crate::gate::GateIn;
use crate::render::{HeldIn, Stride, stride_velocity, uses_between};

/// Values of `GSFpsState._f` a row reads, and how many the block must hold at least.
const POSITION: usize = 0;
const VELOCITY: usize = 3;
const MODE: usize = 9;
const YAW: usize = 12;
const BUTTONS: usize = 13;
const SLIDE_TIME: usize = 17;
const LAUNCH_LEFT: usize = 19;
const DASH_LEFT: usize = 20;
const WALL_RUN_TIME: usize = 22;
const WALL_JUMPS: usize = 25;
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
    /// Where it stands, x and z.
    pub at: [f32; 2],
    pub buttons: i64,
    pub sliding: bool,
    /// The launch and dash cooldowns left, and the wall jumps taken in this air time.
    pub launch: f64,
    pub dash: f64,
    pub walls: i64,
}

impl DrawnRow {
    /// From the state's number block and its pitch; `None` for a short block and for a body on a wall, whose lean the
    /// script advances.
    pub fn read(f: &[f64], pitch: f64) -> Option<Self> {
        Self::read_any(f, pitch).filter(|_| f[WALL_RUN_TIME] < 0.0)
    }

    /// [method DrawnRow::read] for a body on a wall too; `None` for a short block only.
    pub fn read_any(f: &[f64], pitch: f64) -> Option<Self> {
        if f.len() < STATE_LEN {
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
            at: [f[POSITION] as f32, f[POSITION + 2] as f32],
            buttons: f[BUTTONS] as i64,
            sliding: f[SLIDE_TIME] >= 0.0 && f[MODE] as i64 == GROUND,
            launch: f[LAUNCH_LEFT],
            dash: f[DASH_LEFT],
            walls: f[WALL_JUMPS] as i64,
        })
    }

    pub fn on_ground(&self) -> bool {
        self.mode == GROUND
    }
}

/// The move a body made since its cooldowns were [param dash] and [param launch] with [param walls] wall jumps taken: a
/// rise in one is that move, 0 for none. A negative [param dash] is a body not seen before.
pub fn move_made(dash: f64, launch: f64, walls: i64, drawn: &DrawnRow) -> i64 {
    if dash < 0.0 {
        0
    } else if drawn.dash > dash + MOVE_ROSE {
        MOVE_DASH
    } else if drawn.launch > launch + MOVE_ROSE {
        MOVE_LAUNCH
    } else if drawn.walls > walls {
        MOVE_WALL_JUMP
    } else {
        0
    }
}

/// `GSFpsState.Mode.GROUND`, and the buttons a sprint is read from.
const GROUND: i64 = 0;
const CROUCH_KEY: i64 = 1 << 1;
const SPRINT_KEY: i64 = 1 << 2;
const WALK_KEY: i64 = 1 << 3;
const SPRINT_SPEED: f32 = 1.0;

/// A cooldown that jumped up by more than this was just started: the move was made.
const MOVE_ROSE: f64 = 0.2;

/// What a clip step leaves the script to do: the figure's aim changed; its sprint changed, and to what; it swings; and
/// the move it made, in the two bits from [constant MOVE_SHIFT].
pub const EVENT_AIM: i64 = 1;
pub const EVENT_SPRINT: i64 = 2;
pub const EVENT_SPRINTING: i64 = 4;
pub const EVENT_SWING: i64 = 8;
pub const MOVE_SHIFT: i64 = 4;
pub const MOVE_DASH: i64 = 1;
pub const MOVE_LAUNCH: i64 = 2;
pub const MOVE_WALL_JUMP: i64 = 3;

/// Numbers a clip row is armed with, in the order of [method ClipRow::read].
pub const CLIP_NUMS: usize = 14;

fn flat_speed(v: &[f32; 3]) -> f32 {
    (v[0] * v[0] + v[2] * v[2]).sqrt()
}

impl DrawnRow {
    /// Whether the wire says it sprints: the key held, not crouched or walked, and moving.
    pub fn sprints(&self) -> bool {
        self.buttons & SPRINT_KEY != 0
            && self.buttons & (CROUCH_KEY | WALK_KEY) == 0
            && flat_speed(&self.velocity) > SPRINT_SPEED
    }
}

/// The motion a figure picks its clip from, as far as an armed body changes it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub on_floor: bool,
    pub crouched: bool,
    pub sliding: bool,
    pub swimming: bool,
    pub climbing: bool,
    pub sprinting: bool,
    pub vertical: f64,
    pub crouch: f64,
    pub aim: f64,
    pub velocity: [f32; 3],
}

/// A body's clip input kept between its clip steps: the stride, the moves it was last seen to make, the shot it was last
/// seen to fire and what its figure was last told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipRow {
    pub stride: Stride,
    /// The fire sequence the figure last saw, and the body's own, which a row holds still.
    pub fire_seq: i64,
    seq: i64,
    melee: bool,
    pub dash: f64,
    pub launch: f64,
    pub walls: i64,
    /// Mode ids of the map's water and ladders, -1 for a map without.
    swim: i64,
    ladder: i64,
    /// The motion's sprint, and the figure's own, which follows it a step later.
    sprint: bool,
    drawn_sprint: bool,
    aim: Option<f64>,
}

/// [param deg] in -180..180, one already there untouched.
pub fn wrap_deg(deg: f64) -> f64 {
    if (-180.0..180.0).contains(&deg) {
        deg
    } else {
        (deg + 180.0).rem_euclid(360.0) - 180.0
    }
}

/// One clip step of a [ClipRow].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipOut {
    pub speed: f32,
    pub motion: Motion,
    pub events: i64,
}

impl ClipRow {
    pub fn read(v: &[f64; CLIP_NUMS]) -> Self {
        Self {
            fire_seq: v[0] as i64,
            seq: v[1] as i64,
            melee: v[2] != 0.0,
            stride: Stride {
                from: (v[5] != 0.0).then_some([v[3] as f32, v[4] as f32]),
                scale: v[6],
            },
            dash: v[7],
            launch: v[8],
            walls: v[9] as i64,
            swim: v[10] as i64,
            ladder: v[11] as i64,
            sprint: v[12] != 0.0,
            drawn_sprint: v[13] != 0.0,
            aim: None,
        }
    }

    /// The move made since the last step, 0 for none.
    fn moved(&mut self, drawn: &DrawnRow) -> i64 {
        let made = move_made(self.dash, self.launch, self.walls, drawn);
        self.dash = drawn.dash;
        self.launch = drawn.launch;
        self.walls = drawn.walls;
        made
    }

    /// Steps the clip input by [param delta] from what the body is drawn from; [param wrap] is the fire sequence's.
    pub fn step(&mut self, drawn: &DrawnRow, delta: f64, wrap: i64) -> ClipOut {
        let mut events = self.moved(drawn) << MOVE_SHIFT;
        let velocity = stride_velocity(&mut self.stride, drawn.velocity, drawn.at, delta);
        let aim = wrap_deg(drawn.pitch) * (std::f64::consts::PI / 180.0);
        if self.aim != Some(aim) {
            self.aim = Some(aim);
            events |= EVENT_AIM;
        }
        // The figure is told the motion before its sprint is read anew, so it sprints a step late.
        if self.drawn_sprint != self.sprint {
            self.drawn_sprint = self.sprint;
            events |= EVENT_SPRINT | if self.sprint { EVENT_SPRINTING } else { 0 };
        }
        self.sprint = drawn.sprints();
        if uses_between(self.fire_seq, self.seq, wrap) > 0 && self.melee {
            events |= EVENT_SWING;
        }
        self.fire_seq = self.seq;
        ClipOut {
            speed: flat_speed(&velocity),
            motion: Motion {
                on_floor: drawn.mode == GROUND,
                crouched: drawn.crouch > 0.5,
                sliding: drawn.sliding,
                swimming: drawn.mode == self.swim,
                climbing: drawn.mode == self.ladder,
                sprinting: self.sprint,
                vertical: f64::from(velocity[1]),
                crouch: drawn.crouch,
                aim,
                velocity,
            },
            events,
        }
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

    fn clip() -> ClipRow {
        let mut nums = [0.0; CLIP_NUMS];
        nums[6] = 1.0;
        nums[10] = -1.0;
        nums[11] = -1.0;
        ClipRow::read(&nums)
    }

    fn drawn(f: &[f64; STATE_LEN]) -> DrawnRow {
        DrawnRow::read(f, 10.0).expect("on no wall")
    }

    #[test]
    fn a_clip_row_strides_as_the_queued_anim_does() {
        let (mut row, mut stride) = (clip(), clip().stride);
        let mut f = block();
        f[MODE] = 0.0;
        for i in 0..6 {
            f[POSITION] = f64::from(i) * 0.03;
            f[POSITION + 2] = f64::from(i) * -0.01;
            let d = drawn(&f);
            let want = stride_velocity(&mut stride, d.velocity, d.at, 0.02);
            let out = row.step(&d, 0.02, 256);
            assert_eq!(out.motion.velocity, want);
            assert_eq!(out.speed, (want[0] * want[0] + want[2] * want[2]).sqrt());
            assert!(out.motion.on_floor);
        }
        assert_eq!(row.stride, stride);
    }

    #[test]
    fn a_still_clip_row_has_no_events_after_its_first_step() {
        let mut row = clip();
        let d = drawn(&block());
        assert_eq!(row.step(&d, 0.02, 256).events, EVENT_AIM);
        assert_eq!(row.step(&d, 0.02, 256).events, 0);
    }

    #[test]
    fn a_figure_sprints_a_step_after_its_motion() {
        let mut row = clip();
        let mut f = block();
        f[BUTTONS] = SPRINT_KEY as f64;
        let first = row.step(&drawn(&f), 0.02, 256);
        assert!(first.motion.sprinting);
        assert_eq!(first.events & EVENT_SPRINT, 0);
        let second = row.step(&drawn(&f), 0.02, 256);
        assert_eq!(second.events, EVENT_SPRINT | EVENT_SPRINTING);
        f[BUTTONS] = (SPRINT_KEY | WALK_KEY) as f64;
        assert!(!row.step(&drawn(&f), 0.02, 256).motion.sprinting);
        assert_eq!(row.step(&drawn(&f), 0.02, 256).events, EVENT_SPRINT);
    }

    #[test]
    fn a_swing_and_a_move_are_told_once() {
        let mut nums = [0.0; CLIP_NUMS];
        (nums[1], nums[2], nums[6]) = (3.0, 1.0, 1.0);
        let mut row = ClipRow::read(&nums);
        let mut f = block();
        f[DASH_LEFT] = 1.0;
        let out = row.step(&drawn(&f), 0.02, 256).events;
        assert_eq!(out & EVENT_SWING, EVENT_SWING);
        assert_eq!(out >> MOVE_SHIFT, MOVE_DASH);
        assert_eq!(row.step(&drawn(&f), 0.02, 256).events, 0);
        f[WALL_JUMPS] = 1.0;
        assert_eq!(
            row.step(&drawn(&f), 0.02, 256).events >> MOVE_SHIFT,
            MOVE_WALL_JUMP
        );
        // Before the first look at a body its cooldowns say nothing.
        row.dash = -1.0;
        f[LAUNCH_LEFT] = 2.0;
        assert_eq!(row.step(&drawn(&f), 0.02, 256).events, 0);
    }
}
