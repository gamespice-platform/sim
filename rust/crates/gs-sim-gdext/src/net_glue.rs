//! `GSSimNetGlue`: the per-packet and per-snapshot bookkeeping gs-net's scripts did around the
//! native cores. Each entry point is one call from the script and writes back to the object itself,
//! or answers with what it built. Scripts whose static functions are needed (`GSResult`, the log)
//! are handed in, so no path into gs-net is spelled here.

use crate::game_frame::obj;
use crate::net_core::GSSimNetCore;
use crate::net_frame::GSSimNetFrame;
use crate::net_tables;
use crate::stock::Stock;

static LEDGER: Stock = Stock::new(
    "gs_net_manager.gd",
    &["_ledger_load", "_ledger_apply", "_ledger_off"],
);
static VIEWS: Stock = Stock::new("gs_net_behaviour.gd", &["forget_peer"]);

fn load_peer(manager: &Gd<Object>, core: &Gd<Object>, loads: &mut VarArray, id: i64, version: i64) {
    let (Some(mut budget), Some(messages)) = (obj(manager, "budget"), obj(manager, "messages"))
    else {
        return;
    };
    let peer = id.to_variant();
    let Some(mut row) = net_tables::record(&mut budget, &peer) else {
        return;
    };
    if let Some(previous) = obj(&row, "_native")
        && previous.instance_id() != core.instance_id()
    {
        net_tables::for_peer(&mut budget, &peer);
    }
    let fresh = row.get("_native").is_nil();
    let compact = net_tables::peer_supports(&messages, &peer, 1);
    let leads = net_tables::peer_supports(&messages, &peer, 2);
    let flags = i64::from(compact) | (i64::from(leads) << 1);
    let ack = int(&manager
        .get("_acks")
        .call("get", std::slice::from_ref(&peer)));
    let wired = manager
        .get("_ack_wired")
        .call("get", std::slice::from_ref(&peer))
        .booleanize();
    let values = PackedFloat64Array::from([
        ack as f64,
        i64::from(wired) as f64,
        flags as f64,
        whole(&row, "bytes_this_second") as f64,
        whole(&row, "packets_this_second") as f64,
        whole(&row, "window_started_ms") as f64,
        crate::game_frame::num(&row, "bytes_per_sec"),
        crate::game_frame::num(&row, "packets_per_sec"),
        whole(&row, "starved_this_tick") as f64,
        whole(&row, "total_starved") as f64,
        i64::from(flag(&row, "was_starving")) as f64,
    ]);
    let ring = manager
        .get("_acked_rings")
        .call("get", std::slice::from_ref(&peer))
        .try_to::<PackedInt64Array>()
        .unwrap_or_default();
    loads.push(&peer);
    loads.push(&values.to_variant());
    loads.push(&ring.to_variant());
    for name in ["accumulators", "starved_ticks"] {
        loads.push(&if fresh { row.get(name) } else { Variant::nil() });
    }
    row.set("_native", &core.to_variant());
    row.set("_ledger", &core.to_variant());
    row.set("_ledger_at", &version.to_variant());
}

pub(crate) fn stop_ledger(manager: &mut Gd<Object>) {
    if !flag(manager, "_ledger_live") {
        return;
    }
    if LEDGER.own(manager) & 4 != 0 {
        manager.call("_ledger_off", &[]);
        return;
    }
    clear_ledger(manager);
}

pub(crate) fn clear_ledger(manager: &mut Gd<Object>) {
    manager.set("_ledger_live", &false.to_variant());
    manager.set("_ledger_acks", &PackedInt64Array::new().to_variant());
    let Some(mut budget) = obj(manager, "budget") else {
        return;
    };
    let records = budget.get("_peers");
    let peers = manager.get("_peers");
    for i in 0..len(&peers) {
        let peer = at(&peers, i);
        if records
            .call("has", std::slice::from_ref(&peer))
            .booleanize()
        {
            net_tables::record(&mut budget, &peer);
        }
    }
}
use godot::classes::{ClassDb, Time};
use godot::prelude::*;

/// The settings the interpolator's buffer was last given.
#[derive(PartialEq, Clone)]
struct Buffered {
    tick_rate: i64,
    snapshot_rate: i64,
    adaptive: bool,
    extrapolation: f64,
    ease_max: f64,
    ease_sec: f64,
}

/// `GSSimNetGlue.send_ledger`; [param share] is the phase and period.
pub(crate) fn send_ledger(
    manager: &mut Gd<Object>,
    mut core: Gd<Object>,
    share: (i64, i64),
    context: &Variant,
    lead_none: i64,
) -> i64 {
    let (phase, period) = share;
    let started = usec();
    let messages = manager.get("messages");
    let version = prop(&messages, "peers_version");
    let listed = manager.get("_peers");
    let peers: PackedInt64Array = (0..len(&listed)).map(|i| int(&at(&listed, i))).collect();
    let mut loads = VarArray::new();
    let held = prop(&manager.get("budget"), "_peers");
    let mut native = core.clone().try_cast::<GSSimNetCore>().ok();
    let hooks = LEDGER.own(manager);
    let unheld = if let Some(core) = &native {
        core.bind()
            .ledger_unheld(peers.clone(), held.to(), phase, period, int(&version))
    } else {
        core.call(
            "ledger_unheld",
            &[
                peers.to_variant(),
                held,
                phase.to_variant(),
                period.to_variant(),
                version.clone(),
            ],
        )
        .to::<PackedInt64Array>()
    };
    for &peer_id in unheld.as_slice() {
        if hooks & 1 != 0 {
            manager.call(
                "_ledger_load",
                &[
                    core.to_variant(),
                    loads.to_variant(),
                    peer_id.to_variant(),
                    version.clone(),
                ],
            );
        } else {
            load_peer(manager, &core, &mut loads, peer_id, int(&version));
        }
    }
    let submit_at = usec();
    add(
        manager,
        "_snapshot_interest_usec_total",
        submit_at - started,
    );
    let asked = PackedInt64Array::from(
        &[
            int(&prop(&manager.get("config"), "per_client_budget")),
            lead_none,
            phase,
            period,
            int(&prop(&manager.get("registry"), "owners_version")),
        ][..],
    );
    let queued = if let Some(core) = &mut native {
        core.bind_mut().submit_ledger_roster(
            manager.clone(),
            asked,
            manager.get("_ledger_acks").to(),
            loads,
            peers,
            manager.get("_input_buffers").to(),
        )
    } else {
        int(&core.call(
            "submit_ledger_roster",
            &[
                manager.to_variant(),
                asked.to_variant(),
                manager.get("_ledger_acks"),
                loads.to_variant(),
                peers.to_variant(),
                manager.get("_input_buffers"),
            ],
        ))
    };
    manager.set("_ledger_acks", &PackedInt64Array::new().to_variant());
    manager.set("_ledger_live", &true.to_variant());
    let finish_at = usec();
    add(
        manager,
        "_snapshot_submit_usec_total",
        finish_at - submit_at,
    );
    let result = if let Some(core) = &mut native {
        core.bind_mut().finish_ledger().to_variant()
    } else {
        core.call("finish_ledger", &[])
    };
    let apply_at = usec();
    add(manager, "_snapshot_join_usec_total", apply_at - finish_at);
    if hooks & 2 != 0 {
        manager.call("_ledger_apply", &[result, context.clone()]);
    } else if let (Some(budget), Some(probe)) = (
        obj(manager, "_budget_script"),
        obj(manager, "_packet_probe"),
    ) {
        GSSimNetFrame {}.ledger_apply(manager.clone(), result, context.clone(), budget, probe, 1);
    }
    add(manager, "_snapshot_apply_usec_total", usec() - apply_at);
    queued
}

#[derive(GodotClass, Default)]
#[class(base = RefCounted, init)]
pub struct GSSimNetGlue {
    buffered: Option<Buffered>,
    cut: Option<(f64, String)>,
}

pub(crate) fn int(v: &Variant) -> i64 {
    v.try_to::<i64>().unwrap_or_default()
}

pub(crate) fn len(v: &Variant) -> i64 {
    int(&v.call("size", &[]))
}

pub(crate) fn at(v: &Variant, i: i64) -> Variant {
    v.call("get", &[i.to_variant()])
}

pub(crate) fn prop(v: &Variant, name: &str) -> Variant {
    v.call("get", &[StringName::from(name).to_variant()])
}

fn set_prop(v: &Variant, name: &str, value: &Variant) {
    v.call("set", &[StringName::from(name).to_variant(), value.clone()]);
}

pub(crate) fn add(o: &mut Gd<Object>, name: &str, by: i64) {
    let v = int(&o.get(name)) + by;
    o.set(name, &v.to_variant());
}

pub(crate) fn whole(o: &Gd<Object>, name: &str) -> i64 {
    int(&o.get(name))
}

pub(crate) fn flag(o: &Gd<Object>, name: &str) -> bool {
    o.get(name).booleanize()
}

pub(crate) fn usec() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

/// The first `size` elements of `typed` emptied out: an array of its element type to fill.
pub(crate) fn empty_like(typed: &Variant) -> Variant {
    let out = typed.call("duplicate", &[]);
    out.call("clear", &[]);
    out
}

// `code` is a `GSError.CODE_*`, which is a String: it is passed through, never converted.
pub(crate) fn fail(result: &mut Gd<Object>, code: &Variant, message: &str) -> Variant {
    result.call("fail", &[code.clone(), message.to_variant()])
}

pub(crate) fn fail_with(
    result: &mut Gd<Object>,
    code: &Variant,
    message: &str,
    detail: &str,
) -> Variant {
    result.call(
        "fail",
        &[code.clone(), message.to_variant(), detail.to_variant()],
    )
}

pub(crate) fn success(result: &mut Gd<Object>, value: &Variant) -> Variant {
    result.call("success", std::slice::from_ref(value))
}

/// The manager's snapshot core, made on first use.
pub(crate) fn snapshot_core(manager: &mut Gd<Object>) -> Variant {
    if manager.get("_native").is_nil() {
        let made = ClassDb::singleton().instantiate("GSSimNetCore");
        manager.set("_native", &made);
        manager.set("_native_note", &"on (GameSpice Sim)".to_variant());
    }
    manager.get("_native")
}

pub(crate) fn id_in(registry: &mut Gd<Object>, name: &Variant) -> i64 {
    if !registry.get("_sealed").booleanize() {
        registry.call("seal", &[]);
    }
    let by_name = registry.get("_by_name");
    if !by_name.call("has", std::slice::from_ref(name)).booleanize() {
        return -1;
    }
    int(&by_name
        .call("get", std::slice::from_ref(name))
        .call("get", &["id".to_variant()]))
}

#[godot_api]
impl GSSimNetGlue {
    /// Whether any of [param peers] gets this snapshot: one at all, or, staggered, one whose id falls on [param phase].
    #[func]
    fn peer_due(&self, peers: Array<i64>, phase: i64, period: i64) -> bool {
        crate::calls::hit("GSSimNetGlue.peer_due");
        if phase < 0 {
            return !peers.is_empty();
        }
        period > 0 && peers.iter_shared().any(|id| id.rem_euclid(period) == phase)
    }

    /// `GSNetClock.advance`: configures a stale core, runs it and returns the row the script takes.
    #[func]
    fn advance_clock(
        &self,
        mut clock: Gd<Object>,
        delta: f64,
        max_ticks: i64,
        served: bool,
    ) -> Variant {
        crate::calls::hit("GSSimNetGlue.advance_clock");
        crate::net_clock_frame::advance_row(&mut clock, delta, max_ticks, served).to_variant()
    }

    /// `GSNetClock.lead_error`.
    #[func]
    fn lead_error(&self, mut clock: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimNetGlue.lead_error");
        let Some(mut native) = crate::net_clock_frame::configured(&mut clock) else {
            return 0.0;
        };
        native
            .bind_mut()
            .lead_error(int(&clock.get("tick")), int(&clock.get("_received_tick")))
    }

    /// The snapshot core, made on first use unless a game installed its own.
    #[func]
    fn core_for_snapshot(&self, mut manager: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimNetGlue.core_for_snapshot");
        snapshot_core(&mut manager)
    }

    /// A peer's first acknowledgement: what it missed for longer than `window` is sent again.
    #[func]
    pub(crate) fn first_ack(
        &self,
        manager: Gd<Object>,
        mut log: Gd<Object>,
        channel: GString,
        peer_id: i64,
        window: i64,
    ) {
        crate::calls::hit("GSSimNetGlue.first_ack");
        let peer = peer_id.to_variant();
        let added = int(&manager
            .get("_peer_added_tick")
            .call("get", &[peer.clone(), 0.to_variant()]));
        if int(&manager.get("_last_snapshot_tick")) - added > window {
            let Some(mut registry) = obj(&manager, "registry") else {
                return;
            };
            let identities = net_tables::all(&mut registry);
            for i in 0..len(&identities) {
                let behaviours = prop(&at(&identities, i), "behaviours");
                for b in 0..len(&behaviours) {
                    let value = at(&behaviours, b);
                    let Ok(mut behaviour) = value.try_to::<Gd<Object>>() else {
                        continue;
                    };
                    if VIEWS.own(&behaviour) != 0 {
                        behaviour.call("forget_peer", std::slice::from_ref(&peer));
                    } else if let Some(mut core) = obj(&behaviour, "_native_core") {
                        if let Ok(mut native) = core.clone().try_cast::<GSSimNetCore>() {
                            native.bind_mut().forget_view(value, peer_id);
                        } else {
                            core.call("forget_view", &[value, peer.clone()]);
                        }
                    }
                }
            }
        }
        let mut context = VarDictionary::new();
        context.set("peer", peer_id);
        log.call(
            "debug",
            &[
                channel.to_variant(),
                "peer is acknowledging snapshots; lost state will be re-sent".to_variant(),
                context.to_variant(),
            ],
        );
    }

    #[func]
    pub(crate) fn note_unknown_entity(&self, mut log: Gd<Object>, channel: GString, net_id: i64) {
        crate::calls::hit("GSSimNetGlue.note_unknown_entity");
        let mut context = VarDictionary::new();
        context.set("net_id", net_id);
        log.call(
            "debug",
            &[
                channel.to_variant(),
                "state for an unknown entity".to_variant(),
                context.to_variant(),
            ],
        );
    }

    /// Counts a decode failure. `failed` is a `GSResult` already, or `[version?, message, detail]`.
    #[func]
    pub(crate) fn failed_read(
        &self,
        mut stats: Gd<Object>,
        failed: Variant,
        mut result: Gd<Object>,
        code_version: Variant,
        code_parse: Variant,
    ) -> Variant {
        crate::calls::hit("GSSimNetGlue.failed_read");
        add(&mut stats, "decode_failures", 1);
        if failed.get_type() == VariantType::OBJECT {
            return failed;
        }
        let code = if at(&failed, 0).booleanize() {
            code_version
        } else {
            code_parse
        };
        result.call("fail", &[code.clone(), at(&failed, 1), at(&failed, 2)])
    }

    /// The snapshot codec's failure `code` (stop in the low three bits, index above) as a `GSResult`.
    #[func]
    pub(crate) fn codec_failure(
        &self,
        mut result: Gd<Object>,
        code: i64,
        net_vars: Variant,
        code_parse: Variant,
        code_version: Variant,
    ) -> Variant {
        crate::calls::hit("GSSimNetGlue.codec_failure");
        let index = -code >> 3;
        match -code & 7 {
            1 => fail(&mut result, &code_parse, "Truncated state header."),
            2 => fail(&mut result, &code_parse, "Truncated state entry."),
            3 => fail_with(
                &mut result,
                &code_version,
                "State references an unknown property index.",
                &format!(
                    "index {index}, this behaviour has {} — the peers' declarations differ",
                    len(&net_vars)
                ),
            ),
            _ => fail_with(
                &mut result,
                &code_parse,
                "Truncated property value.",
                &prop(&at(&net_vars, index), "property").to_string(),
            ),
        }
    }

    /// A snapshot to the peers of a stock interest strategy: the core ranks and builds them all.
    /// `context` is the strategy's. Returns how many were queued.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn send_ledger(
        &self,
        mut manager: Gd<Object>,
        core: Gd<Object>,
        phase: i64,
        period: i64,
        context: Variant,
        lead_none: i64,
    ) -> i64 {
        crate::calls::hit("GSSimNetGlue.send_ledger");
        send_ledger(&mut manager, core, (phase, period), &context, lead_none)
    }

    /// A snapshot to the peers of an interest strategy a game replaced: the strategy names each
    /// peer's entities in order, the core builds them all. Returns how many peers were sent to.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn send_ranked(
        &self,
        manager: Gd<Object>,
        mut core: Gd<Object>,
        identities: Variant,
        phase: i64,
        period: i64,
        context: Variant,
        lead_none: i64,
        feature_input_lead: Variant,
        feature_unchanged_runs: Variant,
        cost_probe: Gd<Object>,
        cost_out: Variant,
        unreliable: i64,
    ) -> i64 {
        crate::calls::hit("GSSimNetGlue.send_ranked");
        let mut manager = manager;
        stop_ledger(&mut manager);
        let started = usec();
        let mut to = Vec::new();
        let peers = manager.get("_peers");
        let (Some(mut budget), Some(messages)) =
            (obj(&manager, "budget"), obj(&manager, "messages"))
        else {
            return 0;
        };
        for i in 0..len(&peers) {
            let peer_id = int(&at(&peers, i));
            let peer = peer_id.to_variant();
            if phase >= 0 && peer_id.rem_euclid(period) != phase {
                continue;
            }
            net_tables::begin_tick(&mut budget, &peer);
            let ordered = net_tables::ranked(&manager, &peer, &identities, &context);
            let mut lead = Vector2i::new(lead_none as i32, -1);
            let buffer = manager
                .get("_input_buffers")
                .call("get", std::slice::from_ref(&peer));
            if !buffer.is_nil() {
                lead = Vector2i::new(
                    int(&prop(&buffer, "_lead_min")) as i32,
                    int(&prop(&buffer, "_lead_input_tick")) as i32,
                );
                set_prop(&buffer, "_lead_min", &lead_none.to_variant());
                set_prop(&buffer, "_lead_input_tick", &(-1_i64).to_variant());
            }
            let supports =
                |feature: &Variant| net_tables::peer_supports(&messages, &peer, int(feature));
            let leads = i64::from(lead.x) != lead_none && supports(&feature_input_lead);
            let ring = manager
                .get("_acked_rings")
                .call("get", std::slice::from_ref(&peer))
                .try_to::<PackedInt64Array>()
                .unwrap_or_default();
            let ack = int(&manager
                .get("_acks")
                .call("get", &[peer.clone(), 0.to_variant()]));
            let wired = manager
                .get("_ack_wired")
                .call("get", &[peer.clone(), false.to_variant()])
                .booleanize();
            let mut info = PackedInt64Array::from(
                &[
                    peer_id,
                    ack,
                    i64::from(wired),
                    i64::from(supports(&feature_unchanged_runs)),
                    net_tables::remaining(&mut budget, &peer),
                    i64::from(leads),
                    i64::from(lead.x),
                    i64::from(lead.y),
                    ring.len() as i64,
                ][..],
            );
            info.extend_array(&ring);
            let record = net_tables::for_peer(&mut budget, &peer).to_variant();
            let accumulators = prop(&record, "accumulators");
            let starved = prop(&record, "starved_ticks");
            if let Ok(mut native) = core.clone().try_cast::<GSSimNetCore>() {
                native
                    .bind_mut()
                    .submit_peer(ordered, info.to_variant(), accumulators, starved);
            } else {
                core.call(
                    "submit_peer",
                    &[ordered, info.to_variant(), accumulators, starved],
                );
            }
            to.push(peer_id);
        }
        let join_at = usec();
        add(
            &mut manager,
            "_snapshot_interest_usec_total",
            join_at - started,
        );
        let results = if let Ok(mut native) = core.clone().try_cast::<GSSimNetCore>() {
            native.bind_mut().finish_snapshot().to_variant()
        } else {
            core.call("finish_snapshot", &[])
        };
        let apply_at = usec();
        add(
            &mut manager,
            "_snapshot_join_usec_total",
            apply_at - join_at,
        );
        let count = len(&results);
        let mut probe = cost_probe;
        for index in 0..count {
            let Some(&peer_id) = to.get(index as usize) else {
                break;
            };
            apply_built(
                &mut manager,
                peer_id,
                &at(&results, index),
                &mut probe,
                &cost_out,
                unreliable,
            );
        }
        add(
            &mut manager,
            "_snapshot_apply_usec_total",
            usec() - apply_at,
        );
        count
    }

    /// Entities of `registry` owned by `peer_id`, into `out` (a typed array the script made).
    #[func]
    fn owned_by(&self, mut registry: Gd<Object>, peer_id: i64, out: Variant) -> Variant {
        crate::calls::hit("GSSimNetGlue.owned_by");
        let owned = registry
            .get("_by_owner")
            .call("get", &[peer_id.to_variant()]);
        if !owned.is_nil() {
            for i in 0..len(&owned) {
                let identity = net_tables::identity(&mut registry, &at(&owned, i));
                if !identity.is_nil() {
                    out.call("append", &[identity]);
                }
            }
        }
        out
    }

    /// `GSNetReader.read_fields`: unpacks `layout` from where `reader` stands and moves it on.
    #[func]
    fn read_fields(
        &self,
        reader: Gd<Object>,
        layout: PackedFloat64Array,
        names: PackedStringArray,
    ) -> VarDictionary {
        crate::calls::hit("GSSimNetGlue.read_fields");
        let Ok(mut native) = reader.try_cast::<crate::net_bits::stream::GSSimNetReader>() else {
            let mut refused = VarDictionary::new();
            refused.set("ok", false);
            return refused;
        };
        native.bind_mut().read_fields(layout, names)
    }

    /// Makes `buffer` the one the predictor's core mirrors.
    #[func]
    pub(crate) fn mirror_inputs(&self, mut predictor: Gd<Object>, mut buffer: Gd<Object>) {
        crate::calls::hit("GSSimNetGlue.mirror_inputs");
        let native = predictor.get("_native");
        let old = predictor.get("_buffer");
        if !old.is_nil() && prop(&old, "mirror") == native {
            set_prop(&old, "mirror", &Variant::nil());
        }
        predictor.set("_buffer", &buffer.to_variant());
        #[cfg(feature = "predict")]
        if let Ok(core) = native.try_to::<Gd<crate::predict::GSSimPredictor>>() {
            let core = core.bind();
            core.clear_inputs();
            let acknowledged = buffer.get("_acknowledged");
            if let Ok(input) = acknowledged.try_to::<Gd<Object>>() {
                core.set_acknowledged_input(whole(&input, "tick"), acknowledged);
            }
            let capacity = whole(&buffer, "capacity");
            if let Ok(inputs) = buffer.get("_inputs").try_to::<godot::builtin::AnyArray>() {
                for input in inputs.iter_shared() {
                    if let Ok(command) = input.try_to::<Gd<Object>>() {
                        core.push_input(whole(&command, "tick"), input, capacity);
                    }
                }
            }
        }
        buffer.set("mirror", &native);
    }

    /// How the predictor compares a value of `declaration`, as `GSNetVar.matches` does:
    /// `[kind, slack, epsilon, lo, hi, length]`. Kinds follow `GSNetVar.Type`'s order.
    #[func]
    pub(crate) fn compare_rule(&self, declaration: Gd<Object>) -> PackedFloat64Array {
        crate::calls::hit("GSSimNetGlue.compare_rule");
        let spec = crate::net_bits::var::declaration(&declaration);
        let kind = match spec.kind {
            gs_sim_snapshot::Kind::Bool => 1,
            gs_sim_snapshot::Kind::Uint
            | gs_sim_snapshot::Kind::Int
            | gs_sim_snapshot::Kind::Varint => 2,
            gs_sim_snapshot::Kind::Float => 3,
            gs_sim_snapshot::Kind::FloatRange => 4,
            gs_sim_snapshot::Kind::Vec3Position
            | gs_sim_snapshot::Kind::Vec3Velocity
            | gs_sim_snapshot::Kind::Vec3Range => 5,
            gs_sim_snapshot::Kind::Angle => 6,
            gs_sim_snapshot::Kind::PackedFloat32 => 7,
            _ => 0,
        };
        let epsilon = declaration.get("epsilon").to::<f64>();
        let slack = epsilon.max(crate::net_bits::var::quantum(&spec) * 1.5);
        PackedFloat64Array::from([
            f64::from(kind),
            slack,
            epsilon,
            spec.min,
            spec.max,
            spec.len as f64,
        ])
    }

    /// Tells the interpolator's core of a config change at run time (a cvar).
    #[func]
    pub(crate) fn match_config(&mut self, native: Variant, config: Gd<Object>) {
        crate::calls::hit("GSSimNetGlue.match_config");
        let Ok(mut native) = native.try_to::<Gd<crate::interp::GSSimInterpolator>>() else {
            return;
        };
        let float = |v: Variant| v.try_to::<f64>().unwrap_or_default();
        let distance = float(config.get("teleport_distance"));
        let property = config.get("teleport_property");
        let cut = (distance, property.to_string());
        let was = self.cut.clone().unwrap_or((0.0, String::new()));
        if cut != was {
            native.bind_mut().set_teleport_cut(property.to(), distance);
            self.cut = Some(cut);
        }
        let now = Buffered {
            tick_rate: int(&config.get("tick_rate")),
            snapshot_rate: int(&config.get("snapshot_rate")),
            adaptive: config.get("adaptive_interpolation").booleanize(),
            extrapolation: float(config.get("max_extrapolation_sec")),
            ease_max: float(config.get("resume_ease_max")),
            ease_sec: float(config.get("resume_ease_sec")),
        };
        if self.buffered.as_ref() == Some(&now) {
            return;
        }
        native.bind_mut().buffer_configure(
            now.adaptive,
            now.tick_rate as f64,
            net_tables::ticks_per_snapshot(&config) as f64,
            now.extrapolation,
            now.ease_max,
            now.ease_sec,
        );
        self.buffered = Some(now);
    }

    /// `GSNetMessageRegistry.id_of`: seals on first use; -1 for a name never registered.
    #[func]
    fn id_of(&self, mut registry: Gd<Object>, name: Variant) -> i64 {
        crate::calls::hit("GSSimNetGlue.id_of");
        id_in(&mut registry, &name)
    }

    /// `GSNetMessageRegistry.encode`: `message` framed into `writer`, as a `GSResult` of its id.
    #[func]
    pub(crate) fn encode(
        &self,
        mut registry: Gd<Object>,
        mut message: Gd<Object>,
        mut writer: Gd<Object>,
        mut writer_type: Gd<Object>,
        mut result: Gd<Object>,
        code_invalid: Variant,
    ) -> Variant {
        crate::calls::hit("GSSimNetGlue.encode");
        let name = crate::net_say::type_name(&message.to_variant());
        let id = id_in(&mut registry, &name);
        if id < 0 {
            let said = format!("Message type '{name}' is not registered.");
            return fail(&mut result, &code_invalid, &said);
        }
        let Some(mut body) = crate::net_packets::encode_body(&message, &mut writer_type) else {
            return fail(&mut result, &code_invalid, "No GSNetWriter.");
        };
        if flag(&body, "overflowed") {
            let said = format!("Message '{name}' is too large to encode.");
            return fail(&mut result, &code_invalid, &said);
        }
        crate::net_say::frame(&mut writer, id, crate::net_packets::ID_BITS, &mut body);
        success(&mut result, &id.to_variant())
    }
}

/// Sends one peer's build (a `finish_snapshot` result) and records it.
fn apply_built(
    manager: &mut Gd<Object>,
    peer_id: i64,
    r: &Variant,
    probe: &mut Gd<Object>,
    cost_out: &Variant,
    unreliable: i64,
) {
    let peer = peer_id.to_variant();
    let Some(mut budget) = obj(manager, "budget") else {
        return;
    };
    let record = net_tables::for_peer(&mut budget, &peer).to_variant();
    for (name, from) in [
        ("starved_this_tick", 3),
        ("total_starved", 3),
        ("bytes_this_second", 4),
    ] {
        let v = int(&prop(&record, name)) + int(&at(r, from));
        set_prop(&record, name, &v.to_variant());
    }
    if at(r, 5).booleanize() {
        add(manager, "snapshots_split", 1);
    }
    add(manager, "unchanged_listed", int(&at(r, 6)));
    add(manager, "unchanged_bytes_saved", int(&at(r, 7)));
    add(manager, "input_leads_sent", int(&at(r, 8)));
    if !manager.get("_warned_oversize").booleanize() && int(&at(r, 9)) >= 0 {
        manager.call("_warn_oversize", &[at(r, 9), at(r, 10)]);
    }
    let payloads = at(r, 1);
    let counts = at(r, 2).to::<PackedInt32Array>();
    let send = manager.get("send_fn");
    let stats = manager.get("stats");
    let kind = StringName::from("snapshot").to_variant();
    for index in 0..len(&payloads) {
        let payload = at(&payloads, index).to::<PackedByteArray>();
        let size = payload.len() as i64;
        crate::gs_net::game_io::deliver(&send, int(&peer), payload, unreliable);
        let largest = int(&manager.get("largest_part_bytes")).max(size);
        manager.set("largest_part_bytes", &largest.to_variant());
        net_tables::note_packet(&mut budget, &peer, size);
        let count = counts.as_slice().get(index as usize).copied().unwrap_or(0);
        if let Ok(mut stats) = stats.try_to::<Gd<Object>>() {
            crate::net_packets::sent(&mut stats, size, 1, i64::from(count));
        }
        crate::net_packets::note_probe(probe, &kind, cost_out.booleanize(), size);
    }
}
