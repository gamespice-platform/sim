//! The room around the listener, as gs-audio's `GSAudioEnclosure` measures it: ray distances swept into a mean size and
//! a miss fraction, eased, named as a tail class and turned into reverb and comb settings. To the bit of the script.

use crate::{clampf, lerpf, maxf};

/// The tail classes in the order their index is answered.
pub const SMALL: u8 = 0;
pub const MEDIUM: u8 = 1;
pub const LARGE: u8 = 2;
pub const HALL: u8 = 3;
pub const OUTDOOR: u8 = 4;

const OPEN_FROM: f64 = 0.12;
const OPEN_TO: f64 = 0.55;
const TIGHT_FROM: f64 = 2.5;
const TIGHT_TO: f64 = 8.0;
const SPEED_OF_SOUND: f64 = 343.0;

/// The rules a step reads.
#[derive(Clone, Copy, Debug)]
pub struct RoomTun {
    pub max_range: f64,
    pub smoothing: f64,
    /// `GSShotRules.reverb`, over the wet level.
    pub reverb: f64,
    /// Rays in one full sweep.
    pub rays: i64,
    /// `GSShotRules.enclosure`: off, everywhere is outdoors.
    pub enclosure: bool,
}

/// The effect settings of one room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomEffects {
    /// room_size, damping, wet.
    pub reverb: [f32; 3],
    /// tap delay ms, tap level dB, feedback delay ms, feedback level dB.
    pub comb: [f64; 4],
}

/// The sweep under way, the room it eases towards and what the effects were last written for.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub size: f64,
    pub openness: f64,
    pub target_size: f64,
    pub target_open: f64,
    pub sum: f64,
    pub hits: i64,
    pub misses: i64,
    pub cursor: i64,
    pub swept: bool,
    pub class: u8,
    pub written: [f32; 2],
    pub written_params: [f32; 3],
}

impl Default for Room {
    fn default() -> Self {
        Self {
            size: 20.0,
            openness: 1.0,
            target_size: 20.0,
            target_open: 1.0,
            sum: 0.0,
            hits: 0,
            misses: 0,
            cursor: 0,
            swept: false,
            class: OUTDOOR,
            written: [f32::INFINITY; 2],
            written_params: [f32::INFINITY; 3],
        }
    }
}

fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    let s = clampf((x - from) / (to - from), 0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// The engine's `linear_to_db`.
pub fn linear_to_db(x: f64) -> f64 {
    #[allow(clippy::excessive_precision)]
    const NEPER_DB: f64 = 8.685_889_638_065_036_553_022_578_378_332_1;
    x.ln() * NEPER_DB
}

/// The engine's `is_equal_approx` for one `f32`.
fn near(a: f32, b: f32) -> bool {
    #[allow(clippy::float_cmp)]
    if a == b {
        return true;
    }
    (a - b).abs() < (1e-5_f32 * a.abs()).max(1e-5)
}

/// The tail class of a room `size` metres wide and `open` (0-1); no hysteresis.
#[must_use]
pub fn classify(size: f64, open: f64) -> u8 {
    if open >= 0.4 {
        OUTDOOR
    } else if size < 3.5 {
        SMALL
    } else if size < 8.0 {
        MEDIUM
    } else if size < 18.0 {
        LARGE
    } else {
        HALL
    }
}

/// 1 for a closet or corridor (small and shut), 0 for a big or open space.
#[must_use]
pub fn tightness(size: f64, open: f64) -> f64 {
    let small = 1.0 - smoothstep(TIGHT_FROM, TIGHT_TO, size);
    small * (1.0 - smoothstep(OPEN_FROM, OPEN_TO, open))
}

impl Room {
    /// One ray's answer: a distance, or negative for a miss. `rays` of them end a sweep.
    pub fn feed(&mut self, distance: f64, tun: &RoomTun) {
        if distance < 0.0 || distance >= tun.max_range {
            self.misses += 1;
        } else {
            self.hits += 1;
            self.sum += distance;
        }
        self.cursor += 1;
        if self.cursor >= tun.rays.max(1) {
            self.cursor = 0;
            self.target_size = if self.hits > 0 {
                self.sum / self.hits as f64
            } else {
                tun.max_range
            };
            self.target_open = self.misses as f64 / (self.hits + self.misses) as f64;
            self.sum = 0.0;
            self.hits = 0;
            self.misses = 0;
            self.swept = true;
        }
    }

    /// Nothing overhead or around: the room eases to the open.
    pub fn to_outdoor(&mut self, tun: &RoomTun) {
        self.target_size = tun.max_range;
        self.target_open = 1.0;
        self.swept = true;
    }

    /// Eases towards the last finished sweep and names the class again. The effects to write, when they moved.
    pub fn advance(&mut self, delta: f64, tun: &RoomTun) -> Option<RoomEffects> {
        if !self.swept {
            return None;
        }
        let k = 1.0 - (-tun.smoothing * maxf(delta, 0.0)).exp();
        self.size = lerpf(self.size, self.target_size, k);
        self.openness = lerpf(self.openness, self.target_open, k);
        self.pick(tun);
        self.effects(tun)
    }

    fn pick(&mut self, tun: &RoomTun) {
        if !tun.enclosure {
            self.class = OUTDOOR;
            return;
        }
        let low = classify(self.size * 0.88, self.openness - 0.04);
        let high = classify(self.size * 1.12, self.openness + 0.04);
        // Near a boundary the two disagree and the current class stands: a doorway does not flap the tail.
        if low == high {
            self.class = classify(self.size, self.openness);
        }
    }

    fn effects(&mut self, tun: &RoomTun) -> Option<RoomEffects> {
        let reverb = [
            clampf(self.size / 30.0, 0.1, 1.0) as f32,
            clampf(0.35 + 0.4 * self.openness, 0.0, 1.0) as f32,
            clampf((0.30 - 0.26 * self.openness) * tun.reverb, 0.0, 1.0) as f32,
        ];
        let room = [self.size as f32, self.openness as f32];
        let same = room.iter().zip(&self.written).all(|(a, b)| near(*a, *b))
            && reverb
                .iter()
                .zip(&self.written_params)
                .all(|(a, b)| near(*a, *b));
        if same {
            return None;
        }
        self.written = room;
        self.written_params = reverb;
        let t = tightness(self.size, self.openness);
        let ms = clampf(2.0 * self.size / SPEED_OF_SOUND * 1000.0, 3.0, 60.0);
        Some(RoomEffects {
            reverb,
            comb: [
                ms,
                linear_to_db(maxf(0.55 * t, 0.001)),
                ms * 1.31,
                linear_to_db(maxf(0.5 * t, 0.001)),
            ],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TUN: RoomTun = RoomTun {
        max_range: 40.0,
        smoothing: 2.5,
        reverb: 1.0,
        rays: 4,
        enclosure: true,
    };

    #[test]
    fn nothing_eases_before_the_first_sweep_ends() {
        let mut room = Room::default();
        for _ in 0..3 {
            room.feed(2.0, &TUN);
        }
        assert!(room.advance(1.0, &TUN).is_none());
        assert_eq!(room.size, 20.0);
        room.feed(-1.0, &TUN);
        assert_eq!(
            (room.target_size, room.target_open, room.cursor),
            (2.0, 0.25, 0)
        );
    }

    #[test]
    fn a_closet_ends_small_and_a_settled_room_is_not_written_again() {
        let mut room = Room::default();
        for _ in 0..4 {
            room.feed(2.0, &TUN);
        }
        assert!(room.advance(0.1, &TUN).is_some());
        for _ in 0..200 {
            room.advance(0.1, &TUN);
        }
        assert_eq!(room.class, SMALL);
        assert!(room.advance(0.1, &TUN).is_none());
        let louder = RoomTun { reverb: 0.5, ..TUN };
        assert!(room.advance(0.1, &louder).is_some());
    }

    #[test]
    fn a_boundary_keeps_the_class_and_the_rule_off_is_outdoors() {
        let mut room = Room {
            size: 8.0,
            target_size: 8.0,
            openness: 0.0,
            target_open: 0.0,
            swept: true,
            class: MEDIUM,
            ..Room::default()
        };
        room.advance(0.1, &TUN);
        assert_eq!(room.class, MEDIUM);
        room.advance(
            0.1,
            &RoomTun {
                enclosure: false,
                ..TUN
            },
        );
        assert_eq!(room.class, OUTDOOR);
        room.to_outdoor(&TUN);
        assert_eq!((room.target_size, room.target_open), (40.0, 1.0));
    }
}
