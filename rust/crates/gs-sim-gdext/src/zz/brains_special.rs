//! `ZzSpecialBrain`: what every special infected shares. A pack's brain says what its special does in `_special` and
//! the other hooks here, which are called on its script; the stock answers never leave Rust.

use godot::prelude::*;

use super::brains::{Z, anim, flat, flat_gap};
use super::mutants::{self, Act};
use crate::gs_npc_ai::{motion, tactics};
use crate::names::{held, read};
use crate::stock::Stock;

const CHOOSE: u32 = 1;
const ALLOWED: u32 = 2;
const BONUS: u32 = 4;
const MAY_RETREAT: u32 = 8;
const HOLDING: u32 = 16;

static SPECIAL: Stock = Stock::new(
    "zz_special_brain.gd",
    &[
        "choose_victim",
        "_victim_allowed",
        "_victim_bonus",
        "_may_retreat",
        "_holding",
    ],
);

/// A special below this health backs off once (fraction), for this long (s).
const RETREAT_HEALTH: f64 = 0.35;
const RETREAT_SECONDS: f64 = 5.0;
/// How long a special waits for the team to be busy before it strikes anyway (s).
const PATIENCE: f64 = 6.0;
/// One that got no closer than this (m) by this much (m) for so long (s) rushes in for so long (s).
const PARK_FAR: f64 = 16.0;
const PARK_PROGRESS: f64 = 2.0;
const PARK_AFTER: f64 = 12.0;
const PARK_RUSH: f64 = 25.0;
/// How long a hiding place is kept (s), and how many are looked at.
const HIDE_SECONDS: f64 = 2.0;
const HIDE_TRIES: i32 = 40;

/// `act` is the special a pack's brain names in `native_act`: its hooks are Rust, and its script is not asked.
pub(super) fn decide(z: &Z, act: Option<Act>, delta: f64) {
    let k = z.k;
    let own = if act.is_some() { 0 } else { SPECIAL.own(&z.b) };
    let now = z.now();
    let state = z.state();
    if state == "retreat" {
        if now < z.get::<f64>(&k.retreat_until) {
            retreat_step(z, z.move_speed());
            return;
        }
        z.go("approach");
    }
    if holding(z, act, delta) {
        return;
    }
    static INSTANCE: Stock = Stock::new("gs_npc_instance.gd", &["health_fraction"]);
    let health = if INSTANCE.own(&z.npc) != 0 {
        z.npc
            .clone()
            .call(&k.health_fraction, &[])
            .try_to_relaxed()
            .unwrap_or(1.)
    } else {
        let max = crate::game_frame::obj(&z.npc, "def")
            .map_or(0., |d| crate::game_frame::num(&d, "max_health"));
        if max > 0. {
            (crate::game_frame::num(&z.npc, "health") / max).clamp(0., 1.)
        } else {
            0.
        }
    };
    if health < RETREAT_HEALTH
        && health < z.get::<f64>(&k.retreated_at_health) - 0.05
        && z.state() != "claw"
        && act.is_none_or(Act::may_retreat)
        && (own & MAY_RETREAT == 0 || z.call("_may_retreat", &[]).booleanize())
    {
        z.put(&k.retreated_at_health, health);
        z.put(&k.retreat_until, now + RETREAT_SECONDS);
        z.go("retreat");
        return;
    }
    if parked(z, now) {
        z.melee_chase(z.move_speed());
        return;
    }
    let victim = if let Some(act) = act {
        mutants::choose(z, act)
    } else if own & CHOOSE != 0 {
        StringName::from(&z.call("choose_victim", &[]).stringify())
    } else {
        choose_victim(z)
    };
    z.put(&k.victim, victim.clone());
    if victim.is_empty() {
        if !z.melee_chase(z.move_speed()) {
            z.halt();
            z.anim(anim::IDLE);
        }
        return;
    }
    match act {
        Some(act) => mutants::special(z, act, &victim, delta),
        None => {
            z.call("_special", &[delta.to_variant()]);
        }
    }
}

/// The living survivors and where they stand, without the player who holds this zombie.
pub(super) fn holding(z: &Z, act: Option<Act>, delta: f64) -> bool {
    static HORDE: Stock = Stock::new("zz_horde.gd", &["pinning"]);
    let Some(mut horde) = z.horde.clone() else {
        return false;
    };
    let pinned = if HORDE.extends(&horde) && HORDE.own(&horde) == 0 {
        let Some(game) = crate::game_frame::obj(&horde, "game") else {
            return false;
        };
        let Some(mut pins) = crate::game_frame::obj(&game, "pins") else {
            return false;
        };
        let entity = crate::zz_asks::npc_id(&game, &mut horde, &z.npc);
        !crate::zz_pins::victim_of(&mut pins, entity).is_empty()
    } else {
        !z.ask(&z.k.pinning, vslice![z.npc]).stringify().is_empty()
    };
    if !pinned {
        return false;
    }
    if let Some(act) = act {
        mutants::holding(z, act, delta);
    } else if SPECIAL.own(&z.b) & HOLDING != 0 {
        z.call("_holding", vslice![delta]);
    } else {
        z.halt();
        z.anim(anim::PIN);
    }
    true
}

pub(super) fn hunted(z: &Z) -> Vec<(StringName, Vector3)> {
    let holder = held::<Object>(&z.b, &z.k.drive)
        .filter(|drive| read::<bool>(drive, &z.k.active))
        .map(|drive| read::<StringName>(&drive, &z.k.holder));
    living(z)
        .into_iter()
        .filter(|(id, _)| holder.as_ref() != Some(id))
        .collect()
}

fn living(z: &Z) -> Vec<(StringName, Vector3)> {
    z.survivors()
        .iter_shared()
        .filter_map(|(id, facts)| {
            let facts = facts.try_to::<VarDictionary>().ok()?;
            if !facts.get("alive")?.booleanize() {
                return None;
            }
            Some((
                StringName::from(&id.stringify()),
                facts.get("position")?.try_to().ok()?,
            ))
        })
        .collect()
}

/// How many survivors on their feet are within `radius` of `at`, without `but`.
pub(super) fn company(z: &Z, at: Vector3, radius: f64, but: &StringName) -> i64 {
    z.tables().map_or(0, |tables| {
        tables
            .bind()
            .up_near(z.survivors(), at, radius, but.clone())
    })
}

fn seen_from_afar(z: &Z, at: Vector3) -> bool {
    let (Some(horde), Some(mut tables)) = (z.horde.clone(), z.tables()) else {
        return false;
    };
    let survivors = z.survivors();
    tables
        .bind_mut()
        .seen_by(horde, survivors, at + Vector3::new(0.0, 1.2, 0.0))
}

/// The survivor worth going for: near, on their own, and what the special prefers.
pub(super) fn choose_victim(z: &Z) -> StringName {
    let own = SPECIAL.own(&z.b);
    choose_by(
        z,
        |id| {
            if own & ALLOWED != 0 {
                z.call("_victim_allowed", &[id.to_variant()]).booleanize()
            } else {
                stock_allowed(z, id)
            }
        },
        |id, at| {
            if own & BONUS == 0 {
                return 0.0;
            }
            z.call("_victim_bonus", &[id.to_variant(), at.to_variant()])
                .try_to_relaxed::<f64>()
                .unwrap_or(0.0)
        },
    )
}

pub(super) fn stock_allowed(z: &Z, id: &StringName) -> bool {
    z.survivor_is(id, "up") && !z.survivor_is(id, "pinned")
}

/// `choose_victim` with who may be chosen and what is added to a survivor's score.
pub(super) fn choose_by(
    z: &Z,
    allowed: impl Fn(&StringName) -> bool,
    bonus: impl Fn(&StringName, Vector3) -> f64,
) -> StringName {
    let here = z.here();
    let last: StringName = z.get(&z.k.victim);
    let mut best = StringName::default();
    let mut lowest = f64::INFINITY;
    for (id, at) in living(z) {
        if !allowed(&id) {
            continue;
        }
        let mut score = f64::from(here.distance_to(at)) + 12.0 * company(z, at, 8.0, &id) as f64;
        score += bonus(&id, at);
        if id == last {
            score -= 6.0;
        }
        if score < lowest {
            lowest = score;
            best = id;
        }
    }
    best
}

fn retreat_step(z: &Z, speed: f64) {
    let here = z.here();
    let nearest = hunted(z).into_iter().map(|(_, at)| at).min_by(|a, b| {
        here.distance_squared_to(*a)
            .total_cmp(&here.distance_squared_to(*b))
    });
    let Some(nearest) = nearest else {
        z.go("approach");
        return;
    };
    let away = flat(here - nearest)
        .try_normalized()
        .unwrap_or(Vector3::ZERO);
    z.go_to(z.snap_to_nav(here + away * 8.0), speed, 1.0);
    z.anim(anim::RUN);
    if z.now() >= z.get::<f64>(&z.k.retreat_until)
        || (z.in_state_for() > 1.5 && !seen_from_afar(z, here))
    {
        z.go("approach");
    }
}

/// It has kept its distance for so long that it must come out.
fn parked(z: &Z, now: f64) -> bool {
    let k = z.k;
    if now < z.get::<f64>(&k.rush_until) {
        return true;
    }
    let here = z.here();
    let gap = hunted(z)
        .iter()
        .map(|(_, at)| flat_gap(here, *at))
        .fold(f64::INFINITY, f64::min);
    if gap <= PARK_FAR || gap == f64::INFINITY || gap < z.get::<f64>(&k.park_best) - PARK_PROGRESS {
        z.put(&k.park_best, gap);
        z.put(&k.park_since, now);
        return false;
    }
    if now - z.get::<f64>(&k.park_since) < PARK_AFTER {
        return false;
    }
    z.put(&k.rush_until, now + PARK_RUSH);
    z.put(&k.park_best, gap);
    z.put(&k.park_since, now + PARK_RUSH);
    true
}

/// The team has its hands full: someone is held, down or blinded, or a crowd is on its way.
fn team_busy(z: &Z) -> bool {
    let k = z.k;
    let Some(horde) = &z.horde else {
        return false;
    };
    living(z).iter().any(|(id, _)| {
        ["pinned", "down", "biled"]
            .iter()
            .any(|what| z.survivor_is(id, what))
    }) || read::<f64>(horde, &k.time) < read::<f64>(horde, &k.panic_until)
        || z.ask(&k.mob_incoming, &[]).booleanize()
}

/// The moment to strike: the team is busy, `target` is alone, or the special has waited long enough.
pub(super) fn ready_to_strike(z: &Z, target: &StringName) -> bool {
    let since = &z.k.waited_since;
    let at = z.survivor_at(target);
    if team_busy(z) || (at != Vector3::INF && company(z, at, 8.0, target) == 0) {
        z.put(since, -1.0f64);
        return true;
    }
    let now = z.now();
    let waited: f64 = z.get(since);
    if waited < 0.0 {
        z.put(since, now);
        return false;
    }
    if now - waited < PATIENCE {
        return false;
    }
    z.put(since, -1.0f64);
    true
}

/// A place between `near` and `far` metres from a survivor that nobody sees, or, with `need_line`, that sees them.
pub(super) fn hidden_spot_near(
    z: &Z,
    id: &StringName,
    near: f64,
    far: f64,
    need_line: bool,
) -> Vector3 {
    let k = z.k;
    let now = z.now();
    let kept: Vector3 = z.get(&k.hide_spot);
    if kept != Vector3::INF
        && z.get::<StringName>(&k.hide_for) == *id
        && now - z.get::<f64>(&k.hide_at_time) < HIDE_SECONDS
    {
        return kept;
    }
    z.put(&k.hide_for, id.clone());
    z.put(&k.hide_at_time, now);
    let found = find_spot(z, z.survivor_at(id), near, far, need_line).unwrap_or(Vector3::INF);
    z.put(&k.hide_spot, found);
    found
}

fn find_spot(z: &Z, at: Vector3, near: f64, far: f64, need_line: bool) -> Option<Vector3> {
    if at == Vector3::INF || z.horde.is_none() {
        return None;
    }
    static BRAIN: Stock = Stock::new("gs_npc_ai_brain_tactics.gd", &["_nav_data"]);
    static NAV: Stock = Stock::new("gs_npc_nav_graph.gd", &[]);
    let mut data = if BRAIN.extends(&z.b) && BRAIN.own(&z.b) == 0 {
        let director = crate::game_frame::obj(&z.b, "director")?;
        let graph = crate::game_frame::obj(&director, "nav").filter(|nav| NAV.extends(nav))?;
        crate::game_frame::obj(&graph, "data")?
    } else {
        z.b.clone()
            .call(&z.k.nav_data, &[])
            .try_to::<Gd<Object>>()
            .ok()?
    };
    let points = data.get("points").try_to::<PackedVector3Array>().ok()?;
    static DATA: Stock = Stock::new("gs_npc_nav_data.gd", &["points_within", "_ensure_index"]);
    #[cfg(feature = "navbuild")]
    let native = if DATA.extends(&data) && DATA.own(&data) == 0 {
        crate::navpoints::ensure(&mut data);
        let table = data
            .get("_native_points")
            .try_to::<Gd<crate::navpoints::GSSimNavPoints>>()
            .ok()?;
        let values = table.bind().ranked(at, far.min(1e9));
        Some(values.to_variant())
    } else {
        None
    };
    #[cfg(not(feature = "navbuild"))]
    let native: Option<Variant> = None;
    let within = native.unwrap_or_else(|| data.call("points_within", vslice![at, far]));
    let within: Vec<i64> = within
        .try_to::<PackedInt32Array>()
        .map(|found| {
            found
                .as_slice()
                .iter()
                .map(|index| i64::from(*index))
                .collect()
        })
        .or_else(|_| {
            within
                .try_to::<Array<i64>>()
                .map(|found| found.iter_shared().collect())
        })
        .ok()?;
    let here = z.here();
    let mut best = None;
    let mut lowest = f64::INFINITY;
    let mut tries = 0;
    for index in within {
        let Some(point) = usize::try_from(index)
            .ok()
            .and_then(|index| points.get(index))
        else {
            continue;
        };
        let gap = flat_gap(point, at);
        if gap < near {
            continue;
        }
        tries += 1;
        if tries > HIDE_TRIES {
            break;
        }
        let score = f64::from(point.distance_to(here)) + (gap - (near + far) * 0.5).abs() * 0.5;
        if score >= lowest {
            continue;
        }
        let fits = if need_line {
            z.line_clear(
                point + Vector3::new(0.0, 1.6, 0.0),
                at + Vector3::new(0.0, 1.5, 0.0),
            )
        } else {
            !seen_from_afar(z, point)
        };
        if fits {
            lowest = score;
            best = Some(point);
        }
    }
    best
}

/// Hits whoever comes this close instead of doing its special.
pub(super) fn claw_if_close(z: &Z, speed: f64, within: f64) -> bool {
    let here = z.here();
    let Some((near, _)) = hunted(z)
        .into_iter()
        .find(|(_, at)| f64::from(here.distance_to(*at)) <= within)
    else {
        return false;
    };
    z.put(&z.k.forced, near);
    z.melee_chase(speed);
    z.put(&z.k.forced, StringName::default());
    true
}

/// Where a survivor will be in `seconds`, from the speed this zombie remembers.
pub(super) fn lead(z: &Z, id: &StringName, seconds: f64) -> Vector3 {
    let at = z.survivor_at(id);
    if at == Vector3::INF {
        return at;
    }
    at + flat(tactics::remembered_velocity(
        &z.b,
        id,
        motion::world_now(&z.b),
    )) * seconds as f32
}
