//! Reload choreography by the kind of gun, for `carry`: where the support hand is and how the gun is canted,
//! tipped and knocked at each second of a reload. Kind 0 keeps the one magazine path every class shared.
//! The reload's length is the game's, so a kind that takes long (shells, belt) ends in a cycle it repeats
//! for as long as the reload lasts instead of leaving the hands still.

use crate::{quat_axis_angle, smoothstep};
use gs_sim_math::{Quat, Vec3, quat_mul};

/// A box or drum magazine, then the charging handle.
pub const MAGAZINE: u8 = 1;
/// Shells pushed into the port one at a time.
pub const SHELLS: u8 = 2;
/// A box hung under a machine gun, its belt laid in and the handle pulled.
pub const BELT_BOX: u8 = 3;
/// A rocket slid in from the muzzle.
pub const TUBE: u8 = 4;

#[derive(Clone, Copy, Debug)]
enum At {
    /// The fore-end grip the style gives.
    Fore,
    /// A point of the gun's frame.
    Gun,
    /// A point from the chest: the pouches.
    Chest,
}

/// Seconds in; where the hand is; the gun's cant and pitch in degrees; how far it is knocked, gun frame.
#[derive(Clone, Copy, Debug)]
struct Key(f64, At, [f64; 3], f64, f64, [f64; 3]);

const NONE: [f64; 3] = [0.0; 3];
const POUCH: [f64; 3] = [-0.14, -0.30, -0.08];
const WELL: [f64; 3] = [0.0, -0.10, -0.08];

const MAGAZINE_KEYS: [Key; 11] = [
    Key(0.00, At::Fore, NONE, 0.0, 0.0, NONE),
    Key(0.25, At::Gun, WELL, -28.0, 10.0, NONE),
    Key(
        0.50,
        At::Gun,
        [-0.02, -0.26, -0.08],
        -28.0,
        10.0,
        [0.0, -0.015, 0.0],
    ),
    Key(0.80, At::Chest, POUCH, -20.0, 8.0, NONE),
    Key(1.05, At::Chest, POUCH, -20.0, 8.0, NONE),
    Key(1.35, At::Gun, [0.0, -0.20, -0.09], -30.0, 14.0, NONE),
    Key(
        1.47,
        At::Gun,
        [0.0, -0.08, -0.08],
        -30.0,
        14.0,
        [0.0, 0.035, 0.0],
    ),
    Key(1.75, At::Gun, [-0.05, 0.04, -0.10], 16.0, 6.0, NONE),
    Key(
        1.90,
        At::Gun,
        [-0.05, 0.04, 0.03],
        16.0,
        6.0,
        [0.0, 0.0, 0.03],
    ),
    Key(2.00, At::Gun, [-0.05, 0.04, -0.08], 8.0, 4.0, NONE),
    Key(2.25, At::Fore, NONE, 0.0, 0.0, NONE),
];

const SHELL_KEYS: [Key; 6] = [
    Key(0.00, At::Fore, NONE, 0.0, 0.0, NONE),
    Key(0.30, At::Chest, POUCH, -30.0, 12.0, NONE),
    Key(0.55, At::Gun, [-0.02, -0.09, -0.13], -34.0, 14.0, NONE),
    Key(
        0.68,
        At::Gun,
        [-0.01, -0.05, -0.20],
        -34.0,
        14.0,
        [0.0, 0.012, -0.012],
    ),
    Key(0.76, At::Gun, [-0.03, -0.11, -0.14], -34.0, 14.0, NONE),
    Key(1.02, At::Chest, POUCH, -30.0, 12.0, NONE),
];

const BELT_KEYS: [Key; 12] = [
    Key(0.00, At::Fore, NONE, 0.0, 0.0, NONE),
    Key(0.45, At::Gun, [-0.03, -0.16, -0.14], -18.0, -8.0, NONE),
    Key(
        0.85,
        At::Gun,
        [-0.10, -0.30, -0.10],
        -18.0,
        -8.0,
        [0.0, -0.02, 0.0],
    ),
    Key(1.30, At::Chest, POUCH, -10.0, -4.0, NONE),
    Key(1.90, At::Gun, [-0.08, -0.28, -0.13], -18.0, -8.0, NONE),
    Key(
        2.20,
        At::Gun,
        [-0.02, -0.14, -0.14],
        -18.0,
        -8.0,
        [0.0, 0.03, 0.0],
    ),
    // The belt over the top and the handle, again until the reload ends.
    Key(2.60, At::Gun, [-0.04, 0.07, -0.16], 14.0, -4.0, NONE),
    Key(
        2.95,
        At::Gun,
        [-0.01, 0.07, -0.07],
        14.0,
        -4.0,
        [0.0, -0.015, 0.0],
    ),
    Key(3.30, At::Gun, [-0.08, 0.00, -0.14], 6.0, -6.0, NONE),
    Key(
        3.55,
        At::Gun,
        [-0.08, 0.00, 0.03],
        6.0,
        -6.0,
        [0.0, 0.0, 0.035],
    ),
    Key(3.80, At::Gun, [-0.08, 0.00, -0.14], 6.0, -6.0, NONE),
    Key(4.20, At::Gun, [-0.04, 0.07, -0.16], 14.0, -4.0, NONE),
];

const TUBE_KEYS: [Key; 8] = [
    Key(0.00, At::Fore, NONE, 0.0, 0.0, NONE),
    Key(0.50, At::Chest, POUCH, 0.0, -4.0, NONE),
    Key(0.80, At::Chest, POUCH, 0.0, -4.0, NONE),
    Key(1.40, At::Gun, [-0.04, 0.02, -0.52], -10.0, -10.0, NONE),
    Key(
        1.90,
        At::Gun,
        [-0.01, 0.01, -0.34],
        -10.0,
        -10.0,
        [0.0, 0.0, 0.025],
    ),
    Key(2.25, At::Gun, [-0.06, -0.02, -0.34], 12.0, -6.0, NONE),
    Key(2.60, At::Gun, [-0.06, -0.02, -0.36], -8.0, -6.0, NONE),
    Key(3.00, At::Fore, NONE, 0.0, 0.0, NONE),
];

/// The keys of `kind` and the one its cycle goes back to, none for a path that runs once.
fn keys(kind: u8) -> Option<(&'static [Key], Option<usize>)> {
    match kind {
        MAGAZINE => Some((&MAGAZINE_KEYS, None)),
        SHELLS => Some((&SHELL_KEYS, Some(1))),
        BELT_BOX => Some((&BELT_KEYS, Some(6))),
        TUBE => Some((&TUBE_KEYS, None)),
        _ => None,
    }
}

/// The two keys `t` sits between and how far from the first to the second, eased.
fn sample(kind: u8, t: f64) -> Option<(Key, Key, f64)> {
    let (keys, cycle) = keys(kind)?;
    let end = keys[keys.len() - 1].0;
    let mut t = t.max(0.0);
    if let Some(from) = cycle {
        let start = keys[from].0;
        if t > end {
            t = start + (t - start) % (end - start);
        }
    }
    let next = keys.iter().position(|k| k.0 > t).unwrap_or(keys.len() - 1);
    let (a, b) = (keys[next.max(1) - 1], keys[next.max(1)]);
    Some((a, b, smoothstep(a.0, b.0, t)))
}

fn vec(a: [f64; 3]) -> Vec3 {
    Vec3::new(a[0] as f32, a[1] as f32, a[2] as f32)
}

fn mix(a: Vec3, b: Vec3, u: f64) -> Vec3 {
    a + (b - a).scale(u)
}

/// What the reload does to the gun `t` seconds in, at `weight`: the turn about the grip and the knock in the
/// gun's frame (metres of a 1.8 m figure). None for kind 0.
pub(crate) fn gun(kind: u8, t: f64, weight: f64) -> Option<(Quat, Vec3)> {
    let (a, b, u) = sample(kind, t)?;
    let cant = (a.3 + (b.3 - a.3) * u) * weight;
    let pitch = (a.4 + (b.4 - a.4) * u) * weight;
    let turn = quat_mul(
        quat_axis_angle(Vec3::new(0.0, 0.0, 1.0), cant.to_radians() as f32),
        quat_axis_angle(Vec3::new(1.0, 0.0, 0.0), pitch.to_radians() as f32),
    );
    Some((turn, mix(vec(a.5), vec(b.5), u).scale(weight)))
}

/// The support hand `t` seconds in: `fore` is the style's grip, `gun` and `chest` place a point of the gun's
/// frame and one from the chest. None for kind 0.
pub(crate) fn hand(
    kind: u8,
    t: f64,
    fore: Vec3,
    gun: impl Fn(Vec3) -> Vec3,
    chest: impl Fn(Vec3) -> Vec3,
) -> Option<Vec3> {
    let (a, b, u) = sample(kind, t)?;
    let place = |k: Key| match k.1 {
        At::Fore => fore,
        At::Gun => gun(vec(k.2)),
        At::Chest => chest(vec(k.2)),
    };
    Some(mix(place(a), place(b), u))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_reload_keeps_the_hand_moving_and_kind_zero_is_left_alone() {
        let at = |kind, t| hand(kind, t, Vec3::default(), |p| p, |p| p);
        assert!(at(0, 1.0).is_none() && gun(0, 1.0, 1.0).is_none());
        for kind in [SHELLS, BELT_BOX] {
            for s in 0..40 {
                let t = 8.0 + s as f64 * 0.25;
                // Two offsets: an out-and-back stroke can meet itself at one.
                let far = |d| (at(kind, t + d).unwrap() - at(kind, t).unwrap()).length();
                assert!(far(0.1).max(far(0.2)) > 0.001, "kind {kind} still at {t}");
            }
        }
        // A one-off path ends back on the fore-end with the gun straight.
        for kind in [MAGAZINE, TUBE] {
            assert!(at(kind, 9.0).unwrap().length() < 1e-9);
            assert!(gun(kind, 9.0, 1.0).unwrap().1.length() < 1e-9);
        }
    }
}
