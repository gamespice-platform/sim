//! fc-weapons' `AwReloadSequence` once composed: the hands, the bolt, the drum, the feed cover and every carried
//! part at a share of the reload. The script composes a reload once and hands its keys over; everything it asks of
//! them in a frame is answered here, in its order and precision (`Vector2` spans round to `f32`, floats stay `f64`).

use gs_sim_math::{Vec3, Xform, clampf, maxf};

use crate::{Key, deg_to_rad, euler_yxz, keys_from_rows, lerp_v, sample_field};

/// `AwReloadSequence.CARRY`.
const CARRY: Vec3 = Vec3::new(0.0, 0.035, 0.0);
/// `AwReloadTubes.STEP`: degrees between two chambers.
const STEP: f64 = 60.0;
/// `AwFeedCover.SHUT_BY`: the share of `slap` the cover is shut by.
const SHUT_BY: f64 = 0.8;

/// Floats in [`Sequence::from_rows`]'s head, a phase and a segment.
pub const HEAD: usize = 27;
pub const PHASE: usize = 3;
pub const SEGMENT: usize = 19;
/// Floats in [`Sequence::frame`]'s answer.
pub const FRAME: usize = 13;

fn is_equal_approx(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < maxf(0.00001 * a.abs(), 0.00001)
}

/// The script's `smoothstep(from, to, x)`.
pub(crate) fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    if is_equal_approx(from, to) {
        if from <= to {
            return if x <= from { 0.0 } else { 1.0 };
        }
        return if x <= to { 1.0 } else { 0.0 };
    }
    let s = clampf((x - from) / (to - from), 0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// What a phase means to the samplers; the script sends the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Other,
    /// `charge_back`, `slide_back`.
    Charge,
    /// `MAGAZINE_HOLDS`: the hand has the magazine.
    Holds,
    BoltUp,
    BoltBack,
    BoltFwd,
    BoltDown,
    Return,
    CoverOpen,
    Slap,
}

impl Kind {
    fn of(code: f64) -> Self {
        match code as i64 {
            1 => Self::Charge,
            2 => Self::Holds,
            3 => Self::BoltUp,
            4 => Self::BoltBack,
            5 => Self::BoltFwd,
            6 => Self::BoltDown,
            7 => Self::Return,
            8 => Self::CoverOpen,
            9 => Self::Slap,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Phase {
    kind: Kind,
    t0: f64,
    t1: f64,
}

/// How a part moves through one segment: `props_at`'s match, by the number the script sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Still,
    Hand,
    Rhand,
    At,
    Line,
    Drum,
    From,
    Into,
    Fall,
    Drop,
    Eject,
}

impl Mode {
    fn of(code: f64) -> Self {
        match code as i64 {
            1 => Self::Hand,
            2 => Self::Rhand,
            3 => Self::At,
            4 => Self::Line,
            5 => Self::Drum,
            6 => Self::From,
            7 => Self::Into,
            8 => Self::Fall,
            9 => Self::Drop,
            10 => Self::Eject,
            _ => Self::Still,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Segment {
    prop: usize,
    t0: f64,
    t1: f64,
    mode: Mode,
    a: Vec3,
    index: i64,
    turn: Option<(Vec3, Vec3)>,
    end: Option<Vec3>,
}

/// One carried part of the reload.
#[derive(Clone, Copy, Debug)]
struct Prop {
    own: bool,
    size: f64,
}

/// A part in sight: where (Aim space) and its turn in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    pub at: Vec3,
    pub turn: Vec3,
}

/// A composed reload.
#[derive(Clone, Debug, Default)]
pub struct Sequence {
    bolt: bool,
    magazine: bool,
    out: Option<(f64, f64)>,
    drum: Option<(f64, f64)>,
    grip: Vec3,
    right: Vec3,
    to_aim: Xform,
    phases: Vec<Phase>,
    left_keys: Vec<Key>,
    right_keys: Vec<Key>,
    drum_keys: Vec<(f64, f64)>,
    props: Vec<Prop>,
    segments: Vec<Segment>,
}

fn vec3(r: &[f64]) -> Vec3 {
    Vec3::new(r[0] as f32, r[1] as f32, r[2] as f32)
}

/// The packed tables of a composed reload, as the script sends them.
#[derive(Clone, Copy, Debug)]
pub struct Rows<'a> {
    /// `bolt, magazine, has_out, out0, out1, has_drum, axis.x, axis.y`, then `grip`, `right`, `to_aim`'s rows and
    /// origin, and one spare.
    pub head: &'a [f64],
    /// `kind, t0, t1` a phase.
    pub phases: &'a [f64],
    /// [`crate::KEY_STRIDE`] floats a key.
    pub left: &'a [f64],
    pub right: &'a [f64],
    /// `t, degrees` a key.
    pub drum: &'a [f64],
    /// `own, size` a part.
    pub props: &'a [f64],
    /// `prop, t0, t1, mode, a (3), index, has_turn, turn0 (3), turn1 (3), has_end, end (3)`.
    pub segments: &'a [f64],
}

impl Sequence {
    /// The sequence the rows describe; `None` when one is not whole.
    pub fn from_rows(rows: &Rows) -> Option<Self> {
        let h = rows.head;
        let whole = |r: &[f64], n: usize| r.len().is_multiple_of(n);
        if h.len() != HEAD
            || !whole(rows.phases, PHASE)
            || !whole(rows.left, crate::KEY_STRIDE)
            || !whole(rows.right, crate::KEY_STRIDE)
            || !whole(rows.drum, 2)
            || !whole(rows.props, 2)
            || !whole(rows.segments, SEGMENT)
        {
            return None;
        }
        let props: Vec<Prop> = rows
            .props
            .as_chunks::<2>()
            .0
            .iter()
            .map(|r| Prop {
                own: r[0] != 0.0,
                size: r[1],
            })
            .collect();
        let segments: Vec<Segment> = rows
            .segments
            .as_chunks::<SEGMENT>()
            .0
            .iter()
            .map(|r| Segment {
                prop: r[0] as usize,
                t0: r[1],
                t1: r[2],
                mode: Mode::of(r[3]),
                a: vec3(&r[4..7]),
                index: r[7] as i64,
                turn: (r[8] != 0.0).then(|| (vec3(&r[9..12]), vec3(&r[12..15]))),
                end: (r[15] != 0.0).then(|| vec3(&r[16..19])),
            })
            .collect();
        if segments.iter().any(|s| s.prop >= props.len()) {
            return None;
        }
        Some(Self {
            bolt: h[0] != 0.0,
            magazine: h[1] != 0.0,
            out: (h[2] != 0.0).then_some((h[3], h[4])),
            drum: (h[5] != 0.0).then_some((h[6], h[7])),
            grip: vec3(&h[8..11]),
            right: vec3(&h[11..14]),
            to_aim: Xform {
                rows: [vec3(&h[14..17]), vec3(&h[17..20]), vec3(&h[20..23])],
                origin: vec3(&h[23..26]),
            },
            phases: rows
                .phases
                .as_chunks::<PHASE>()
                .0
                .iter()
                .map(|r| Phase {
                    kind: Kind::of(r[0]),
                    t0: r[1],
                    t1: r[2],
                })
                .collect(),
            left_keys: keys_from_rows(rows.left),
            right_keys: keys_from_rows(rows.right),
            drum_keys: rows
                .drum
                .as_chunks::<2>()
                .0
                .iter()
                .map(|r| (r[0], r[1]))
                .collect(),
            props,
            segments,
        })
    }

    /// `left_hand`: the support hand in Aim space.
    pub fn left_hand(&self, f: f64) -> Vec3 {
        sample_field(&self.left_keys, f, false)
    }

    /// `right_offset`: the firing hand's offset from its grip.
    pub fn right_offset(&self, f: f64) -> Vec3 {
        sample_field(&self.right_keys, f, false)
    }

    /// `holds_magazine`.
    pub fn holds_magazine(&self, f: f64) -> bool {
        self.magazine
            && self
                .phases
                .iter()
                .find(|p| f >= p.t0 && f < p.t1)
                .is_some_and(|p| p.kind == Kind::Holds)
    }

    /// `own_magazine_out`.
    pub fn own_magazine_out(&self, f: f64) -> bool {
        self.out.is_some_and(|(from, to)| f >= from && f < to)
    }

    /// `_span`, a `Vector2` in the script: rounded to `f32`; (-1, -1) without the phase.
    fn span(&self, kind: Kind) -> (f64, f64) {
        self.phases
            .iter()
            .find(|p| p.kind == kind)
            .map_or((-1.0, -1.0), |p| (p.t0 as f32 as f64, p.t1 as f32 as f64))
    }

    /// `bolt_back`.
    pub fn bolt_back(&self, f: f64) -> f64 {
        for (i, p) in self.phases.iter().enumerate() {
            if p.kind != Kind::Charge {
                continue;
            }
            if f >= p.t0 && f < p.t1 {
                return smoothstep(p.t0, p.t1, f);
            }
            if f >= p.t1
                && let Some(next) = self.phases.get(i + 1)
            {
                let release = p.t1 + (next.t1 - p.t1) * 0.25;
                if f < release {
                    return 1.0 - smoothstep(p.t1, maxf(release, p.t1 + 0.0001), f);
                }
            }
        }
        0.0
    }

    /// `handle_reach`.
    pub fn handle_reach(&self, f: f64) -> f64 {
        if !self.bolt {
            return 0.0;
        }
        smoothstep(0.0, self.span(Kind::BoltUp).0, f)
            * (1.0 - smoothstep(self.span(Kind::BoltDown).1, self.span(Kind::Return).1, f))
    }

    /// `bolt_stroke`: (lift, back).
    pub fn bolt_stroke(&self, f: f64) -> (f64, f64) {
        if !self.bolt {
            return (-1.0, self.bolt_back(f));
        }
        let up = self.span(Kind::BoltUp);
        let back = self.span(Kind::BoltBack);
        let fwd = self.span(Kind::BoltFwd);
        let down = self.span(Kind::BoltDown);
        let missing = up.0 < 0.0 || back.0 < 0.0 || fwd.0 < 0.0 || down.0 < 0.0;
        if missing || f < up.0 || f >= down.1 {
            return (0.0, 0.0);
        }
        if f < up.1 {
            return (smoothstep(up.0, up.1, f), 0.0);
        }
        if f < back.1 {
            return (1.0, smoothstep(back.0, back.1, f));
        }
        if f < fwd.0 {
            return (1.0, 1.0);
        }
        if f < fwd.1 {
            return (1.0, 1.0 - smoothstep(fwd.0, fwd.1, f));
        }
        (1.0 - smoothstep(down.0, down.1, f), 0.0)
    }

    /// `AwReloadTubes.drum_angle`, degrees.
    pub fn drum_angle(&self, f: f64) -> f64 {
        let (mut from, mut at) = (0.0, 0.0);
        for &(t, degrees) in &self.drum_keys {
            if f < t {
                return at + (degrees - at) * smoothstep(from, t, f);
            }
            from = t;
            at = degrees;
        }
        if f >= 1.0 { 0.0 } else { at }
    }

    /// `AwReloadTubes.on_drum`: a gun point on chamber `k` as the drum stands, in Aim space.
    fn on_drum(&self, at: Vec3, k: i64, f: f64) -> Vec3 {
        let mut at = at;
        if let Some((x, y)) = self.drum {
            let pivot = Vec3::new(x as f32, y as f32, at.z);
            let angle = deg_to_rad(self.drum_angle(f) - STEP * k as f64) as f32;
            let spin = Xform::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), angle);
            at = pivot + spin.basis_xform(at - pivot);
        }
        self.to_aim.xform(at)
    }

    /// `AwFeedCover.share_at`: how far open the feed cover stands.
    pub fn cover(&self, f: f64) -> f64 {
        if f <= 0.0 || f >= 1.0 {
            return 0.0;
        }
        let rise = self.span(Kind::CoverOpen);
        let fall = self.span(Kind::Slap);
        if rise.0 < 0.0 || fall.0 < 0.0 || f <= rise.0 {
            return 0.0;
        }
        if f < fall.0 {
            return smoothstep(rise.0, rise.1, f);
        }
        1.0 - smoothstep(fall.0, fall.0 + (fall.1 - fall.0) * SHUT_BY, f)
    }

    fn segment(
        &self,
        s: &Segment,
        f: f64,
        left: &mut dyn FnMut(f64) -> Vec3,
        right: &mut dyn FnMut(f64) -> Vec3,
    ) -> Placed {
        let u = (f - s.t0) / (s.t1 - s.t0);
        let eased = u * u * (3.0 - 2.0 * u);
        let v = |x: f64, y: f64, z: f64| Vec3::new(x as f32, y as f32, z as f32);
        let to = |weight: f64| s.end.map_or(s.a, |end| lerp_v(s.a, end, weight));
        let mut p = Placed::default();
        match s.mode {
            Mode::Still => {}
            Mode::Hand => p.at = left(f) + CARRY + to(eased),
            Mode::Rhand => p.at = self.grip + right(f) + CARRY,
            Mode::At => p.at = s.a,
            Mode::Line => p.at = to(eased),
            Mode::Drum => p.at = self.on_drum(s.a, s.index, f),
            Mode::From => {
                p.at = left(f)
                    + CARRY
                    + (s.a - left(s.t0) - CARRY).scale(1.0 - eased);
            }
            Mode::Into => p.at = lerp_v(left(f) + CARRY, s.a, eased),
            Mode::Fall => {
                p.at = s.a + v(0.0, -0.45 * u * u - 0.03 * u, 0.03 * u);
                p.turn = v(-40.0 * u, 0.0, 12.0 * u);
            }
            Mode::Drop => {
                p.at = left(s.t0) + CARRY + v(0.0, -0.55 * u * u - 0.04 * u, 0.05 * u);
                p.turn = v(-55.0 * u * u, 8.0 * u, 18.0 * u);
            }
            Mode::Eject => {
                let i = s.index;
                let spread = (i % 3 - 1) as f64 * 0.015;
                p.at = s.a
                    + self.right.scale(0.10 * u + spread)
                    + v(0.0, 0.07 * u - 0.40 * u * u, 0.02 * u + spread);
                p.turn = v(0.0, 300.0 * u, 540.0 * u + 37.0 * i as f64);
            }
        }
        if let Some((from, to)) = s.turn {
            p.turn = p.turn + lerp_v(from, to, eased);
        }
        p
    }

    /// Whether part `i` is the gun's own magazine.
    pub fn is_own(&self, i: usize) -> bool {
        self.props.get(i).is_some_and(|prop| prop.own)
    }

    /// `props_at`: every part at `f`, `None` out of sight.
    pub fn props_at(&self, f: f64) -> Vec<Option<Placed>> {
        self.props_through(f, &mut |t| self.left_hand(t), &mut |t| self.right_offset(t))
    }

    /// `props_at` with the hands where `left` and `right` say: a game's sequence may move them.
    pub fn props_through(
        &self,
        f: f64,
        left: &mut dyn FnMut(f64) -> Vec3,
        right: &mut dyn FnMut(f64) -> Vec3,
    ) -> Vec<Option<Placed>> {
        let mut out = vec![None; self.props.len()];
        for s in &self.segments {
            if out[s.prop].is_some() || f < s.t0 || f >= s.t1 || s.t1 <= s.t0 {
                continue;
            }
            out[s.prop] = Some(self.segment(s, f, left, right));
        }
        out
    }

    /// `AwReloadProps.show_at`'s transforms: every part at `f` in the holder's space, `None` out of sight. A part
    /// that is the gun's own magazine (`own` given) keeps its size and sits on `own`, its rest about its middle.
    pub fn placed(
        &self,
        f: f64,
        to_holder: &Xform,
        size: f64,
        own: Option<&Xform>,
    ) -> Vec<Option<Xform>> {
        self.props_at(f)
            .into_iter()
            .zip(&self.props)
            .map(|(placed, prop)| {
                let p = placed?;
                let rows = euler_yxz(p.turn.scale(std::f64::consts::PI / 180.0));
                let origin = to_holder.xform(p.at);
                if let (true, Some(own)) = (prop.own, own) {
                    return Some(Xform { rows, origin }.mul(own));
                }
                let s = Vec3::new(1.0, 1.0, 1.0).scale(size).scale(prop.size).x as f64;
                Some(Xform {
                    rows: rows.map(|row| row.scale(s)),
                    origin,
                })
            })
            .collect()
    }

    /// What a frame asks of the reload: `left_hand`, `right_offset`, `bolt_stroke`, `handle_reach`,
    /// `holds_magazine`, `own_magazine_out`, `drum_angle`, `cover`.
    pub fn frame(&self, f: f64) -> [f64; FRAME] {
        let (l, r) = (self.left_hand(f), self.right_offset(f));
        let (lift, back) = self.bolt_stroke(f);
        [
            l.x as f64,
            l.y as f64,
            l.z as f64,
            r.x as f64,
            r.y as f64,
            r.z as f64,
            lift,
            back,
            self.handle_reach(f),
            f64::from(self.holds_magazine(f)),
            f64::from(self.own_magazine_out(f)),
            self.drum_angle(f),
            self.cover(f),
        ]
    }
}

/// The share of its sequence a watched reload stands at `time` seconds in, of `period`: a one-round sequence
/// repeats, a whole one holds just short of its end until the reload is over.
pub fn watched_share(time: f64, period: f64, per_round: bool) -> f64 {
    if period <= 0.0 {
        return 0.0;
    }
    let f = maxf(time / period, 0.0);
    if per_round { f.fract() } else { f.min(0.999) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IDENTITY;

    fn head(bolt: bool, magazine: bool) -> Vec<f64> {
        let mut h = vec![0.0; HEAD];
        h[0] = f64::from(bolt);
        h[1] = f64::from(magazine);
        (h[2], h[3], h[4]) = (1.0, 0.2, 0.6);
        h[11] = 1.0;
        (h[14], h[18], h[22]) = (1.0, 1.0, 1.0);
        h
    }

    fn sequence(head: &[f64], phases: &[f64], props: &[f64], segments: &[f64]) -> Sequence {
        let keys = [
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, //
            0.5, 0.1, -0.2, 0.0, 0.0, 0.0, 0.0, //
            1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        Sequence::from_rows(&Rows {
            head,
            phases,
            left: &keys,
            right: &keys,
            drum: &[0.5, 60.0, 0.75, 0.0],
            props,
            segments,
        })
        .expect("whole rows")
    }

    #[test]
    fn a_short_row_is_refused() {
        let h = head(false, false);
        let mut rows = Rows {
            head: &h[1..],
            phases: &[],
            left: &[],
            right: &[],
            drum: &[],
            props: &[],
            segments: &[],
        };
        assert!(Sequence::from_rows(&rows).is_none());
        rows.head = &h;
        assert!(Sequence::from_rows(&rows).is_some());
        // A segment of a part that is not there.
        let orphan = [0.0; SEGMENT];
        rows.segments = &orphan;
        assert!(Sequence::from_rows(&rows).is_none());
    }

    #[test]
    fn the_magazine_is_held_only_in_its_phases() {
        let phases = [0.0, 0.0, 0.2, 2.0, 0.2, 0.6, 1.0, 0.6, 0.8, 0.0, 0.8, 1.0];
        let s = sequence(&head(false, true), &phases, &[], &[]);
        assert!(!s.holds_magazine(0.1) && s.holds_magazine(0.2) && !s.holds_magazine(0.6));
        assert!(!s.own_magazine_out(0.1) && s.own_magazine_out(0.3) && !s.own_magazine_out(0.6));
        // Drawn back, let go, home by a quarter of the next phase.
        assert_eq!(s.bolt_stroke(0.6), (-1.0, 0.0));
        assert!((s.bolt_back(0.7) - 0.5).abs() < 1e-9);
        assert!(s.bolt_back(0.81) > 0.5 && s.bolt_back(0.86) == 0.0);
        assert_eq!(s.handle_reach(0.5), 0.0);
    }

    #[test]
    fn a_bolt_lifts_draws_waits_and_runs_home() {
        let phases = [
            3.0, 0.1, 0.2, 4.0, 0.2, 0.3, 0.0, 0.3, 0.6, 5.0, 0.6, 0.7, 6.0, 0.7, 0.8, 7.0, 0.8,
            1.0,
        ];
        let s = sequence(&head(true, false), &phases, &[], &[]);
        assert_eq!(s.bolt_stroke(0.05), (0.0, 0.0));
        assert_eq!(s.bolt_stroke(0.5), (1.0, 1.0));
        assert_eq!(s.bolt_stroke(0.9), (0.0, 0.0));
        assert!(s.handle_reach(0.5) == 1.0 && s.handle_reach(1.0) == 0.0);
    }

    #[test]
    fn the_drum_turns_between_its_keys_and_rests_at_the_end() {
        let s = sequence(&head(false, false), &[], &[], &[]);
        assert_eq!(s.drum_angle(0.25), 30.0);
        assert_eq!(s.drum_angle(0.5), 60.0);
        assert_eq!(s.drum_angle(1.0), 0.0);
    }

    #[test]
    fn a_watched_round_repeats_and_a_whole_reload_holds() {
        assert_eq!(watched_share(0.75, 0.5, true), 0.5);
        assert_eq!(watched_share(0.75, 0.5, false), 0.999);
        assert_eq!(watched_share(0.25, 0.5, false), 0.5);
        assert_eq!(watched_share(1.0, 0.0, true), 0.0);
    }

    #[test]
    fn a_part_shows_in_its_own_segments() {
        let mut seg = vec![0.0; SEGMENT * 2];
        (seg[1], seg[2], seg[3], seg[5]) = (0.0, 0.5, 3.0, 0.25);
        (seg[SEGMENT], seg[SEGMENT + 1], seg[SEGMENT + 2]) = (1.0, 0.5, 1.0);
        seg[SEGMENT + 3] = 10.0;
        let s = sequence(&head(false, false), &[], &[0.0, 2.0, 1.0, 1.0], &seg);
        let early = s.placed(0.25, &Xform::IDENTITY, 0.5, None);
        let part = early[0].expect("in sight");
        assert_eq!(part.origin, Vec3::new(0.0, 0.25, 0.0));
        assert_eq!(part.rows, IDENTITY);
        assert!(early[1].is_none());
        let late = s.placed(0.75, &Xform::IDENTITY, 0.5, Some(&Xform::IDENTITY));
        assert!(late[0].is_none() && late[1].is_some());
    }
}
