//! `GSSimViewMagazine`: the magazine (or the loose round) of a first-person reload without its own composed sequence,
//! one call a frame: when it falls, when it is out of sight, when the support hand carries it and when it is seated.
//!
//! The support hand stays a hook of the view model (`_support_hand`), asked only in the frames that carry something.

use std::f64::consts::PI;

use godot::classes::{Node3D, RefCounted};
use godot::prelude::*;
use gs_sim_math::clampf;

use crate::names::{held, names, read};

names!(MagazineNames {
    art = "_art",
    holder = "_holder",
    magazine = "_magazine",
    feeds = "_feeds",
    support_hand = "_support_hand",
    magazine_loose,
    magazine_carry,
    load_count,
});

thread_local! {
    static KEYS: MagazineNames = MagazineNames::default();
}

/// The gun's own magazine is out of the gun from the hand's pull to the seat.
const OWN_OUT: f64 = 0.20;
/// The magazine leaves the gun, is out of sight, is in the hand, and is seated: shares of the reload.
const FALLS: f64 = 0.10;
const GONE: f64 = 0.28;
const CARRIED: f64 = 0.36;
const SEATED: f64 = 0.58;
/// The part of a reload in which rounds are fed by hand, and the share of each round's trip after which it is in the gun.
const FEED_START: f64 = 0.26;
const FEED_END: f64 = 0.70;
const FEED_AT_SEAT: f64 = 0.82;
/// Where a fed round lies in the hand, and where a single loose one is held up between the fingertips.
const FEED_CARRY: Vector3 = Vector3::new(0.03, 0.06, 0.0);
const LOOSE_CARRY: Vector3 = Vector3::new(0.0, 0.065, 0.0);
/// Where the palm is under a magazine about to be seated.
const SEAT_CARRY: Vector3 = Vector3::new(0.0, 0.035, 0.0);

fn tipped(rest: Basis, degrees: f64) -> Basis {
    rest * Basis::from_axis_angle(Vector3::RIGHT, (degrees * PI / 180.0) as f32)
}

/// Whether a round of `count` is in the hand at `f` of the reload.
fn round_in_hand(f: f64, count: i64) -> bool {
    let into = f - FEED_START;
    if into < 0.0 || f >= FEED_END {
        return false;
    }
    let span = (FEED_END - FEED_START) / count.max(1) as f64;
    (into % span) / span < FEED_AT_SEAT
}

/// The support hand moved by `carry`, in the holder's (model) space; `None` when either is not finite.
fn in_hand(view: &mut Gd<Node3D>, carry: Vector3, k: &MagazineNames) -> Option<Vector3> {
    let holder = held::<Node3D>(view, &k.holder)?;
    let hand = view
        .call(&k.support_hand, &[])
        .try_to::<Vector3>()
        .ok()?;
    let at = holder.get_transform().affine_inverse() * (hand + carry);
    at.is_finite().then_some(at)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewMagazine {}

#[godot_api]
impl GSSimViewMagazine {
    /// Stands the view's magazine where a reload at `f` (0 to 1) has it. `rest` is its place in the gun and `own` the
    /// gun's own magazine node, null for a gun without one.
    #[func]
    fn place(mut view: Gd<Node3D>, f: f64, rest: Transform3D, own: Option<Gd<Node3D>>) {
        crate::calls::hit("GSSimViewMagazine.place");
        let f = clampf(f, 0.0, 1.0);
        if let Some(mut own) = own {
            own.set_visible(!(OWN_OUT..SEATED).contains(&f));
        }
        KEYS.with(|k| {
            let (Some(art), Some(mut magazine)) = (
                held::<Object>(&view, &k.art),
                held::<Node3D>(&view, &k.magazine),
            ) else {
                return;
            };
            let carried = (CARRIED..SEATED).contains(&f);
            let mut at = rest;
            let mut shown = true;
            if read::<bool>(&view, &k.feeds) {
                let fed = if round_in_hand(f, read(&art, &k.load_count)) {
                    in_hand(&mut view, FEED_CARRY, k)
                } else {
                    None
                };
                shown = fed.is_some();
                at.origin = fed.unwrap_or(rest.origin);
            } else if read::<bool>(&art, &k.magazine_loose) {
                shown = carried;
                if carried {
                    at.origin = in_hand(&mut view, LOOSE_CARRY, k).unwrap_or(rest.origin);
                }
            } else if (FALLS..GONE).contains(&f) {
                // Falls, faster as it goes, and tips forward off the hand's line.
                let drop = (f - FALLS) / (GONE - FALLS);
                at.origin += Vector3::new(
                    0.0,
                    (-0.40 * drop * drop - 0.04 * drop) as f32,
                    (0.02 * drop) as f32,
                );
                at.basis = tipped(rest.basis, -35.0 * drop);
            } else if (GONE..CARRIED).contains(&f) {
                shown = false;
            } else if carried {
                let settle = clampf((f - CARRIED) / (SEATED - CARRIED), 0.0, 1.0);
                let carry = read::<Vector3>(&art, &k.magazine_carry)
                    .lerp(SEAT_CARRY, (settle * settle * settle) as f32);
                at.origin = in_hand(&mut view, carry, k).unwrap_or(rest.origin);
                at.basis = tipped(rest.basis, -20.0 * (1.0 - settle));
            }
            magazine.set_visible(shown);
            magazine.set_transform(at);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_is_in_the_hand_until_it_is_seated() {
        assert!(!round_in_hand(0.25, 1));
        assert!(round_in_hand(0.27, 1));
        assert!(!round_in_hand(0.69, 1));
        assert!(!round_in_hand(0.70, 1));
        // The second of two starts half way.
        assert!(!round_in_hand(0.47, 2));
        assert!(round_in_hand(0.49, 2));
    }
}
