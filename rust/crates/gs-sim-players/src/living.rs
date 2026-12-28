//! The living players of a roster as an NPC crowd senses them: where, how loud, how healthy.

use crate::state::{HEALTH, MAX_HEALTH, Sense};

/// How loud a mover is: silent under `still`, then from `quiet` to `loud` as the speed goes from 0 to `full`,
/// times `crouched` when ducking.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hearing {
    pub still: f64,
    pub quiet: f64,
    pub loud: f64,
    pub full: f64,
    pub crouched: f64,
}

impl Hearing {
    /// The loudness of a horizontal velocity: an engine `Vector2.length()` in f32, the rest in the script's f64.
    pub fn loudness(&self, x: f32, z: f32, crouching: bool) -> f64 {
        let speed = f64::from((x * x + z * z).sqrt());
        let mut out = 0.0;
        if speed >= self.still {
            let weight = (speed / self.full).clamp(0.0, 1.0);
            out = self.quiet + (self.loud - self.quiet) * weight;
        }
        if crouching {
            out *= self.crouched;
        }
        out
    }
}

/// One pass over the living, row for row in the order noted.
#[derive(Debug, Default)]
pub struct Living {
    pub ids: Vec<i64>,
    /// Where each stands (the feet), rounded once as the script reads a Vector3.
    pub feet: Vec<[f32; 3]>,
    /// The feet raised by the caller's height.
    pub raised: Vec<[f32; 3]>,
    pub loudness: Vec<f64>,
    /// Health over the maximum, the maximum counted as at least 1.
    pub health: Vec<f64>,
}

impl Living {
    pub fn clear(&mut self) {
        self.ids.clear();
        self.feet.clear();
        self.raised.clear();
        self.loudness.clear();
        self.health.clear();
    }

    /// Adds a living player from their sense and their vitals' columns.
    pub fn note(&mut self, s: &Sense, vitals: &[f64], raise: f32, hearing: &Hearing) {
        let p = s.position.map(|v| v as f32);
        let (vx, vz) = (s.velocity[0] as f32, s.velocity[2] as f32);
        self.ids.push(s.id);
        self.feet.push(p);
        self.raised.push([p[0] + 0.0, p[1] + raise, p[2] + 0.0]);
        self.loudness
            .push(hearing.loudness(vx, vz, s.crouch > 0.001));
        self.health
            .push(vitals[HEALTH] / vitals[MAX_HEALTH].max(1.0));
    }
}

/// A living player as something that walks into loose things.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    pub id: i64,
    /// Where they stand (the feet), rounded once as the script reads a Vector3.
    pub feet: [f32; 3],
    pub velocity: [f32; 3],
    /// How tall they are now, between standing and ducked.
    pub height: f64,
}

impl Walker {
    pub fn of(s: &Sense, stand: f64, duck: f64) -> Self {
        Self {
            id: s.id,
            feet: s.position.map(|v| v as f32),
            velocity: s.velocity.map(|v| v as f32),
            height: stand + (duck - stand) * s.crouch,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEARING: Hearing = Hearing {
        still: 0.5,
        quiet: 4.0,
        loud: 18.0,
        full: 9.0,
        crouched: 0.4,
    };

    #[test]
    fn a_mover_is_louder_the_faster_and_quieter_ducked() {
        assert_eq!(HEARING.loudness(0.3, 0.3, false), 0.0);
        assert_eq!(HEARING.loudness(0.0, 4.5, false), 11.0);
        assert_eq!(HEARING.loudness(30.0, 0.0, false), 18.0);
        assert_eq!(HEARING.loudness(30.0, 0.0, true), 18.0 * 0.4);
    }

    #[test]
    fn a_walker_is_as_tall_as_their_duck_leaves_them() {
        let mut states = crate::state::States::default();
        let slot = states.add(7);
        let mut s = states.sense(slot, None).expect("the row exists");
        s.position = [1.0, 2.0, 3.0];
        s.velocity = [4.0, 0.0, -1.0];
        s.crouch = 0.5;
        let w = Walker::of(&s, 1.8, 1.2);
        assert_eq!((w.id, w.feet), (7, [1.0, 2.0, 3.0]));
        assert_eq!(w.velocity, [4.0, 0.0, -1.0]);
        assert!((w.height - 1.5).abs() < 1e-12);
    }

    #[test]
    fn a_row_holds_feet_raised_feet_and_the_health_left() {
        let mut living = Living::default();
        let mut states = crate::state::States::default();
        let slot = states.add(7);
        states.set(slot, crate::state::ALIVE, &[1.0, 30.0, 120.0]);
        let s = states.sense(slot, None).expect("the row exists");
        let mut s = s;
        s.position = [1.0, 2.0, 3.0];
        living.note(&s, states.cols(slot).expect("cols"), 0.9, &HEARING);
        assert_eq!(living.ids, [7]);
        assert_eq!(living.feet, [[1.0, 2.0, 3.0]]);
        assert_eq!(living.raised, [[1.0, 2.0f32 + 0.9f32, 3.0]]);
        assert_eq!(living.health, [0.25]);
        living.clear();
        assert!(living.ids.is_empty() && living.health.is_empty());
    }
}
