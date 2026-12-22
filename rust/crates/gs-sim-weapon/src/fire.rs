//! One use of a hitscan weapon whole: `GSWeaponHitscan._use`'s cone, recoil, pellets, bloom and the cone after it,
//! in the script's order, over the kernels each step already has.

use crate::shot::{Kick, Recoil, RecoilState, Shot, offset_direction, recoil, scatter};
use crate::{Frame, Posture, State, Tuning, spread_with};
use gs_sim_math::Vec3;

/// What a use answers besides its pellets.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fired {
    /// The cone the pellets were scattered in.
    pub spread: f64,
    /// The cone after the use's bloom (the behaviour's `_shown`).
    pub shown: f64,
    /// The outcome's view kick; zero with no recoil rules.
    pub view: (f32, f32),
    /// The use's direction turned by the recoil's bullet offset.
    pub direction: Vec3,
}

/// The use at `p` of a weapon with tuning `t`: `shot`'s spread and direction are filled here (its direction comes in as
/// the use's aim), the pellets go into `out`, and `s` and `rs` (untouched with no `rules`) are left as the script does.
#[allow(clippy::too_many_arguments)]
pub fn fire(
    t: &Tuning,
    p: &Posture,
    frame: &Frame,
    rules: Option<&Recoil>,
    s: &mut State,
    rs: &mut RecoilState,
    shot: &mut Shot,
    out: &mut Vec<Vec3>,
) -> Fired {
    shot.spread = spread_with(t, p, frame, s);
    let mut kick = Kick::default();
    if let Some(r) = rules {
        kick = recoil(r, p, rs);
        shot.direction = offset_direction(shot.direction, kick.offset.0, kick.offset.1);
    }
    scatter(shot, out);
    if t.bloom > 0.0 {
        let grown = s.bloom.unwrap_or(0.0) + t.bloom;
        s.bloom = Some(if grown < t.bloom_max {
            grown
        } else {
            t.bloom_max
        });
    }
    s.since = Some(0);
    let shown = spread_with(t, p, frame, s);
    s.now = Some(shown);
    Fired {
        spread: shot.spread,
        shown,
        view: kick.view,
        direction: shot.direction,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TUNING_LEN;
    use crate::shot::RECOIL_LEN;

    fn tuning(bloom: f64) -> Tuning {
        let mut row = [0.0; TUNING_LEN];
        row[0] = 0.8;
        row[1] = 2.0;
        row[2] = 6.0;
        row[5] = bloom;
        row[6] = 1.0;
        row[7] = 0.05;
        Tuning::from_row(&row).expect("a whole row")
    }

    fn posture(tick: f64) -> Posture {
        Posture::from_row(&[3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, tick, -1000.0]).expect("a whole row")
    }

    fn rules() -> Recoil {
        let mut row = [1.0; RECOIL_LEN];
        row[0] = 66.0;
        row[1] = 0.4;
        row[9] = 77.0;
        Recoil::from_row(&row).expect("a whole row")
    }

    /// A burst through `fire` against the same burst through the single kernels.
    #[test]
    fn a_burst_is_the_single_kernels_in_order() {
        let frame = Frame::default();
        let r = rules();
        for bloom in [0.0, 0.3] {
            let t = tuning(bloom);
            let (mut s, mut rs) = (State::default(), RecoilState::default());
            let (mut s2, mut rs2) = (s, rs);
            let (mut got, mut want) = (Vec::new(), Vec::new());
            for n in 0..12_i64 {
                let p = posture((100 + n * 7) as f64);
                let aim = Vec3::new(0.0, 0.0, -1.0);
                let mut shot = Shot {
                    direction: aim,
                    entity: 5,
                    tick: 100 + n * 7,
                    pellet_count: 1 + n % 3,
                    ..Shot::default()
                };
                let mut single = shot;
                let f = fire(
                    &t,
                    &p,
                    &frame,
                    Some(&r),
                    &mut s,
                    &mut rs,
                    &mut shot,
                    &mut got,
                );
                single.spread = spread_with(&t, &p, &frame, &s2);
                let kick = recoil(&r, &p, &mut rs2);
                single.direction = offset_direction(aim, kick.offset.0, kick.offset.1);
                scatter(&single, &mut want);
                if bloom > 0.0 {
                    s2.bloom = Some((s2.bloom.unwrap_or(0.0) + bloom).min(1.0));
                }
                s2.since = Some(0);
                s2.now = Some(spread_with(&t, &p, &frame, &s2));
                assert_eq!(
                    (f.spread, f.view, f.direction),
                    (single.spread, kick.view, single.direction)
                );
                assert_eq!(Some(f.shown), s2.now);
                assert_eq!((s, rs), (s2, rs2));
                assert_eq!(got, want);
            }
            assert_eq!(s.bloom, (bloom > 0.0).then_some(1.0));
        }
    }

    #[test]
    fn no_rules_leave_the_recoil_and_the_aim_alone() {
        let (mut s, mut rs) = (State::default(), RecoilState::default());
        let mut shot = Shot {
            direction: Vec3::new(1.0, 0.0, 0.0),
            pellet_count: 2,
            ..Shot::default()
        };
        let mut out = Vec::new();
        let f = fire(
            &tuning(0.3),
            &posture(9.0),
            &Frame::default(),
            None,
            &mut s,
            &mut rs,
            &mut shot,
            &mut out,
        );
        assert_eq!(rs, RecoilState::default());
        assert_eq!(f.direction, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(f.view, (0.0, 0.0));
        assert_eq!(out.len(), 2);
    }
}
