//! `GSSimZeeMagazine`: the separate magazine (or the loose round) of a Zee first-person reload without its own composed
//! sequence, one call a frame, timed to the pose's reload keys: out while the gun rolls onto its side (0.10 to 0.28), in
//! the hand from 0.36, seated with the jolt at 0.58.
//!
//! The support hand and the hand-fed round stay hooks of the view model, asked only in the frames that carry something.

use godot::builtin::AnyDictionary;
use godot::classes::{Node3D, RefCounted};
use godot::prelude::*;

use crate::names::{held, names, read};

names!(MagazineNames {
    art = "_art",
    holder = "_holder",
    magazine = "_magazine",
    feeds = "_feeds",
    support_hand = "_support_hand",
    fed_round = "_fed_round",
    magazine_loose,
    magazine_carry,
});

thread_local! {
    static KEYS: MagazineNames = MagazineNames::default();
}

const OUT: f64 = 0.10;
const GONE: f64 = 0.28;
const FETCHED: f64 = 0.36;
const SEATED: f64 = 0.58;
/// A loose round is held up between the fingertips, higher than a magazine: inside the fist, the hand fetched nothing.
const FINGERTIPS: Vector3 = Vector3::new(0.0, 0.065, 0.0);
/// Where a magazine stands over the palm as it is seated.
const PALM: Vector3 = Vector3::new(0.0, 0.035, 0.0);

/// A magazine `f` of the way through the reload falls, faster as it goes, off the hand's line; `None` out of the fall.
fn fall(f: f64) -> Option<(Vector3, f64)> {
    (OUT..GONE).contains(&f).then(|| {
        let drop = (f - OUT) / (GONE - OUT);
        let down = -0.40 * drop * drop - 0.04 * drop;
        (Vector3::new(0.0, down as f32, (0.02 * drop) as f32), -35.0 * drop)
    })
}

fn tipped(rest: Basis, degrees: f64) -> Basis {
    rest * Basis::from_axis_angle(Vector3::RIGHT, degrees.to_radians() as f32)
}

/// Where the support hand holds something `carry` over it, in the holder's (model) space.
fn in_hand(view: &mut Gd<Node3D>, carry: Vector3, k: &MagazineNames) -> Option<Vector3> {
    let holder = held::<Node3D>(view, &k.holder)?;
    let hand = view.call(&k.support_hand, &[]).try_to::<Vector3>().ok()?;
    let at = holder.get_transform().affine_inverse() * (hand + carry);
    at.is_finite().then_some(at)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZeeMagazine {}

#[godot_api]
impl GSSimZeeMagazine {
    /// Places the view's separate magazine at `f` of the reload. `rest` is where it is seated, `own` the gun model's
    /// own magazine, which the separate one stands in for only while it is out of the gun.
    #[func]
    fn place(mut view: Gd<Node3D>, f: f64, rest: Transform3D, own: Option<Gd<Node3D>>) {
        crate::calls::hit("GSSimZeeMagazine.place");
        KEYS.with(|k| {
            let (Some(art), Some(mut magazine)) = (
                held::<Object>(&view, &k.art),
                held::<Node3D>(&view, &k.magazine),
            ) else {
                return;
            };
            let f = f.clamp(0.0, 1.0);
            let own_out = (OUT..SEATED).contains(&f);
            let has_own = own.is_some();
            if let Some(mut own) = own {
                own.set_visible(!own_out);
            }
            let carried = (FETCHED..SEATED).contains(&f);
            let mut shown = true;
            let mut at = rest;
            if read::<bool>(&view, &k.feeds) {
                // Fetched, carried to where its push starts and pushed home.
                let fed = view
                    .call(&k.fed_round, &[f.to_variant()])
                    .try_to::<AnyDictionary>()
                    .ok()
                    .and_then(|row| row.get("at"))
                    .and_then(|at| at.try_to::<Vector3>().ok());
                shown = fed.is_some();
                at.origin = fed.unwrap_or(rest.origin);
            } else if read::<bool>(&art, &k.magazine_loose) {
                shown = carried;
                if shown {
                    at.origin = in_hand(&mut view, FINGERTIPS, k).unwrap_or(rest.origin);
                }
            } else if let Some((down, tip)) = fall(f) {
                at = Transform3D::new(tipped(rest.basis, tip), rest.origin + down);
            } else if (GONE..FETCHED).contains(&f) {
                shown = false;
            } else if carried && held::<Node3D>(&view, &k.holder).is_some() {
                let settle = (f - FETCHED) / (SEATED - FETCHED);
                let carry: Vector3 = read(&art, &k.magazine_carry);
                let carry = carry.lerp(PALM, settle.powi(3) as f32);
                at.origin = in_hand(&mut view, carry, k).unwrap_or(rest.origin);
                at.basis = tipped(rest.basis, -20.0 * (1.0 - settle));
            }
            magazine.set_visible(shown && (!has_own || own_out));
            magazine.set_transform(at);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_magazine_falls_only_between_the_pull_and_the_reach() {
        assert!(fall(0.05).is_none());
        assert!(fall(0.28).is_none());
        let (down, tip) = fall(0.19).unwrap();
        assert!((down.y + 0.12).abs() < 1e-6);
        assert!((tip + 17.5).abs() < 1e-9);
    }
}
