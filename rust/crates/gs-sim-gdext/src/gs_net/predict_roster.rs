//! [`GSSimPredictor`] over a client's predicted entities: the settings, the binding and a whole tick, one call.

use godot::prelude::*;

use crate::predict::{GSSimPredictor, UNBOUND};

/// How many behaviours [param identity] has: compared with what it was bound with.
fn behaviours(identity: &Gd<Object>) -> i64 {
    identity
        .get("behaviours")
        .call("size", &[])
        .try_to_relaxed::<i64>()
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
                        &var.get("property"),
                        &var.clone(),
                        &var.get("client_predicts"),
                        &spec
                    ]
                    .to_variant(),
                );
            }
            parts.push(&varray![&behaviour, reads, writes, listen, &rows].to_variant());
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
                refused.to_variant().call("set", vslice![id, true]);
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
            let id = identity.get("net_id").try_to_relaxed::<i64>().unwrap_or(0);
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
        let id = identity.get("net_id").try_to_relaxed::<i64>().unwrap_or(0);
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
        let id = identity.get("net_id").try_to_relaxed::<i64>().unwrap_or(0);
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
    stock_reconcile(predictor, identity, tick, values, inputs, now, step)
}

#[cfg(feature = "net_core")]
fn stock_reconcile(
    predictor: &mut Gd<Object>,
    identity: &Variant,
    tick: &Variant,
    values: &Variant,
    inputs: &Gd<Object>,
    now: &Variant,
    step: &Variant,
) -> i64 {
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
        static REPORT: crate::stock::Stock =
            crate::stock::Stock::new("gs_net_predictor.gd", &["_report"]);
        if REPORT.own(predictor) != 0 {
            predictor.call("_report", &[identity.get("net_id"), out.to_variant()]);
        } else {
            report(predictor, &native, identity.get("net_id"), out);
        }
    }
    out.max(0) & 0xffffffff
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

#[cfg(feature = "net_core")]
fn report(host: &Gd<Object>, native: &Gd<GSSimPredictor>, id: Variant, out: i64) {
    let Some(mut log) = crate::game_frame::obj(host, "_predict_log") else {
        return;
    };
    let channel = "net.predict".to_variant();
    if out & (1 << 32) != 0 {
        let mut fields = VarDictionary::new();
        fields.set("tick", native.bind().gap_tick());
        if let Some(config) = crate::game_frame::obj(host, "config") {
            fields.set("history", &config.get("input_history_ticks"));
        }
        log.call(
            "debug",
            &[
                channel.clone(),
                "replay gap; input history is too short for this latency".to_variant(),
                fields.to_variant(),
            ],
        );
    }
    if out & (1 << 33) != 0 {
        let mut fields = VarDictionary::new();
        fields.set("net_id", &id);
        fields.set(
            "error",
            &format!("{:.2} m", native.bind().last_error()).to_variant(),
        );
        log.call(
            "debug",
            &[
                channel,
                "correction snapped".to_variant(),
                fields.to_variant(),
            ],
        );
    }
}

#[cfg(feature = "net_core")]
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetPredictorHost {}

#[cfg(feature = "net_core")]
fn host_core(host: &Gd<Object>) -> Option<Gd<GSSimPredictor>> {
    host.get("_native").try_to().ok()
}

#[cfg(feature = "net_core")]
fn layout(host: &Gd<Object>) -> i64 {
    crate::game_frame::obj(host, "_layout_statics")
        .map_or(0, |s| crate::net_glue::whole(&s, "layout_version"))
}

#[cfg(feature = "net_core")]
#[godot_api]
impl GSSimNetPredictorHost {
    #[func(gd_self)]
    fn predict(
        this: Gd<Self>,
        identities: AnyArray,
        tick: i64,
        delta: f64,
        #[opt(default=crate::any_dict::Opt(Variant::nil()))] input: crate::any_dict::Opt<Variant>,
    ) {
        let host = this.upcast::<Object>();
        let (Some(native), Some(config)) =
            (host_core(&host), crate::game_frame::obj(&host, "config"))
        else {
            return;
        };
        if config.get("enable_prediction").booleanize() {
            native.bind().predict_all(
                host.clone(),
                config,
                identities,
                layout(&host),
                tick,
                delta,
                input.0,
            );
        }
    }

    #[func(gd_self)]
    fn _remember(this: Gd<Self>, identity: Gd<Object>, tick: i64) {
        let host = this.upcast::<Object>();
        let (Some(native), Some(config)) =
            (host_core(&host), crate::game_frame::obj(&host, "config"))
        else {
            return;
        };
        native
            .bind()
            .remember_now(host.clone(), config, identity, layout(&host), tick);
    }

    #[func(gd_self)]
    fn reconcile(
        this: Gd<Self>,
        identity: Gd<Object>,
        server_tick: i64,
        authoritative_values: AnyDictionary,
        input_buffer: Gd<Object>,
        current_tick: i64,
        tick_delta: f64,
    ) -> Variant {
        let mut host = this.upcast::<Object>();
        let Some(mut result) = crate::game_frame::obj(&host, "_predict_result") else {
            return Variant::nil();
        };
        let ticks = stock_reconcile(
            &mut host,
            &identity.to_variant(),
            &server_tick.to_variant(),
            &authoritative_values.to_variant(),
            &input_buffer,
            &current_tick.to_variant(),
            &tick_delta.to_variant(),
        );
        crate::net_glue::success(&mut result, &ticks.to_variant())
    }

    #[func(gd_self)]
    fn _report(this: Gd<Self>, net_id: i64, out: i64) {
        let host = this.upcast::<Object>();
        if let Some(native) = host_core(&host) {
            report(&host, &native, net_id.to_variant(), out);
        }
    }

    #[func(gd_self)]
    fn _mirror(this: Gd<Self>, buffer: Gd<Object>) {
        crate::net_glue::GSSimNetGlue::default().mirror_inputs(this.upcast(), buffer);
    }

    #[func(gd_self)]
    fn _bind(this: Gd<Self>, identity: Gd<Object>) -> bool {
        bind_owner(&mut this.upcast(), &identity)
    }

    #[func(gd_self)]
    fn visual_offset(this: Gd<Self>, net_id: i64) -> Vector3 {
        let host = this.upcast::<Object>();
        let Some(native) = host_core(&host) else {
            return Vector3::ZERO;
        };
        native
            .bind()
            .visual_offset(net_id, crate::net_glue::whole(&host, "fixed_now_ms"))
    }

    #[func(gd_self)]
    fn has_pending_correction(this: Gd<Self>, net_id: i64) -> bool {
        host_core(&this.upcast()).is_some_and(|native| native.bind().has_correction(net_id))
    }

    #[func(gd_self)]
    fn clear(this: Gd<Self>) {
        if let Some(native) = host_core(&this.upcast()) {
            native.bind().clear();
        }
    }

    #[func(gd_self)]
    fn forget(this: Gd<Self>, net_id: i64) {
        if let Some(native) = host_core(&this.upcast()) {
            native.bind().forget(net_id);
        }
    }

    #[func(gd_self)]
    fn correction_rate(this: Gd<Self>) -> f64 {
        let Some(native) = host_core(&this.upcast()) else {
            return 0.0;
        };
        let native = native.bind();
        let replays = native.replays();
        if replays > 0 {
            native.corrections() as f64 / replays as f64
        } else {
            0.0
        }
    }
    #[func(gd_self)]
    fn skipped(this: Gd<Self>) -> i64 {
        host_core(&this.upcast()).map_or(0, |native| native.bind().skipped())
    }
    #[func(gd_self)]
    fn replays(this: Gd<Self>) -> i64 {
        host_core(&this.upcast()).map_or(0, |native| native.bind().replays())
    }
    #[func(gd_self)]
    fn corrections(this: Gd<Self>) -> i64 {
        host_core(&this.upcast()).map_or(0, |native| native.bind().corrections())
    }
    #[func(gd_self)]
    fn snaps(this: Gd<Self>) -> i64 {
        host_core(&this.upcast()).map_or(0, |native| native.bind().snaps())
    }
}
