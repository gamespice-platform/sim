//! The support hand's way into and out of its magazine grip: a reload names the grip from one frame to the next, and a
//! hand that took the new pose at once moved its wrist and forearm 3 to 4 cm in that frame.

use godot::prelude::*;
use std::cell::Cell;

/// How long the hand takes from one grip to the other, seconds.
const EASE: f64 = 0.14;
/// The pose a carried magazine is held in, as the arms' `hand_poses` names it.
const MAGAZINE: &str = "magazine";
/// The pose in between, rebuilt each frame the hand is on its way.
const BETWEEN: &str = "magazine_ease";
const SUPPORT: &str = "support";
const RIFLE: &str = "rifle";

/// How far one pair of arms is into its magazine grip.
#[derive(Default)]
pub(crate) struct MagazineHand {
    /// The arms node the weight belongs to, 0 for none yet.
    of: Cell<i64>,
    /// 0 on the gun, 1 on the magazine.
    weight: Cell<f64>,
}

impl MagazineHand {
    /// Moves the hand of the arms `host` toward the magazine (`held`) or back to the gun over `delta` seconds; its
    /// eased weight. A node seen for the first time starts where it is.
    pub(crate) fn follow(&self, host: i64, held: bool, delta: f64) -> f64 {
        let to = if held { 1.0 } else { 0.0 };
        let now = if self.of.replace(host) == host {
            step(self.weight.get(), to, delta)
        } else {
            to
        };
        self.weight.set(now);
        now * now * (3.0 - 2.0 * now)
    }
}

fn step(from: f64, to: f64, delta: f64) -> f64 {
    let most = (delta / EASE).max(0.0);
    from + (to - from).clamp(-most, most)
}

/// The name in `poses` of the support pose `weight` of the way from `kind`'s own to the magazine's, written there when
/// it is in between; empty for the gun's own.
pub(crate) fn pose(poses: Option<VarDictionary>, kind: &Variant, weight: f64) -> &'static str {
    let nearest = if weight >= 0.5 { MAGAZINE } else { "" };
    if weight <= 0.0 || weight >= 1.0 {
        return nearest;
    }
    let Some(mut poses) = poses else {
        return nearest;
    };
    let support = |name: &Variant| {
        let entry = poses.get(name)?.try_to::<VarDictionary>().ok()?;
        let hand = entry.get(&StringName::from(SUPPORT).to_variant())?;
        hand.try_to::<VarDictionary>()
            .ok()
            .filter(|h| !h.is_empty())
    };
    let own = support(kind).or_else(|| support(&StringName::from(RIFLE).to_variant()));
    let (Some(own), Some(magazine)) = (own, support(&StringName::from(MAGAZINE).to_variant()))
    else {
        return nearest;
    };
    let mut entry = VarDictionary::new();
    entry.set(
        &StringName::from(SUPPORT).to_variant(),
        &between(&own, &magazine, weight),
    );
    poses.set(&StringName::from(BETWEEN).to_variant(), &entry);
    BETWEEN
}

/// `from` with every direction, angle and number `weight` of the way to `to`'s; a pose without a size is full size.
fn between(from: &VarDictionary, to: &VarDictionary, weight: f64) -> VarDictionary {
    let mut out = from.duplicate_shallow();
    let size = StringName::from("size").to_variant();
    if from.get(&size).is_some() && to.get(&size).is_none() {
        out.set(&size, mix(from, &size, 1.0, weight));
    }
    for (key, value) in to.iter_shared() {
        if let Ok(v) = value.try_to::<Vector3>() {
            let own = from.get(&key).and_then(|o| o.try_to().ok());
            out.set(&key, own.unwrap_or(v).lerp(v, weight as f32));
        } else if let Some(v) = crate::vehicle_game::num(&value)
            && (from.get(&key).is_some() || key == size)
        {
            out.set(&key, mix(from, &key, v, weight));
        }
    }
    out
}

fn mix(from: &VarDictionary, key: &Variant, to: f64, weight: f64) -> f64 {
    let own = from
        .get(key)
        .and_then(|v| crate::vehicle_game::num(&v))
        .unwrap_or(1.0);
    own + (to - own) * weight
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hand_never_changes_grip_in_one_frame() {
        let hand = MagazineHand::default();
        assert_eq!(hand.follow(7, false, 1.0 / 60.0), 0.0);
        let mut last = 0.0;
        for _ in 0..12 {
            let now = hand.follow(7, true, 1.0 / 60.0);
            assert!(now >= last && now - last < 0.2, "{last} to {now}");
            last = now;
        }
        assert_eq!(last, 1.0);
        assert!(hand.follow(7, false, 1.0 / 60.0) > 0.8);
    }

    #[test]
    fn other_arms_start_where_they_are() {
        let hand = MagazineHand::default();
        hand.follow(7, false, 0.1);
        assert_eq!(hand.follow(8, true, 0.0), 1.0);
    }
}
