//! The part of FC's per-bot `think_setup` that reads the bot's own row: whether it was carried
//! further in a tick than anything walks or flies ([`teleported`]), as the script decides it.

/// Whether a body at `position` that stood at `last` last think jumped further than `jump`:
/// `position.distance_to(last) > jump` in the engine's f32 order (`(last - position).length()`,
/// the squares summed x, y, z), never when `last` is `Vector3.INF` (no last think).
pub fn teleported(position: [f32; 3], last: [f32; 3], jump: f64) -> bool {
    if last == [f32::INFINITY; 3] {
        return false;
    }
    let d = [
        last[0] - position[0],
        last[1] - position[1],
        last[2] - position[2],
    ];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    f64::from(len) > jump
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumps_past_the_limit_only() {
        assert!(!teleported([0.0; 3], [f32::INFINITY; 3], 4.0));
        assert!(!teleported([0.0; 3], [3.0, 0.0, 0.0], 4.0));
        assert!(!teleported([0.0; 3], [0.0, 0.0, 4.0], 4.0));
        assert!(teleported([0.0; 3], [0.0, 0.0, 4.001], 4.0));
        assert!(teleported([1.0, 2.0, 3.0], [5.0, 2.0, 3.0 + 0.5], 4.0));
        // One component at infinity is not "no last think".
        assert!(teleported([0.0; 3], [f32::INFINITY, 0.0, 0.0], 4.0));
        // f32: 0.1 + 0.2 sums as the engine's floats do.
        let f = (0.1f32 * 0.1 + 0.2f32 * 0.2).sqrt();
        assert!(!teleported([0.0; 3], [0.1, 0.2, 0.0], f64::from(f)));
        assert!(teleported([0.0; 3], [0.1, 0.2, 0.0], f64::from(f) - 1e-9));
    }
}
