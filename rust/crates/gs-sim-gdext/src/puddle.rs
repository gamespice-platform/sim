//! Rain puddles. Where they lie is value noise over the ground plane, the same arithmetic as the puddle shader
//! (gs-weather's `gs_puddle_cover.gdshader`), so what is drawn is what slows and splashes. How full they are is one
//! number the game sets when its weather changes, on the server and on each client. With `drift_to` they fill in
//! the rain and dry after it, worked out from the clock when asked, so nothing runs per tick.

use std::sync::{PoisonError, RwLock};
use std::time::Instant;

use godot::prelude::*;

/// Less water than this is no puddle.
const MIN_LEVEL: f32 = 0.05;

/// Seconds from dry ground to brimming, and back.
const FILL_SEC: f32 = 90.0;
const DRY_SEC: f32 = 240.0;

#[derive(Clone, Copy)]
struct Water {
    from: f32,
    to: f32,
    /// None: the water stands at `to`.
    since: Option<Instant>,
}

impl Water {
    fn now(&self) -> f32 {
        match self.since {
            Some(since) => drift(self.from, self.to, since.elapsed().as_secs_f32()),
            None => self.to,
        }
    }
}

static WATER: RwLock<Water> = RwLock::new(Water {
    from: 0.0,
    to: 0.0,
    since: None,
});

fn water() -> Water {
    *WATER.read().unwrap_or_else(PoisonError::into_inner)
}

fn keep(water: Water) {
    *WATER.write().unwrap_or_else(PoisonError::into_inner) = water;
}

/// `from` on its way to `to`, `secs` later.
fn drift(from: f32, to: f32, secs: f32) -> f32 {
    if to > from {
        (from + secs / FILL_SEC).min(to)
    } else {
        (from - secs / DRY_SEC).max(to)
    }
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimPuddles {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimPuddles {
    /// How full the puddles are, 0..1.
    #[func]
    fn set_level(level: f64) {
        crate::calls::hit("GSSimPuddles.set_level");
        keep(Water {
            from: 0.0,
            to: level.clamp(0.0, 1.0) as f32,
            since: None,
        });
    }

    /// The weather wants `level` of water, and has for `age_sec` (a late joiner is that far along).
    #[func]
    fn drift_to(level: f64, age_sec: f64) {
        crate::calls::hit("GSSimPuddles.drift_to");
        let from = water().now();
        let to = level.clamp(0.0, 1.0) as f32;
        let from = drift(from, to, age_sec.max(0.0) as f32);
        keep(Water {
            from,
            to,
            since: Some(Instant::now()),
        });
    }

    /// How full they are at this moment.
    #[func]
    fn level() -> f64 {
        crate::calls::hit("GSSimPuddles.level");
        f64::from(water().now())
    }
}

fn hash(ix: i32, iz: i32) -> f32 {
    let mut h = (ix as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((iz as u32).wrapping_mul(668_265_263));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h >> 8) as f32 / 16_777_215.0
}

fn value(x: f32, z: f32) -> f32 {
    let (cx, cz) = (x.floor(), z.floor());
    let (fx, fz) = (x - cx, z - cz);
    let (u, v) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let (ix, iz) = (cx as i32, cz as i32);
    let near = hash(ix, iz) * (1.0 - u) + hash(ix + 1, iz) * u;
    let far = hash(ix, iz + 1) * (1.0 - u) + hash(ix + 1, iz + 1) * u;
    near * (1.0 - v) + far * v
}

fn lies(x: f32, z: f32, level: f32) -> bool {
    if level < MIN_LEVEL {
        return false;
    }
    let mask = 0.7 * value(x / 3.5, z / 3.5) + 0.3 * value(x / 1.3 + 17.0, z / 1.3 + 31.0);
    mask > 0.78 + (0.55 - 0.78) * level
}

/// Whether a puddle lies at (`x`, `z`) now, taken no account of what is overhead.
pub(crate) fn over(x: f32, z: f32) -> bool {
    lies(x, z, water().now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_and_dries_over_time() {
        assert_eq!(drift(0.0, 1.0, 45.0), 0.5);
        assert_eq!(drift(0.0, 0.4, 900.0), 0.4);
        assert_eq!(drift(1.0, 0.0, 120.0), 0.5);
        assert_eq!(drift(0.3, 0.0, 900.0), 0.0);
    }

    #[test]
    fn more_water_covers_more_ground() {
        let share = |level: f32| {
            let n = (0..10_000)
                .filter(|i| lies((i % 100) as f32 * 0.7, (i / 100) as f32 * 0.7, level))
                .count();
            n as f32 / 10_000.0
        };
        assert_eq!(share(0.0), 0.0);
        assert!(share(0.3) < share(1.0));
        assert!(share(1.0) > 0.15 && share(1.0) < 0.6);
    }
}
