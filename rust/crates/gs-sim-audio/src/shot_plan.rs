//! What a layered shot plays: `GSShotPlayer.plan`'s layers and weights, the variant that never repeats and the cap on
//! tail voices. The rolls are the caller's, so a seeded player gives the same shots as the script.

use crate::room::tightness;
use std::f64::consts::PI;

pub const ATTACK: usize = 0;
pub const BODY: usize = 1;
/// The five tails follow in `room`'s class order.
pub const TAIL: usize = 2;
pub const FAR: usize = 7;
pub const SUPPRESSED_BODY: usize = 8;
pub const SUPPRESSED_FAR: usize = 9;
pub const LAYERS: usize = 10;

/// `GSShotDef.layer` names by index.
pub const NAMES: [&str; LAYERS] = [
    "attack",
    "body",
    "tail_small",
    "tail_medium",
    "tail_large",
    "tail_hall",
    "tail_outdoor",
    "far",
    "suppressed_body",
    "suppressed_far",
];

/// `GSShotRules.TAIL_SECONDS` in the same order as the tails.
const TAIL_SECONDS: [f64; 5] = [0.27, 0.66, 1.52, 3.17, 1.5];
const CENTRES: [f64; 4] = [1.8, 4.5, 10.0, 24.0];
const OPEN_FROM: f64 = 0.12;
const OPEN_TO: f64 = 0.55;
const TIGHT_TAIL_GAIN: f64 = 0.5;
const TIGHT_LOUD_DB: f64 = 1.5;
const TIGHT_BODY_PITCH: f64 = 0.90;
const SPEED_OF_SOUND: f64 = 343.0;

/// The engine's `db_to_linear`.
pub fn db_to_linear(db: f64) -> f64 {
    (db * 0.115_129_254_649_702_28).exp()
}

/// `GSAudioEnclosure.tail_weights`: small, medium, large, hall, outdoor.
pub fn tail_weights(size: f64, open: f64) -> [f64; 5] {
    let x = size.clamp(0.2, 400.0).ln();
    let mut amp = [0.0; 4];
    if x <= CENTRES[0].ln() {
        amp[0] = 1.0;
    } else if x >= CENTRES[3].ln() {
        amp[3] = 1.0;
    } else {
        for i in 0..3 {
            let (a, b) = (CENTRES[i].ln(), CENTRES[i + 1].ln());
            if x >= a && x <= b {
                let t = (x - a) / (b - a);
                amp[i] = (t * PI * 0.5).cos();
                amp[i + 1] = (t * PI * 0.5).sin();
                break;
            }
        }
    }
    let s = ((open - OPEN_FROM) / (OPEN_TO - OPEN_FROM)).clamp(0.0, 1.0);
    let o = s * s * (3.0 - 2.0 * s);
    let shut = (o * PI * 0.5).cos();
    [
        amp[0] * shut,
        amp[1] * shut,
        amp[2] * shut,
        amp[3] * shut,
        (o * PI * 0.5).sin(),
    ]
}

/// `GSShotRules.weights`: the close and far sets', rounded as the script's Vector2 stores them.
pub fn distance_weights(metres: f64, near: f64, far: f64) -> (f64, f64) {
    let span = (far - near).max(0.001);
    let t = ((metres - near) / span).clamp(0.0, 1.0);
    (
        f64::from((t * PI * 0.5).cos() as f32),
        f64::from((t * PI * 0.5).sin() as f32),
    )
}

/// `GSShotRules.delay_for` with the delay on.
pub fn delay(metres: f64) -> f64 {
    (metres / SPEED_OF_SOUND).min(2.5)
}

/// The room a shot is heard from: its tails' weights and how tight it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub tails: [f64; 5],
    pub tight: f64,
}

impl Heard {
    pub const OUTDOOR: Self = Self {
        tails: [0.0, 0.0, 0.0, 0.0, 1.0],
        tight: 0.0,
    };

    pub fn room(size: f64, open: f64) -> Self {
        Self {
            tails: tail_weights(size, open),
            tight: tightness(size, open),
        }
    }

    /// What every layer's volume is scaled by.
    pub fn loud(&self) -> f64 {
        db_to_linear(TIGHT_LOUD_DB * self.tight)
    }
}

/// One layer to play, before its rolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub layer: usize,
    pub weight: f64,
    pub pitch: f64,
}

/// `GSShotPlayer.plan`'s layers in its order, without the ones that have no file or weigh under `floor`.
pub fn layers(
    counts: &[usize; LAYERS],
    weights: (f64, f64),
    heard: &Heard,
    suppressed: bool,
    floor: f64,
) -> Vec<Layer> {
    let (near, far) = weights;
    let mut out = Vec::with_capacity(LAYERS);
    let mut add = |layer: usize, weight: f64, pitch: f64| {
        if counts[layer] > 0 && weight >= floor {
            out.push(Layer {
                layer,
                weight,
                pitch,
            });
        }
    };
    let body_pitch = 1.0 + (TIGHT_BODY_PITCH - 1.0) * heard.tight;
    let tail_gain = 1.0 + TIGHT_TAIL_GAIN * heard.tight;
    let quiet = suppressed && counts[SUPPRESSED_BODY] > 0;
    let tail_near = if quiet {
        add(SUPPRESSED_BODY, near, body_pitch);
        near * 0.35
    } else {
        add(ATTACK, near * near, 1.0);
        add(BODY, near, body_pitch);
        near
    };
    for (i, w) in heard.tails.iter().enumerate() {
        add(TAIL + i, tail_near * w * tail_gain, 1.0);
    }
    if suppressed && counts[SUPPRESSED_FAR] > 0 {
        add(SUPPRESSED_FAR, far, 1.0);
    } else {
        add(FAR, far, 1.0);
    }
    out
}

/// `GSShotPlayer._pick`: a variant that is not the `last` one. `roll(top)` answers 0 to `top` inclusive.
pub fn pick(last: &mut Option<usize>, count: usize, roll: impl FnOnce(usize) -> usize) -> usize {
    if count <= 1 {
        return 0;
    }
    let index = match *last {
        None => roll(count - 1),
        Some(last) => {
            let i = roll(count - 2);
            if i >= last { i + 1 } else { i }
        }
    };
    *last = Some(index);
    index
}

/// `GSShotPlayer._tail_ends`.
#[derive(Default, Debug)]
pub struct Tails(Vec<f64>);

impl Tails {
    /// Whether a tail (`layer` from `TAIL`) due at `due` gets a voice under `cap`; 0 or less is no cap.
    pub fn take(&mut self, clock: f64, due: f64, layer: usize, cap: i64) -> bool {
        if cap <= 0 {
            return true;
        }
        let length = TAIL_SECONDS[layer - TAIL];
        self.0.retain(|t| *t > clock);
        if self.0.len() as i64 >= cap {
            return false;
        }
        let cap = cap as f64;
        let newest = self.0.iter().copied().reduce(f64::max);
        if newest.is_some_and(|end| due < end - length * (cap - 1.0) / cap) {
            return false;
        }
        self.0.push(due + length);
        true
    }

    pub fn sounding(&self, clock: f64) -> usize {
        self.0.iter().filter(|t| **t > clock).count()
    }
}

pub fn is_tail(layer: usize) -> bool {
    (TAIL..FAR).contains(&layer)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [usize; LAYERS] = [2; LAYERS];

    #[test]
    fn close_and_far_sets_cross() {
        let near = layers(
            &ALL,
            distance_weights(0.0, 25.0, 130.0),
            &Heard::OUTDOOR,
            false,
            0.03,
        );
        let names: Vec<_> = near.iter().map(|l| NAMES[l.layer]).collect();
        assert_eq!(names, ["attack", "body", "tail_outdoor"]);
        let far = layers(
            &ALL,
            distance_weights(500.0, 25.0, 130.0),
            &Heard::OUTDOOR,
            false,
            0.03,
        );
        assert_eq!(far.len(), 1);
        assert_eq!((far[0].layer, far[0].weight), (FAR, 1.0));
    }

    #[test]
    fn suppressed_falls_back_to_the_loud_set() {
        let w = distance_weights(77.5, 25.0, 130.0);
        let quiet = layers(&ALL, w, &Heard::OUTDOOR, true, 0.03);
        assert_eq!(quiet[0].layer, SUPPRESSED_BODY);
        assert_eq!(quiet.last().unwrap().layer, SUPPRESSED_FAR);
        let mut bare = ALL;
        bare[SUPPRESSED_BODY] = 0;
        bare[SUPPRESSED_FAR] = 0;
        let loud = layers(&bare, w, &Heard::OUTDOOR, true, 0.03);
        assert_eq!(loud[0].layer, ATTACK);
        assert_eq!(loud.last().unwrap().layer, FAR);
    }

    #[test]
    fn a_room_is_equal_power() {
        for (size, open) in [(1.0, 0.0), (3.0, 0.2), (6.0, 0.4), (17.0, 0.1), (50.0, 1.0)] {
            let sum: f64 = tail_weights(size, open).iter().map(|w| w * w).sum();
            assert!((sum - 1.0).abs() < 1e-9, "{size} {open} {sum}");
        }
        assert_eq!(tail_weights(1.0, 0.0), [1.0, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn variants_never_repeat() {
        let mut last = None;
        assert_eq!(pick(&mut last, 1, |_| unreachable!()), 0);
        assert_eq!(pick(&mut last, 3, |top| top), 2);
        assert_eq!(pick(&mut last, 3, |top| top), 1);
        assert_eq!(pick(&mut last, 3, |top| top), 2);
        assert_eq!(pick(&mut last, 3, |_| 0), 0);
        assert_eq!(pick(&mut last, 3, |_| 0), 1);
    }

    #[test]
    fn tails_are_capped_and_spaced() {
        let mut t = Tails::default();
        assert!(t.take(0.0, 0.0, TAIL + 4, 2));
        // Two at once would be a burst: the next waits until half a tail has passed.
        assert!(!t.take(0.0, 0.0, TAIL + 4, 2));
        assert!(t.take(0.8, 0.8, TAIL + 4, 2));
        assert!(!t.take(0.9, 0.9, TAIL + 4, 2));
        assert_eq!(t.sounding(1.6), 1);
        assert!(t.take(0.9, 0.9, TAIL, 0));
    }
}
