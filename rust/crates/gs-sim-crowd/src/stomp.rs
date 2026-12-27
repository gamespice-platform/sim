//! Who a falling body could land on: the pairs a game's stomp rule has to look at.

use gs_sim_math::Vec3;

/// How far past the rule's own limits a pair is still handed to it: the rule decides, this only
/// drops the pairs it cannot take.
const SLACK: f64 = 0.05;

/// For each of `fallers` (slots into `feet`), how many bodies it could land on and then their
/// slots: feet within `tolerance` of the other's head and within `reach` of it flat. A faller
/// outside the table, and a slot without a height, take and are nobody.
pub fn under(
    feet: &[Vec3],
    heights: &[f64],
    fallers: &[i32],
    reach: f64,
    tolerance: f64,
) -> Vec<i32> {
    let mut out = Vec::new();
    for &faller in fallers {
        let head = out.len();
        out.push(0);
        let Some((me, mine)) = usize::try_from(faller)
            .ok()
            .and_then(|i| feet.get(i).map(|p| (i, *p)))
        else {
            continue;
        };
        for (i, (other, height)) in feet.iter().zip(heights).enumerate() {
            let gap = f64::from(mine.y) - (f64::from(other.y) + height);
            let (x, z) = (f64::from(mine.x - other.x), f64::from(mine.z - other.z));
            if i != me && gap.abs() <= tolerance + SLACK && x.hypot(z) <= reach + SLACK {
                out.push(i as i32);
                out[head] += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_the_body_under_the_feet() {
        let feet = [
            Vec3::new(0.0, 1.8, 0.0),
            Vec3::new(0.1, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
        ];
        let heights = [1.8, 1.8, 1.8];
        assert_eq!(under(&feet, &heights, &[0], 0.7, 0.3), vec![1, 1]);
        assert_eq!(under(&feet, &heights, &[1, 9], 0.7, 0.3), vec![0, 0]);
    }
}
