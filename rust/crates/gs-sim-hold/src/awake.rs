//! A held gun on a person's carry while something about it moves: the clocks and eases of
//! `AwWorldModel.advance`, kept here between frames instead of read back from the script. All `f64`, in the
//! script's order, so a gun can change hands between the two on any frame.

use crate::{HoldIn, Key, Reload, basis_mul, deg_to_rad, hold, sample_field, smoothstep01};
use gs_sim_math::{Vec3, Xform, clampf, maxf, minf};

/// `AwWorldModel.WALL_PROBE_EVERY`.
pub const PROBE_EVERY: f64 = 0.05;
/// Seconds the reload pose takes to show or let go.
const RELOAD_EASE: f64 = 0.2;
/// `INSPECT_RELEASE_SECONDS`.
const INSPECT_EASE: f64 = 0.2;
/// `THROW_RELEASE` and `THROW_BACK`: the share of a throw the hand is empty for.
pub const RELEASE: f64 = 0.36;
pub const BACK: f64 = 0.9;
/// `CARRY_RELOAD_DIP` and `CARRY_RELOAD_ROLL`.
pub const RELOAD_DIP: Vec3 = Vec3 {
    x: 0.0,
    y: -0.06,
    z: 0.02,
};
const RELOAD_ROLL: f64 = 20.0;

/// The engine's `move_toward`.
fn move_toward(from: f64, to: f64, delta: f64) -> f64 {
    if (to - from).abs() <= delta {
        to
    } else if to > from {
        from + delta
    } else {
        from - delta
    }
}

/// One gun's animation state. The field names are the script's without the underscore.
#[derive(Clone, Debug)]
pub struct Awake {
    pub keys: Vec<Key>,
    pub action: f64,
    pub action_seconds: f64,
    pub action_hides: bool,
    /// The share of the action the hand is empty for, and the size the weapon grows back from.
    pub release: f64,
    pub back: f64,
    pub back_scale: f64,
    pub kick: f64,
    pub reloading: bool,
    pub reload: Reload,
    /// How far a reload lowers the gun: [`RELOAD_DIP`], or a launcher's own.
    pub reload_dip: Vec3,
    pub inspect: f64,
    pub inspect_shown: f64,
    pub inspect_told: bool,
    pub inspect_was_on: bool,
    pub sprint: f64,
    pub sprint_was_on: bool,
    pub wall_response: bool,
    pub wall_rate: f64,
    pub wall_clock: f64,
    pub wall_target: f64,
    pub carry_wall: f64,
    /// Whether a carry (the person's arm pose) takes the wall pull and the reload. Without one the gun itself is
    /// pushed back, tilted by [`Awake::wall_tilt`] and lowered.
    pub carried: bool,
    /// Degrees the free gun tilts per metre of wall pull.
    pub wall_tilt: f64,
    /// A free gun stood off a wall last frame, so one more frame puts it back.
    pub wall_was: bool,
    pub rest: Xform,
    pub sprint_offset: Vec3,
    pub sprint_degrees: Vec3,
}

impl Default for Awake {
    fn default() -> Self {
        Self {
            keys: Vec::new(),
            action: 1.0,
            action_seconds: 1.0,
            action_hides: false,
            release: RELEASE,
            back: BACK,
            back_scale: 1.0,
            kick: 0.0,
            reloading: false,
            reload: Reload {
                blend: 0.0,
                time: 0.0,
                period: 1.5,
            },
            reload_dip: RELOAD_DIP,
            inspect: 1.0,
            inspect_shown: 0.0,
            inspect_told: false,
            inspect_was_on: false,
            sprint: 0.0,
            sprint_was_on: false,
            wall_response: true,
            wall_rate: 0.0,
            wall_clock: 0.0,
            wall_target: 0.0,
            carry_wall: 0.0,
            carried: true,
            wall_tilt: 0.0,
            wall_was: false,
            rest: Xform::IDENTITY,
            sprint_offset: Vec3::default(),
            sprint_degrees: Vec3::default(),
        }
    }
}

/// What a frame leaves to be drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Posed {
    /// The carry's wall pull, when this frame moved it.
    pub wall_pull: Option<f64>,
    /// The holder's transform; none on a frame with nothing to animate.
    pub holder: Option<Xform>,
    /// Whether the weapon shows in the hand (a throw empties it). Only with a [`Posed::holder`].
    pub shown: bool,
    /// Nothing animates and no wall pulls: every later frame would be the same.
    pub at_rest: bool,
}

impl Awake {
    /// The start of a frame: the reload's blend and clock.
    pub fn begin(&mut self, delta: f64) {
        let to = if self.reloading { 1.0 } else { 0.0 };
        self.reload.blend = move_toward(self.reload.blend, to, delta / RELOAD_EASE);
        self.reload.time += delta;
    }

    /// The wall-probe clock: the seconds since the last probe when one is due now. `shown` is whether the weapon
    /// is in the hand; an empty hand is not probed.
    pub fn probe_due(&mut self, delta: f64, shown: bool) -> Option<f64> {
        self.wall_clock += delta;
        if self.wall_response && self.wall_clock >= PROBE_EVERY && shown {
            let since = self.wall_clock;
            self.wall_clock = 0.0;
            return Some(since);
        }
        if !self.wall_response {
            self.wall_target = 0.0;
        }
        None
    }

    /// `_advance_carry_wall`: the new pull when it moved.
    fn ease_wall(&mut self, delta: f64) -> Option<f64> {
        let target = self.wall_target;
        if target == 0.0 && self.carry_wall == 0.0 {
            return None;
        }
        let weight = 1.0 - (-self.wall_rate * clampf(delta, 0.0, 0.25)).exp();
        self.carry_wall += (target - self.carry_wall) * weight;
        if target == 0.0 && self.carry_wall < 0.002 {
            self.carry_wall = 0.0;
        }
        Some(self.carry_wall)
    }

    /// `_inspect_turn`: the offset and degrees of looking the gun over.
    fn inspect_turn(&mut self, delta: f64, told: bool, keys: &[Key]) -> (Vec3, Vec3) {
        let none = (Vec3::default(), Vec3::default());
        if self.inspect_shown <= 0.0 {
            return none;
        }
        if !told {
            self.inspect_shown = maxf(0.0, self.inspect_shown - delta / INSPECT_EASE);
            if self.inspect_shown <= 0.0 {
                self.inspect = 1.0;
                return none;
            }
        }
        let share = smoothstep01(self.inspect_shown);
        (
            sample_field(keys, self.inspect, false).scale(share),
            sample_field(keys, self.inspect, true).scale(share),
        )
    }

    /// `_regrown`: the size the weapon is drawn at.
    fn grown(&self) -> f64 {
        if !self.action_hides
            || self.back_scale >= 1.0
            || self.action < self.back
            || self.action >= 1.0
        {
            return 1.0;
        }
        let share = smoothstep01((self.action - self.back) / (1.0 - self.back));
        self.back_scale + (1.0 - self.back_scale) * share
    }

    /// The rest of the frame, once a due probe has set [`Awake::wall_target`].
    pub fn finish(&mut self, delta: f64, inspect_keys: &[Key]) -> Posed {
        let wall_pull = self.ease_wall(delta);
        let told = std::mem::take(&mut self.inspect_told);
        let (looked_moved, looked_degrees) = self.inspect_turn(delta, told, inspect_keys);
        let looking = self.inspect_shown > 0.0;
        let walled = !self.carried && (self.carry_wall > 0.0 || self.wall_was);
        self.wall_was = !self.carried && self.carry_wall > 0.0;
        if !walled
            && self.kick <= 0.00001
            && self.action >= 1.0
            && self.sprint <= 0.0
            && !self.sprint_was_on
            && self.reload.blend <= 0.0
            && !self.reloading
            && !looking
            && !self.inspect_was_on
        {
            return Posed {
                wall_pull,
                at_rest: self.wall_target == 0.0 && self.carry_wall == 0.0,
                ..Posed::default()
            };
        }
        self.inspect_was_on = looking;
        self.sprint_was_on = self.sprint > 0.0;
        self.kick = move_toward(self.kick, 0.0, self.kick * 12.0 * delta + 0.0002);
        let acting = self.action < 1.0;
        if acting {
            self.action = minf(1.0, self.action + delta / maxf(self.action_seconds, 0.01));
        }
        let pushed = if self.carried { 0.0 } else { self.carry_wall };
        let mut at = hold(
            &self.keys,
            &HoldIn {
                acting,
                action: self.action,
                looking,
                looked_moved,
                looked_degrees,
                reload: if self.carried { 0.0 } else { self.reload.blend },
                rest: self.rest,
                sprint: self.sprint,
                sprint_offset: self.sprint_offset,
                sprint_degrees: self.sprint_degrees,
                wall_tilt: pushed * self.wall_tilt,
                push: self.kick + pushed,
                grown: self.grown(),
            },
        );
        if self.carried && self.reload.blend > 0.0 {
            let share = smoothstep01(self.reload.blend);
            let roll = Xform::from_axis_angle(
                Vec3::new(0.0, 0.0, 1.0),
                (deg_to_rad(RELOAD_ROLL) * share) as f32,
            );
            at.rows = basis_mul(&at.rows, &roll.rows);
            at.origin = at.origin + self.reload_dip.scale(share);
        }
        Posed {
            wall_pull,
            holder: Some(at),
            shown: !(self.action_hides && self.action >= self.release && self.action < self.back),
            at_rest: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn keys() -> Vec<Key> {
        [(0.0, 0.0), (0.5, 0.4), (1.0, 0.0)]
            .iter()
            .map(|&(t, z)| Key {
                t,
                pos: Vec3::new(0.0, 0.0, z),
                rot: Vec3::new(z * 50.0, 0.0, 0.0),
            })
            .collect()
    }

    fn frame(g: &mut Awake) -> Posed {
        g.begin(DT);
        g.finish(DT, &keys())
    }

    #[test]
    fn nothing_to_animate_is_at_rest() {
        let p = frame(&mut Awake::default());
        assert!(p.at_rest && p.holder.is_none() && p.wall_pull.is_none());
    }

    #[test]
    fn a_throw_empties_the_hand_and_ends_on_the_rest_pose() {
        let mut g = Awake {
            keys: keys(),
            action: 0.0,
            action_seconds: 0.5,
            action_hides: true,
            ..Awake::default()
        };
        let (mut hidden, mut last) = (0, Xform::IDENTITY);
        for _ in 0..40 {
            let p = frame(&mut g);
            if let Some(at) = p.holder {
                hidden += i32::from(!p.shown);
                last = at;
            }
        }
        assert!((15..=18).contains(&hidden), "{hidden}");
        assert_eq!(last.origin, Vec3::default());
        assert!(frame(&mut g).at_rest);
    }

    #[test]
    fn a_lob_leaves_at_its_own_share_and_grows_back() {
        let mut g = Awake {
            action: 0.0,
            action_seconds: 1.0,
            action_hides: true,
            release: 0.1,
            back: 0.72,
            back_scale: 0.35,
            ..Awake::default()
        };
        let mut size = 0.0;
        for _ in 0..58 {
            let p = frame(&mut g);
            assert_eq!(p.shown, g.action < 0.1 || g.action >= 0.72);
            let x = p.holder.unwrap().rows[0].x;
            if g.action >= 0.72 {
                assert!(x >= size && x >= 0.35 && x < 1.0);
                size = x;
            } else {
                assert_eq!(x, 1.0);
            }
        }
        assert!(size > 0.95);
    }

    #[test]
    fn a_reload_rolls_the_gun_and_lets_go() {
        let mut g = Awake {
            reloading: true,
            ..Awake::default()
        };
        for _ in 0..13 {
            frame(&mut g);
        }
        assert_eq!(g.reload.blend, 1.0);
        let at = frame(&mut g).holder.unwrap();
        assert_eq!(at.origin, RELOAD_DIP);
        assert!((at.rows[1].x as f64 - deg_to_rad(20.0).sin()).abs() < 1e-6);
        g.reloading = false;
        for _ in 0..13 {
            frame(&mut g);
        }
        assert!(frame(&mut g).at_rest);
    }

    #[test]
    fn a_launcher_is_lowered_by_its_own_dip() {
        let dip = Vec3::new(0.0, -0.015, 0.005);
        let mut g = Awake {
            reloading: true,
            reload_dip: dip,
            ..Awake::default()
        };
        for _ in 0..13 {
            frame(&mut g);
        }
        let at = frame(&mut g).holder.unwrap();
        assert_eq!(at.origin, dip);
        assert!((at.rows[1].x as f64 - deg_to_rad(20.0).sin()).abs() < 1e-6);
    }

    #[test]
    fn an_inspect_told_once_eases_out() {
        let mut g = Awake {
            inspect: 0.5,
            inspect_shown: 1.0,
            inspect_told: true,
            ..Awake::default()
        };
        let full = frame(&mut g).holder.unwrap().origin.z;
        assert_eq!(full, 0.4);
        let less = frame(&mut g).holder.unwrap().origin.z;
        assert!(less < full && less > 0.0);
        for _ in 0..13 {
            frame(&mut g);
        }
        assert!(g.inspect == 1.0 && frame(&mut g).at_rest);
    }

    #[test]
    fn the_wall_is_probed_on_its_clock_and_eased_to_zero() {
        let mut g = Awake {
            wall_rate: 14.0,
            ..Awake::default()
        };
        assert_eq!(g.probe_due(0.03, true), None);
        assert_eq!(g.probe_due(0.03, false), None);
        assert_eq!(g.probe_due(0.03, true), Some(0.09));
        g.wall_target = 0.2;
        let p = frame(&mut g);
        let pull = p.wall_pull.unwrap();
        assert!(pull > 0.0 && pull < 0.2 && !p.at_rest);
        g.wall_response = false;
        assert_eq!(g.probe_due(1.0, true), None);
        for _ in 0..60 {
            frame(&mut g);
        }
        assert!(g.carry_wall == 0.0 && frame(&mut g).at_rest);
    }

    #[test]
    fn the_frame_after_a_sprint_puts_the_gun_back() {
        let mut g = Awake {
            sprint: 0.5,
            sprint_offset: Vec3::new(0.2, 0.0, 0.0),
            ..Awake::default()
        };
        assert_eq!(frame(&mut g).holder.unwrap().origin.x, 0.1);
        g.sprint = 0.0;
        assert_eq!(frame(&mut g).holder.unwrap().origin.x, 0.0);
        assert!(frame(&mut g).at_rest);
    }

    #[test]
    fn a_free_gun_is_pushed_off_a_wall_and_put_back() {
        let mut g = Awake {
            keys: keys(),
            carried: false,
            wall_rate: 10.0,
            wall_target: 0.2,
            ..Awake::default()
        };
        for _ in 0..60 {
            frame(&mut g);
        }
        let at = frame(&mut g).holder.expect("a pushed gun is posed");
        assert!((at.origin.z - 0.2).abs() < 0.01);
        g.wall_target = 0.0;
        let mut last = None;
        for _ in 0..240 {
            let posed = frame(&mut g);
            if posed.at_rest {
                break;
            }
            last = posed.holder.or(last);
        }
        assert!(last.expect("a last pose").origin.z.abs() < 1e-6);
        assert!(frame(&mut g).at_rest);
    }
}
