//! Rain puddles. Where they lie is value noise over the ground plane, the same arithmetic as the puddle shader
//! (gs-weather's `gs_puddle_cover.gdshader`), so what is drawn is what slows and splashes. How full they are is one
//! number the game sets when its weather changes, on the server and on each client.

use std::sync::atomic::{AtomicU32, Ordering};

use godot::prelude::*;

/// Less water than this is no puddle.
const MIN_LEVEL: f32 = 0.05;

static LEVEL: AtomicU32 = AtomicU32::new(0);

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
        LEVEL.store((level.clamp(0.0, 1.0) as f32).to_bits(), Ordering::Relaxed);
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
    lies(x, z, f32::from_bits(LEVEL.load(Ordering::Relaxed)))
}

#[cfg(test)]
mod tests {
    use super::*;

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
