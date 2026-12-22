//! Where a drawn kill drop is this frame (Fatal Contact's `fc_drops.gd` `_process`): burst out in an arc, then
//! bob where it landed; a taken one flies at its taker. `f64` for the script's floats, `f32` for its `Vector3`s.

/// Seconds a taken drop flies before it is gone.
pub const FLY_SEC: f64 = 0.3;
/// Seconds the burst out of the body takes.
pub const BURST_SEC: f64 = 0.4;

fn lerp(a: [f32; 3], b: [f32; 3], w: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * w,
        a[1] + (b[1] - a[1]) * w,
        a[2] + (b[2] - a[2]) * w,
    ]
}

/// The place of an untaken drop [param age] seconds out of the body at `from`, landing at `at`.
pub fn resting(from: [f32; 3], at: [f32; 3], age: f64) -> [f32; 3] {
    let burst = (age / BURST_SEC).clamp(0.0, 1.0);
    let ground = lerp(from, at, burst as f32);
    let up = if burst < 1.0 {
        1.0 + 1.6 * (burst * std::f64::consts::PI).sin() * (1.0 - burst * 0.5)
    } else {
        0.45 + 0.08 * (age * 4.0).sin()
    };
    [ground[0] + 0.0, ground[1] + up as f32, ground[2] + 0.0]
}

/// A taken drop's next place from `node`, towards a metre above its taker's feet.
pub fn flying(node: [f32; 3], target: [f32; 3], age: f64) -> [f32; 3] {
    let to = [target[0] + 0.0, target[1] + 1.0, target[2] + 0.0];
    lerp(node, to, (age / FLY_SEC).clamp(0.0, 1.0) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bursts_from_the_body_lands_and_flies_to_the_taker() {
        let (from, at) = ([0.0, 1.0, 0.0], [2.0, 1.0, 0.0]);
        assert_eq!(resting(from, at, 0.0), [0.0, 2.0, 0.0]);
        let landed = resting(from, at, 1.0);
        assert_eq!(landed[0], 2.0);
        assert_eq!(landed[1], 1.0 + (0.45 + 0.08 * 4.0f64.sin()) as f32);
        assert_eq!(flying([0.0; 3], [3.0, 0.0, 0.0], 0.15), [1.5, 0.5, 0.0]);
        assert_eq!(flying([0.0; 3], [3.0, 0.0, 0.0], 1.0), [3.0, 1.0, 0.0]);
    }
}
