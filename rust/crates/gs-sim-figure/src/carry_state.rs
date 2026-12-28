//! A gun carry's eases between frames: `GSHumanoidCarryPose.step`, `fired` and `resume` in
//! gs-player-char, in the script's order and in `f64` as GDScript's floats.

use crate::carry::CarryFrame;
use crate::secondary::move_toward;

/// Seconds the whole carry eases in and out.
const EASE: f64 = 0.2;
const AIM_IN: f64 = 0.2;
const AIM_OUT: f64 = 0.3;
/// Seconds the gun stays up after a shot.
const AIM_HOLD: f64 = 1.2;
/// Seconds a reload or a weapon change eases in and out.
const STANCE_EASE: f64 = 0.35;
/// Seconds the gun takes down at a weapon change; [`STANCE_EASE`] brings it back up.
const SWAP_DOWN: f64 = 0.19;
const KICK_RISE: f64 = 0.05;
const KICK_SECONDS: f64 = 0.18;
/// The clock wraps here (seconds).
const CLOCK_WRAP: f64 = 1000.0;
/// Under this weight the carry is out.
pub const OUT: f64 = 0.001;

/// What the script tells when it changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CarryFlags {
    pub raised: bool,
    pub reloading: bool,
    pub switching: bool,
    /// Has a style to draw.
    pub styled: bool,
    /// The game chose the style itself.
    pub explicit: bool,
}

impl CarryFlags {
    /// Bits: raised 1, reloading 2, switching 4, styled 8, explicit 16.
    pub fn from_bits(bits: i64) -> Self {
        Self {
            raised: bits & 1 != 0,
            reloading: bits & 2 != 0,
            switching: bits & 4 != 0,
            styled: bits & 8 != 0,
            explicit: bits & 16 != 0,
        }
    }
}

/// The eases the script mirrors.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CarryEases {
    pub weight: f64,
    pub aim: f64,
    pub reload: f64,
    pub swap: f64,
}

impl CarryEases {
    pub fn to_array(self) -> [f64; 4] {
        [self.weight, self.aim, self.reload, self.swap]
    }
}

/// What a frame's draw adds to the state: the script's arguments of `apply`.
#[derive(Clone, Copy, Debug)]
pub struct CarryDraw {
    pub w: f64,
    pub sprint: f64,
    pub phase: f64,
    pub pitch: f64,
    pub size: f64,
    pub speed: f64,
    pub support: bool,
}

impl CarryDraw {
    /// Number of floats in [`CarryDraw::from_slice`]'s layout; a full [`CarryFrame`] is longer.
    pub const LEN: usize = 7;

    /// The fields in declaration order, `support` as 0 or 1. `None` for any other length.
    pub fn from_slice(v: &[f64]) -> Option<Self> {
        let &[w, sprint, phase, pitch, size, speed, support] = v else {
            return None;
        };
        Some(Self {
            w,
            sprint,
            phase,
            pitch,
            size,
            speed,
            support: support != 0.0,
        })
    }
}

/// How the gun in hand kicks its holder, against its carry style's own kick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarryKick {
    /// Multiplier on the style's kick and climb.
    pub strength: f64,
    /// Degrees the gun rolls at the kick's top.
    pub roll: f64,
    /// Seconds the kick takes to go.
    pub seconds: f64,
}

impl Default for CarryKick {
    fn default() -> Self {
        Self {
            strength: 1.0,
            roll: 0.0,
            seconds: KICK_SECONDS,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CarryState {
    pub flags: CarryFlags,
    pub eases: CarryEases,
    /// Metres a wall ahead takes from the gun's reach.
    pub wall: f64,
    /// How far this frame's stride swings the elbows ([`crate::secondary::Secondary::elbow_swing`]).
    pub swing: f64,
    pub kick_of: CarryKick,
    /// The share of the aim stance a shot not down the sights leaves out (0 = none, 1 = it stays at the ready).
    pub shot_low: f64,
    fire_hold: f64,
    was_raised: bool,
    stepped: bool,
    kick: f64,
    kick_rising: bool,
    bolt: f64,
    clock: f64,
    reload_time: f64,
    /// Seconds of the gun bash playing still to go, and its length.
    bash_left: f64,
    bash_seconds: f64,
}

impl CarryState {
    /// Whether [`CarryState::step`] can run: a carry shown with neither a style nor a choice needs the
    /// script to give it the default style first.
    pub fn can_step(&self, active: bool) -> bool {
        !active || self.flags.styled || self.flags.explicit
    }

    /// `delta` seconds on; `active` while the figure carries.
    pub fn step(&mut self, delta: f64, active: bool) {
        let shown = active && self.flags.styled;
        let e = &mut self.eases;
        if !self.stepped {
            self.stepped = true;
            if shown {
                e.weight = 1.0;
            }
        }
        e.weight = move_toward(e.weight, on(shown), delta / EASE);
        if self.was_raised && !self.flags.raised {
            self.fire_hold = 0.0;
        }
        self.was_raised = self.flags.raised;
        self.fire_hold = (self.fire_hold - delta).max(0.0);
        let up = self.flags.raised || self.fire_hold > 0.0;
        let to = if self.flags.raised {
            1.0
        } else {
            on(up) * (1.0 - self.shot_low)
        };
        e.aim = move_toward(e.aim, to, delta / if up { AIM_IN } else { AIM_OUT });
        e.reload = move_toward(e.reload, on(self.flags.reloading), delta / STANCE_EASE);
        // Down inside a holster (13 ticks at 66), so the gun in hand is changed at the bottom of the swap;
        // half way down, the new one popped into the raised hands.
        let swap_ease = if self.flags.switching {
            SWAP_DOWN
        } else {
            STANCE_EASE
        };
        e.swap = move_toward(e.swap, on(self.flags.switching), delta / swap_ease);
        self.reload_time = if self.flags.reloading {
            self.reload_time + delta
        } else {
            0.0
        };
        if self.kick_rising {
            self.kick = move_toward(self.kick, 1.0, delta / KICK_RISE);
            self.kick_rising = self.kick < 1.0;
        } else {
            self.kick = move_toward(self.kick, 0.0, delta / self.kick_of.seconds.max(0.01));
        }
        self.bolt = (self.bolt - delta).max(0.0);
        self.bash_left = (self.bash_left - delta).max(0.0);
        self.clock = (self.clock + delta) % CLOCK_WRAP;
    }

    /// A shot: the gun comes up, kicks, and works its bolt for `bolt` seconds.
    pub fn fired(&mut self, bolt: f64) {
        self.fire_hold = AIM_HOLD;
        self.kick_rising = true;
        self.bolt = bolt;
    }

    /// A gun bash that takes `seconds`, 0 or less for none; one during another starts over.
    pub fn bashed(&mut self, seconds: f64) {
        self.bash_seconds = seconds.max(0.0);
        self.bash_left = self.bash_seconds;
    }

    fn bash_at(&self) -> f64 {
        if self.bash_left > 0.0 {
            1.0 - self.bash_left / self.bash_seconds
        } else {
            0.0
        }
    }

    /// Drawn again after a gap: the eases stand where they are going.
    pub fn resume(&mut self) {
        self.stepped = false;
        self.bash_left = 0.0;
        self.eases.aim = on(self.flags.raised);
        self.eases.reload = on(self.flags.reloading);
        self.eases.swap = on(self.flags.switching);
    }

    /// The kick, the bolt work left, the breathing clock and the seconds reloading.
    pub fn clocks(&self) -> [f64; 4] {
        [
            self.kick * self.kick_of.strength,
            self.bolt,
            self.clock,
            self.reload_time,
        ]
    }

    pub fn is_out(&self) -> bool {
        self.eases.weight <= OUT
    }

    /// The full frame to pose from.
    pub fn frame(&self, d: CarryDraw) -> CarryFrame {
        CarryFrame {
            w: d.w,
            aim: self.eases.aim,
            reload: self.eases.reload,
            swap: self.eases.swap,
            sprint: d.sprint,
            phase: d.phase,
            pitch: d.pitch,
            size: d.size,
            speed: d.speed,
            kick: self.kick * self.kick_of.strength,
            kick_roll: self.kick * self.kick_of.roll,
            bolt: self.bolt,
            clock: self.clock,
            reload_time: self.reload_time,
            support: d.support,
            wall: self.wall,
            bash: self.bash_at(),
            swing: self.swing,
        }
    }
}

fn on(v: bool) -> f64 {
    if v { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled(bits: i64) -> CarryState {
        CarryState {
            flags: CarryFlags::from_bits(bits | 8),
            ..Default::default()
        }
    }

    fn draw() -> CarryDraw {
        CarryDraw::from_slice(&[0.5, 0.1, -1.0, 0.2, 1.0, 3.0, 1.0]).unwrap()
    }

    #[test]
    fn the_first_step_shows_a_styled_carry_at_once_and_later_ones_ease() {
        let mut s = styled(0);
        s.step(0.01, true);
        assert_eq!(s.eases.weight, 1.0);
        s.step(EASE / 2.0, false);
        assert!((s.eases.weight - 0.5).abs() < 1e-12);
        s.step(EASE, false);
        assert!(s.is_out());
        s.step(EASE / 2.0, true);
        assert!((s.eases.weight - 0.5).abs() < 1e-12);
    }

    #[test]
    fn a_shot_holds_the_gun_up_until_lowered_or_the_hold_ends() {
        let mut s = styled(0);
        s.fired(0.4);
        s.step(0.1, true);
        assert!((s.eases.aim - 0.5).abs() < 1e-12);
        assert_eq!(s.frame(draw()).kick, 1.0);
        assert!((s.frame(draw()).bolt - 0.3).abs() < 1e-12);
        s.flags.raised = true;
        s.step(0.1, true);
        s.flags.raised = false;
        s.step(AIM_OUT, true);
        assert_eq!(s.eases.aim, 0.0, "letting go ends the hold");
    }

    #[test]
    fn a_shot_from_the_hip_stops_short_of_the_aim_and_the_sights_do_not() {
        let mut s = styled(0);
        s.shot_low = 0.25;
        s.fired(0.0);
        s.step(AIM_IN, true);
        assert_eq!(s.eases.aim, 0.75);
        s.flags.raised = true;
        s.step(AIM_IN, true);
        assert_eq!(s.eases.aim, 1.0);
    }

    #[test]
    fn a_guns_own_kick_scales_rolls_and_takes_its_time() {
        let mut s = styled(0);
        s.kick_of = CarryKick {
            strength: 2.0,
            roll: 3.0,
            seconds: 0.4,
        };
        s.fired(0.0);
        s.step(KICK_RISE, true);
        assert_eq!(
            (s.frame(draw()).kick, s.frame(draw()).kick_roll),
            (2.0, 3.0)
        );
        assert_eq!(s.clocks()[0], 2.0);
        s.step(0.2, true);
        assert!((s.frame(draw()).kick - 1.0).abs() < 1e-12);
        s.step(0.2, true);
        assert_eq!(s.frame(draw()).kick, 0.0);
    }

    #[test]
    fn a_reload_counts_its_time_only_while_it_runs() {
        let mut s = styled(2);
        s.step(0.1, true);
        s.step(0.1, true);
        assert!((s.frame(draw()).reload_time - 0.2).abs() < 1e-12);
        s.flags.reloading = false;
        s.step(0.1, true);
        assert_eq!(s.frame(draw()).reload_time, 0.0);
    }

    #[test]
    fn resume_stands_the_eases_at_their_ends() {
        let mut s = styled(1 | 4);
        s.resume();
        assert_eq!(s.eases.to_array(), [0.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn an_active_carry_with_no_style_waits_for_the_script() {
        assert!(!CarryState::default().can_step(true));
        assert!(CarryState::default().can_step(false));
        assert!(styled(0).can_step(true));
    }

    #[test]
    fn a_full_frame_is_not_a_short_one() {
        assert!(CarryDraw::from_slice(&[0.0; CarryFrame::LEN]).is_none());
        let f = styled(0).frame(draw());
        assert_eq!((f.w, f.phase, f.speed, f.support), (0.5, -1.0, 3.0, true));
    }

    #[test]
    fn the_gun_is_down_when_a_holster_ends() {
        let mut s = CarryState::default();
        s.flags.styled = true;
        s.flags.switching = true;
        for _ in 0..12 {
            s.step(1.0 / 60.0, true);
        }
        assert_eq!(s.eases.swap, 1.0);
        s.flags.switching = false;
        for _ in 0..12 {
            s.step(1.0 / 60.0, true);
        }
        assert!(s.eases.swap > 0.3, "it comes up over the longer ease");
    }
}
