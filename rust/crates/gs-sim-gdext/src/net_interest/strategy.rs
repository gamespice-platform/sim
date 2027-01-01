//! A grid or a game's interest rule. Cache, linger, cap, thinning and scores stay on
//! the main thread. Games supply only the decisions that their own class overrides.

use crate::game_frame::{float, num};
use crate::net_core::position::world_position;
use crate::net_glue::{at, empty_like, flag, int, len, prop, whole};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static RULE: Stock = Stock::new(
    "gs_net_interest.gd",
    &[
        "index_snapshot",
        "relevant_for",
        "_evaluate",
        "_evaluate_into",
        "_candidates",
        "_is_relevant",
        "scores_for",
        "_score",
        "thin_into",
        "_far_distance_for",
        "prioritise",
        "_rank_into",
        "_note_cap",
    ],
);
const INDEX: u32 = 1;
const RELEVANT: u32 = 1 << 1;
const EVALUATE: u32 = 1 << 2;
const EVALUATE_INTO: u32 = 1 << 3;
const CANDIDATES: u32 = 1 << 4;
const RELEVANCE: u32 = 1 << 5;
const SCORES: u32 = 1 << 6;
const SCORE: u32 = 1 << 7;
const THIN: u32 = 1 << 8;
const FAR: u32 = 1 << 9;
const PRIORITY: u32 = 1 << 10;
const RANK: u32 = 1 << 11;
const CAP: u32 = 1 << 12;

pub(crate) fn is_grid(interest: &Obj) -> bool {
    interest
        .get_script()
        .is_some_and(|script| script.get_global_name() == "GSNetInterestGrid")
}

pub(super) fn position(identity: &Obj) -> Vector3 {
    let [x, y, z] = world_position(identity);
    Vector3::new(x, y, z)
}

pub(super) fn array(value: &Variant) -> AnyArray {
    value
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

fn dictionary(value: &Variant) -> AnyDictionary {
    value
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_dict())
}

fn row(table: &AnyDictionary, key: i64) -> VarDictionary {
    table
        .get(key)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

pub(super) fn pinned(identity: &Obj, owner: Option<i64>) -> bool {
    flag(identity, "always_relevant")
        || owner.is_some_and(|id| whole(identity, "owner_peer_id") == id)
}

pub(super) fn append(out: &Variant, item: &Variant) {
    out.call("append", std::slice::from_ref(item));
}

pub(crate) fn index(interest: &mut Obj, identities: &Variant) {
    if RULE.own(interest) & INDEX != 0 {
        interest.call("index_snapshot", std::slice::from_ref(identities));
        return;
    }
    if super::exact(interest) && len(identities) == 0 {
        interest.get("_clusters").call("clear", &[]);
    }
    interest.set("_indexed", identities);
    let mut by_id = dictionary(&interest.get("_by_id"));
    by_id.clear();
    let mut positions = PackedVector3Array::new();
    let mut owners = PackedInt32Array::new();
    let mut flags = PackedByteArray::new();
    let mut frozen = true;
    for value in array(identities).iter_shared() {
        let Ok(identity) = value.try_to::<Obj>() else {
            continue;
        };
        by_id
            .to_variant()
            .call("set", &[identity.get("net_id"), value]);
        frozen &= flag(&identity, "_position_frozen");
        positions.push(
            identity
                .get("_frozen_position")
                .try_to::<Vector3>()
                .unwrap_or(Vector3::ZERO),
        );
        owners.push(whole(&identity, "owner_peer_id") as i32);
        flags.push(
            u8::from(flag(&identity, "always_relevant"))
                | (u8::from(flag(&identity, "interest_tags")) << 1),
        );
    }
    interest.set("_pk_pos", &positions.to_variant());
    interest.set("_pk_owner", &owners.to_variant());
    interest.set("_pk_flags", &flags.to_variant());
    let packed = frozen
        && !positions.is_empty()
        && interest
            .get_script()
            .is_some_and(|script| script.get("use_packed").booleanize());
    interest.set("_packed_ok", &packed.to_variant());
}

#[cfg(feature = "interest")]
pub(crate) fn prepare_grid(interest: &mut Obj, identities: &Variant) {
    use crate::interest::GSSimInterestGrid;
    let slots = interest.get("_slots");
    slots.call("clear", &[]);
    interest.get("_cells").call("clear", &[]);
    let mut positions = PackedVector3Array::new();
    let native = flag(interest, "native");
    let cells = interest.get("_cells");
    let cell = num(interest, "cell_size");
    let flat = flag(interest, "ignore_vertical");
    for value in array(identities).iter_shared() {
        let Ok(identity) = value.try_to::<Obj>() else {
            continue;
        };
        if !flag(&identity, "always_relevant") {
            let pos = position(&identity);
            if native {
                append(&slots, &value);
            } else {
                let coord = |v: f32| (f64::from(v) / cell).floor() as i64;
                let key = gs_sim_interest::key(
                    coord(pos.x),
                    if flat { 0 } else { coord(pos.y) },
                    coord(pos.z),
                )
                .to_variant();
                let mut list = cells.call("get", std::slice::from_ref(&key));
                if list.is_nil() {
                    list = VarArray::new().to_variant();
                    cells.call("set", &[key, list.clone()]);
                }
                append(&list, &value);
            }
            positions.push(pos);
        }
    }
    interest.set("_indexed_count", &(positions.len() as i64).to_variant());
    if !native {
        interest.set("_index", &Variant::nil());
        return;
    }
    let mut grid = interest
        .get("_index")
        .try_to::<Gd<GSSimInterestGrid>>()
        .unwrap_or_else(|_| GSSimInterestGrid::new_gd());
    grid.bind_mut().build(
        positions,
        num(interest, "cell_size"),
        flag(interest, "ignore_vertical"),
    );
    interest.set("_index", &grid.to_variant());
}

#[cfg(not(feature = "interest"))]
pub(crate) fn prepare_grid(_interest: &mut Obj, _identities: &Variant) {}

#[cfg(feature = "interest")]
pub(crate) fn grid_candidates(interest: &Obj, observer: &Variant, identities: &Variant) -> Variant {
    if whole(interest, "far_every") <= 1 {
        return identities.clone();
    }
    let Ok(view) = observer.try_to::<Obj>() else {
        return Variant::nil();
    };
    if interest.get("_index").is_nil() {
        let cells = interest.get("_cells");
        if !cells.booleanize() {
            return Variant::nil();
        }
        let cell = num(interest, "cell_size");
        let reach = (num(interest, "radius") / cell.max(1.0)).ceil() as i64;
        let flat = flag(interest, "ignore_vertical");
        let pos = position(&view);
        let coord = |v: f32| (f64::from(v) / cell).floor() as i64;
        let (cx, cy, cz) = (
            coord(pos.x),
            if flat { 0 } else { coord(pos.y) },
            coord(pos.z),
        );
        let mut out = VarArray::new();
        let vertical = if flat { 0 } else { reach };
        for dx in -reach..=reach {
            for dy in -vertical..=vertical {
                for dz in -reach..=reach {
                    let key = gs_sim_interest::key(
                        cx.wrapping_add(dx),
                        cy.wrapping_add(dy),
                        cz.wrapping_add(dz),
                    );
                    for value in array(&cells.call("get", &[key.to_variant()])).iter_shared() {
                        out.push(&value);
                    }
                }
            }
        }
        for value in array(identities).iter_shared() {
            if value
                .try_to::<Obj>()
                .is_ok_and(|id| flag(&id, "always_relevant"))
            {
                out.push(&value)
            }
        }
        return out.to_variant();
    }
    let (Ok(observer), Ok(grid)) = (
        observer.try_to::<Obj>(),
        interest
            .get("_index")
            .try_to::<Gd<crate::interest::GSSimInterestGrid>>(),
    ) else {
        return Variant::nil();
    };
    let slots = array(&interest.get("_slots"));
    if slots.is_empty() {
        return Variant::nil();
    }
    let mut out = VarArray::new();
    let found = grid
        .bind()
        .query(position(&observer), num(interest, "radius"));
    for &i in found.as_slice() {
        if let Some(entity) = slots.get(i as usize) {
            out.push(&entity);
        }
    }
    for value in array(identities).iter_shared() {
        if value
            .try_to::<Obj>()
            .is_ok_and(|id| flag(&id, "always_relevant"))
        {
            out.push(&value);
        }
    }
    out.to_variant()
}

#[cfg(not(feature = "interest"))]
pub(crate) fn grid_candidates(
    _interest: &Obj,
    _observer: &Variant,
    _identities: &Variant,
) -> Variant {
    Variant::nil()
}

pub(super) fn grid_relevant(interest: &Obj, observer: &Obj, entity: &Obj) -> bool {
    let tags = interest
        .get("always_tags")
        .try_to::<PackedStringArray>()
        .unwrap_or_default();
    if !tags.is_empty() {
        let hers = entity
            .get("interest_tags")
            .try_to::<PackedStringArray>()
            .unwrap_or_default();
        if hers
            .as_slice()
            .iter()
            .any(|tag| tags.as_slice().contains(tag))
        {
            return true;
        }
    }
    let radius = num(interest, "radius");
    f64::from(position(observer).distance_squared_to(position(entity))) <= radius * radius
}

pub(super) fn evaluate(
    interest: &mut Obj,
    observer: &Variant,
    all: &Variant,
    context: &Variant,
) -> Variant {
    let hooks = RULE.own(interest);
    let grid = is_grid(interest);
    let args = [observer.clone(), all.clone(), context.clone()];
    if !grid && hooks & EVALUATE != 0 {
        return interest.call("_evaluate", &args);
    }
    let out = empty_like(all);
    if !grid && hooks & EVALUATE_INTO != 0 {
        #[cfg(all(feature = "deathrun", feature = "doors", feature = "crowd"))]
        if crate::hide_seek_port::interest::tell(interest, &out, observer, all) {
            return out;
        }
        #[cfg(all(feature = "seek", feature = "brain"))]
        if crate::prophunt::interest::tell(interest, &out, observer, all) {
            return out;
        }
        interest.call(
            "_evaluate_into",
            &[out.clone(), observer.clone(), all.clone(), context.clone()],
        );
        return out;
    }
    #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
    if crate::gs_net::hungry::interest::stock(interest, 15) {
        let peer = observer
            .try_to::<Obj>()
            .ok()
            .map(|v| whole(&v, "owner_peer_id"));
        let rect = peer.and_then(|peer| crate::gs_net::hungry::interest::view(interest, peer));
        for value in array(all).iter_shared() {
            let Ok(entity) = value.try_to::<Obj>() else {
                continue;
            };
            if pinned(&entity, peer)
                || rect.is_none_or(|rect| {
                    let pos = position(&entity);
                    rect.contains_point(Vector2::new(pos.x, pos.y))
                })
            {
                append(&out, &value);
            }
        }
        return out;
    }
    let candidates = if grid {
        grid_candidates(interest, observer, all)
    } else if hooks & CANDIDATES != 0 {
        interest.call("_candidates", &args)
    } else {
        Variant::nil()
    };
    let pool = if candidates.get_type() == VariantType::ARRAY {
        &candidates
    } else {
        all
    };
    let look = observer.try_to::<Obj>().ok();
    let owner = look.as_ref().map(|v| whole(v, "owner_peer_id"));
    for value in array(pool).iter_shared() {
        let Ok(entity) = value.try_to::<Obj>() else {
            continue;
        };
        if pinned(&entity, owner)
            || if grid {
                look.as_ref()
                    .is_none_or(|view| grid_relevant(interest, view, &entity))
            } else if super::exact(interest) {
                look.as_ref()
                    .is_none_or(|v| super::host::distance(interest, v, &entity))
            } else {
                hooks & RELEVANCE == 0
                    || interest
                        .call(
                            "_is_relevant",
                            &[observer.clone(), value.clone(), context.clone()],
                        )
                        .booleanize()
            }
        {
            append(&out, &value);
        }
    }
    out
}

pub(crate) fn relevant(
    interest: &mut Obj,
    observer: &Variant,
    all: &Variant,
    peer: i64,
    context: &Variant,
) -> Variant {
    if RULE.own(interest) & RELEVANT != 0 {
        return interest.call(
            "relevant_for",
            &[
                observer.clone(),
                all.clone(),
                peer.to_variant(),
                context.clone(),
            ],
        );
    }
    let answer = answer(interest, observer, all, peer, context);
    commit(interest, peer, &answer);
    answer.at(0)
}

pub(super) fn commit(interest: &Obj, peer: i64, answer: &VarArray) {
    if answer.at(1).is_nil() {
        return;
    }
    interest
        .get("_cache")
        .call("set", vslice![peer, answer.at(1)]);
    interest
        .get("_lingering")
        .call("set", vslice![peer, answer.at(2)]);
}

pub(super) fn answer(
    interest: &mut Obj,
    observer: &Variant,
    all: &Variant,
    peer: i64,
    context: &Variant,
) -> VarArray {
    let now = context.to::<VarDictionary>().get("now_ms").map_or_else(
        || godot::classes::Time::singleton().get_ticks_msec() as i64,
        |v| int(&v),
    );
    let cache = dictionary(&interest.get("_cache"));
    let last = row(&cache, peer);
    let old = last
        .get("ids")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let interval = num(interest, "evaluation_interval_sec");
    if interval > 0.0
        && let Some(at) = last.get("at_ms")
        && (now - int(&at)) as f64 / 1000.0 < interval
    {
        let out = empty_like(all);
        let owner = observer
            .try_to::<Obj>()
            .ok()
            .map(|v| whole(&v, "owner_peer_id"));
        for value in array(all).iter_shared() {
            if let Ok(id) = value.try_to::<Obj>()
                && (old.contains_key(whole(&id, "net_id")) || pinned(&id, owner))
            {
                append(&out, &value);
            }
        }
        return varray![&out, &Variant::nil(), &Variant::nil()];
    }
    let out = evaluate(interest, observer, all, context);
    let mut ids = VarDictionary::new();
    for value in array(&out).iter_shared() {
        if let Ok(id) = value.try_to::<Obj>() {
            ids.set(whole(&id, "net_id"), true);
        }
    }
    let lingering = dictionary(&interest.get("_lingering"));
    let mut linger = row(&lingering, peer).duplicate_shallow();
    for id in old.keys_array().iter_shared() {
        if !ids.contains_key(&id) && !linger.contains_key(&id) {
            linger.set(&id, now);
        }
    }
    let mut still = VarDictionary::new();
    let indexed = dictionary(&interest.get("_by_id"));
    for (id, at) in linger.iter_shared() {
        if ids.contains_key(&id) {
            continue;
        }
        let Some(value) = indexed.get(&id).or_else(|| {
            array(all)
                .iter_shared()
                .find(|row| prop(row, "net_id") == id)
        }) else {
            continue;
        };
        let Ok(entity) = value.try_to::<Obj>() else {
            continue;
        };
        if (now - int(&at)) as f64 / 1000.0 < num(&entity, "interest_linger_sec") {
            still.set(&id, &at);
            ids.set(&id, true);
            append(&out, &value);
        }
    }
    varray![&out, &vdict! {"at_ms"=>now,"ids"=>&ids}, &still]
}

pub(crate) fn scores(
    interest: &mut Obj,
    observer: &Variant,
    entities: &Variant,
    context: &Variant,
) -> VarDictionary {
    let hooks = RULE.own(interest);
    if !is_grid(interest) && hooks & SCORES != 0 {
        return interest
            .call(
                "scores_for",
                &[observer.clone(), entities.clone(), context.clone()],
            )
            .try_to()
            .unwrap_or_default();
    }
    let grid = is_grid(interest);
    let view = observer.try_to::<Obj>().ok().map(|v| position(&v));
    let mut out = VarDictionary::new();
    for value in array(entities).iter_shared() {
        let Ok(entity) = value.try_to::<Obj>() else {
            continue;
        };
        let priority = num(&entity, "priority");
        #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
        if crate::gs_net::hungry::interest::stock(interest, 16) {
            let score = crate::gs_net::hungry::interest::score(view, &entity, position(&entity));
            out.set(whole(&entity, "net_id"), score);
            continue;
        }
        let score = if !grid && hooks & SCORE != 0 {
            float(&interest.call("_score", &[observer.clone(), value, context.clone()]))
        } else if let Some(here) = view {
            let distance = f64::from(here.distance_to(position(&entity)));
            if grid || super::exact(interest) {
                let radius = if grid {
                    num(interest, "radius")
                } else {
                    super::host::radius(interest, &entity)
                };
                priority * (1.0 - (distance / radius.max(1.0)).clamp(0.0, 1.0))
            } else {
                priority / (1.0 + distance * num(interest, "distance_falloff"))
            }
        } else if grid || super::exact(interest) {
            priority
        } else {
            1.0
        };
        out.set(whole(&entity, "net_id"), score);
    }
    out
}

pub(super) fn far_distance(interest: &mut Obj, entity: &Obj, hooks: u32) -> f64 {
    if hooks & FAR != 0 {
        return float(&interest.call("_far_distance_for", &[entity.to_variant()]));
    }
    let map = dictionary(&interest.get("far_distance_by_tag"));
    if !map.is_empty()
        && let Ok(tags) = entity.get("interest_tags").try_to::<PackedStringArray>()
    {
        for tag in tags.as_slice() {
            if let Some(value) = map.get(tag) {
                return float(&value);
            }
        }
    }
    num(interest, "far_distance")
}

pub(crate) fn thin(
    interest: &mut Obj,
    observer: &Variant,
    entities: &Variant,
    peer: i64,
    context: &Variant,
) -> Variant {
    let hooks = RULE.own(interest);
    let out = empty_like(entities);
    if hooks & THIN != 0 {
        interest.call(
            "thin_into",
            &[
                out.clone(),
                observer.clone(),
                entities.clone(),
                peer.to_variant(),
                context.clone(),
            ],
        );
        return out;
    }
    let Ok(view) = observer.try_to::<Obj>() else {
        return entities.clone();
    };
    let period = context
        .call("get", &["config".to_variant()])
        .try_to::<Obj>()
        .ok()
        .map_or(1, |cfg| crate::net_tables::ticks_per_snapshot(&cfg));
    let mut index = int(&context.call("get", &["tick".to_variant()])) / period;
    if !flag(interest, "far_coherent") {
        index += peer
    }
    let every = whole(interest, "far_every");
    let tiers = whole(interest, "far_tiers");
    let owner = whole(&view, "owner_peer_id");
    let here = position(&view);
    let aim = view
        .get("interest_aim")
        .try_to::<Vector3>()
        .unwrap_or(Vector3::ZERO);
    let degrees = num(interest, "aim_cone_deg");
    let cone = if degrees > 0.0 && aim != Vector3::ZERO {
        degrees.to_radians().cos()
    } else {
        1.0
    };
    for value in array(entities).iter_shared() {
        let Ok(entity) = value.try_to::<Obj>() else {
            continue;
        };
        let turn = index.wrapping_add(whole(&entity, "net_id"));
        if whole(&entity, "owner_peer_id") == owner
            || (turn.checked_rem(every) == Some(0) && tiers == 1)
        {
            append(&out, &value);
            continue;
        }
        let far = far_distance(interest, &entity, hooks);
        let mut limit = far * far;
        let there = position(&entity);
        let d2 = f64::from(here.distance_squared_to(there));
        if far <= 0.0 || d2 <= limit {
            append(&out, &value);
            continue;
        }
        let mut step = every;
        for _ in 1..tiers {
            limit *= 4.0;
            if d2 <= limit {
                break;
            }
            step = step.wrapping_shl(1);
        }
        if step > every && cone < 1.0 && f64::from(aim.dot(there - here)) >= cone * d2.sqrt() {
            step = every
        }
        if turn.checked_rem(step) == Some(0) {
            append(&out, &value)
        }
    }
    out
}

pub(crate) fn prioritise(
    interest: &mut Obj,
    observer: &Variant,
    entities: &Variant,
    limit: i64,
    context: &Variant,
    peer: i64,
    scores: &VarDictionary,
) -> Variant {
    let hooks = RULE.own(interest);
    if hooks & PRIORITY != 0 {
        return interest.call(
            "prioritise",
            &[
                observer.clone(),
                entities.clone(),
                limit.to_variant(),
                context.clone(),
                peer.to_variant(),
                scores.to_variant(),
            ],
        );
    }
    let count = len(entities);
    if hooks & CAP != 0 {
        interest.call(
            "_note_cap",
            &[
                peer.to_variant(),
                count.to_variant(),
                limit.to_variant(),
                context.clone(),
            ],
        );
    } else {
        super::cap_edge(interest, peer, count, limit, context);
    }
    if limit <= 0 || count <= limit {
        return entities.clone();
    }
    rank(interest, observer, entities, limit, context, scores)
}
pub(super) fn rank(
    interest: &mut Obj,
    observer: &Variant,
    entities: &Variant,
    limit: i64,
    context: &Variant,
    scores: &VarDictionary,
) -> Variant {
    let hooks = RULE.own(interest);
    let given = if scores.is_empty() {
        Some(self::scores(interest, observer, entities, context))
    } else {
        None
    };
    let scores = given.as_ref().unwrap_or(scores);
    let out = empty_like(entities);
    if hooks & RANK != 0 {
        interest.call(
            "_rank_into",
            &[
                out.clone(),
                observer.clone(),
                entities.clone(),
                limit.to_variant(),
                context.clone(),
                scores.to_variant(),
            ],
        );
        return out;
    }
    let mut keys = Vec::new();
    for (i, value) in array(entities).iter_shared().enumerate() {
        let Ok(identity) = value.try_to::<Obj>() else {
            continue;
        };
        let score = scores
            .get(whole(&identity, "net_id"))
            .map_or(0.0, |v| float(&v));
        let key = if flag(&identity, "always_relevant") {
            -1e9f32
        } else {
            (-score) as f32
        };
        keys.push((key, i));
    }
    keys.sort_by(|a, b| {
        a.0.is_nan()
            .cmp(&b.0.is_nan())
            .then(a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.1.cmp(&b.1))
    });
    for (_, i) in keys.into_iter().take(limit as usize) {
        append(&out, &at(entities, i as i64));
    }
    out
}
