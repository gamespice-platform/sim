//! Which soundscape a body hears (`GSMapVolumes._nearest_scape`).

/// One live soundscape.
#[derive(Clone, Copy, Debug)]
pub struct Scape {
    pub at: [f32; 3],
    /// Metres; infinite for the whole map.
    pub reach: f64,
    /// Heard only when told to.
    pub triggerable: bool,
    pub heard: bool,
}

/// The nearest of `scapes` covering a body at `at`; one it was put inside of (`listening`) comes before any other,
/// and the first of equals wins.
pub fn nearest(at: [f32; 3], scapes: &[Scape], listening: impl Fn(usize) -> bool) -> Option<usize> {
    let mut best = None;
    let mut best_d = f64::INFINITY;
    for (j, s) in scapes.iter().enumerate() {
        let listens = listening(j);
        let (x, y, z) = (s.at[0] - at[0], s.at[1] - at[1], s.at[2] - at[2]);
        let mut d = f64::from((x * x + y * y + z * z).sqrt());
        if !(s.triggerable && listens) && ((s.triggerable && !s.heard) || d > s.reach) {
            continue;
        }
        if listens {
            d = -1.0;
        }
        if d < best_d {
            best_d = d;
            best = Some(j);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_that_covers_or_is_listened_to() {
        let s = |x, reach, triggerable| Scape {
            at: [x, 0.0, 0.0],
            reach,
            triggerable,
            heard: false,
        };
        let all = [s(5.0, 10.0, false), s(2.0, 1.0, false), s(9.0, 1.0, true)];
        assert_eq!(nearest([0.0; 3], &all, |_| false), Some(0));
        assert_eq!(nearest([0.0; 3], &all, |j| j == 2), Some(2));
        assert_eq!(nearest([-9.0, 0.0, 0.0], &all, |_| false), None);
    }
}
