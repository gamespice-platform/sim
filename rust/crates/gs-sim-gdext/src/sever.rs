//! `GSSimSever`: which parts of a body a death takes off (`gs_sim_damage::sever`), one call a death on the server.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_damage::Group;
use gs_sim_damage::sever::{
    Mode, Pellet, SeverBody, SeverHit, SeverRules, Volley, sever, shown_of,
};
use gs_sim_math::Vec3;

fn vec(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub(crate) fn group_of(name: &str) -> Group {
    match name {
        "head" => Group::HEAD,
        "chest" => Group::CHEST,
        "stomach" => Group::STOMACH,
        "arm" => Group::ARM,
        "leg" => Group::LEG,
        "neck" => Group::NECK,
        "hand" => Group::HAND,
        "foot" => Group::FOOT,
        "knee" => Group::KNEE,
        _ => Group::GENERIC,
    }
}

fn field<T: FromGodot>(obj: &Gd<Object>, name: &str) -> Option<T> {
    obj.get(name).try_to_relaxed::<T>().ok()
}

fn pellet_of(damage: &Gd<Object>) -> Pellet {
    let point: Vector3 = field(damage, "point").unwrap_or(Vector3::ZERO);
    let group: StringName = field(damage, "hit_group").unwrap_or_default();
    Pellet {
        group: group_of(&group.to_string()),
        point: (point != Vector3::ZERO).then(|| vec(point)),
    }
}

/// How many pellets a gs-combat `GSShot` fired, and those on `victim`. A pellet refused because the body was already
/// dead landed on it as well.
fn volley_of(shot: &Gd<Object>, victim: i64) -> (usize, Vec<Pellet>) {
    let fired = field::<AnyArray>(shot, "pellets").map_or(0, |p| p.len());
    if fired < 2 {
        return (fired, Vec::new());
    }
    let landed = field::<AnyArray>(shot, "damages").map_or_else(Vec::new, |rows| {
        rows.iter_shared()
            .filter_map(|v| v.try_to::<Gd<Object>>().ok())
            .filter(|d| field::<i64>(d, "victim") == Some(victim))
            .map(|d| pellet_of(&d))
            .collect()
    });
    (fired, landed)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSever {}

#[godot_api]
impl GSSimSever {
    /// The parts a death takes off, as bits: head 1, left arm 2, right arm 4, left leg 8, right leg 16; 0 for none,
    /// and -1 with an error for a call that is not the one below.
    ///
    /// [param damage] is the lethal gs-combat `GSDamage` and [param shot] the `GSShot` that did it, or null: its
    /// pellets on this victim are read here. [param shown] is the rows `[id, feet xyz, crouch or -1]` the shot was
    /// traced against, empty for none. [param body] is `[feet xyz, crouch 0..1, yaw in degrees, scale, zone height
    /// crouched over standing]` now. [param gun] is `[power 0..1, falloff start, falloff min, max range, critical,
    /// blast, pellets a shot]`: a shot not given (a pellet flown as a projectile) counts as one pellet of them.
    /// [param rules] is `[mode 0 none 1 limbs 2 all, limbs, criticals only, min power, blast damage of full power,
    /// share of the pellets of full power]`.
    #[func]
    pub(crate) fn parts(
        &self,
        damage: Gd<Object>,
        shot: Option<Gd<Object>>,
        shown: PackedFloat64Array,
        body: PackedFloat64Array,
        gun: PackedFloat64Array,
        rules: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimSever.parts");
        let (Ok(b), Ok(g), Ok(r)) = (
            <[f64; 7]>::try_from(body.as_slice()),
            <[f64; 7]>::try_from(gun.as_slice()),
            <[f64; 6]>::try_from(rules.as_slice()),
        ) else {
            godot_error!("GSSimSever.parts: body, gun and rules take 7, 7 and 6 numbers");
            return -1;
        };
        let Some(victim) = field::<i64>(&damage, "victim") else {
            godot_error!("GSSimSever.parts: the damage has no victim");
            return -1;
        };
        let stood = |feet: Vec3, crouch: f64| SeverBody {
            feet,
            yaw: b[4],
            scale: b[5],
            squeeze: 1.0 + (b[6] - 1.0) * crouch.clamp(0.0, 1.0),
        };
        #[allow(clippy::cast_possible_truncation)]
        let now = stood(Vec3::new(b[0] as f32, b[1] as f32, b[2] as f32), b[3]);
        let mut bodies = Vec::with_capacity(2);
        if let Some((feet, crouch)) = shown_of(shown.as_slice(), victim) {
            bodies.push(stood(feet, if crouch < 0.0 { b[3] } else { crouch }));
        }
        bodies.push(now);
        let lethal = pellet_of(&damage);
        let hit = SeverHit {
            group: lethal.group,
            point: lethal.point,
            direction: vec(field(&damage, "direction").unwrap_or(Vector3::ZERO)),
            damage: field(&damage, "amount").unwrap_or(0.0),
            distance: field(&damage, "distance").unwrap_or(0.0),
            power: g[0],
            falloff_start: g[1],
            falloff_min: g[2],
            max_range: g[3],
            critical: g[4] != 0.0,
            blast: g[5] != 0.0,
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let rules = SeverRules {
            mode: match r[0] as i64 {
                0 => Mode::None,
                2 => Mode::Explode,
                _ => Mode::Limbs,
            },
            limbs: r[1].max(0.0) as usize,
            criticals_only: r[2] != 0.0,
            min_power: r[3],
            blast_damage: r[4],
            pellet_share: r[5],
        };
        let (mut fired, mut landed) = shot.map_or((0, Vec::new()), |s| volley_of(&s, victim));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        if fired < 2 {
            fired = g[6].max(0.0) as usize;
            landed.push(lethal);
        }
        let volley = Volley {
            fired,
            landed: &landed,
        };
        i64::from(sever(&hit, &volley, &bodies, &rules))
    }
}
