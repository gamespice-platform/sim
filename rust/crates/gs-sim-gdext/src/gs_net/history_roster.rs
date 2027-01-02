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
    if identity
        .get("history_seen")
        .try_to_relaxed::<i64>()
        .unwrap_or(-1)
        != count
    {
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
            let id = identity.get("net_id").try_to_relaxed::<i64>().unwrap_or(0);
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

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetHistoryHost {}

type Obj = Gd<Object>;

fn native(history: &Obj) -> Option<Gd<GSSimNetHistory>> {
    history.get("_native").try_to().ok()
}

pub(crate) fn record(history: Obj, identities: AnyArray, tick: i64) {
    let Some(config) = crate::game_frame::obj(&history, "config") else {
        return;
    };
    if !config.get("enable_lag_compensation").booleanize() {
        return;
    }
    let Some(native) = native(&history) else {
        return;
    };
    let seconds = crate::game_frame::num(&config, "history_sec");
    let rate = crate::game_frame::num(&config, "tick_rate");
    let capacity = ((seconds * rate).ceil() as i64 + 2).max(2);
    GSSimNetHistory::record_identities(native, history, identities, tick, capacity);
}

pub(crate) fn rewind(
    mut history: Obj,
    identities: AnyArray,
    target_tick: i64,
    current_tick: i64,
    exclude: i64,
) -> Variant {
    use crate::game_frame::{num, obj};
    use crate::net_glue::{add, fail, fail_with, success};
    let Some(mut result) = obj(&history, "_history_result") else {
        return Variant::nil();
    };
    let Some((config, native)) = obj(&history, "config")
        .zip(native(&history))
        .filter(|(config, _)| config.get("enable_lag_compensation").booleanize())
    else {
        return fail(
            &mut result,
            &"unsupported".to_variant(),
            "Lag compensation is disabled.",
        );
    };
    if native.bind().is_holding() {
        return fail_with(
            &mut result,
            &"state".to_variant(),
            "The world is already rewound.",
            "restore() before rewinding again",
        );
    }
    let behind = current_tick - target_tick;
    if behind < 0 {
        return fail_with(
            &mut result,
            &"invalid".to_variant(),
            "Cannot rewind to a future tick.",
            &format!("target {target_tick}, current {current_tick}"),
        );
    }
    let max = (num(&config, "max_rewind_sec") * num(&config, "tick_rate")) as i64;
    let clamped = target_tick.max(current_tick - max);
    if behind > max {
        add(&mut history, "_refused", 1);
        if let Some(mut log) = obj(&history, "_history_log") {
            let mut detail = VarDictionary::new();
            detail.set("asked", behind);
            detail.set("max", max);
            log.call(
                "debug",
                vslice!["net.lagcomp", "rewind clamped to the maximum", detail],
            );
        }
    }
    let moved = GSSimNetHistory::rewind_identities(native, identities, clamped as f64, exclude);
    add(&mut history, "_rewinds", 1);
    let mut values = VarDictionary::new();
    values.set("rewound", moved);
    values.set("tick", clamped);
    values.set("ticks_back", current_tick - clamped);
    success(&mut result, &values.to_variant())
}

/// The world of [param net] moved back to [param target_tick] for one shot, the shooter included. A history that is not
/// ours, or one whose script declares its own `rewind`, is asked by name.
pub(crate) fn rewind_shot(net: &Obj, target_tick: f64) {
    use crate::game_frame::obj;
    static HISTORY: crate::stock::Stock =
        crate::stock::Stock::new("gs_net_history.gd", &["rewind", "restore"]);
    let (Some(mut history), Some(mut registry), Some(clock)) =
        (obj(net, "history"), obj(net, "registry"), obj(net, "clock"))
    else {
        return;
    };
    let all = crate::net_tables::all(&mut registry);
    let tick = crate::net_glue::int(&clock.get("tick"));
    if HISTORY.extends(&history) && HISTORY.own(&history) == 0 {
        rewind(history, all.to(), target_tick as i64, tick, 0);
        return;
    }
    history.call(
        "rewind",
        &[all, (target_tick as i64).to_variant(), tick.to_variant()],
    );
}

/// Everything [method rewind_shot] moved, back where it stood; how many moved.
pub(crate) fn restore_shot(net: &Obj) -> i64 {
    static HISTORY: crate::stock::Stock =
        crate::stock::Stock::new("gs_net_history.gd", &["rewind", "restore"]);
    let Some(mut history) = crate::game_frame::obj(net, "history") else {
        return 0;
    };
    if HISTORY.extends(&history)
        && HISTORY.own(&history) == 0
        && let Some(native) = native(&history)
    {
        return GSSimNetHistory::restore(native);
    }
    history
        .call("restore", &[])
        .try_to_relaxed::<i64>()
        .unwrap_or_default()
}

#[godot_api]
impl GSSimNetHistoryHost {
    /// gs-combat's `rewind_fn` for a server on [param net]: `GSSimNetHistoryHost.rewind_shot.bind(net)`.
    #[func]
    fn rewind_shot(target_tick: f64, net: Variant) {
        crate::calls::hit("GSSimNetHistoryHost.rewind_shot");
        if let Ok(net) = net.try_to::<Obj>() {
            rewind_shot(&net, target_tick);
        }
    }

    /// gs-combat's `restore_fn` for a server on [param net].
    #[func]
    fn restore_shot(net: Variant) -> i64 {
        crate::calls::hit("GSSimNetHistoryHost.restore_shot");
        net.try_to::<Obj>().map_or(0, |net| restore_shot(&net))
    }

    #[func(gd_self)]
    fn record(this: Gd<Self>, identities: AnyArray, tick: i64) {
        record(this.upcast(), identities, tick);
    }

    #[func(gd_self)]
    fn sample_at(this: Gd<Self>, net_id: i64, tick: f64) -> Variant {
        let history = this.upcast::<Object>();
        let Some((native, kind)) =
            native(&history).zip(crate::game_frame::obj(&history, "_history_sample"))
        else {
            return Variant::nil();
        };
        let value = native.bind().sample(kind, net_id, tick);
        value
    }

    #[func(gd_self)]
    fn rewind(
        this: Gd<Self>,
        identities: AnyArray,
        target_tick: i64,
        current_tick: i64,
        #[opt(default = 0)] exclude_net_id: i64,
    ) -> Variant {
        rewind(
            this.upcast(),
            identities,
            target_tick,
            current_tick,
            exclude_net_id,
        )
    }

    #[func(gd_self)]
    fn restore(this: Gd<Self>) -> i64 {
        native(&this.upcast()).map_or(0, GSSimNetHistory::restore)
    }

    #[func(gd_self)]
    fn with_rewind(
        this: Gd<Self>,
        identities: AnyArray,
        target_tick: i64,
        current_tick: i64,
        exclude_net_id: i64,
        body: Callable,
    ) -> Variant {
        let history = this.upcast::<Object>();
        let answer = rewind(
            history.clone(),
            identities,
            target_tick,
            current_tick,
            exclude_net_id,
        );
        let moved = answer
            .try_to::<Obj>()
            .is_ok_and(|result| result.get("ok").booleanize());
        let value = body.call(&[]);
        if moved && let Some(native) = native(&history) {
            GSSimNetHistory::restore(native);
        }
        value
    }

    #[func(gd_self)]
    fn position_at(this: Gd<Self>, net_id: i64, tick: f64) -> Variant {
        native(&this.upcast()).map_or(Variant::nil(), |native| {
            native.bind().position_at(net_id, tick)
        })
    }

    #[func(gd_self)]
    fn client_view_tick(
        this: Gd<Self>,
        current_tick: i64,
        rtt_ms: f64,
        interpolation_delay_ticks: f64,
    ) -> i64 {
        let rate = crate::game_frame::obj(&this.upcast(), "config")
            .map_or(0.0, |config| crate::game_frame::num(&config, "tick_rate"));
        current_tick - (rtt_ms * 0.5 / 1000.0 * rate + interpolation_delay_ticks).round() as i64
    }

    #[func(gd_self)]
    fn forget(this: Gd<Self>, net_id: i64) {
        if let Some(mut native) = native(&this.upcast()) {
            native.bind_mut().forget(net_id);
        }
    }

    #[func(gd_self)]
    fn clear(this: Gd<Self>) {
        if let Some(mut native) = native(&this.upcast()) {
            GSSimNetHistory::restore(native.clone());
            native.bind_mut().clear();
        }
    }

    #[func(gd_self)]
    fn is_rewound(this: Gd<Self>) -> bool {
        native(&this.upcast()).is_some_and(|native| native.bind().is_holding())
    }
}
