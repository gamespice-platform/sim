//! GameSpice NPC's stagger: whose turn it is to look (`GSNpcPerception.perceive`).

/// Whether the `slot`th living NPC (from 1) looks on tick `ticks`, one tick in `every`.
pub fn is_turn(slot: i64, ticks: i64, every: i64) -> bool {
    (slot + ticks) % every.max(1) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_are_spread_over_the_period() {
        let looks: Vec<i64> = (1..=6).filter(|&slot| is_turn(slot, 4, 3)).collect();
        assert_eq!(looks, [2, 5]);
        assert!(is_turn(1, 0, 0));
    }
}
