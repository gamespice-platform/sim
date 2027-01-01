//! `GSSimNetServerTick`: the loops of gs-net's server tick (every peer's input, every entity's `_net_simulate`) and the
//! queue of `GSNetInput.Buffer`, one call each. Holds nothing: the script objects keep the state, so a game's own
//! `_net_apply_input`, `_net_simulate`, `_sanitise` and `can_simulate` run as they did. A behaviour with a `net_work` has
//! the first two run here instead ([`super::player_work`]).

use super::player_work::Direct;
use crate::net_tables::identity as identity_of;
use godot::prelude::*;

/// What [`GSSimNetServerTick::offer`] did with an input.
const LATE: i64 = 0;
const DUPLICATE: i64 = 1;
const TAKEN: i64 = 2;

pub(crate) fn int(object: &Gd<Object>, name: &str) -> i64 {
    object.get(name).try_to_relaxed::<i64>().unwrap_or(0)
}

fn add(object: &mut Gd<Object>, name: &str) {
    let next = int(object, name) + 1;
    object.set(name, &next.to_variant());
}

fn object(value: &Variant) -> Option<Gd<Object>> {
    // A freed object does not convert.
    value.try_to::<Gd<Object>>().ok()
}

pub(crate) fn inputs_of(buffer: &Gd<Object>) -> Option<AnyArray> {
    buffer.get("_inputs").try_to::<AnyArray>().ok()
}

fn tick_at(inputs: &AnyArray, index: usize) -> i64 {
    object(&inputs.at(index)).map_or(i64::MIN, |input| int(&input, "tick"))
}

/// The first of [param inputs] (ascending) for [param tick] or later.
pub(crate) fn lower_bound(inputs: &AnyArray, tick: i64) -> usize {
    let (mut low, mut high) = (0, inputs.len());
    while low < high {
        let middle = (low + high) / 2;
        if tick_at(inputs, middle) < tick {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

fn mirror_of(buffer: &Gd<Object>) -> Option<Gd<Object>> {
    object(&buffer.get("mirror"))
}

fn take_from(buffer: &mut Gd<Object>, tick: i64) -> Option<Gd<Object>> {
    let consumed = int(buffer, "_last_consumed_tick").max(tick);
    let inputs = inputs_of(buffer)?;
    let index = lower_bound(&inputs, tick);
    let found = (index < inputs.len())
        .then(|| object(&inputs.at(index)))
        .flatten()
        .filter(|input| int(input, "tick") == tick);
    if found.is_some() {
        inputs
            .to_variant()
            .call("remove_at", &[(index as i64).to_variant()]);
        #[cfg(feature = "predict")]
        if let Some(mirror) =
            mirror_of(buffer).and_then(|v| v.try_cast::<crate::predict::GSSimPredictor>().ok())
        {
            mirror.bind().take_input(tick);
        }
    }
    buffer.set("_last_consumed_tick", &consumed.to_variant());
    found
}

pub(crate) fn offer_to(buffer: &mut Gd<Object>, input: &Gd<Object>, measure: bool) -> i64 {
    let tick = int(input, "tick");
    let consumed = int(buffer, "_last_consumed_tick");
    // Measured only for an input newer than any before it, and of a packet only on its newest: that one came as late as
    // the packet did. An older one seen first here was in a lost packet, and its lateness is the loss.
    if tick > int(buffer, "_newest_tick") {
        buffer.set("_newest_tick", &tick.to_variant());
        if measure && consumed >= 0 {
            let lead = tick - (consumed + 1);
            if lead < int(buffer, "_lead_min") {
                buffer.set("_lead_min", &lead.to_variant());
                buffer.set("_lead_input_tick", &tick.to_variant());
            }
        }
    }
    if tick <= consumed {
        // Its tick is simulated already: applying it now would rewrite what everyone was sent.
        add(buffer, "late_count");
        return LATE;
    }
    let Some(inputs) = inputs_of(buffer) else {
        return LATE;
    };
    let index = lower_bound(&inputs, tick);
    if index < inputs.len() && tick_at(&inputs, index) == tick {
        // Clients resend recent inputs, so duplicates are expected.
        add(buffer, "duplicate_count");
        return DUPLICATE;
    }
    let held = inputs.to_variant();
    held.call("insert", &[(index as i64).to_variant(), input.to_variant()]);
    let capacity = int(buffer, "capacity").max(0);
    for _ in 0..(inputs.len() as i64 - capacity).max(0) {
        // A command the simulation never took: whoever queued it may still want its trigger.
        if tick_at(&inputs, 0) > consumed {
            add(buffer, "overflow_count");
        }
        held.call("pop_front", &[]);
    }
    #[cfg(feature = "predict")]
    if let Some(mirror) =
        mirror_of(buffer).and_then(|v| v.try_cast::<crate::predict::GSSimPredictor>().ok())
    {
        mirror
            .bind()
            .push_input(tick, input.to_variant(), int(buffer, "capacity"));
    }
    TAKEN
}

/// One packet's `inputs`, oldest first, as [method GSSimNetServerTick.offer_batch] queues them.
pub(crate) fn offer_all(buffer: &mut Gd<Object>, inputs: &[Gd<Object>]) -> i64 {
    let mut out = DUPLICATE;
    for (index, input) in inputs.iter().enumerate() {
        let newest = index + 1 == inputs.len();
        if !newest && int(input, "tick") <= int(buffer, "_last_consumed_tick") {
            continue;
        }
        out = offer_to(buffer, input, newest);
    }
    out
}

/// The live entities [param peer] owns, listed before any of them is handed anything: one the input registers waits.
fn owned_by(registry: &mut Gd<Object>, peer: &Variant) -> Vec<Gd<Object>> {
    let ids = registry
        .get("_by_owner")
        .call("get", std::slice::from_ref(peer));
    let Ok(ids) = ids.try_to::<AnyArray>() else {
        return Vec::new();
    };
    // Copied: `get_identity` drops a freed entity from the table as it finds it.
    let ids: Vec<Variant> = ids.iter_shared().collect();
    ids.iter()
        .filter_map(|id| object(&identity_of(registry, id)))
        .collect()
}

/// `direct` answers whether it did the work itself; `method` is called on the behaviours it did not.
fn call_each(
    identity: &Gd<Object>,
    list: &str,
    method: &str,
    args: &[Variant],
    mut direct: impl FnMut(&Gd<Object>) -> bool,
) {
    if !identity.is_instance_valid() {
        return;
    }
    let Ok(behaviours) = identity.get(list).try_to::<AnyArray>() else {
        return;
    };
    // By index and length each time: a hook may add or remove a behaviour.
    let mut index = 0;
    while index < behaviours.len() {
        if let Some(mut behaviour) = object(&behaviours.at(index))
            && !direct(&behaviour)
        {
            behaviour.call(method, args);
        }
        index += 1;
    }
}

/// Sanitises [param input] (everything in it came from a client) and hands it to what [param peer] owns.
fn apply(registry: &mut Gd<Object>, peer: &Variant, input: &mut Gd<Object>, tick: i64, rate: i64) {
    #[cfg(feature = "net_bits")]
    super::input_path::sanitise(input, rate);
    #[cfg(not(feature = "net_bits"))]
    if !crate::fc_command::sanitise(input, rate) {
        input.call("sanitise", &[rate.to_variant()]);
    }
    let args = [input.to_variant(), tick.to_variant()];
    let direct = Direct::default();
    for identity in owned_by(registry, peer) {
        call_each(
            &identity,
            "behaviours",
            "_net_apply_input",
            &args,
            |behaviour| direct.apply_input(behaviour, &args[0], tick),
        );
    }
}

/// Whether the table of [param registry] still holds [param identity] under its own id.
fn registered(registry: &mut Gd<Object>, identity: &Gd<Object>) -> bool {
    let held = identity_of(registry, &identity.get("net_id"));
    object(&held).is_some_and(|held| held.instance_id() == identity.instance_id())
}

#[derive(GodotClass)]
#[class(init, base = RefCounted, tool)]
pub struct GSSimNetServerTick {}

#[godot_api]
impl GSSimNetServerTick {
    /// Hands every peer of [param manager] (a `GSNetManager`) its input for [param tick]. A peer without one repeats its
    /// last, so a lost packet keeps it moving; past [param hold] ticks it is given that input neutralised.
    #[func]
    pub(crate) fn take_inputs(&self, manager: Gd<Object>, tick: i64, hold: i64) {
        crate::calls::hit("GSSimNetServerTick.take_inputs");
        let (Some(mut registry), Some(config)) = (
            object(&manager.get("registry")),
            object(&manager.get("config")),
        ) else {
            return;
        };
        let rate = int(&config, "tick_rate");
        let buffers = manager.get("_input_buffers");
        let starving = manager.get("_starved_ticks");
        let last = manager.get("_last_inputs");
        let Ok(peers) = manager.get("_peers").try_to::<AnyArray>() else {
            return;
        };
        // Copied: a hook may drop a peer.
        let peers: Vec<Variant> = peers.iter_shared().collect();
        for peer in &peers {
            let Some(mut buffer) = object(&buffers.call("get", std::slice::from_ref(peer))) else {
                continue;
            };
            if let Some(mut input) = take_from(&mut buffer, tick) {
                starving.call("set", &[peer.clone(), 0_i64.to_variant()]);
                last.call("set", &[peer.clone(), input.to_variant()]);
                apply(&mut registry, peer, &mut input, tick, rate);
                continue;
            }
            add(&mut buffer, "starved_count");
            let starved = starving
                .call("get", &[peer.clone(), 0_i64.to_variant()])
                .try_to_relaxed::<i64>()
                .unwrap_or(0)
                + 1;
            starving.call("set", &[peer.clone(), starved.to_variant()]);
            if starved <= hold {
                continue;
            }
            let Some(mut kept) = object(&last.call("get", std::slice::from_ref(peer))) else {
                continue;
            };
            #[cfg(feature = "net_bits")]
            let held = super::input_path::neutralised(&mut kept, tick);
            #[cfg(not(feature = "net_bits"))]
            let held = object(&kept.call("neutralised", &[tick.to_variant()]));
            if let Some(mut input) = held {
                apply(&mut registry, peer, &mut input, tick, rate);
            }
        }
    }

    /// Simulates [param tick] for every one of [param identities] that may. The list was taken when the registry's
    /// `_changes` read [param table]: an entity another behaviour unregistered since is skipped (gs-net history.md 30).
    #[func]
    pub(crate) fn simulate(
        &self,
        mut registry: Gd<Object>,
        identities: AnyArray,
        table: i64,
        tick: i64,
        step: f64,
    ) {
        crate::calls::hit("GSSimNetServerTick.simulate");
        let args = [tick.to_variant(), step.to_variant()];
        let mut direct = Direct::default();
        for identity in identities.iter_shared() {
            let Some(mut identity) = object(&identity) else {
                continue;
            };
            if int(&registry, "_changes") != table && !registered(&mut registry, &identity) {
                continue;
            }
            let may = if identity.get("asks_simulate").booleanize() {
                identity.call("can_simulate", &[]).booleanize()
            } else {
                identity.get("simulates").booleanize()
            };
            if may {
                call_each(
                    &identity,
                    "simulate_behaviours",
                    "_net_simulate",
                    &args,
                    |behaviour| direct.simulate(behaviour, tick, step),
                );
            }
        }
    }

    /// Those of [param identities] still registered as themselves: the same array while nothing left. One registered
    /// during the tick is in the next tick's list.
    #[func]
    pub(crate) fn still_registered(
        &self,
        mut registry: Gd<Object>,
        identities: AnyArray,
        table: i64,
    ) -> Variant {
        crate::calls::hit("GSSimNetServerTick.still_registered");
        let whole = identities.to_variant();
        if int(&registry, "_changes") == table {
            return whole;
        }
        let kept: Vec<Variant> = identities
            .iter_shared()
            .filter(|identity| object(identity).is_some_and(|i| registered(&mut registry, &i)))
            .collect();
        if kept.len() == identities.len() {
            return whole;
        }
        // Copied and emptied, which keeps the element type.
        let out = whole.call("duplicate", &[]);
        out.call("clear", &[]);
        for identity in &kept {
            out.call("append", std::slice::from_ref(identity));
        }
        out
    }

    /// Whether no member of [param list] was freed.
    #[func]
    fn all_live(&self, list: AnyArray) -> bool {
        crate::calls::hit("GSSimNetServerTick.all_live");
        list.iter_shared().all(|held| object(&held).is_some())
    }

    /// The input of [param tick], taken out of [param buffer] (a `GSNetInput.Buffer`), or null.
    #[func]
    fn take(&self, mut buffer: Gd<Object>, tick: i64) -> Variant {
        crate::calls::hit("GSSimNetServerTick.take");
        take_from(&mut buffer, tick).map_or_else(Variant::nil, |input| input.to_variant())
    }

    /// Queues [param input] in tick order: 0 too late, 1 held already, 2 taken.
    #[func]
    fn offer(&self, mut buffer: Gd<Object>, input: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimNetServerTick.offer");
        offer_to(&mut buffer, &input, true)
    }

    /// Queues one packet's [param inputs], oldest first, and answers [method offer]'s number for the last one queued.
    /// Copies of ticks already simulated are skipped, not counted late; the arrival lead is measured on the newest only.
    #[func]
    fn offer_batch(&self, mut buffer: Gd<Object>, inputs: AnyArray) -> i64 {
        crate::calls::hit("GSSimNetServerTick.offer_batch");
        let inputs: Vec<Gd<Object>> = inputs.iter_shared().filter_map(|v| object(&v)).collect();
        offer_all(&mut buffer, &inputs)
    }

    /// The index of the first of [param inputs] (ascending) for [param tick] or later; their number when there is none.
    #[func]
    fn first_from(&self, inputs: AnyArray, tick: i64) -> i64 {
        crate::calls::hit("GSSimNetServerTick.first_from");
        lower_bound(&inputs, tick) as i64
    }
}

/// Reconciles [param identity] of [param manager] against the server's [param values] at [param tick].
pub(super) fn reconcile_one(
    manager: &mut Gd<Object>,
    identity: &Variant,
    tick: &Variant,
    values: &Variant,
) {
    let (Some(mut predictor), Some(inputs), Some(clock)) = (
        object(&manager.get("predictor")),
        object(&manager.get("_local_inputs")),
        object(&manager.get("clock")),
    ) else {
        return;
    };
    let started = std::time::Instant::now();
    let now = clock.get("tick");
    let step = crate::net_clock_frame::tick_duration(&clock).to_variant();
    #[cfg(all(feature = "predict", feature = "net_core"))]
    let replayed = super::predict_roster::reconcile(
        &mut predictor,
        identity,
        tick,
        values,
        &inputs,
        &now,
        &step,
    );
    #[cfg(not(all(feature = "predict", feature = "net_core")))]
    let replayed = {
        predictor.call(
            "reconcile",
            &[
                identity.clone(),
                tick.clone(),
                values.clone(),
                inputs.to_variant(),
                now,
                step,
            ],
        );
        int(&predictor, "_last_replay_ticks")
    };
    GSSimNetServerTick {}.acknowledge(inputs, tick.try_to_relaxed::<i64>().unwrap_or_default());
    let spent = i64::try_from(started.elapsed().as_micros()).unwrap_or(0);
    let usec = int(manager, "_perf_reconcile_usec") + spent;
    manager.set("_perf_reconcile_usec", &usec.to_variant());
    add(manager, "_perf_reconciles");
    let replayed = int(manager, "_perf_replayed_ticks") + replayed;
    manager.set("_perf_replayed_ticks", &replayed.to_variant());
}

/// Leaves a reconcile waiting in [param manager]'s `_pending_reconcile`, a row of (identity, tick, values, held). The
/// newest tick wins: `values` is the server's whole state, so an older snapshot's has nothing the newer one lacks.
pub(super) fn queue_one(
    manager: &mut Gd<Object>,
    identity: &Gd<Object>,
    tick: i64,
    values: &Variant,
) {
    let waiting = manager.get("_pending_reconcile");
    let net_id = identity.get("net_id");
    let row = waiting.call("get", std::slice::from_ref(&net_id));
    if let Ok(held) = row.try_to::<AnyArray>()
        && held.len() > 1
    {
        if held.at(1).try_to_relaxed::<i64>().unwrap_or(0) > tick {
            return;
        }
        add(manager, "_reconciles_coalesced");
    }
    let fresh = varray![identity, tick, values, false];
    waiting.call("set", &[net_id, fresh.to_variant()]);
}

/// `GSNetInput.Buffer.push`'s answer for [`offer_to`]'s `code` as a `GSResult`.
pub(crate) fn said(
    buffer: &Gd<Object>,
    code: i64,
    input: Option<Gd<Object>>,
    result: &mut Gd<Object>,
    code_state: Variant,
) -> Variant {
    if code != LATE {
        return result.call("success", &[(code == TAKEN).to_variant()]);
    }
    let detail = format!(
        "tick {}, already at {}",
        input.map_or(0, |input| int(&input, "tick")),
        int(buffer, "_last_consumed_tick")
    );
    result.call(
        "fail",
        &[
            code_state,
            "Input arrived too late.".to_variant(),
            detail.to_variant(),
        ],
    )
}

#[godot_api(secondary)]
impl GSSimNetServerTick {
    /// [method offer], answered as the buffer's `push` does.
    #[func]
    fn offer_said(
        &self,
        mut buffer: Gd<Object>,
        input: Gd<Object>,
        mut result: Gd<Object>,
        code_state: Variant,
    ) -> Variant {
        crate::calls::hit("GSSimNetServerTick.offer_said");
        let code = offer_to(&mut buffer, &input, true);
        said(&buffer, code, Some(input), &mut result, code_state)
    }

    /// [method offer_batch], answered as the buffer's `push_batch` does.
    #[func]
    fn offer_batch_said(
        &self,
        buffer: Gd<Object>,
        inputs: AnyArray,
        mut result: Gd<Object>,
        code_state: Variant,
    ) -> Variant {
        crate::calls::hit("GSSimNetServerTick.offer_batch_said");
        let last = (!inputs.is_empty()).then(|| inputs.at(inputs.len() - 1));
        let code = self.offer_batch(buffer.clone(), inputs);
        said(
            &buffer,
            code,
            last.and_then(|v| object(&v)),
            &mut result,
            code_state,
        )
    }

    /// Drops [param buffer]'s inputs at or before [param tick], keeping the last as acknowledged.
    #[func]
    pub(crate) fn acknowledge(&self, mut buffer: Gd<Object>, tick: i64) -> i64 {
        crate::calls::hit("GSSimNetServerTick.acknowledge");
        let Some(inputs) = inputs_of(&buffer) else {
            return 0;
        };
        let removed = lower_bound(&inputs, tick + 1);
        if removed == 0 {
            return 0;
        }
        buffer.set("_acknowledged", &inputs.at(removed - 1));
        let held = buffer.get("_inputs");
        let rest = held.call("slice", &[(removed as i64).to_variant()]);
        held.call("assign", &[rest]);
        #[cfg(feature = "predict")]
        if let Some(mirror) =
            mirror_of(&buffer).and_then(|v| v.try_cast::<crate::predict::GSSimPredictor>().ok())
        {
            mirror.bind().acknowledge_inputs(tick);
        }
        removed as i64
    }
}

#[godot_api(secondary)]
impl GSSimNetServerTick {
    /// Reconciles one entity now: a client that does not wait for the frame's flush.
    #[func]
    fn reconcile(&self, mut manager: Gd<Object>, identity: Variant, tick: i64, values: Variant) {
        crate::calls::hit("GSSimNetServerTick.reconcile");
        reconcile_one(&mut manager, &identity, &tick.to_variant(), &values);
    }

    /// Leaves one entity's reconcile for the next flush.
    #[func]
    fn queue_reconcile(
        &self,
        mut manager: Gd<Object>,
        identity: Gd<Object>,
        tick: i64,
        values: Variant,
    ) {
        crate::calls::hit("GSSimNetServerTick.queue_reconcile");
        queue_one(&mut manager, &identity, tick, &values);
    }

    /// Leaves the reconciles of [param rows], (net id, values) pairs a snapshot batch applied at [param tick].
    #[func]
    fn queue_reconciles(&self, mut manager: Gd<Object>, rows: AnyArray, tick: i64) {
        crate::calls::hit("GSSimNetServerTick.queue_reconciles");
        let Some(mut registry) = object(&manager.get("registry")) else {
            return;
        };
        for index in (1..rows.len()).step_by(2) {
            let held = identity_of(&mut registry, &rows.at(index - 1));
            if let Some(identity) = object(&held) {
                queue_one(&mut manager, &identity, tick, &rows.at(index));
            }
        }
    }

    /// Reconciles every row of [param waiting] whose entity is still registered as itself.
    #[func]
    pub(crate) fn flush_reconciles(&self, mut manager: Gd<Object>, waiting: AnyDictionary) {
        crate::calls::hit("GSSimNetServerTick.flush_reconciles");
        let Some(mut registry) = object(&manager.get("registry")) else {
            return;
        };
        for row in waiting.values_array().iter_shared() {
            let Ok(row) = row.try_to::<AnyArray>() else {
                continue;
            };
            if row.len() < 3 {
                continue;
            }
            // Unregistered (or freed) since the snapshot: nothing left to correct.
            let current = object(&row.at(0)).is_some_and(|i| registered(&mut registry, &i));
            if current {
                reconcile_one(&mut manager, &row.at(0), &row.at(1), &row.at(2));
            }
        }
    }

    /// Hands each waiting entity its prediction back, once: reading the snapshot ran `_net_state_applied` with the
    /// server's older state, and its replay waits for a later flush.
    #[func]
    pub(crate) fn hold_reconciles(&self, manager: Gd<Object>) {
        crate::calls::hit("GSSimNetServerTick.hold_reconciles");
        let Some(mut registry) = object(&manager.get("registry")) else {
            return;
        };
        let Ok(waiting) = manager.get("_pending_reconcile").try_to::<AnyDictionary>() else {
            return;
        };
        for row in waiting.values_array().iter_shared() {
            let Ok(held) = row.try_to::<AnyArray>() else {
                continue;
            };
            if held.len() < 4 || held.at(3).booleanize() {
                continue;
            }
            row.call("set", &[3_i64.to_variant(), true.to_variant()]);
            let Some(identity) = object(&held.at(0)) else {
                continue;
            };
            if registered(&mut registry, &identity) {
                call_each(
                    &identity,
                    "behaviours",
                    "_net_state_applied",
                    &[held.at(1)],
                    |behaviour| {
                        crate::body_mirror::applied(&mut behaviour.clone(), &held.at(1));
                        true
                    },
                );
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimNetInputBuffer {}

#[godot_api]
impl GSSimNetInputBuffer {
    #[func(gd_self)]
    fn push(this: Gd<Self>, input: Gd<Object>) -> Variant {
        let mut buffer = this.upcast::<Object>();
        let Some(mut result) = object(&buffer.get("_input_result")) else {
            return Variant::nil();
        };
        let code = offer_to(&mut buffer, &input, true);
        said(
            &buffer,
            code,
            Some(input),
            &mut result,
            "state".to_variant(),
        )
    }

    #[func(gd_self)]
    fn push_batch(this: Gd<Self>, inputs: AnyArray) -> Variant {
        let buffer = this.upcast::<Object>();
        let Some(result) = object(&buffer.get("_input_result")) else {
            return Variant::nil();
        };
        GSSimNetServerTick {}.offer_batch_said(buffer, inputs, result, "state".to_variant())
    }

    #[func(gd_self)]
    fn last_consumed_tick(this: Gd<Self>) -> i64 {
        int(&this.upcast(), "_last_consumed_tick")
    }

    #[func(gd_self)]
    fn recent(this: Gd<Self>, count: i64, upto_tick: i64) -> Variant {
        let buffer = this.upcast::<Object>();
        let Some(inputs) = inputs_of(&buffer) else {
            return Variant::nil();
        };
        let end = lower_bound(&inputs, upto_tick.saturating_add(1)) as i64;
        inputs.to_variant().call(
            "slice",
            &[(end - count.max(0)).max(0).to_variant(), end.to_variant()],
        )
    }

    #[func(gd_self)]
    fn take(this: Gd<Self>, tick: i64) -> Option<Gd<Object>> {
        take_from(&mut this.upcast(), tick)
    }

    #[func(gd_self)]
    fn peek(this: Gd<Self>, tick: i64) -> Option<Gd<Object>> {
        let inputs = inputs_of(&this.upcast())?;
        let at = lower_bound(&inputs, tick);
        if at >= inputs.len() || tick_at(&inputs, at) != tick {
            return None;
        }
        object(&inputs.at(at))
    }

    #[func(gd_self)]
    fn latest_before(this: Gd<Self>, tick: i64) -> Option<Gd<Object>> {
        let buffer = this.upcast::<Object>();
        let inputs = inputs_of(&buffer)?;
        let at = lower_bound(&inputs, tick);
        if at > 0 {
            return object(&inputs.at(at - 1));
        }
        object(&buffer.get("_acknowledged")).filter(|input| int(input, "tick") < tick)
    }

    #[func(gd_self)]
    fn since(this: Gd<Self>, from_tick: i64) -> Variant {
        let Some(inputs) = inputs_of(&this.upcast()) else {
            return Variant::nil();
        };
        inputs.to_variant().call(
            "slice",
            &[(lower_bound(&inputs, from_tick) as i64).to_variant()],
        )
    }

    #[func(gd_self)]
    fn acknowledge(this: Gd<Self>, tick: i64) -> i64 {
        GSSimNetServerTick {}.acknowledge(this.upcast(), tick)
    }

    #[func(gd_self)]
    fn note_starved(this: Gd<Self>) {
        add(&mut this.upcast(), "starved_count");
    }

    #[func(gd_self)]
    fn newest(this: Gd<Self>) -> Option<Gd<Object>> {
        let inputs = inputs_of(&this.upcast())?;
        object(&inputs.at(inputs.len().checked_sub(1)?))
    }

    #[func(gd_self)]
    fn oldest(this: Gd<Self>) -> Option<Gd<Object>> {
        let inputs = inputs_of(&this.upcast())?;
        if inputs.is_empty() {
            return None;
        }
        object(&inputs.at(0))
    }

    #[func(gd_self)]
    fn size(this: Gd<Self>) -> i64 {
        inputs_of(&this.upcast()).map_or(0, |inputs| inputs.len() as i64)
    }

    #[func(gd_self)]
    fn is_empty(this: Gd<Self>) -> bool {
        inputs_of(&this.upcast()).is_none_or(|inputs| inputs.is_empty())
    }

    #[func(gd_self)]
    fn clear(this: Gd<Self>) {
        let mut buffer = this.upcast::<Object>();
        buffer.get("_inputs").call("clear", &[]);
        #[cfg(feature = "predict")]
        if let Some(mirror) =
            mirror_of(&buffer).and_then(|v| v.try_cast::<crate::predict::GSSimPredictor>().ok())
        {
            mirror.bind().clear_inputs();
        }
        buffer.set("_acknowledged", &Variant::nil());
        for name in ["_last_consumed_tick", "_newest_tick", "_lead_input_tick"] {
            buffer.set(name, &(-1_i64).to_variant());
        }
        buffer.set("_lead_min", &(1_i64 << 30).to_variant());
    }

    #[func(gd_self)]
    fn take_lead_sample(this: Gd<Self>) -> Vector2i {
        let mut buffer = this.upcast::<Object>();
        let lead = Vector2i::new(
            int(&buffer, "_lead_min") as i32,
            int(&buffer, "_lead_input_tick") as i32,
        );
        buffer.set("_lead_min", &(1_i64 << 30).to_variant());
        buffer.set("_lead_input_tick", &(-1_i64).to_variant());
        lead
    }

    #[func(gd_self)]
    fn depth(this: Gd<Self>, current_tick: i64) -> i64 {
        inputs_of(&this.upcast()).map_or(0, |inputs| {
            (inputs.len() - lower_bound(&inputs, current_tick)) as i64
        })
    }
}
