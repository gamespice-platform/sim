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
    /// The reload fraction of the frame before, for how fast the reload runs.
    fraction: Cell<f64>,
}

fn magazine(seq: &mut Gd<Object>, at: f64) -> bool {
    #[cfg(feature = "world_hold")]
    {
        static SEQ: crate::stock::Stock =
            crate::stock::Stock::new("aw_reload_sequence.gd", &["holds_magazine", "frame"]);
        if SEQ.extends(seq) && SEQ.own(seq) == 0 && !seq.get("_own_samplers").booleanize() {
            return crate::reload_seq::sample(seq, at)[9] != 0.0;
        }
    }
    seq.call("holds_magazine", &[at.to_variant()]).booleanize()
}

pub(crate) fn held(model: &mut Gd<Object>) -> bool {
    #[cfg(feature = "world_hold")]
    {
        static VIEW: crate::stock::Stock =
            crate::stock::Stock::new("aw_view_model_hands.gd", &["support_holds_magazine"]);
        if VIEW.extends(model) && VIEW.own(model) == 0 {
            let at = model.get("_reload_fraction").to::<f64>();
            if !(at > 0.0 && at < 1.0) {
                return false;
            }
            if let Ok(mut seq) = model.get("_seq").try_to::<Gd<Object>>() {
                return magazine(&mut seq, at);
            }
            if model.get("_has_well").booleanize()
                && !model.get("_feeds").booleanize()
                && let Ok(mut reload) = model.get("_generic_reload").try_to::<Gd<Object>>()
            {
                crate::view_reload::sample_into(&mut reload, at, model.get("_fore_at").to());
                return reload.get("holding").booleanize();
            }
            return false;
        }
    }
    model.has_method("support_holds_magazine")
        && model.call("support_holds_magazine", &[]).booleanize()
}

impl MagazineHand {
    /// Whether the reload of `model` puts the magazine in the hand within the time the hand needs to take its grip: the
    /// fingers open on the way, so they are around the magazine on the first frame it is carried.
    pub(crate) fn coming(&self, model: &mut Gd<Object>, delta: f64) -> bool {
        let now = crate::vehicle_game::num(&model.get("_reload_fraction")).unwrap_or(0.0);
        let Some(at) = ahead(self.fraction.replace(now), now, delta) else {
            return false;
        };
        crate::vehicle_game::object(model, "_seq").is_some_and(|mut seq| magazine(&mut seq, at))
    }

    /// Moves the hand of the arms `host` toward the magazine (`held`, or about to be) or back to the gun over `delta` seconds; its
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

/// The reload fraction the time of one grip change after `now`; None while no reload runs on that far.
fn ahead(was: f64, now: f64, delta: f64) -> Option<f64> {
    if now <= was || delta <= 0.0 {
        return None;
    }
    let at = now + (now - was) / delta * (EASE + delta);
    (at < 1.0).then_some(at)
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
    fn the_hand_is_on_the_magazine_when_it_comes() {
        let (hand, delta, seconds, takes) = (MagazineHand::default(), 1.0 / 60.0, 2.0, 0.3);
        let (mut was, mut grips) = (0.0, 0.0);
        hand.follow(7, false, delta);
        while was < takes {
            let now = was + delta / seconds;
            let near = ahead(was, now, delta).is_some_and(|at| at >= takes);
            grips = hand.follow(7, near || now >= takes, delta);
            was = now;
        }
        assert_eq!(grips, 1.0);
        assert_eq!(ahead(0.5, 0.5, delta), None);
        assert_eq!(ahead(0.98, 0.99, delta), None);
    }

    #[test]
    fn other_arms_start_where_they_are() {
        let hand = MagazineHand::default();
        hand.follow(7, false, 0.1);
        assert_eq!(hand.follow(8, true, 0.0), 1.0);
    }
}
