//! `GSSimHullRows`: the hulls a lag-compensated mover stops at, from GameSpice Net's `near_between` rows, in one call.
//! Fatal Contact's solid players: [`hull_against`] holds the rule a mover's hull is set back by.
//! [`GSSimHullRows::lagged`] (the server) and [`GSSimHullRows::viewed`] (a predicting client) also give each hull the height
//! the player had where the mover saw their feet; there is no script twin of that: without them the height is the present one.

use crate::roster_tick::field;
use godot::builtin::{AnyArray, Vector3};
use godot::prelude::*;

/// Values per row: roster index, known, x, y, z.
const ROW: usize = 5;
/// Values in a view: the fractional tick drawn, the older sample's tick (< 0: none named) and the ticks to the newer.
#[cfg(any(feature = "unlag", feature = "interp"))]
const VIEW: usize = 3;
/// The gap left between a mover and a hull set back (under the motor's skin, far over float rounding at a map's edge),
/// and the overlap at a hull's top this shallow that is a mover standing on it, not one inside it.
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
    const API: i64 = 2;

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
        let mover = Mover {
            id,
            me,
            coarse_sq,
            reach_sq,
            pair,
        };
        self.gather_rows(rows.as_slice(), &ids, &roster, &mover, |_| None)
    }

    /// [method against] with the height a predicting client drew: a known row's crouch is [param property] read off
    /// [param interpolator] (entity `net_ids[index]`) at [param view], `[at, older, span]`, as its feet were.
    #[cfg(feature = "interp")]
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn viewed(
        &self,
        rows: PackedFloat64Array,
        ids: PackedInt64Array,
        roster: AnyArray,
        id: i64,
        me: Vector3,
        coarse_sq: f64,
        reach_sq: f64,
        pair: Callable,
        interpolator: Gd<crate::interp::GSSimInterpolator>,
        net_ids: PackedInt64Array,
        property: StringName,
        view: PackedFloat64Array,
        cut: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimHullRows.viewed");
        let mover = Mover {
            id,
            me,
            coarse_sq,
            reach_sq,
            pair,
        };
        let interp = interpolator.bind();
        let key = interp.keys.get(&property).copied();
        let view: Option<[f64; VIEW]> = view.as_slice().try_into().ok();
        self.gather_rows(rows.as_slice(), &ids, &roster, &mover, |i| {
            let (key, [at, older, span]) = (key?, view?);
            let net_id = *net_ids.as_slice().get(i)?;
            let value = if older >= 0.0 {
                let (older, newer) = (older as i64, (older + span) as i64);
                interp
                    .interp
                    .value_between(net_id, key, older, newer, at, cut)
            } else {
                interp.interp.value_at(net_id, key, at, cut)
            };
            match value {
                Some(gs_sim_interp::Value::Float(part)) => Some(part),
                _ => None,
            }
        })
    }

    /// The hulls a lag-compensated mover stops at on the server, over the roster indices [param cand]: each player where
    /// the mover's view had them, off [param ring], at the height they had there. [param view] is `[at, older, span]`;
    /// with `older` >= 0 both samples are rounded as [param wire] sends them (`[position extent, position bits, crouch
    /// bits]`, 0 bits: not rounded). A player the ring does not know stands as now.
    #[cfg(feature = "unlag")]
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lagged(
        &self,
        cand: AnyArray,
        ids: PackedInt64Array,
        roster: AnyArray,
        id: i64,
        me: Vector3,
        coarse_sq: f64,
        reach_sq: f64,
        pair: Callable,
        ring: Gd<crate::unlag::GSSimUnlagRing>,
        view: PackedFloat64Array,
        wire: PackedFloat64Array,
    ) -> VarArray {
        crate::calls::hit("GSSimHullRows.lagged");
        let mover = Mover {
            id,
            me,
            coarse_sq,
            reach_sq,
            pair,
        };
        let mut out = VarArray::new();
        let (Ok([at, older, span]), Ok(wire)) = (
            <[f64; VIEW]>::try_from(view.as_slice()),
            <[f64; 3]>::try_from(wire.as_slice()),
        ) else {
            return out;
        };
        let ring = ring.bind();
        for i in cand.iter_shared() {
            let Ok(i) = i.try_to::<i64>() else {
                continue;
            };
            let Some((other_id, other, body)) = self.other(&ids, &roster, i as usize, &mover)
            else {
                continue;
            };
            if f64::from(body.feet.distance_squared_to(me)) > coarse_sq
                || !self.alive(&other)
                || !mover.blocks(other_id)
            {
                continue;
            }
            let (feet, part) = seen(&ring.rings, other_id, [at, older, span], wire);
            let feet = feet.map_or(body.feet, |p| Vector3::new(p[0], p[1], p[2]));
            if f64::from(feet.distance_squared_to(me)) > reach_sq {
                continue;
            }
            let height = body.height(part);
            out.push(&hull_against(feet, height, body.radius, body.crouch, me).to_variant());
        }
        out
    }
}

/// Who the hulls are for.
pub(crate) struct Mover {
    pub(crate) id: i64,
    pub(crate) me: Vector3,
    pub(crate) coarse_sq: f64,
    pub(crate) reach_sq: f64,
    pub(crate) pair: Callable,
}

impl Mover {
    fn blocks(&self, other: i64) -> bool {
        !self.pair.is_valid()
            || self
                .pair
                .call(&[self.id.to_variant(), other.to_variant()])
                .booleanize()
    }
}

/// Where and how crouched the ring saw player `id` at `view` (`[at, older, span]`), as FcGame.unlag_position_between and
/// unlag_crouch_between read it (`older` < 0: the plain `_at` reads). None for what it does not know.
#[cfg(feature = "unlag")]
pub(crate) fn seen(
    rings: &gs_sim_unlag::Rings,
    id: i64,
    [at, older, span]: [f64; VIEW],
    [extent, position_bits, crouch_bits]: [f64; 3],
) -> (Option<[f32; 3]>, Option<f64>) {
    let known = |part: f64| (part >= 0.0).then_some(part);
    if older < 0.0 {
        return (rings.position_at(id, at), known(rings.crouch_at(id, at)));
    }
    let newer = older + span;
    let weight = if span > 0.0 {
        ((at - older) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let snap = |v: f64, lo: f64, hi: f64, bits: f64| {
        if bits > 0.0 {
            gs_sim_motor::net_pack::snap_range(v, lo, hi, bits as i64)
        } else {
            v
        }
    };
    let (Some(a), Some(b)) = (rings.position_at(id, older), rings.position_at(id, newer)) else {
        return (None, None);
    };
    let round = |p: [f32; 3]| p.map(|c| snap(f64::from(c), -extent, extent, position_bits) as f32);
    let (a, b) = (round(a), round(b));
    let w = weight as f32;
    let feet = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * w);
    let part = match (
        known(rings.crouch_at(id, older)),
        known(rings.crouch_at(id, newer)),
    ) {
        (Some(a), Some(b)) => {
            let a = snap(a, 0.0, 1.0, crouch_bits);
            let b = snap(b, 0.0, 1.0, crouch_bits);
            Some(a + (b - a) * weight)
        }
        _ => None,
    };
    (Some(feet), part)
}

struct Standing {
    feet: Vector3,
    stand: f64,
    crouch: f64,
    part: f64,
    radius: f64,
}

impl Standing {
    /// `FcSolidBody.height_of`, at crouch fraction `seen` or the present one.
    fn height(&self, seen: Option<f64>) -> f64 {
        self.stand + (self.crouch - self.stand) * seen.unwrap_or(self.part)
    }
}

impl GSSimHullRows {
    /// Roster player `i` when it is somebody else, sent and readable.
    fn other(
        &self,
        ids: &PackedInt64Array,
        roster: &AnyArray,
        i: usize,
        mover: &Mover,
    ) -> Option<(i64, Gd<Object>, Standing)> {
        let other_id = ids.get(i)?;
        if other_id == mover.id {
            return None;
        }
        let other: Gd<Object> = roster.get(i)?.try_to().ok()?;
        let body = self.standing(&other)?;
        Some((other_id, other, body))
    }

    /// The hulls among the roster indices `of`, each player where its state has it, or, with `feet_fn`
    /// (`(other_id, id, tick) -> Vector3 or null`, the game's lag-compensation hook) and a tick, where the
    /// mover saw them. `near` false: the mover has no position, so nobody is out of reach.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn walk(
        &self,
        out: &mut VarArray,
        of: impl Iterator<Item = usize>,
        ids: &PackedInt64Array,
        roster: &AnyArray,
        mover: &Mover,
        near: bool,
        feet_fn: Option<(&Callable, i64)>,
    ) {
        for i in of {
            let Some((other_id, other, body)) = self.other(ids, roster, i, mover) else {
                continue;
            };
            if near && f64::from(body.feet.distance_squared_to(mover.me)) > mover.coarse_sq {
                continue;
            }
            if !mover.blocks(other_id) || !self.alive(&other) {
                continue;
            }
            let height = body.height(None);
            let Some((feet_fn, tick)) = feet_fn else {
                let r = body.radius as f32;
                let size = Vector3::new(
                    (body.radius * 2.0) as f32,
                    height as f32,
                    (body.radius * 2.0) as f32,
                );
                out.push(&Aabb::new(body.feet - Vector3::new(r, 0.0, r), size).to_variant());
                continue;
            };
            let feet = crate::fc_tick::feet::remote_for(feet_fn, other_id, mover.id, tick)
                .try_to::<Vector3>()
                .unwrap_or(body.feet);
            if near && f64::from(feet.distance_squared_to(mover.me)) > mover.reach_sq {
                continue;
            }
            let hull = hull_against(feet, height, body.radius, body.crouch, mover.me);
            out.push(&hull.to_variant());
        }
    }

    /// [method against] with `crouch(index)` for a known row's crouch fraction, where one was seen.
    pub(crate) fn gather_rows(
        &self,
        rows: &[f64],
        ids: &PackedInt64Array,
        roster: &AnyArray,
        mover: &Mover,
        crouch: impl Fn(usize) -> Option<f64>,
    ) -> VarArray {
        let mut out = VarArray::new();
        for row in rows.as_chunks::<ROW>().0 {
            let i = row[0] as usize;
            let Some((other_id, other, body)) = self.other(ids, roster, i, mover) else {
                continue;
            };
            let away = f64::from(body.feet.distance_squared_to(mover.me));
            let known = row[1] > 0.0;
            if away > mover.coarse_sq
                || !self.alive(&other)
                || (!known && away > mover.reach_sq)
                || !mover.blocks(other_id)
            {
                continue;
            }
            let (feet, height) = if known {
                let feet = Vector3::new(row[2] as f32, row[3] as f32, row[4] as f32);
                (feet, body.height(crouch(i)))
            } else {
                (body.feet, body.height(None))
            };
            out.push(&hull_against(feet, height, body.radius, body.crouch, mover.me).to_variant());
        }
        out
    }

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
        let part: f64 = crate::fps_state::field(&state, "crouch_fraction")?;
        Some(Standing {
            feet: Vector3::new(x as f32, y as f32, z as f32),
            stand,
            crouch,
            part,
            radius: field(&tunables, &k.radius)?,
        })
    }

    fn alive(&self, player: &Gd<Object>) -> bool {
        field::<Gd<Object>>(player, &self.k.health)
            .and_then(|h| field(&h, &self.k.alive))
            .unwrap_or(false)
    }
}

/// The hull at `feet` for a lag-compensated mover at `me`: a face it overlaps by up to a radius is set back to the
/// mover's, since a sweep starting inside a box misses. Deeper overlaps are left alone. Scalars in f64 and vector parts in f32, as GDScript keeps them.
/// A mover `crouch` or more under `feet` is under the hull, not beside it: no set-back.
pub(crate) fn hull_against(
    feet: Vector3,
    height: f64,
    radius: f64,
    crouch: f64,
    me: Vector3,
) -> Aabb {
    let r = radius as f32;
    let wide = (radius * 2.0) as f32;
    let mut at = feet - Vector3::new(r, 0.0, r);
    let mut size = Vector3::new(wide, height as f32, wide);
    let up = f64::from(me.y) - f64::from(feet.y);
    if up < height && up > -(height * 0.7).min(crouch - TOP_OVERLAP) {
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
        let hull = hull_against(Vector3::new(2.0, 0.0, 0.0), 1.8, 0.4, 1.2, ME);
        assert_eq!(hull.size, Vector3::new(0.8, 1.8, 0.8));
    }

    #[test]
    fn a_shallow_overlap_is_set_back_to_the_mover() {
        // The mover stands on the hull's low side (dx < 0), 0.1 m inside it.
        let hull = hull_against(Vector3::new(0.7, 0.0, 0.0), 1.8, 0.4, 1.2, ME);
        assert!((hull.position.x - 0.4005).abs() < 1e-5);
        assert!((hull.size.x - 0.6995).abs() < 1e-5);
        let hull = hull_against(Vector3::new(0.0, 0.0, -0.7), 1.8, 0.4, 1.2, ME);
        assert!((hull.position.z + 1.1).abs() < 1e-5);
        assert!((hull.size.z - 0.6995).abs() < 1e-5);
    }

    #[test]
    fn a_mover_on_top_trims_the_top_and_a_deep_overlap_is_left() {
        let hull = hull_against(Vector3::new(0.7, -1.78, 0.0), 1.8, 0.4, 1.2, ME);
        assert!((hull.size.y - 1.7795).abs() < 1e-5);
        let hull = hull_against(Vector3::new(0.1, 0.0, 0.0), 1.8, 0.4, 1.2, ME);
        assert_eq!(hull.size.x, 0.8);
    }

    #[test]
    fn a_hull_over_a_crouched_mover_is_not_set_back() {
        let hull = hull_against(Vector3::new(0.7, 1.2, 0.0), 1.8, 0.4, 1.2, ME);
        assert_eq!(hull.size, Vector3::new(0.8, 1.8, 0.8));
    }

    #[cfg(feature = "unlag")]
    #[test]
    fn a_lagged_player_is_read_at_the_viewed_samples() {
        let mut rings = gs_sim_unlag::Rings::new(8);
        rings.record(10, 1, [1.0, 0.0, 0.0], 0.0, 100.0);
        rings.record(11, 1, [2.0, 0.0, 0.0], 1.0, 100.0);
        let (feet, part) = seen(&rings, 1, [10.25, 10.0, 1.0], [512.0, 0.0, 0.0]);
        assert_eq!(feet, Some([1.25, 0.0, 0.0]));
        assert_eq!(part, Some(0.25));
        let (feet, part) = seen(&rings, 1, [10.5, -1.0, 0.0], [512.0, 0.0, 0.0]);
        assert_eq!(feet, Some([1.5, 0.0, 0.0]));
        assert_eq!(part, Some(0.5));
        let (feet, part) = seen(&rings, 1, [12.0, 11.0, 2.0], [512.0, 0.0, 0.0]);
        assert_eq!((feet, part), (None, None));
    }
}
