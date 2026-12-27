//! Which parts of a body a death takes off: only what the killing hit landed on, and only for a weapon with the
//! power to do it. Decided once a death, on the server.

use crate::Group;
use gs_sim_math::Vec3;

/// The parts of a body that can come off, as bits.
pub const HEAD: u8 = 1;
pub const ARM_L: u8 = 2;
pub const ARM_R: u8 = 4;
pub const LEG_L: u8 = 8;
pub const LEG_R: u8 = 16;
pub const ALL: u8 = 31;

/// Where each part is on a standing body of scale 1: (metres to its right, metres up).
const ANCHORS: [(u8, f64, f64); 5] = [
    (HEAD, 0.0, 1.62),
    (ARM_L, -0.28, 1.15),
    (ARM_R, 0.28, 1.15),
    (LEG_L, -0.12, 0.5),
    (LEG_R, 0.12, 0.5),
];
/// A torso zone holds the arms too: a hit this far to the side, between these heights, met an arm.
const ARM_OUT: f64 = 0.19;
const ARM_LOW: f64 = 0.75;
const ARM_HIGH: f64 = 1.55;
/// No zone of a body reaches farther sideways than this, so a point beyond it was read against the wrong feet.
const REACH: f64 = 0.7;
/// Columns of a row of lag compensated players: id, feet, crouch (or below 0).
pub const SHOWN_ROW: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    None,
    #[default]
    Limbs,
    Explode,
}

/// What a server allows to come off.
#[derive(Clone, Copy, Debug)]
pub struct SeverRules {
    pub mode: Mode,
    /// The most parts one blast takes. A bullet takes one.
    pub limbs: usize,
    pub criticals_only: bool,
    /// The least power, 0 to 1, that takes a part off.
    pub min_power: f64,
    /// The blast damage that counts as full power; 0 leaves a blast its weapon's power.
    pub blast_damage: f64,
    /// The share of a shot's pellets on one part that carries the weapon's whole power; fewer carry their part of it.
    /// 0 judges every pellet at whole power.
    pub pellet_share: f64,
}

impl Default for SeverRules {
    fn default() -> Self {
        Self {
            mode: Mode::Limbs,
            limbs: 1,
            criticals_only: false,
            min_power: 0.6,
            blast_damage: 100.0,
            pellet_share: 0.5,
        }
    }
}

/// The killing hit.
#[derive(Clone, Copy, Debug, Default)]
pub struct SeverHit {
    pub group: Group,
    /// Where it landed; None when the damage has no place (a grenade's, a hazard's).
    pub point: Option<Vec3>,
    /// The way it travelled; zero for none.
    pub direction: Vec3,
    pub damage: f64,
    pub critical: bool,
    pub blast: bool,
    /// The weapon's power, 0 to 1, and how its damage falls off, which its power follows.
    pub power: f64,
    pub distance: f64,
    pub falloff_start: f64,
    pub falloff_min: f64,
    pub max_range: f64,
}

/// One pellet of the killing shot on this body, the lethal one among them.
#[derive(Clone, Copy, Debug)]
pub struct Pellet {
    pub group: Group,
    pub point: Option<Vec3>,
}

/// The killing shot's pellets: how many it fired, and those that met this body. Default for a single bullet or no shot.
#[derive(Clone, Copy, Debug, Default)]
pub struct Volley<'a> {
    pub fired: usize,
    pub landed: &'a [Pellet],
}

/// The body hit, as it stood when it was hit.
#[derive(Clone, Copy, Debug)]
pub struct SeverBody {
    pub feet: Vec3,
    /// Degrees, 0 facing -Z.
    pub yaw: f64,
    pub scale: f64,
    /// Height of its zones now over standing.
    pub squeeze: f64,
}

/// What is left of a weapon's power where the hit landed.
#[must_use]
pub fn power_of(hit: &SeverHit, rules: &SeverRules) -> f64 {
    if hit.blast {
        let force = if rules.blast_damage > 0.0 {
            (hit.damage / rules.blast_damage).clamp(0.0, 1.0)
        } else {
            0.0
        };
        return hit.power.max(force);
    }
    if hit.falloff_min >= 1.0
        || hit.distance <= hit.falloff_start
        || hit.max_range <= hit.falloff_start
    {
        return hit.power;
    }
    let far =
        ((hit.distance - hit.falloff_start) / (hit.max_range - hit.falloff_start)).clamp(0.0, 1.0);
    hit.power * (1.0 + (hit.falloff_min - 1.0) * far)
}

/// A point in the body's own frame at scale 1 standing: (right, up), or None when it is not on this body.
fn local(point: Vec3, body: &SeverBody) -> Option<(f64, f64)> {
    let scale = body.scale.max(0.01);
    let (dx, dy, dz) = (
        f64::from(point.x - body.feet.x) / scale,
        f64::from(point.y - body.feet.y) / scale,
        f64::from(point.z - body.feet.z) / scale,
    );
    let out = dx * dx + dz * dz;
    if out.is_nan() || out > REACH * REACH {
        return None;
    }
    let yaw = body.yaw.to_radians();
    Some((dx * yaw.cos() - dz * yaw.sin(), dy / body.squeeze.max(0.1)))
}

/// The body's feet and crouch as the shooter was shown them, from the rows its shot was traced against.
#[must_use]
pub fn shown_of(rows: &[f64], id: i64) -> Option<(Vec3, f64)> {
    #[allow(clippy::cast_precision_loss, clippy::float_cmp)]
    let row = rows
        .as_chunks::<SHOWN_ROW>()
        .0
        .iter()
        .find(|r| r[0] == id as f64)?;
    #[allow(clippy::cast_possible_truncation)]
    let feet = Vec3::new(row[1] as f32, row[2] as f32, row[3] as f32);
    Some((feet, row[4]))
}

/// The part one bullet or pellet landed on, 0 for the trunk or nowhere on this body.
fn part_of(group: Group, point: Option<Vec3>, bodies: &[SeverBody]) -> u8 {
    let at = place(point, bodies);
    match group {
        Group::HEAD | Group::NECK => HEAD,
        Group::ARM | Group::HAND => at.map_or(0, |(right, _)| side(right, ARM_L, ARM_R)),
        Group::LEG | Group::FOOT | Group::KNEE => {
            at.map_or(0, |(right, _)| side(right, LEG_L, LEG_R))
        }
        _ => match at {
            Some((right, up)) if right.abs() > ARM_OUT && (ARM_LOW..=ARM_HIGH).contains(&up) => {
                side(right, ARM_L, ARM_R)
            }
            _ => 0,
        },
    }
}

fn place(point: Option<Vec3>, bodies: &[SeverBody]) -> Option<(f64, f64)> {
    point.and_then(|p| bodies.iter().find_map(|b| local(p, b)))
}

/// The part a volley's pellets landed on most, and the share of the shot that is. A lethal pellet in the head leaves
/// only the head to choose: a headshot takes no arm. Pellets on different parts are never added up.
fn most_hit(lethal: u8, volley: &Volley, bodies: &[SeverBody]) -> (u8, f64) {
    let mut counts = [0_usize; 5];
    for pellet in volley.landed {
        let part = part_of(pellet.group, pellet.point, bodies);
        if part != 0 {
            counts[part.trailing_zeros() as usize] += 1;
        }
    }
    let of = |part: u8| {
        if part == 0 {
            0
        } else {
            counts[part.trailing_zeros() as usize]
        }
    };
    let mut best = lethal;
    if lethal != HEAD {
        for (part, _, _) in ANCHORS {
            if of(part) > of(best) {
                best = part;
            }
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let share = of(best) as f64 / volley.fired as f64;
    (best, share)
}

/// The parts that come off, 0 for none. `bodies` are the places the body may have stood when it was hit, the likeliest
/// first: the first the point is on is the one it is read against.
#[must_use]
pub fn sever(hit: &SeverHit, volley: &Volley, bodies: &[SeverBody], rules: &SeverRules) -> u8 {
    if rules.mode == Mode::None || (rules.criticals_only && !hit.critical) {
        return 0;
    }
    let mut power = power_of(hit, rules);
    let mut part = part_of(hit.group, hit.point, bodies);
    if !hit.blast && volley.fired > 1 {
        let share;
        (part, share) = most_hit(part, volley, bodies);
        if rules.pellet_share > 0.0 {
            power *= (share / rules.pellet_share).min(1.0);
        }
    }
    // Not `<`: a power that is not a number takes nothing.
    if !(power > 0.0 && power + 1e-6 >= rules.min_power) {
        return 0;
    }
    if rules.mode == Mode::Explode {
        return ALL;
    }
    if hit.blast {
        return blast_parts(hit, place(hit.point, bodies), bodies, rules.limbs);
    }
    part
}

fn side(right: f64, left_part: u8, right_part: u8) -> u8 {
    if right < 0.0 { left_part } else { right_part }
}

/// The parts nearest to where a blast met the body; with no such place, to the side of it the blast came from.
fn blast_parts(hit: &SeverHit, at: Option<(f64, f64)>, bodies: &[SeverBody], limbs: usize) -> u8 {
    let faced = || {
        let body = bodies.first()?;
        if f64::from(hit.direction.length_squared()) < 0.0001 {
            return None;
        }
        let way = hit.direction.normalized();
        let yaw = body.yaw.to_radians();
        let right = f64::from(way.x) * yaw.cos() - f64::from(way.z) * yaw.sin();
        Some((-0.4 * right, 0.9 - 0.8 * f64::from(way.y)))
    };
    let Some((right, up)) = at.or_else(faced) else {
        return 0;
    };
    let mut near = ANCHORS;
    let far = |a: &(u8, f64, f64)| (a.1 - right).powi(2) + (a.2 - up).powi(2);
    near.sort_by(|a, b| far(a).total_cmp(&far(b)));
    near.iter().take(limbs).fold(0, |parts, a| parts | a.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: SeverBody = SeverBody {
        feet: Vec3::new(10.0, 0.0, 5.0),
        yaw: 0.0,
        scale: 1.0,
        squeeze: 1.0,
    };

    fn sniper(group: Group, right: f32, up: f32) -> SeverHit {
        SeverHit {
            group,
            point: Some(Vec3::new(10.0 + right, up, 5.0)),
            power: 1.0,
            damage: 100.0,
            falloff_min: 1.0,
            ..SeverHit::default()
        }
    }

    fn one(hit: &SeverHit) -> u8 {
        sever(hit, &Volley::default(), &[BODY], &SeverRules::default())
    }

    #[test]
    fn a_headshot_takes_the_head_only() {
        for right in [-0.14, 0.0, 0.14] {
            assert_eq!(one(&sniper(Group::HEAD, right, 1.62)), HEAD);
        }
        let mut nowhere = sniper(Group::HEAD, 0.0, 0.0);
        nowhere.point = None;
        assert_eq!(one(&nowhere), HEAD);
    }

    #[test]
    fn a_limb_comes_off_on_the_side_hit() {
        assert_eq!(one(&sniper(Group::CHEST, 0.27, 1.1)), ARM_R);
        assert_eq!(one(&sniper(Group::CHEST, -0.27, 1.1)), ARM_L);
        assert_eq!(one(&sniper(Group::LEG, 0.1, 0.4)), LEG_R);
        assert_eq!(one(&sniper(Group::FOOT, -0.1, 0.1)), LEG_L);
        assert_eq!(
            one(&sniper(Group::CHEST, 0.05, 1.1)),
            0,
            "the middle of a torso"
        );
        assert_eq!(one(&sniper(Group::CHEST, 0.27, 0.6)), 0, "a hip is no arm");
    }

    #[test]
    fn the_side_turns_with_the_body() {
        // Facing +Z (180 degrees) the body's right is world -X; facing -X (90) it is world -Z.
        let hit = sniper(Group::CHEST, 0.27, 1.1);
        let turned = SeverBody { yaw: 180.0, ..BODY };
        assert_eq!(
            sever(&hit, &Volley::default(), &[turned], &SeverRules::default()),
            ARM_L
        );
        let mut north = hit;
        north.point = Some(Vec3::new(10.0, 1.1, 5.0 - 0.27));
        let quarter = SeverBody { yaw: 90.0, ..BODY };
        assert_eq!(
            sever(
                &north,
                &Volley::default(),
                &[quarter],
                &SeverRules::default()
            ),
            ARM_R
        );
    }

    #[test]
    fn a_point_is_read_where_the_shooter_saw_the_body() {
        let rows = [7.0, 1.0, 0.0, 1.0, -1.0, 9.0, 10.0, 0.0, 5.0, 0.5];
        let (feet, crouch) = shown_of(&rows, 9).unwrap();
        assert_eq!((feet, crouch), (BODY.feet, 0.5));
        assert!(shown_of(&rows, 8).is_none());
        // A step to the right since: against where it stands now the same point is its other arm.
        let now = SeverBody {
            feet: Vec3::new(10.5, 0.0, 5.0),
            ..BODY
        };
        let hit = sniper(Group::CHEST, 0.27, 1.1);
        let rules = SeverRules::default();
        assert_eq!(sever(&hit, &Volley::default(), &[BODY, now], &rules), ARM_R);
        assert_eq!(sever(&hit, &Volley::default(), &[now], &rules), ARM_L);
        let gone = SeverBody {
            feet: Vec3::new(30.0, 0.0, 5.0),
            ..BODY
        };
        assert_eq!(
            sever(&hit, &Volley::default(), &[gone, BODY], &rules),
            ARM_R
        );
        assert_eq!(
            sever(&hit, &Volley::default(), &[gone], &rules),
            0,
            "on nobody: no guess"
        );
    }

    #[test]
    fn a_crouch_lowers_the_arms() {
        let low = SeverBody {
            squeeze: 0.6,
            ..BODY
        };
        let hit = sniper(Group::CHEST, 0.27, 0.6);
        assert_eq!(
            sever(&hit, &Volley::default(), &[low], &SeverRules::default()),
            ARM_R
        );
    }

    #[test]
    fn a_weak_gun_takes_nothing() {
        let mut hit = sniper(Group::HEAD, 0.0, 1.62);
        hit.critical = true;
        for power in [0.0, 0.5, f64::NAN] {
            hit.power = power;
            assert_eq!(one(&hit), 0);
        }
        hit.power = 0.0;
        let any = SeverRules {
            min_power: 0.0,
            ..SeverRules::default()
        };
        assert_eq!(
            sever(&hit, &Volley::default(), &[BODY], &any),
            0,
            "no power is no power"
        );
        hit.power = 0.1;
        assert_eq!(sever(&hit, &Volley::default(), &[BODY], &any), HEAD);
    }

    #[test]
    fn a_shotgun_only_close() {
        let mut hit = sniper(Group::HEAD, 0.0, 1.62);
        (hit.power, hit.falloff_start, hit.falloff_min, hit.max_range) = (0.6, 12.0, 0.7, 60.0);
        for (distance, parts) in [(3.0, HEAD), (12.0, HEAD), (20.0, 0), (90.0, 0)] {
            hit.distance = distance;
            assert_eq!(one(&hit), parts, "{distance} m");
        }
    }

    #[test]
    fn a_blast_takes_what_it_met() {
        let mut hit = sniper(Group::GENERIC, -0.1, 0.1);
        (hit.blast, hit.power) = (true, 0.0);
        assert_eq!(one(&hit), LEG_L);
        let two = SeverRules {
            limbs: 2,
            ..SeverRules::default()
        };
        assert_eq!(
            sever(&hit, &Volley::default(), &[BODY], &two),
            LEG_L | LEG_R
        );
        hit.damage = 30.0;
        assert_eq!(one(&hit), 0, "the edge of a blast");
        hit.damage = 100.0;
        hit.point = None;
        assert_eq!(one(&hit), 0, "from nowhere");
        hit.direction = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(
            one(&hit) & (ARM_R | LEG_R | HEAD),
            0,
            "the side it came from"
        );
        assert_ne!(one(&hit), 0);
    }

    #[test]
    fn the_rules_hold() {
        let hit = sniper(Group::CHEST, 0.27, 1.1);
        let with = |mode, criticals_only| SeverRules {
            mode,
            criticals_only,
            ..SeverRules::default()
        };
        assert_eq!(
            sever(&hit, &Volley::default(), &[BODY], &with(Mode::None, false)),
            0
        );
        assert_eq!(
            sever(&hit, &Volley::default(), &[BODY], &with(Mode::Limbs, true)),
            0
        );
        assert_eq!(
            sever(
                &hit,
                &Volley::default(),
                &[BODY],
                &with(Mode::Explode, false)
            ),
            ALL
        );
    }

    /// A nine pellet blast from `distance`: pellets on (group, right, up), the first the lethal one.
    fn shotgun(distance: f64, landed: &[(Group, f32, f32, usize)]) -> u8 {
        let mut hit = sniper(landed[0].0, landed[0].1, landed[0].2);
        (hit.power, hit.falloff_start, hit.falloff_min, hit.max_range) = (0.6, 12.0, 0.7, 26.0);
        hit.distance = distance;
        let mut pellets = Vec::new();
        for &(group, right, up, count) in landed {
            let point = Some(Vec3::new(10.0 + right, up, 5.0));
            pellets.extend(std::iter::repeat_n(Pellet { group, point }, count));
        }
        let volley = Volley {
            fired: 9,
            landed: &pellets,
        };
        sever(&hit, &volley, &[BODY], &SeverRules::default())
    }

    #[test]
    fn a_shotgun_takes_the_part_most_pellets_met() {
        let (head, arm) = ((Group::HEAD, 0.0, 1.62), (Group::CHEST, 0.27, 1.4));
        let on = |a: (Group, f32, f32), n| (a.0, a.1, a.2, n);
        assert_eq!(shotgun(3.0, &[on(head, 7), on(arm, 2)]), HEAD);
        assert_eq!(
            shotgun(3.0, &[on(arm, 1), on(head, 8)]),
            HEAD,
            "a stray that killed"
        );
        assert_eq!(shotgun(3.0, &[on(arm, 6), on(head, 1)]), ARM_R);
        assert_eq!(
            shotgun(3.0, &[on(head, 1), on(arm, 8)]),
            0,
            "a headshot takes no arm"
        );
    }

    #[test]
    fn pellets_on_different_parts_are_not_added_up() {
        let split = [
            (Group::HEAD, 0.0, 1.62, 3),
            (Group::CHEST, 0.27, 1.4, 3),
            (Group::CHEST, -0.27, 1.4, 3),
        ];
        assert_eq!(shotgun(3.0, &split), 0);
        assert_eq!(shotgun(3.0, &[(Group::CHEST, 0.0, 1.1, 9)]), 0, "the trunk");
    }

    #[test]
    fn a_shotgun_at_range_takes_nothing() {
        assert_eq!(
            shotgun(20.0, &[(Group::HEAD, 0.0, 1.62, 9)]),
            0,
            "fallen off"
        );
        assert_eq!(
            shotgun(10.0, &[(Group::HEAD, 0.0, 1.62, 2)]),
            0,
            "spread wide"
        );
    }
}
