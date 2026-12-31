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

/// `owner._bind(identity)`: the script lists the declarations, once per entity and layout.
fn bound_by(owner: &mut Gd<Object>, identity: &Gd<Object>) -> bool {
    owner.call("_bind", &[identity.to_variant()]).booleanize()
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
    fn reconcile_now(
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
