//! A body's hitboxes as authored, where they stand for one shot, and what a sphere reaches of them.
//!
//! [`fit_boxes`] is the crouch fit (`GSHitboxSet` children scaled between standing and crouched); the rest is
//! `GSHitbox` and `GSHitboxSet`: `overlaps_sphere`, `closest_point` and `contains_point`.

use crate::bullet::{
    HitSet, Hitbox, Shape, V3, Xform, add, distance, length, normalized, scale, sub,
};

/// One box as authored: its local transform below the set, and the stand numbers a crouch fit scales.
#[derive(Clone, Copy, Debug)]
pub struct BoxRest {
    pub local: Xform,
    pub shape: Shape,
    pub radius: f64,
    pub height: f64,
    pub half: V3,
    pub damage_scale: f64,
    pub precedence: i64,
    /// `stand_y` and `stand_h` metas; NaN when the box is never fitted.
    pub stand_y: f64,
    pub stand_h: f64,
}

/// One body's boxes as authored.
#[derive(Clone, Debug)]
pub struct SetRest {
    pub entity: i64,
    /// The set's local transform below its root.
    pub local: Xform,
    pub bounds_offset: V3,
    pub bounds_radius: f64,
    pub boxes: Vec<BoxRest>,
}

/// The boxes of `rest` for a set standing at `set_global`; `k` is the crouch fit, below 0 = as authored.
pub fn fit_boxes(rest: &SetRest, set_global: &Xform, k: f64, out: &mut Vec<Hitbox>) {
    out.clear();
    for b in &rest.boxes {
        let mut local = b.local;
        let mut height = b.height;
        if k >= 0.0 && !b.stand_y.is_nan() {
            local.o[1] = (b.stand_y * k) as f32;
            if b.shape == Shape::Capsule && !b.stand_h.is_nan() {
                height = (b.stand_h * k).max(b.radius * 2.0 + 0.02);
            }
        }
        let mut hb = Hitbox::new(set_global.mul(&local), b.shape, b.radius, height, b.half);
        hb.damage_scale = b.damage_scale;
        hb.precedence = b.precedence;
        out.push(hb);
    }
}

fn clamp_axis(v: f32, half: f32) -> f32 {
    v.max(-half).min(half)
}

/// Where a box's surface or core is measured from, in its own space.
fn on_core(hb: &Hitbox, local: V3) -> V3 {
    match hb.shape {
        Shape::Sphere => [0.0; 3],
        Shape::Box => [
            clamp_axis(local[0], hb.half[0]),
            clamp_axis(local[1], hb.half[1]),
            clamp_axis(local[2], hb.half[2]),
        ],
        Shape::Capsule => {
            let half = (hb.height * 0.5 - hb.radius).max(0.0);
            [0.0, f64::from(local[1]).clamp(-half, half) as f32, 0.0]
        }
    }
}

/// `GSHitbox.overlaps_sphere`.
#[must_use]
pub fn box_overlaps(hb: &Hitbox, centre: V3, radius: f64) -> bool {
    if !hb.enabled {
        return false;
    }
    let local = hb.inverse.xform(centre);
    let reach = if hb.shape == Shape::Box {
        radius
    } else {
        hb.radius + radius
    };
    f64::from(distance(local, on_core(hb, local))) <= reach
}

/// `GSHitbox.closest_point`: `point` itself when it is inside.
#[must_use]
pub fn box_closest(hb: &Hitbox, point: V3) -> V3 {
    let local = hb.inverse.xform(point);
    let core = on_core(hb, local);
    let nearest = if hb.shape == Shape::Box {
        core
    } else {
        let offset = sub(local, core);
        if f64::from(length(offset)) > hb.radius {
            add(core, scale(normalized(offset), hb.radius))
        } else {
            local
        }
    };
    hb.global.xform(nearest)
}

/// `GSHitboxSet.overlaps_sphere`; the set's boxes must be fitted.
#[must_use]
pub fn set_overlaps(set: &HitSet, centre: V3, radius: f64) -> bool {
    set.enabled
        && f64::from(distance(set.centre, centre)) <= set.radius + radius
        && set.boxes.iter().any(|b| box_overlaps(b, centre, radius))
}

/// `GSHitboxSet.contains_point`; the set's boxes must be fitted.
#[must_use]
pub fn set_contains(set: &HitSet, point: V3) -> bool {
    set_overlaps(set, point, 0.0)
}

/// `GSHitboxSet.closest_point`: the bounds' centre for a set without a live box.
#[must_use]
pub fn set_closest(set: &HitSet, point: V3) -> V3 {
    let mut best = set.centre;
    let mut nearest = f32::INFINITY;
    for b in set.boxes.iter().filter(|b| b.enabled) {
        let at = box_closest(b, point);
        let away = sub(at, point);
        let squared = away[0] * away[0] + away[1] * away[1] + away[2] * away[2];
        if squared < nearest {
            nearest = squared;
            best = at;
        }
    }
    best
}
