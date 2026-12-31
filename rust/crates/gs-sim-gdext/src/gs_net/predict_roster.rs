//! [`GSSimPredictor`] over a client's predicted entities: the settings, the binding and a whole tick, one call.

use godot::prelude::*;

use crate::predict::{GSSimPredictor, UNBOUND};

/// How many behaviours [param identity] has: compared with what it was bound with.
fn behaviours(identity: &Gd<Object>) -> i64 {
    identity
        .get("behaviours")
        .call("size", &[])
        .try_to::<i64>()
        .unwrap_or(0)
}

/// Bind a predicted identity from the layout each behaviour has already registered.
fn bound_by(owner: &mut Gd<Object>, identity: &Gd<Object>) -> bool {
    static PREDICTOR: crate::stock::Stock =
        crate::stock::Stock::new("gs_net_predictor.gd", &["_bind"]);
    if PREDICTOR.own(owner) != 0 || !PREDICTOR.extends(owner) {
        return owner.call("_bind", &[identity.to_variant()]).booleanize();
    }
    bind_owner(owner, identity)
}

fn bind_owner(owner: &mut Gd<Object>, identity: &Gd<Object>) -> bool {
    #[cfg(feature = "net_core")]
    {
        let Ok(native) = owner.get("_native").try_to::<Gd<GSSimPredictor>>() else {
            return false;
        };
        let Ok(behaviours) = identity.get("behaviours").try_to::<AnyArray>() else {
            return false;
        };
        let mut parts = VarArray::new();
        let glue = crate::net_glue::GSSimNetGlue::new_gd();
        for entry in behaviours.iter_shared() {
            let Ok(behaviour) = entry.try_to::<Gd<Object>>() else {
                return false;
            };
            let Some(codec) = crate::gs_net::batch_calls::codec(&behaviour) else {
                return false;
            };
            let (reads, writes, listen) = codec.bind().hooks();
            let Ok(vars) = behaviour.get("net_vars").try_to::<AnyArray>() else {
                return false;
            };
            let mut rows = VarArray::new();
            for var in vars.iter_shared() {
                let Ok(var) = var.try_to::<Gd<Object>>() else {
                    return false;
                };
                let spec = glue.bind().compare_rule(var.clone());
                rows.push(
                    &varray![
                        var.get("property"),
                        var.clone(),
                        var.get("client_predicts"),
                        spec
                    ]
                    .to_variant(),
                );
            }
            parts.push(&varray![behaviour, reads, writes, listen, rows].to_variant());
        }
        let id = identity.get("net_id").to::<i64>();
        let version = owner
            .get("_layout_statics")
            .try_to::<Gd<Object>>()
            .ok()
            .map_or(0, |s| s.get("layout_version").to::<i64>());
        let accepted = native.bind().bind(id, identity.clone(), version, parts);
        if let Ok(mut refused) = owner.get("_refused").try_to::<AnyDictionary>() {
            if accepted {
                refused.remove(&id.to_variant());
            } else if !refused.contains_key(&id.to_variant()) {
                refused.to_variant().call("set", &vslice![id, true]);
                godot_error!(
                    "GSSimPredictor refused entity {id}: a behaviour is freed or malformed."
                );
            }
        }
        accepted
    }
    #[cfg(not(feature = "net_core"))]
    {
        false
    }
}

impl GSSimPredictor {
    /// Takes the `GSNetConfig`'s prediction settings: a cvar may change them at any time.
    fn tune_from(&self, config: &Gd<Object>) {
        let float = |name: &str| config.get(name).try_to_relaxed::<f64>().unwrap_or(0.0);
        let on = |name: &str| config.get(name).booleanize();
        self.tune(
            config
                .get("input_history_ticks")
                .try_to_relaxed::<i64>()
                .unwrap_or(0),
            on("skip_matching_replays") && on("reconcile_once_per_frame"),
            float("reconcile_position_epsilon"),
            float("reconcile_smooth_sec"),
            float("reconcile_snap_distance"),
            float("reconcile_large_ease_sec"),
            float("reconcile_large_snap_distance"),
        );
    }
}

#[godot_api(secondary)]
impl GSSimPredictor {
    #[func]
    fn bind_entity(&self, mut owner: Gd<Object>, identity: Gd<Object>) -> bool {
        bind_owner(&mut owner, &identity)
    }

    /// One tick of every predicted one of [param identities]: input, simulate, keep. [param owner] is the
    /// `GSNetPredictor`, asked to bind an entity whose behaviours changed; one it cannot bind stands still.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn predict_all(
        &self,
        mut owner: Gd<Object>,
        config: Gd<Object>,
        identities: AnyArray,
        version: i64,
        tick: i64,
        delta: f64,
        input: Variant,
    ) {
        crate::calls::hit("GSSimPredictor.predict_all");
        self.tune_from(&config);
        for identity in identities.iter_shared() {
            // A hook of an earlier entity may have freed this one.
            let Ok(identity) = identity.try_to::<Gd<Object>>() else {
                continue;
            };
            if !identity.get("predicted").booleanize() {
                continue;
            }
            let id = identity.get("net_id").try_to::<i64>().unwrap_or(0);
            let count = behaviours(&identity);
            let run = || {
                self.predict(
                    id,
                    identity.clone(),
                    version,
                    count,
                    tick,
                    delta,
                    input.clone(),
                )
            };
            if !run() && bound_by(&mut owner, &identity) {
                run();
            }
        }
    }

    /// [`Self::remember`] for [param identity] as it is now, bound first where it must be.
    #[func]
    fn remember_now(
        &self,
        mut owner: Gd<Object>,
        config: Gd<Object>,
        identity: Gd<Object>,
        version: i64,
        tick: i64,
    ) {
        crate::calls::hit("GSSimPredictor.remember_now");
        self.tune_from(&config);
        let id = identity.get("net_id").try_to::<i64>().unwrap_or(0);
        let count = behaviours(&identity);
        if !self.remember(id, identity.clone(), version, count, tick)
            && bound_by(&mut owner, &identity)
        {
            self.remember(id, identity, version, count, tick);
        }
    }

    /// [`Self::reconcile`] for [param identity] as it is now, bound first where it must be; -1 when it cannot be.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reconcile_now(
        &self,
        mut owner: Gd<Object>,
        config: Gd<Object>,
        identity: Gd<Object>,
        version: i64,
        server_tick: i64,
        values: AnyDictionary,
        current_tick: i64,
        delta: f64,
        fixed_now_ms: i64,
    ) -> i64 {
        crate::calls::hit("GSSimPredictor.reconcile_now");
        self.tune_from(&config);
        let id = identity.get("net_id").try_to::<i64>().unwrap_or(0);
        let count = behaviours(&identity);
        let run = || {
            self.reconcile(
                id,
                identity.clone(),
                version,
                count,
                server_tick,
                values.clone(),
                current_tick,
                delta,
                fixed_now_ms,
            )
        };
        let out = run();
        if out == UNBOUND && bound_by(&mut owner, &identity) {
            return run();
        }
        out
    }
}

#[cfg(feature = "net_core")]
pub(super) fn reconcile(
    predictor: &mut Gd<Object>,
    identity: &Variant,
    tick: &Variant,
    values: &Variant,
    inputs: &Gd<Object>,
    now: &Variant,
    step: &Variant,
) -> i64 {
    static STOCK: crate::stock::Stock =
        crate::stock::Stock::new("gs_net_predictor.gd", &["reconcile"]);
    if !STOCK.extends(predictor) || STOCK.own(predictor) != 0 {
        predictor.call(
            "reconcile",
            &[
                identity.clone(),
                tick.clone(),
                values.clone(),
                inputs.to_variant(),
                now.clone(),
                step.clone(),
            ],
        );
        return predictor
            .get("_last_replay_ticks")
            .try_to()
            .unwrap_or_default();
    }
    let (Ok(native), Ok(identity), Ok(values), Ok(config)) = (
        predictor.get("_native").try_to::<Gd<GSSimPredictor>>(),
        identity.try_to::<Gd<Object>>(),
        values.try_to::<AnyDictionary>(),
        predictor.get("config").try_to::<Gd<Object>>(),
    ) else {
        return 0;
    };
    if !identity.get("predicted").booleanize() {
        return 0;
    }
    if predictor.get("_buffer") != inputs.to_variant()
        || inputs.get("mirror") != native.to_variant()
    {
        crate::net_glue::GSSimNetGlue::new_gd()
            .bind()
            .mirror_inputs(predictor.clone(), inputs.clone());
    }
    let version = predictor
        .get("_layout_statics")
        .try_to::<Gd<Object>>()
        .ok()
        .map_or(0, |s| s.get("layout_version").to::<i64>());
    let out = native.bind().reconcile_now(
        predictor.clone(),
        config,
        identity.clone(),
        version,
        tick.to(),
        values,
        now.to(),
        step.to(),
        predictor.get("fixed_now_ms").to(),
    );
    if out > 0xffffffff {
        predictor.call("_report", &[identity.get("net_id"), out.to_variant()]);
    }
    native.bind().last_replay_ticks()
}

#[cfg(feature = "net_core")]
pub(crate) fn compare(var: &Gd<Object>, predicted: &Variant, received: &Variant) -> Option<bool> {
    static MATCHES: crate::stock::Stock = crate::stock::Stock::new("gs_net_var.gd", &["matches"]);
    if !MATCHES.extends(var) || MATCHES.own(var) != 0 {
        return None;
    }
    let spec = crate::net_bits::var::declaration(var);
    Some(crate::net_bits::var::matches(
        var, &spec, predicted, received,
    ))
}
