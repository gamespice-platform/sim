//! `GSSimZeeHands`: where the Zee first-person gun's hands are, every frame: on the grip and the fore-end, through a
//! reload, or easing home from a cut one; handed out by the view's `hands_reached` and reached by its arms.
//!
//! The support hand is one answer for the hands and for the magazine or round it carries (`super::magazine`): the two
//! must not part.

use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_hold::magazine_hand::{Change, sample};
use gs_sim_hold::{keys_from_rows, sample_field};

use crate::names::{held, names, read};
use crate::stock::Stock;
static ARMS: Stock = Stock::new("zee_view_arms.gd", &["reach"]);
static ART: Stock = Stock::new("zee_weapon_art.gd", &["has_model"]);
use crate::reload_seq::GSSimReloadSequence;
use crate::weapon_fx::aim::ease;
use crate::world_hold::{gv, v3};

names!(HandNames {
    art = "_art",
    aim_node = "_aim_node",
    animated = "_animated",
    holder = "_holder",
    frame = "_hands_frame",
    arms = "_arms",
    seq = "_seq",
    native = "_native",
    reload_fraction = "_reload_fraction",
    release = "_release",
    release_at = "_release_at",
    grip_at = "_grip_at",
    fore_at = "_fore_at",
    grip_axis = "_grip_axis",
    fore_axis = "_fore_axis",
    grip_radius = "_grip_radius",
    well = "_well",
    has_well = "_has_well",
    feeds = "_feeds",
    feed_keys = "_feed_keys",
    hands_scale,
    hands_min_distance,
    hands_reached,
    // The art.
    pose,
    has_model,
    model_path,
    hands_life,
    world_scale,
    load_count,
    // The arms.
    reach,
    support_free,
    support_blend,
});

thread_local! {
    static KEYS: HandNames = HandNames::default();
}

/// The share of a reload the support hand spends leaving the grip for the well, and returning.
const SUPPORT_EASE: f64 = 0.12;
/// How far below the well a generic reload's hand holds the magazine, and the length of that magazine.
const GENERIC_GRAB: f64 = 0.035;
const GENERIC_LENGTH: f64 = 0.15;
/// The share of a reload hand-fed rounds go in, where in each round's share it is home, and its place over the hand
/// (`FEED_START`, `FEED_END`, `FEED_AT_SEAT` and `FEED_CARRY` of the script that writes the hand's keys).
const FEED_START: f64 = 0.26;
const FEED_END: f64 = 0.70;
const FEED_AT_SEAT: f64 = 0.82;
const FEED_CARRY: Vector3 = Vector3::new(0.03, 0.06, 0.0);

fn playing(f: f64) -> bool {
    f > 0.0 && f < 1.0
}

/// The generic magazine change's hand: on the magazine at 0.16, fetched by 0.36, the fresh one seated at 0.58, home by 0.78.
fn generic(well: Vector3, home: Vector3, f: f64) -> Vector3 {
    let mut well = v3(well);
    well.y += (GENERIC_LENGTH * 0.55 - GENERIC_GRAB) as f32;
    let change = Change {
        well,
        out_dir: v3(Vector3::DOWN),
        away: v3(Vector3::new(0.0, -0.205, 0.08)),
        length: GENERIC_LENGTH,
        line_up: 1.8,
        line_up_at: 0.6,
        marks: [0.16, 0.24, 0.36, 0.5, 0.58, 0.78],
    };
    gv(sample(&change, f, v3(home)).hand)
}

/// Whether a hand-fed round is in the hand at `f` of a reload of `count` rounds.
fn round_in_hand(f: f64, count: i64) -> bool {
    let span = (FEED_END - FEED_START) / count.max(1) as f64;
    let into = f - FEED_START;
    into >= 0.0 && f < FEED_END && (into % span) / span < FEED_AT_SEAT
}

/// How much of a cut reload's pose is left in the hands: 1 just cut, 0 home.
fn release_weight(view: &Gd<Node3D>, k: &HandNames) -> f64 {
    ease(read::<f64>(view, &k.release).clamp(0.0, 1.0))
}

/// The composed reload being played, if any.
fn sequence(view: &Gd<Node3D>, k: &HandNames) -> Option<Gd<GSSimReloadSequence>> {
    held::<GSSimReloadSequence>(&held::<Object>(view, &k.seq)?, &k.native)
}

/// The support hand at `f` of the reload, in the aim node's space.
fn support_at(view: &Gd<Node3D>, f: f64, k: &HandNames) -> Vector3 {
    let fore: Vector3 = read(view, &k.fore_at);
    if !playing(f) {
        return fore;
    }
    if let Some(seq) = sequence(view, k) {
        return seq.bind().hands(f).0;
    }
    if !read::<bool>(view, &k.has_well) {
        return fore;
    }
    if read::<bool>(view, &k.feeds) {
        let rows: PackedFloat64Array = read(view, &k.feed_keys);
        return gv(sample_field(&keys_from_rows(rows.as_slice()), f, false));
    }
    generic(read(view, &k.well), fore, f)
}

/// The support hand this frame, a cut reload's easing home with the gun.
fn support_now(view: &Gd<Node3D>, k: &HandNames) -> Vector3 {
    let f: f64 = read(view, &k.reload_fraction);
    let left = release_weight(view, k);
    if left > 0.0 && f <= 0.0 {
        let fore: Vector3 = read(view, &k.fore_at);
        return fore.lerp(support_at(view, read(view, &k.release_at), k), left as f32);
    }
    support_at(view, f, k)
}

/// Where the support hand holds something `carry` over it, in the holder's (model) space.
pub(super) fn in_hand(view: &Gd<Node3D>, carry: Vector3) -> Option<Vector3> {
    KEYS.with(|k| {
        let holder = held::<Node3D>(view, &k.holder)?;
        let at = holder.get_transform().affine_inverse() * (support_now(view, k) + carry);
        at.is_finite().then_some(at)
    })
}

/// A hand-fed round in the hand at `f`, in the holder's space; `None` when it is in the gun or not yet fetched.
pub(super) fn fed_round(view: &Gd<Node3D>, art: &Gd<Object>, f: f64) -> Option<Vector3> {
    let count = KEYS.with(|k| read::<i64>(art, &k.load_count));
    round_in_hand(f, count)
        .then(|| in_hand(view, FEED_CARRY))
        .flatten()
}

/// The scale the hands' frame shrinks the drawn weapon by about the eye, so a game's life-size arms reach the drawn
/// grip: the holder's scale across the view over the art's size in a hand, never bringing a grip drawn `drawn` metres
/// from the eye nearer than `nearest`.
fn frame_scale(across: f64, life: f64, world: f64, hands: f64, drawn: f64, nearest: f64) -> f64 {
    let real = if life > 0.0 { life } else { world };
    let real = if real > 0.0 { real } else { 1.0 };
    let scale = (across / real).max(0.001) / hands.max(0.01);
    if nearest > 0.0 && drawn > 0.0 {
        scale.min(drawn / nearest)
    } else {
        scale
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZeeHands {}

#[godot_api]
impl GSSimZeeHands {
    /// The support hand at `f` of the reload, in the aim node's space.
    #[func]
    fn support_hand(view: Gd<Node3D>, f: f64) -> Vector3 {
        crate::calls::hit("GSSimZeeHands.support_hand");
        KEYS.with(|k| support_at(&view, f, k))
    }

    /// A frame's hands: hands their points out (`hands_reached`) and has the view's arms reach them. The hands follow
    /// the gun while the built arms' shoulders stay put in the view, so neither a wall's pull-back nor a reload swings
    /// them up into view or past the near plane.
    #[func]
    pub(crate) fn place(mut view: Gd<Node3D>) {
        crate::calls::hit("GSSimZeeHands.place");
        KEYS.with(|k| {
            let (Some(mut art), Some(aim_node), Some(animated)) = (
                held::<Object>(&view, &k.art),
                held::<Node3D>(&view, &k.aim_node),
                held::<Node3D>(&view, &k.animated),
            ) else {
                return;
            };
            let mut aim = aim_node.get_transform();
            let modelled = if ART.own(&art) != 0 {
                art.call(&k.has_model, &[])
                    .try_to_relaxed::<bool>()
                    .unwrap_or(false)
            } else {
                !read::<GString>(&art, &k.model_path).is_empty()
            };
            let pose = if modelled {
                read::<StringName>(&art, &k.pose)
            } else {
                StringName::from("fists")
            };
            let f: f64 = read(&view, &k.reload_fraction);
            let cut_at: f64 = read(&view, &k.release_at);
            let left = release_weight(&view, k);
            let seq = sequence(&view, k);
            let in_seq = seq.is_some() && playing(f);
            let right = match &seq {
                Some(seq) if in_seq => seq.bind().hands(f).1,
                Some(seq) if left > 0.0 => seq.bind().hands(cut_at).1 * left as f32,
                _ => Vector3::ZERO,
            };
            let mut grip = aim * (read::<Vector3>(&view, &k.grip_at) + right);
            let mut fore = aim * support_now(&view, k);

            let hands: f64 = read(&view, &k.hands_scale);
            let nearest: f64 = read(&view, &k.hands_min_distance);
            let mut anchor = animated.clone();
            if (hands != 1.0 || nearest > 0.0)
                && let Some(mut frame) = held::<Node3D>(&view, &k.frame)
            {
                let eye = view.get_transform();
                let gun = eye * animated.get_transform();
                let holder = held::<Node3D>(&view, &k.holder)
                    .map_or(Transform3D::IDENTITY, |holder| holder.get_transform());
                let scale = frame_scale(
                    f64::from((gun * aim * holder).basis.col_a().length()),
                    read(&art, &k.hands_life),
                    read(&art, &k.world_scale),
                    hands,
                    f64::from((gun * grip).length()),
                    nearest,
                );
                // A point scaled about the eye lands on the same pixel, so the hands still cover the weapon.
                let shrink = Transform3D::new(
                    Basis::from_scale(Vector3::splat((1.0 / scale) as f32)),
                    Vector3::ZERO,
                );
                frame.set_transform(eye.affine_inverse() * shrink * gun);
                anchor = frame;
            }
            view.emit_signal(
                &k.hands_reached,
                &[
                    anchor.to_variant(),
                    grip.to_variant(),
                    fore.to_variant(),
                    pose.to_variant(),
                ],
            );

            let Some(mut arms) =
                held::<Node3D>(&view, &k.arms).filter(|arms| arms.has_method(&k.reach))
            else {
                return;
            };
            if arms
                .get_parent()
                .is_some_and(|parent| parent.instance_id() == animated.instance_id())
            {
                let into = animated.get_transform();
                arms.set_transform(into.affine_inverse());
                aim = into * aim;
                grip = into * grip;
                fore = into * fore;
            }
            // A game's own arms may have neither property.
            if !arms.get(&k.support_free).is_nil() {
                let changing = read::<bool>(&view, &k.has_well)
                    && !read::<bool>(&view, &k.feeds)
                    && playing(f);
                arms.set(
                    &k.support_free,
                    &(in_seq || left > 0.0 || changing).to_variant(),
                );
            }
            if !arms.get(&k.support_blend).is_nil() {
                let (at, share) = if left > 0.0 { (cut_at, left) } else { (f, 1.0) };
                let blend = (at.min(1.0 - at) / SUPPORT_EASE).clamp(0.0, 1.0) * share;
                arms.set(&k.support_blend, &blend.to_variant());
            }
            if ARMS.extends(&arms) && ARMS.own(&arms) == 0 {
                super::arms::GSSimZeeArms::reach(
                    arms,
                    grip,
                    fore,
                    pose,
                    aim.basis * read::<Vector3>(&view, &k.grip_axis),
                    aim.basis * read::<Vector3>(&view, &k.fore_axis),
                    read(&view, &k.grip_radius),
                );
                return;
            }
            let mut points = vec![grip.to_variant(), fore.to_variant(), pose.to_variant()];
            // They may also answer the older three-argument reach; they get no axes.
            if arms.get_method_argument_count(&k.reach) >= 6 {
                points.push((aim.basis * read::<Vector3>(&view, &k.grip_axis)).to_variant());
                points.push((aim.basis * read::<Vector3>(&view, &k.fore_axis)).to_variant());
                points.push(read::<f64>(&view, &k.grip_radius).to_variant());
            }
            arms.call(&k.reach, &points);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generic_hand_fetches_below_the_well_seats_under_it_and_returns() {
        let (well, home) = (Vector3::new(0.0, -0.1, -0.2), Vector3::new(0.0, 0.0, -0.4));
        assert!(generic(well, home, 0.4).y < well.y - 0.15);
        let seat = generic(well, home, 0.58);
        assert!((seat - (well + Vector3::DOWN * GENERIC_GRAB as f32)).length() < 0.01);
        assert_eq!(generic(well, home, 0.9), home);
    }

    #[test]
    fn a_round_is_in_the_hand_only_while_it_is_fed() {
        assert!(!round_in_hand(0.2, 2));
        assert!(round_in_hand(0.3, 2));
        assert!(!round_in_hand(0.47, 2));
        assert!(round_in_hand(0.5, 2));
        assert!(!round_in_hand(0.7, 2));
    }

    #[test]
    fn a_close_grip_is_held_off_the_eye() {
        assert!((frame_scale(3.0, 0.0, 1.5, 1.0, 1.0, 0.0) - 2.0).abs() < 1e-9);
        assert!((frame_scale(3.0, 0.0, 1.5, 1.0, 0.5, 0.5) - 1.0).abs() < 1e-9);
    }
}
