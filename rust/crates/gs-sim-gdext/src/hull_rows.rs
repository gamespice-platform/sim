//! `GSSimHullRows`: the hulls a lag-compensated mover stops at, from GameSpice Net's `near_between` rows, in one call.
//! Fatal Contact's `fc_game.gd` `_add_hull_at` and `fc_solid_body.gd` `hull_against` are the specification and the fallback.

use crate::roster_tick::field;
use godot::builtin::{AnyArray, Vector3};
use godot::prelude::*;

/// Values per row: roster index, known, x, y, z.
const ROW: usize = 5;
/// `FcSolidBody.SET_BACK_GAP` and `TOP_OVERLAP`.
const SET_BACK_GAP: f64 = 5e-4;
const TOP_OVERLAP: f64 = 0.05;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    unsent, controller, state, _f, crouch_fraction, health, alive, tunables, radius, stand_height, crouch_height,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHullRows {
    #[init(val = Names::new())]
    k: Names,
}

#[godot_api]
impl GSSimHullRows {
    #[constant]
    const API: i64 = 1;

    /// The hulls (AABB) player [param id] at [param me] stops at. [param rows] are of 5 (`index, known, x, y, z`): a known one
    /// stands at x, y, z, another where its state has it when that is within [param reach_sq]. Both must be alive, sent and within
    /// [param coarse_sq] now. [param pair] is `(id, other_id) -> bool`, whether the two block each other; invalid, all do.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn against(
        &self,
        rows: PackedFloat64Array,
        ids: PackedInt64Array,
        roster: AnyArray,
        id: i64,
        me: Vector3,
        coarse_sq: f64,
        reach_sq: f64,
        pair: Callable,
    ) -> VarArray {
        crate::calls::hit("GSSimHullRows.against");
        let paired = pair.is_valid();
        let mut out = VarArray::new();
        for row in rows.as_slice().as_chunks::<ROW>().0 {
            let i = row[0] as usize;
            let (Some(other_id), Some(other)) = (ids.get(i), roster.get(i)) else {
                continue;
            };
            if other_id == id {
                continue;
            }
            let Ok(other) = other.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(body) = self.standing(&other) else {
                continue;
            };
            let away = f64::from(body.feet.distance_squared_to(me));
            let known = row[1] > 0.0;
            if away > coarse_sq || !self.alive(&other) || (!known && away > reach_sq) {
                continue;
            }
            if paired
                && !pair
                    .call(&[id.to_variant(), other_id.to_variant()])
                    .booleanize()
            {
                continue;
            }
            let feet = if known {
                Vector3::new(row[2] as f32, row[3] as f32, row[4] as f32)
            } else {
                body.feet
            };
            out.push(&hull_against(feet, body.height, body.radius, me).to_variant());
        }
        out
    }
}

struct Standing {
    feet: Vector3,
    height: f64,
    radius: f64,
}

impl GSSimHullRows {
    fn standing(&self, player: &Gd<Object>) -> Option<Standing> {
        let k = &self.k;
        if field::<bool>(player, &k.unsent)? {
            return None;
        }
        let ctl: Gd<Object> = field(player, &k.controller)?;
        let state: Gd<Object> = field(&ctl, &k.state)?;
        let f: PackedFloat64Array = field(&state, &k._f)?;
        let &[x, y, z, ..] = f.as_slice() else {
            return None;
        };
        let tunables: Gd<Object> = field(&ctl, &k.tunables)?;
        let stand: f64 = field(&tunables, &k.stand_height)?;
        let crouch: f64 = field(&tunables, &k.crouch_height)?;
        let part: f64 = field(&state, &k.crouch_fraction)?;
        Some(Standing {
            feet: Vector3::new(x as f32, y as f32, z as f32),
            height: stand + (crouch - stand) * part,
            radius: field(&tunables, &k.radius)?,
        })
    }

    fn alive(&self, player: &Gd<Object>) -> bool {
        field::<Gd<Object>>(player, &self.k.health)
            .and_then(|h| field(&h, &self.k.alive))
            .unwrap_or(false)
    }
}

/// `FcSolidBody.hull_against`: scalars in f64 and vector parts in f32, as GDScript keeps them.
fn hull_against(feet: Vector3, height: f64, radius: f64, me: Vector3) -> Aabb {
    let r = radius as f32;
    let wide = (radius * 2.0) as f32;
    let mut at = feet - Vector3::new(r, 0.0, r);
    let mut size = Vector3::new(wide, height as f32, wide);
    let up = f64::from(me.y) - f64::from(feet.y);
    if up < height && up > -height * 0.7 {
        let dx = f64::from(me.x) - f64::from(feet.x);
        let dz = f64::from(me.z) - f64::from(feet.z);
        let in_x = radius * 2.0 - dx.abs();
        let in_z = radius * 2.0 - dz.abs();
        let depth = in_x.min(in_z);
        if depth > -SET_BACK_GAP && depth <= radius {
            let cut = depth + SET_BACK_GAP;
            if height - up < TOP_OVERLAP {
                size.y = (up - SET_BACK_GAP) as f32;
            } else if in_x <= in_z {
                size.x = (f64::from(size.x) - cut) as f32;
                if dx < 0.0 {
                    at.x = (f64::from(at.x) + cut) as f32;
                }
            } else {
                size.z = (f64::from(size.z) - cut) as f32;
                if dz < 0.0 {
                    at.z = (f64::from(at.z) + cut) as f32;
                }
            }
        }
    }
    Aabb::new(at, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: Vector3 = Vector3::ZERO;

    #[test]
    fn a_far_hull_is_whole() {
        let hull = hull_against(Vector3::new(2.0, 0.0, 0.0), 1.8, 0.4, ME);
        assert_eq!(hull.size, Vector3::new(0.8, 1.8, 0.8));
    }

    #[test]
    fn a_shallow_overlap_is_set_back_to_the_mover() {
        // The mover stands on the hull's low side (dx < 0), 0.1 m inside it.
        let hull = hull_against(Vector3::new(0.7, 0.0, 0.0), 1.8, 0.4, ME);
        assert!((hull.position.x - 0.4005).abs() < 1e-5);
        assert!((hull.size.x - 0.6995).abs() < 1e-5);
        let hull = hull_against(Vector3::new(0.0, 0.0, -0.7), 1.8, 0.4, ME);
        assert!((hull.position.z + 1.1).abs() < 1e-5);
        assert!((hull.size.z - 0.6995).abs() < 1e-5);
    }

    #[test]
    fn a_mover_on_top_trims_the_top_and_a_deep_overlap_is_left() {
        let hull = hull_against(Vector3::new(0.7, -1.78, 0.0), 1.8, 0.4, ME);
        assert!((hull.size.y - 1.7795).abs() < 1e-5);
        let hull = hull_against(Vector3::new(0.1, 0.0, 0.0), 1.8, 0.4, ME);
        assert_eq!(hull.size.x, 0.8);
    }
}
