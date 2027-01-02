//! Laying a puddle: the caps, the ids and the trail behind whoever moves.
use super::{AreaKeys, GSSimHazardPool, number};
use crate::any_dict;
use crate::game_frame::num;
use godot::prelude::*;

type Obj = Gd<Object>;

/// The puddles of `kind` (every kind when `None`) and `owner` (everybody's when negative): id and when each was laid.
fn matching(
    areas: &VarDictionary,
    keys: &AreaKeys,
    kind: Option<&Variant>,
    owner: i64,
) -> Vec<(Variant, f64)> {
    areas
        .iter_shared()
        .filter_map(|(id, row)| {
            let row = any_dict::element(&row);
            let same = kind.is_none_or(|kind| row.get("kind").as_ref() == Some(kind));
            let theirs = owner < 0 || number(&row, &keys.owner) as i64 == owner;
            (same && theirs).then(|| (id, number(&row, &keys.since)))
        })
        .collect()
}

/// The oldest puddles go until one more fits under `cap`; 0 is no cap.
fn evict(pool: &mut Obj, keys: &AreaKeys, kind: &Variant, owner: i64, cap: i64) {
    if cap <= 0 {
        return;
    }
    let mut areas = pool.get("areas").to::<VarDictionary>();
    loop {
        let rows = matching(&areas, keys, Some(kind), owner);
        if (rows.len() as i64) < cap {
            return;
        }
        let Some(first) = rows
            .into_iter()
            .reduce(|best, row| if row.1 < best.1 { row } else { best })
        else {
            return;
        };
        areas.remove(&first.0);
        pool.emit_signal("ended", &[first.0]);
    }
}

fn next_id(pool: &mut Obj) -> i64 {
    let source = pool.get("id_source").to::<Callable>();
    if source.is_valid() {
        return source.call(&[]).try_to_relaxed().unwrap_or(0);
    }
    let id = pool.get("_next_id").to::<i64>();
    pool.set("_next_id", &(id + 1).to_variant());
    id
}

#[godot_api(secondary)]
impl GSSimHazardPool {
    /// Lays a puddle of `profile` on `pool` and answers its id. `amount` below 0 uses the profile's own rate, a `radius`
    /// or `seconds` that is not above 0 the profile's own.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn lay(
        mut pool: Gd<Object>,
        profile: Gd<Object>,
        at: Vector3,
        now: f64,
        owner: i64,
        amount: f64,
        radius: f64,
        seconds: f64,
    ) -> i64 {
        crate::calls::hit("GSSimHazardPool.lay");
        let keys = AreaKeys::default();
        let kind = profile.get("kind");
        evict(
            &mut pool,
            &keys,
            &kind,
            owner,
            profile.get("max_per_owner").to(),
        );
        evict(&mut pool, &keys, &kind, -1, profile.get("global_cap").to());
        let id = next_id(&mut pool);
        let or = |value: f64, name: &str| {
            if value > 0.0 {
                value
            } else {
                num(&profile, name)
            }
        };
        let (radius, seconds) = (or(radius, "radius"), or(seconds, "seconds"));
        let amount = if amount >= 0.0 {
            amount
        } else {
            num(&profile, "dps") / num(&profile, "amount_mult").max(0.0001)
        };
        let row = vdict! {
            "kind" => &kind, "at" => at, "radius" => radius, "until" => now + seconds, "since" => now,
            "amount" => amount, "owner" => owner, "profile" => &profile,
        };
        pool.get("areas").to::<VarDictionary>().set(id, &row);
        pool.emit_signal("added", vslice![id, kind, at, radius, seconds]);
        id
    }

    /// A puddle behind a moving `owner` when they have gone the profile's spacing since the last one and its interval has
    /// passed. Its id, or 0 when none dropped.
    #[func]
    fn drop_trail(
        pool: Gd<Object>,
        profile: Gd<Object>,
        owner: i64,
        pos: Vector3,
        now: f64,
    ) -> i64 {
        crate::calls::hit("GSSimHazardPool.drop_trail");
        let mut trails = pool.get("_trails").to::<VarDictionary>();
        if let Some(last) = trails.get(owner).map(|row| any_dict::element(&row)) {
            let from: Vector3 = last.get("pos").and_then(|v| v.try_to().ok()).unwrap_or(pos);
            let since: f64 = last
                .get("time")
                .and_then(|v| v.try_to_relaxed().ok())
                .unwrap_or(now);
            if f64::from(from.distance_to(pos)) < num(&profile, "trail_spacing")
                || now - since < num(&profile, "trail_interval")
            {
                return 0;
            }
        }
        trails.set(owner, &vdict! {"pos" => pos, "time" => now});
        let (radius, seconds) = (
            num(&profile, "trail_radius"),
            num(&profile, "trail_seconds"),
        );
        Self::lay(pool, profile, pos, now, owner, -1.0, radius, seconds)
    }

    /// How many puddles of `kind` (every kind when empty) `owner` has (everybody when negative).
    #[func]
    fn count_areas(areas: VarDictionary, kind: StringName, owner: i64) -> i64 {
        let kind = (!kind.is_empty()).then(|| kind.to_variant());
        matching(&areas, &AreaKeys::default(), kind.as_ref(), owner).len() as i64
    }
}
