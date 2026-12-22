//! Where on a body a hit landed and what that is worth.

use gs_sim_math::Vec3;

/// A hit group as an index: the addon's own first, a game's after them in the order it adds them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Group(pub u16);

impl Group {
    pub const GENERIC: Self = Self(0);
    pub const HEAD: Self = Self(1);
    pub const CHEST: Self = Self(2);
    pub const STOMACH: Self = Self(3);
    pub const ARM: Self = Self(4);
    pub const LEG: Self = Self(5);
    pub const NECK: Self = Self(6);
    pub const HAND: Self = Self(7);
    pub const FOOT: Self = Self(8);
    pub const KNEE: Self = Self(9);
    /// The first index a game may give a group of its own.
    pub const OWN: u16 = 10;
}

/// The coarse group a hit zone belongs to (`GSHitzone.coarse`).
#[must_use]
pub fn coarse(group: Group) -> Group {
    match group {
        Group::NECK | Group::STOMACH => Group::CHEST,
        Group::HAND => Group::ARM,
        Group::FOOT | Group::KNEE => Group::LEG,
        other => other,
    }
}

/// `GSHitGroup`: what each group multiplies a damage by.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupScales(Vec<f64>);

impl Default for GroupScales {
    fn default() -> Self {
        Self(vec![1.0, 4.0, 1.0, 1.25, 0.75, 0.75, 2.0, 0.5, 0.5, 0.75])
    }
}

impl GroupScales {
    pub fn set(&mut self, group: Group, scale: f64) {
        let at = usize::from(group.0);
        if self.0.len() <= at {
            self.0.resize(at + 1, 1.0);
        }
        self.0[at] = scale.max(0.0);
    }

    /// 1 for a group nothing was said about.
    #[must_use]
    pub fn of(&self, group: Group) -> f64 {
        self.0.get(usize::from(group.0)).copied().unwrap_or(1.0)
    }
}

/// Which side of a body a hit landed on, seen along the shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Middle,
    Right,
}

/// `GSHitzone.side_of`.
#[must_use]
pub fn side_of(point: Vec3, centre: Vec3, direction: Vec3, half_width: f64) -> Side {
    let right = direction.cross(Vec3::new(0.0, 1.0, 0.0));
    if f64::from(right.length_squared()) < 0.0001 {
        return Side::Middle;
    }
    let lateral = f64::from((point - centre).dot(right.normalized())) / half_width.max(0.01);
    if lateral < -0.33 {
        Side::Left
    } else if lateral > 0.33 {
        Side::Right
    } else {
        Side::Middle
    }
}
