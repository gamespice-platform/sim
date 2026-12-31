//! What a snapshot asks of its interest strategy, answered here for the stock ones: whether the core may rank for it,
//! the settings the core ranks by, and the entity cap's edges. A strategy a game wrote is asked for what it overrides.

use crate::game_frame::obj;
use crate::net_glue::{flag, whole};
use crate::net_tables;
use crate::stock::Stock;
use godot::prelude::*;

mod host;
#[path = "net_interest/strategy.rs"]
pub(crate) mod strategy;
mod visibility;

/// The strategy class the core ports line for line.
const DISTANCE: &str = "GSNetInterestDistance";
const ALL: &str = "GSNetInterestAll";

fn is_all(interest: &Gd<Object>) -> bool {
    interest
        .get_script()
        .is_some_and(|script| script.get_global_name() == ALL)
}

fn native_core(interest: &Gd<Object>) -> bool {
    interest
        .get("native_core")
        .try_to::<Gd<crate::net_core::GSSimNetCore>>()
        .is_ok()
}

const RANKS: u32 = 1;
const CONFIG: u32 = 1 << 1;
const PREPARE: u32 = 1 << 2;
const CAP: u32 = 1 << 3 | 1 << 4;

static INTEREST: Stock = Stock::new(
    "gs_net_interest.gd",
    &[
        "native_interest_ok",
        "native_config",
        "_prepare",
        "note_cap",
        "_note_cap",
    ],
);

/// `GSNetInterestDistance` itself, not a class made from it.
fn exact(interest: &Gd<Object>) -> bool {
    interest
        .get_script()
        .is_some_and(|script| script.get_global_name() == DISTANCE)
}

/// `native_interest_ok`: whether the core ranks this strategy itself.
pub(crate) fn ranks(interest: &mut Gd<Object>) -> bool {
    if native_core(interest) && (exact(interest) || is_all(interest)) {
        return true;
    }
    if exact(interest) {
        let tags = interest.get("always_tags");
        return flag(interest, "use_squared") && !tags.booleanize();
    }
    INTEREST.own(interest) & RANKS != 0 && interest.call("native_interest_ok", &[]).booleanize()
}

/// `_prepare`. Nothing for the base strategy, and nothing but emptying its clusters for one the core ranks.
pub(crate) fn prepare(
    interest: &mut Gd<Object>,
    ranks: bool,
    identities: &Variant,
    context: &Variant,
) {
    #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
    if crate::gs_net::hungry::interest::stock(interest, 15) {
        return;
    }
    if exact(interest) {
        let clusters = interest.get("_clusters");
        if clusters.booleanize() {
            clusters.call("clear", &[]);
        }
        if !ranks
            && let Some(set) = obj(interest, "visibility").filter(ready)
            && flag(interest, "visibility_enabled")
        {
            for value in identities.to::<godot::builtin::AnyArray>().iter_shared() {
                if let Ok(entity) = value.try_to::<Gd<Object>>() {
                    let [x, y, z] = crate::net_core::position::world_position(&entity);
                    let cluster = visibility::cluster(&set, Vector3::new(x, y, z));
                    clusters.call("set", vslice![entity.instance_id().to_i64(), cluster]);
                }
            }
        }
    } else if strategy::is_grid(interest) {
        strategy::prepare_grid(interest, identities);
    } else if INTEREST.own(interest) & PREPARE != 0 {
        interest.call("_prepare", &[identities.clone(), context.clone()]);
    }
}

/// `GSNetVisibility.is_ready`.
fn ready(sight: &Gd<Object>) -> bool {
    let size = |name: &str| crate::net_glue::len(&sight.get(name));
    let (clusters, row, head) = (
        whole(sight, "clusters"),
        whole(sight, "row_bytes"),
        whole(sight, "head"),
    );
    let refs = size("nodes");
    let nodes = refs / 3;
    clusters > 0
        && row == (clusters + 7) >> 3
        && size("rows") == clusters * row
        && refs == nodes * 3
        && nodes > 0
        && (0..nodes).contains(&head)
        && size("planes") % 4 == 0
        && size("leaf_cluster") > 0
}

/// `GSNetVisibility.native_dict`, or nothing while the set is off or unusable.
fn sight(interest: &Gd<Object>) -> VarDictionary {
    let mut out = VarDictionary::new();
    if !flag(interest, "visibility_enabled") {
        return out;
    }
    let Some(set) = obj(interest, "visibility").filter(ready) else {
        return out;
    };
    visibility::dictionary(&set)
}

/// `native_config`: what the core ranks by.
pub(crate) fn config(interest: &mut Gd<Object>, config: &Gd<Object>) -> VarDictionary {
    let all = is_all(interest);
    if !exact(interest) && !all {
        if INTEREST.own(interest) & CONFIG == 0 {
            return VarDictionary::new();
        }
        let asked = interest.call("native_config", &[config.to_variant()]);
        return asked.try_to::<VarDictionary>().unwrap_or_default();
    }
    let mut out = VarDictionary::new();
    out.set("on", true);
    if all {
        out.set("all", true);
        out.set("distance_falloff", &interest.get("distance_falloff"));
    } else {
        out.set("radius", &interest.get("radius"));
        out.set("radius_by_tag", &interest.get("radius_by_tag"));
        out.set("always_tags", &interest.get("always_tags"));
        out.set("squared", flag(interest, "use_squared"));
        out.set("vis", &sight(interest).to_variant());
        out.set("vis_audible", &interest.get("visibility_audible_radius"));
    }
    for (key, name) in [
        ("interval", "evaluation_interval_sec"),
        ("far_every", "far_every"),
        ("far_distance", "far_distance"),
        ("far_by_tag", "far_distance_by_tag"),
        ("far_coherent", "far_coherent"),
        ("far_tiers", "far_tiers"),
        ("aim_cone_deg", "aim_cone_deg"),
        ("invalidation", "invalidation_serial"),
    ] {
        out.set(key, &interest.get(name));
    }
    out.set("ticks_per_snapshot", net_tables::ticks_per_snapshot(config));
    out.set("cap", net_tables::entity_cap(config));
    out.set("send_budget", &config.get("peer_send_budget"));
    out
}

/// The cap is reported only on changes, with a ten-percent margin before it clears.
pub(crate) fn cap_edge(interest: &Gd<Object>, peer: i64, count: i64, cap: i64, context: &Variant) {
    if peer == 0 || cap <= 0 {
        return;
    }
    let Ok(states) = interest.get("_cap_state").try_to::<AnyDictionary>() else {
        return;
    };
    let mut state = states
        .get(peer)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let capped = state.get("capped").is_some_and(|v| v.booleanize());
    if (capped && count * 10 > cap * 9) || (!capped && count <= cap) {
        return;
    }
    let tick = crate::net_glue::int(&context.call("get", &["tick".to_variant()]));
    let mut fields = VarDictionary::new();
    fields.set("peer", peer);
    fields.set("relevant", count);
    fields.set("cap", cap);
    let (severity, line) = if capped {
        state.set("capped", false);
        let since = state
            .get("since_tick")
            .map_or(tick, |v| crate::net_glue::int(&v));
        fields.set("ticks", tick - since);
        ("debug", "a peer's view fits under the entity cap again")
    } else {
        state.set("capped", true);
        state.set("since_tick", tick);
        fields.set("dropped", count - cap);
        fields.set("strategy", &interest.get("strategy_name"));
        if state.get("warned").is_some_and(|v| v.booleanize()) {
            ("debug", "the entity cap is cutting a peer's view again")
        } else {
            state.set("warned", true);
            (
                "warn",
                "the entity cap is cutting entities a peer should see",
            )
        }
    };
    states
        .to_variant()
        .call("set", &[peer.to_variant(), state.to_variant()]);
    if let Some(mut log) = obj(interest, "_interest_log") {
        log.call(
            severity,
            &[
                "net.interest".to_variant(),
                line.to_variant(),
                fields.to_variant(),
            ],
        );
    }
}

pub(crate) fn note_caps(
    interest: &mut Gd<Object>,
    pairs: &[[i64; 2]],
    cap: i64,
    context: &Variant,
) {
    let replaced = INTEREST.own(interest) & CAP != 0;
    if pairs.is_empty() || (cap <= 0 && !replaced) {
        return;
    }
    for &[peer, count] in pairs {
        if replaced {
            interest.call(
                "note_cap",
                &[
                    peer.to_variant(),
                    count.to_variant(),
                    cap.to_variant(),
                    context.clone(),
                ],
            );
        } else {
            cap_edge(interest, peer, count, cap, context);
        }
    }
}
