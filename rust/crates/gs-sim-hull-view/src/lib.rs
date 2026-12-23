//! Where every other player stood on a mover's screen, as gs-player-controller's
//! `GSPlayerHullView` answers it on a server: a ring of feet per player, one sample a tick, read
//! back between the two ticks the mover's command named.

use std::collections::HashMap;

use gs_sim_math::{Vec3, clampf, lerp_f32};

/// One player's feet by tick.
#[derive(Clone, Debug, Default)]
pub struct Ring {
    by_tick: HashMap<i64, Vec3>,
}

/// What a ring says about a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Feet(Vec3),
    /// A tick the ring does not hold.
    Miss,
    /// The two samples are further apart than anyone moves.
    Teleport,
}

impl Ring {
    /// Keeps `feet` at `tick` and drops the sample `capacity` ticks before it.
    pub fn record(&mut self, tick: i64, feet: Vec3, capacity: i64) {
        self.by_tick.insert(tick, feet);
        self.by_tick.remove(&(tick - capacity));
    }

    pub fn at(&self, tick: i64) -> Option<Vec3> {
        self.by_tick.get(&tick).copied()
    }

    /// The feet at `render`, blended between the samples at `older` and `newer`.
    pub fn between(&self, older: i64, newer: i64, render: f64, teleport_cut: f64) -> Answer {
        let (Some(a), Some(b)) = (self.at(older), self.at(newer)) else {
            return Answer::Miss;
        };
        if f64::from(a.distance_to(b)) > teleport_cut {
            return Answer::Teleport;
        }
        let alpha = if newer <= older {
            0.0
        } else {
            clampf((render - older as f64) / (newer - older) as f64, 0.0, 1.0)
        };
        let w = alpha as f32;
        Answer::Feet(Vec3::new(
            lerp_f32(a.x, b.x, w),
            lerp_f32(a.y, b.y, w),
            lerp_f32(a.z, b.z, w),
        ))
    }

    /// What `view` draws: its pair, or the two ticks around its moment when it names none.
    pub fn drawn(&self, view: &View, teleport_cut: f64) -> Answer {
        let (older, newer) = if view.older >= 0 {
            (view.older, view.older + view.span)
        } else {
            let low = view.render.floor() as i64;
            let whole = low as f64 >= view.render;
            (low, if whole { low } else { low + 1 })
        };
        self.between(older, newer, view.render, teleport_cut)
    }
}

/// The moment a mover saw: a fractional tick, and the snapshot pair it was drawn between
/// (`older` is -1 for none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub render: f64,
    pub older: i64,
    pub span: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feet(a: Answer) -> f32 {
        match a {
            Answer::Feet(v) => v.x,
            other => panic!("{other:?}"),
        }
    }

    fn ring() -> Ring {
        let mut r = Ring::default();
        for t in 0..10 {
            r.record(t, Vec3::new(t as f32, 0.0, 0.0), 6);
        }
        r
    }

    #[test]
    fn a_ring_keeps_its_capacity() {
        let r = ring();
        assert_eq!(r.at(3), None);
        assert_eq!(r.at(4).map(|v| v.x), Some(4.0));
        assert_eq!(r.at(10), None);
    }

    #[test]
    fn a_named_pair_is_blended_and_clamped() {
        let r = ring();
        assert_eq!(feet(r.between(4, 8, 5.0, 10.0)), 5.0);
        assert_eq!(feet(r.between(4, 8, 20.0, 10.0)), 8.0);
        assert_eq!(feet(r.between(6, 6, 7.0, 10.0)), 6.0);
    }

    #[test]
    fn no_pair_takes_the_ticks_around_the_moment() {
        let r = ring();
        let mut v = View {
            render: 5.25,
            older: -1,
            span: 0,
        };
        assert_eq!(feet(r.drawn(&v, 10.0)), 5.25);
        // A whole tick needs that one sample only: the newest has none after it.
        v.render = 9.0;
        assert_eq!(feet(r.drawn(&v, 10.0)), 9.0);
        v.render = 9.5;
        assert_eq!(r.drawn(&v, 10.0), Answer::Miss);
    }

    #[test]
    fn a_jump_between_samples_is_no_answer() {
        let r = ring();
        assert_eq!(r.between(4, 8, 5.0, 3.0), Answer::Teleport);
        assert_eq!(r.between(1, 8, 5.0, 3.0), Answer::Miss);
    }
}
