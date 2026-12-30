//! What a snapshot asks of its interest strategy, answered here for the stock ones: whether the core may rank for it,
//! the settings the core ranks by, and the entity cap's edges. A strategy a game wrote is asked for what it overrides.

use crate::game_frame::obj;
use crate::net_glue::{flag, whole};
use crate::net_tables;
use crate::stock::Stock;
use godot::prelude::*;

/// The strategy class the core ports line for line.
const DISTANCE: &str = "GSNetInterestDistance";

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
    if ranks && exact(interest) {
        let clusters = interest.get("_clusters");
        if clusters.booleanize() {
            clusters.call("clear", &[]);
        }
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
    for name in [
        "serial",
        "planes",
        "nodes",
        "head",
        "leaf_cluster",
        "rows",
        "row_bytes",
        "clusters",
        "bounds",
    ] {
        out.set(name, &set.get(name));
    }
    out
}

/// `native_config`: what the core ranks by.
pub(crate) fn config(interest: &mut Gd<Object>, config: &Gd<Object>) -> VarDictionary {
    if !exact(interest) {
        if INTEREST.own(interest) & CONFIG == 0 {
            return VarDictionary::new();
        }
        let asked = interest.call("native_config", &[config.to_variant()]);
        return asked.try_to::<VarDictionary>().unwrap_or_default();
    }
    let mut out = VarDictionary::new();
    out.set("on", true);
    for (key, name) in [
        ("radius", "radius"),
        ("radius_by_tag", "radius_by_tag"),
        ("interval", "evaluation_interval_sec"),
        ("far_every", "far_every"),
        ("far_distance", "far_distance"),
        ("far_by_tag", "far_distance_by_tag"),
        ("far_coherent", "far_coherent"),
        ("far_tiers", "far_tiers"),
        ("aim_cone_deg", "aim_cone_deg"),
        ("invalidation", "invalidation_serial"),
        ("vis_audible", "visibility_audible_radius"),
    ] {
        out.set(key, &interest.get(name));
    }
    out.set("ticks_per_snapshot", net_tables::ticks_per_snapshot(config));
    out.set("cap", net_tables::entity_cap(config));
    out.set("send_budget", &config.get("peer_send_budget"));
    out.set("vis", &sight(interest).to_variant());
    out
}

/// `note_cap` for `(peer, relevant)` pairs: the script is asked only where a peer's view starts or stops being cut,
/// which it logs.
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
    let states = interest.get("_cap_state");
    for &[peer, count] in pairs {
        if !replaced {
            let state = states.call("get", &[peer.to_variant()]);
            let capped = state
                .try_to::<VarDictionary>()
                .ok()
                .and_then(|state| state.get("capped"))
                .is_some_and(|capped| capped.booleanize());
            let edge = if capped {
                count * 10 <= cap * 9
            } else {
                count > cap
            };
            if peer == 0 || !edge {
                continue;
            }
        }
        interest.call(
            "note_cap",
            &[
                peer.to_variant(),
                count.to_variant(),
                cap.to_variant(),
                context.clone(),
            ],
        );
    }
}
