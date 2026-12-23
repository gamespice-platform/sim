//! Where a hitscan shot's shooter was shown its targets: the pair of snapshot ticks its command named for one target, or
//! for the room, blended or run on as the client drew it, else the server's own ring at the view tick. Fatal Contact's
//! `fc_net_bridge_link.gd` `_shot_source`, `shot_feet` and `shot_crouch`, `fc_net_bridge_world.gd` `_target_source` and
//! `_judged_ease` and `fc_game.gd` `unlag_position_between` and `unlag_crouch_between`, in the script's order and precision.

use crate::Rings;

/// How far past a pair's ends the view tick may lie, and how far before the older one a stalled frame puts it.
const SLACK: f64 = 0.2;
const STALL: f64 = 1.0;

/// How a target was stood, or what was refused on the way: what the game counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Target,
    TargetAhead,
    TargetHeld,
    Bracket,
    Eased,
    RefusedEase,
    Held,
    RefusedSpan,
    RefusedView,
    Ring,
    Unrecorded,
}

/// The game's name for each [`How`], in its order.
pub const KEYS: [&str; 11] = [
    "target",
    "target_ahead",
    "target_held",
    "bracket",
    "eased",
    "refused_ease",
    "held",
    "refused_span",
    "refused_view",
    "ring",
    "unrecorded",
];

/// The counts of one shot, and the one counted last.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tally {
    pub counts: [i64; KEYS.len()],
    pub last: Option<How>,
}

impl Tally {
    fn add(&mut self, how: How) {
        self.counts[how as usize] += 1;
        self.last = Some(how);
    }
}

/// What the shooter's command said of its view (`FcPlayerNet.last_view_*`).
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub tick: i64,
    pub targets_tick: i64,
    pub back: i64,
    pub span: i64,
    pub base: i64,
}

/// The widest pair and largest ease taken (0: any), and how many ticks a target is run on past its newer sample.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    pub max_span: i64,
    pub ease_max: f64,
    pub max_ahead: f64,
}

/// One target's own pair of snapshot ticks and the resume ease it was drawn off them by.
#[derive(Clone, Copy, Debug)]
pub struct Named {
    pub older: i64,
    pub newer: i64,
    pub ease: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Source {
    older: i64,
    newer: i64,
    at: f64,
    ahead: bool,
    ease: [f32; 3],
}

impl Limits {
    fn too_wide(&self, span: i64) -> bool {
        self.max_span > 0 && span > self.max_span
    }

    fn judged(&self, ease: [f32; 3], tally: &mut Tally) -> [f32; 3] {
        if ease == [0.0; 3] {
            return ease;
        }
        let length = (ease[0] * ease[0] + ease[1] * ease[1] + ease[2] * ease[2]).sqrt();
        if self.ease_max > 0.0 && f64::from(length) > self.ease_max {
            tally.add(How::RefusedEase);
            return [0.0; 3];
        }
        tally.add(How::Eased);
        ease
    }

    fn own(&self, named: &Named, view_tick: f64, tally: &mut Tally) -> Option<Source> {
        let (older, newer) = (named.older as f64, named.newer as f64);
        let span = named.newer - named.older;
        if span <= 0 || self.too_wide(span) {
            tally.add(How::RefusedSpan);
            return None;
        }
        if view_tick < older - STALL - SLACK {
            tally.add(How::RefusedView);
            return None;
        }
        let (how, at) = if view_tick <= newer + SLACK {
            (How::Target, view_tick.clamp(older, newer))
        } else if view_tick - newer > self.max_ahead {
            (How::TargetHeld, newer)
        } else {
            (How::TargetAhead, view_tick)
        };
        tally.add(how);
        Some(Source {
            older: named.older,
            newer: named.newer,
            at,
            ahead: how == How::TargetAhead,
            ease: self.judged(named.ease, tally),
        })
    }

    fn source(
        &self,
        view: &View,
        named: Option<&Named>,
        view_tick: f64,
        tally: &mut Tally,
    ) -> Option<Source> {
        if let Some(named) = named {
            if view.base >= 0 || view.targets_tick == view.tick {
                return self.own(named, view_tick, tally);
            }
            // A repeated command: its pairs no longer name what was drawn.
            tally.add(How::Held);
        }
        if view.back < 0 {
            return None;
        }
        let base = if view.base >= 0 { view.base } else { view.tick };
        let older = base - view.back;
        if view.span < 0 || self.too_wide(view.span) {
            tally.add(How::RefusedSpan);
            return None;
        }
        let newer = older + view.span;
        let (lo, hi) = (older as f64, newer as f64);
        if view_tick < lo - STALL - SLACK || view_tick > hi + SLACK {
            return None;
        }
        tally.add(How::Bracket);
        Some(Source {
            older,
            newer,
            at: view_tick.clamp(lo, hi),
            ahead: false,
            ease: [0.0; 3],
        })
    }
}

fn each(f: impl Fn(usize) -> f32) -> [f32; 3] {
    [f(0), f(1), f(2)]
}

impl Rings {
    /// Where the shooter of a shot at `view_tick` saw player `id`, and its crouch (-1: not recorded); None when nothing is
    /// recorded there. `view` is None for a shooter whose command said nothing, `snap` is what the wire makes of a position.
    pub fn shown(
        &self,
        id: i64,
        view_tick: f64,
        said: (Option<&View>, Option<&Named>),
        limits: &Limits,
        snap: impl Fn([f32; 3]) -> [f32; 3],
        tally: &mut Tally,
    ) -> Option<([f32; 3], f64)> {
        let source = said
            .0
            .and_then(|view| limits.source(view, said.1, view_tick, tally));
        let mut crouch = -1.0;
        let mut feet = None;
        if let Some(source) = &source {
            feet = self.feet_between(id, source, snap);
            if feet.is_some() {
                crouch = self.crouch_between(id, source);
            }
        }
        if feet.is_none() {
            feet = self.position_at(id, view_tick);
            tally.add(if feet.is_some() {
                How::Ring
            } else {
                How::Unrecorded
            });
        }
        let feet = feet?;
        if crouch < 0.0 {
            crouch = self.crouch_at(id, view_tick);
        }
        Some((feet, crouch))
    }

    fn feet_between(
        &self,
        id: i64,
        s: &Source,
        snap: impl Fn([f32; 3]) -> [f32; 3],
    ) -> Option<[f32; 3]> {
        let a = snap(self.position_at(id, s.older as f64)?);
        let b = snap(self.position_at(id, s.newer as f64)?);
        if s.ahead {
            // The line through its two newest samples.
            let (over, on) = ((s.newer - s.older) as f32, (s.at - s.newer as f64) as f32);
            return Some(each(|i| b[i] + (b[i] - a[i]) / over * on + s.ease[i]));
        }
        if s.newer <= s.older {
            return Some(each(|i| a[i] + s.ease[i]));
        }
        let w = s.weight() as f32;
        Some(each(|i| a[i] + (b[i] - a[i]) * w + s.ease[i]))
    }

    fn crouch_between(&self, id: i64, s: &Source) -> f64 {
        let a = self.crouch_at(id, s.older as f64);
        let b = self.crouch_at(id, s.newer as f64);
        if a < 0.0 || b < 0.0 {
            return -1.0;
        }
        if s.newer <= s.older {
            return a;
        }
        a + (b - a) * s.weight()
    }
}

impl Source {
    fn weight(&self) -> f64 {
        ((self.at - self.older as f64) / (self.newer - self.older) as f64).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: View = View {
        tick: 20,
        targets_tick: 20,
        back: 4,
        span: 2,
        base: -1,
    };
    const LIMITS: Limits = Limits {
        max_span: 8,
        ease_max: 1.0,
        max_ahead: 3.0,
    };

    fn rings() -> Rings {
        let mut r = Rings::new(32);
        for t in 0..=20 {
            r.record(t, 1, [t as f32, 0.0, 0.0], t as f32 / 20.0, 10.0);
        }
        r
    }

    fn named(older: i64, newer: i64) -> Named {
        Named {
            older,
            newer,
            ease: [0.0; 3],
        }
    }

    fn ask(view: Option<&View>, own: Option<&Named>, at: f64) -> (Option<[f32; 3]>, f64, Tally) {
        let mut tally = Tally::default();
        let got = rings().shown(1, at, (view, own), &LIMITS, |p| p, &mut tally);
        (got.map(|g| g.0), got.map_or(-2.0, |g| g.1), tally)
    }

    #[test]
    fn a_shooter_who_said_nothing_gets_the_ring() {
        let (feet, crouch, tally) = ask(None, None, 10.5);
        assert_eq!(feet, Some([10.5, 0.0, 0.0]));
        assert!((crouch - 0.525).abs() < 1e-6);
        assert_eq!(tally.last, Some(How::Ring));
        assert_eq!(tally.counts.iter().sum::<i64>(), 1);
        let (feet, _, tally) = ask(None, None, 40.0);
        assert_eq!(feet, None);
        assert_eq!(tally.last, Some(How::Unrecorded));
    }

    #[test]
    fn the_rooms_pair_is_blended_and_clamped() {
        assert_eq!(ask(Some(&VIEW), None, 17.0).0, Some([17.0, 0.0, 0.0]));
        let (feet, _, tally) = ask(Some(&VIEW), None, 15.0);
        assert_eq!(feet, Some([16.0, 0.0, 0.0]));
        assert_eq!(tally.last, Some(How::Bracket));
        // Outside it the ring answers, uncounted as a refusal.
        let (feet, _, tally) = ask(Some(&VIEW), None, 12.0);
        assert_eq!(feet, Some([12.0, 0.0, 0.0]));
        assert_eq!(tally.counts.iter().sum::<i64>(), 1);
    }

    #[test]
    fn a_targets_own_pair_wins_and_runs_ahead() {
        let own = named(8, 12);
        assert_eq!(ask(Some(&VIEW), Some(&own), 10.0).2.last, Some(How::Target));
        let (feet, crouch, tally) = ask(Some(&VIEW), Some(&own), 14.0);
        assert_eq!(feet, Some([14.0, 0.0, 0.0]));
        assert!((crouch - 0.6).abs() < 1e-6);
        assert_eq!(tally.last, Some(How::TargetAhead));
        let (feet, _, tally) = ask(Some(&VIEW), Some(&own), 16.0);
        assert_eq!(feet, Some([12.0, 0.0, 0.0]));
        assert_eq!(tally.last, Some(How::TargetHeld));
    }

    #[test]
    fn a_refused_pair_goes_to_the_ring_not_the_rooms_pair() {
        for own in [named(12, 12), named(2, 12)] {
            let (feet, _, tally) = ask(Some(&VIEW), Some(&own), 17.5);
            assert_eq!(feet, Some([17.5, 0.0, 0.0]));
            assert_eq!(tally.counts[How::RefusedSpan as usize], 1);
            assert_eq!(tally.last, Some(How::Ring));
        }
        let tally = ask(Some(&VIEW), Some(&named(8, 12)), 6.0).2;
        assert_eq!(tally.counts[How::RefusedView as usize], 1);
    }

    #[test]
    fn a_repeated_command_falls_to_the_rooms_pair_unless_its_base_is_known() {
        let mut view = VIEW;
        view.targets_tick = 19;
        let own = named(8, 12);
        let tally = ask(Some(&view), Some(&own), 17.0).2;
        assert_eq!(tally.counts[How::Held as usize], 1);
        assert_eq!(tally.last, Some(How::Bracket));
        view.base = 20;
        let tally = ask(Some(&view), Some(&own), 10.0).2;
        assert_eq!(tally.last, Some(How::Target));
    }

    #[test]
    fn an_ease_is_added_up_to_its_limit() {
        let mut own = named(8, 12);
        own.ease = [0.0, 0.5, 0.0];
        let (feet, _, tally) = ask(Some(&VIEW), Some(&own), 10.0);
        assert_eq!(feet, Some([10.0, 0.5, 0.0]));
        assert_eq!(tally.last, Some(How::Eased));
        own.ease = [0.0, 1.5, 0.0];
        let (feet, _, tally) = ask(Some(&VIEW), Some(&own), 10.0);
        assert_eq!(feet, Some([10.0, 0.0, 0.0]));
        assert_eq!(tally.last, Some(How::RefusedEase));
    }

    #[test]
    fn keys_follow_the_order_of_how() {
        assert_eq!(KEYS[How::Unrecorded as usize], "unrecorded");
        assert_eq!(KEYS[How::RefusedSpan as usize], "refused_span");
        assert_eq!(KEYS[How::Bracket as usize], "bracket");
    }
}
