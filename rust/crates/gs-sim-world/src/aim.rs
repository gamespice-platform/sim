//! How a held weapon is carried: raised sights and the barrel a sprint or a wall turns.

use gs_sim_arsenal::{Def, Posed};
use gs_sim_math::{Vec3, Xform};
use gs_sim_weapon::lerpf;

const UP: Vec3 = Vec3 {
    x: 0.0,
    y: 1.0,
    z: 0.0,
};
const FORWARD: Vec3 = Vec3 {
    x: 0.0,
    y: 0.0,
    z: -1.0,
};

/// A weapon's raised sights, as fc-weapons' `AwAdsRules` settles them for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ads {
    /// Hip to sights.
    pub seconds: f64,
    pub move_speed: f64,
    pub spread: f64,
    pub recoil: f64,
    /// Below this much raised the trigger is not read; 0 = always read.
    pub fire_min: f64,
    /// A shot before the sights are all the way up is a quickscope.
    pub scoped: bool,
}

/// A gun's `wall_*` numbers for a barrel a wall turns, with the scale its view is drawn at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WallGun {
    pub view_scale: f64,
    pub reach: f64,
    pub margin: f64,
    /// The most a wall pushes the gun back.
    pub cap: f64,
    pub floor_look: f64,
    pub cast: f64,
    pub spread: f64,
    pub impulse: f64,
    pub lean: f64,
}

/// What the art and the rules say of one [`Def`], worked out by the caller once and on a change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Handling {
    /// `None`: this weapon has no sights to raise.
    pub ads: Option<Ads>,
    /// Where the barrel points in the sprint pose, in the view's space.
    pub sprint_barrel: Option<Vec3>,
    /// A wall in front turns the barrel: ask [`crate::Site::barrel`].
    pub wall_barrel: bool,
    /// With what numbers, for a [`crate::Site`] that measures the wall itself.
    pub wall: Option<WallGun>,
    pub can_bash: bool,
}

impl Ads {
    /// How far up the sights are after `ticks` ticks held.
    pub(crate) fn ramp(&self, ticks: i64, rate: i64) -> f64 {
        (ticks as f64 / (self.seconds * rate as f64).max(1.0)).clamp(0.0, 1.0)
    }

    /// The weapon's cone and kick with the sights `ramp` of the way up.
    pub(crate) fn pose(&self, def: &Def, ramp: f64) -> Posed {
        let mut tuning = def.tuning;
        let k = lerpf(1.0, self.spread, ramp);
        tuning.spread *= k;
        tuning.spread_moving *= k;
        tuning.spread_airborne *= k;
        tuning.bloom *= k;
        let factor = lerpf(1.0, tuning.aim, ramp);
        tuning.aim = factor;
        tuning.spread += tuning.hip * (1.0 - ramp) / factor.max(0.001);
        let rk = lerpf(1.0, self.recoil, ramp);
        let recoil = def.recoil.map(|mut r| {
            r.pitch *= rk;
            r.yaw *= rk;
            r.row.pitch = r.pitch * r.vertical;
            r.row.yaw = r.yaw * r.horizontal;
            r.row.weapon_aim = lerpf(1.0, r.row.weapon_aim, ramp);
            r
        });
        Posed { tuning, recoil }
    }
}

/// `Basis.looking_at(direction)`, upright unless the look is straight up or down; no turn for a zero direction.
pub fn look_basis(direction: Vec3) -> Xform {
    let finite = direction.x.is_finite() && direction.y.is_finite() && direction.z.is_finite();
    if !finite || f64::from(direction.length_squared()) < 0.000001 {
        return Xform::IDENTITY;
    }
    let dir = direction.normalized();
    let up = if f64::from(dir.dot(UP).abs()) < 0.999 {
        UP
    } else {
        FORWARD
    };
    let z = -dir.normalized();
    let x = up.cross(z).normalized();
    let y = z.cross(x);
    Xform {
        rows: [
            Vec3::new(x.x, y.x, z.x),
            Vec3::new(x.y, y.y, z.y),
            Vec3::new(x.z, y.z, z.z),
        ],
        origin: Vec3::default(),
    }
}

/// `barrel`, a direction in the view's space, seen along `direction`.
pub fn along(direction: Vec3, barrel: Vec3) -> Vec3 {
    look_basis(direction).basis_xform(barrel).normalized()
}

/// The look is too steep for the sprint pose to have a side.
pub(crate) fn upright(direction: Vec3) -> bool {
    f64::from(direction.dot(UP).abs()) <= 0.999
}
