//! [`GSSimNetHistory`] over a server's identities: the gather, the record and the rewind of a tick, one call each.

use godot::prelude::*;
use gs_sim_net_history::Sample;

use crate::net_history::{Body, GSSimNetHistory, rewind_rows, vec3};

/// The live entity of [param identity] when it stands in the scene tree.
fn body_of(identity: &Gd<Object>) -> Option<Body> {
    let entity = identity.get("entity").try_to::<Gd<Object>>().ok()?;
    entity
        .is_instance_valid()
        .then(|| Body::of(entity))
        .flatten()
}

/// Cache the scripts that add history when the entity's behaviour list changes.
fn extra_behaviours(identity: &mut Gd<Object>) -> AnyArray {
    static HISTORY: crate::stock::Stock =
        crate::stock::Stock::new("gs_net_behaviour.gd", &["_net_record_history"]);
    let listed = identity.get("history_behaviours");
    let behaviours = identity.get("behaviours").to::<AnyArray>();
    let count = behaviours.len() as i64;
    if identity.get("history_seen").try_to::<i64>().unwrap_or(-1) != count {
        identity.set("history_seen", &count.to_variant());
        listed.call("clear", &[]);
        for value in behaviours.iter_shared() {
            if let Ok(behaviour) = value.try_to::<Gd<Object>>()
                && HISTORY.own(&behaviour) != 0
            {
                listed.call("append", &[value]);
            }
        }
    }
    listed.to()
}

/// What those behaviours say, merged; a later one wins.
fn extra_of(behaviours: &AnyArray) -> Option<VarDictionary> {
    let mut extra: Option<VarDictionary> = None;
    for behaviour in behaviours.iter_shared() {
        let Ok(mut behaviour) = behaviour.try_to::<Gd<Object>>() else {
            continue;
        };
        let said = behaviour.call("_net_record_history", &[]);
        let Ok(said) = said.try_to::<VarDictionary>() else {
            continue;
        };
        if said.is_empty() {
            continue;
        }
        match extra.as_mut() {
            Some(all) => all.extend_dictionary(&said, true),
            None => extra = Some(said.duplicate_shallow()),
        }
    }
    extra
}

#[godot_api(secondary)]
impl GSSimNetHistory {
    /// Records tick [param tick] for every one of [param identities] in the scene tree, [param capacity] samples each.
    #[func(gd_self)]
    pub(crate) fn record_identities(
        mut this: Gd<Self>,
        _owner: Gd<Object>,
        identities: AnyArray,
        tick: i64,
        capacity: i64,
    ) {
        crate::calls::hit("GSSimNetHistory.record_identities");
        for identity in identities.iter_shared() {
            let Ok(mut identity) = identity.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(body) = body_of(&identity) else {
                continue;
            };
            let frozen = identity.get("_position_frozen").booleanize();
            let position = if frozen {
                identity
                    .get("_frozen_position")
                    .try_to::<Vector3>()
                    .unwrap_or(Vector3::ZERO)
            } else {
                body.position()
            };
            // Not bound here: a behaviour's hook may ask this history.
            let extra = extra_of(&extra_behaviours(&mut identity));
            let id = identity.get("net_id").try_to::<i64>().unwrap_or(0);
            let sample = Sample {
                tick,
                position: vec3(position),
                rotation: body.rotation(),
                extra,
            };
            this.bind_mut()
                .history
                .record(id, sample, capacity.max(0) as usize);
        }
    }

    /// Moves every one of [param identities] but [param exclude] to where it was at [param tick], keeping where it stood
    /// for [method restore]. Returns how many moved; -1 when a rewind is still held.
    #[func(gd_self)]
    fn rewind_identities(this: Gd<Self>, identities: AnyArray, tick: f64, exclude: i64) -> i64 {
        crate::calls::hit("GSSimNetHistory.rewind_identities");
        if this.bind().is_holding() {
            return -1;
        }
        let rows: Vec<(i64, Body)> = identities
            .iter_shared()
            .filter_map(|identity| {
                let identity = identity.try_to::<Gd<Object>>().ok()?;
                let id = identity.get("net_id").try_to::<i64>().ok()?;
                (id != exclude)
                    .then(|| body_of(&identity))
                    .flatten()
                    .map(|body| (id, body))
            })
            .collect();
        rewind_rows(this, rows.into_iter(), tick)
    }
}
