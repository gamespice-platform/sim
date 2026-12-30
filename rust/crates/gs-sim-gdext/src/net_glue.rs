//! `GSSimNetGlue`: the per-packet and per-snapshot bookkeeping gs-net's scripts did around the
//! native cores. Each entry point is one call from the script and writes back to the object itself,
//! or answers with what it built. Scripts whose static functions are needed (`GSResult`, the log)
//! are handed in, so no path into gs-net is spelled here.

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

#[derive(GodotClass)]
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

fn id_in(registry: &mut Gd<Object>, name: &Variant) -> i64 {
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
        if clock.get("_native_stale").booleanize() {
            clock.call("_configure_native", &[]);
        }
        let native = clock.get("_native");
        if clock.get("is_authority").booleanize() {
            return native.call(
                "advance_authority",
                &[
                    delta.to_variant(),
                    max_ticks.to_variant(),
                    clock.get("tick"),
                ],
            );
        }
        native.call(
            "advance",
            &[
                delta.to_variant(),
                max_ticks.to_variant(),
                clock.get("follow_engine_time"),
                served.to_variant(),
                clock.get("tick"),
                clock.get("_received_tick"),
                clock.get("_receive_slip"),
                clock.get("_slip"),
            ],
        )
    }

    /// `GSNetClock.lead_error`.
    #[func]
    fn lead_error(&self, mut clock: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimNetGlue.lead_error");
        if clock.get("_native_stale").booleanize() {
            clock.call("_configure_native", &[]);
        }
        clock
            .get("_native")
            .call(
                "lead_error",
                &[clock.get("tick"), clock.get("_received_tick")],
            )
            .try_to::<f64>()
            .unwrap_or_default()
    }

    /// The snapshot core, made on first use unless a game installed its own.
    #[func]
    fn core_for_snapshot(&self, mut manager: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimNetGlue.core_for_snapshot");
        snapshot_core(&mut manager)
    }

    /// A peer's first acknowledgement: what it missed for longer than `window` is sent again.
    #[func]
    fn first_ack(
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
            let identities = manager.get("registry").call("all", &[]);
            for i in 0..len(&identities) {
                let behaviours = prop(&at(&identities, i), "behaviours");
                for b in 0..len(&behaviours) {
                    at(&behaviours, b).call("forget_peer", std::slice::from_ref(&peer));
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
    fn note_unknown_entity(&self, mut log: Gd<Object>, channel: GString, net_id: i64) {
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
    fn failed_read(
        &self,
        mut stats: Gd<Object>,
        failed: Variant,
        mut result: Gd<Object>,
        code_version: Variant,
        code_parse: Variant,
    ) -> Variant {
        crate::calls::hit("GSSimNetGlue.failed_read");
        stats.call("note_decode_failure", &[]);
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
    fn codec_failure(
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
        manager: Gd<Object>,
        mut core: Gd<Object>,
        phase: i64,
        period: i64,
        context: Variant,
        lead_none: i64,
    ) -> i64 {
        crate::calls::hit("GSSimNetGlue.send_ledger");
        let mut manager = manager;
        let started = usec();
        let messages = manager.get("messages");
        let version = prop(&messages, "peers_version");
        let listed = manager.get("_peers");
        let peers: PackedInt64Array = (0..len(&listed)).map(|i| int(&at(&listed, i))).collect();
        let loads = VarArray::new().to_variant();
        let held = prop(&manager.get("budget"), "_peers");
        let unheld = core
            .call(
                "ledger_unheld",
                &[
                    peers.to_variant(),
                    held,
                    phase.to_variant(),
                    period.to_variant(),
                    version.clone(),
                ],
            )
            .to::<PackedInt64Array>();
        for &peer_id in unheld.as_slice() {
            manager.call(
                "_ledger_load",
                &[
                    core.to_variant(),
                    loads.clone(),
                    peer_id.to_variant(),
                    version.clone(),
                ],
            );
        }
        let submit_at = usec();
        add(
            &mut manager,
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
        let queued = int(&core.call(
            "submit_ledger_roster",
            &[
                manager.to_variant(),
                asked.to_variant(),
                manager.get("_ledger_acks"),
                loads,
                peers.to_variant(),
                manager.get("_input_buffers"),
            ],
        ));
        manager.set("_ledger_acks", &PackedInt64Array::new().to_variant());
        manager.set("_ledger_live", &true.to_variant());
        let finish_at = usec();
        add(
            &mut manager,
            "_snapshot_submit_usec_total",
            finish_at - submit_at,
        );
        let result = core.call("finish_ledger", &[]);
        let apply_at = usec();
        add(
            &mut manager,
            "_snapshot_join_usec_total",
            apply_at - finish_at,
        );
        manager.call("_ledger_apply", &[result, context]);
        add(
            &mut manager,
            "_snapshot_apply_usec_total",
            usec() - apply_at,
        );
        queued
    }

    /// A snapshot to the peers of an interest strategy a game replaced: the strategy names each
    /// peer's entities in order, the core builds them all. Returns how many peers were sent to.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn send_ranked(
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
        manager.call("_ledger_off", &[]);
        let started = usec();
        let mut to = Vec::new();
        let peers = manager.get("_peers");
        let budget = manager.get("budget");
        let messages = manager.get("messages");
        for i in 0..len(&peers) {
            let peer_id = int(&at(&peers, i));
            let peer = peer_id.to_variant();
            if phase >= 0 && peer_id.rem_euclid(period) != phase {
                continue;
            }
            budget.call("begin_tick", std::slice::from_ref(&peer));
            let ordered = ranked(&mut manager, &peer, &identities, &context);
            let mut lead = Vector2i::new(lead_none as i32, -1);
            let buffer = manager
                .get("_input_buffers")
                .call("get", std::slice::from_ref(&peer));
            if !buffer.is_nil() {
                lead = buffer.call("take_lead_sample", &[]).to::<Vector2i>();
            }
            let supports = |feature: &Variant| {
                messages
                    .call("peer_supports", &[peer.clone(), feature.clone()])
                    .booleanize()
            };
            let leads = i64::from(lead.x) != lead_none && supports(&feature_input_lead);
            let ring = manager
                .call("acked_ring", std::slice::from_ref(&peer))
                .to::<PackedInt64Array>();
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
                    int(&budget.call("remaining", std::slice::from_ref(&peer))),
                    i64::from(leads),
                    i64::from(lead.x),
                    i64::from(lead.y),
                    ring.len() as i64,
                ][..],
            );
            info.extend_array(&ring);
            let record = budget.call("for_peer", std::slice::from_ref(&peer));
            core.call(
                "submit_peer",
                &[
                    ordered,
                    info.to_variant(),
                    prop(&record, "accumulators"),
                    prop(&record, "starved_ticks"),
                ],
            );
            to.push(peer_id);
        }
        let join_at = usec();
        add(
            &mut manager,
            "_snapshot_interest_usec_total",
            join_at - started,
        );
        let results = core.call("finish_snapshot", &[]);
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
                let identity = registry.call("get_identity", &[at(&owned, i)]);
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
        mut reader: Gd<Object>,
        layout: PackedFloat64Array,
        names: PackedStringArray,
    ) -> VarDictionary {
        crate::calls::hit("GSSimNetGlue.read_fields");
        let mut refused = VarDictionary::new();
        refused.set("ok", false);
        if reader.get("exhausted").booleanize() {
            return refused;
        }
        if reader.get("_unpacker").is_nil() {
            let made = ClassDb::singleton().instantiate("GSSimNetBits");
            reader.set("_unpacker", &made);
        }
        let mut read = reader
            .get("_unpacker")
            .call(
                "unpack",
                &[
                    reader.get("_bytes"),
                    reader.get("_bit_pos"),
                    reader.get("_end_bits"),
                    layout.to_variant(),
                    names.to_variant(),
                ],
            )
            .to::<VarDictionary>();
        if read.is_empty() {
            godot_error!(
                "GSNetReader.read_fields: gs-sim does not know this layout ({} rows, {} names)",
                layout.len() >> 2,
                names.len()
            );
            reader.set("exhausted", &true.to_variant());
            return refused;
        }
        if let Some(pos) = read.remove("bit_pos") {
            reader.set("_bit_pos", &pos);
        }
        let ok = read.get("ok").is_some_and(|v| v.booleanize());
        reader.set("exhausted", &(!ok).to_variant());
        read
    }

    /// Makes `buffer` the one the predictor's core mirrors.
    #[func]
    fn mirror_inputs(&self, mut predictor: Gd<Object>, mut buffer: Gd<Object>) {
        crate::calls::hit("GSSimNetGlue.mirror_inputs");
        let native = predictor.get("_native");
        let old = predictor.get("_buffer");
        if !old.is_nil() && prop(&old, "mirror") == native {
            set_prop(&old, "mirror", &Variant::nil());
        }
        predictor.set("_buffer", &buffer.to_variant());
        native.call("clear_inputs", &[]);
        let acknowledged = buffer.get("_acknowledged");
        if !acknowledged.is_nil() {
            native.call(
                "set_acknowledged_input",
                &[prop(&acknowledged, "tick"), acknowledged],
            );
        }
        let inputs = buffer.get("_inputs");
        let capacity = buffer.get("capacity");
        for i in 0..len(&inputs) {
            let input = at(&inputs, i);
            native.call(
                "push_input",
                &[prop(&input, "tick"), input, capacity.clone()],
            );
        }
        buffer.set("mirror", &native);
    }

    /// How the predictor compares a value of `declaration`, as `GSNetVar.matches` does:
    /// `[kind, slack, epsilon, lo, hi, length]`. Kinds follow `GSNetVar.Type`'s order.
    #[func]
    fn compare_rule(&self, mut declaration: Gd<Object>) -> PackedFloat64Array {
        crate::calls::hit("GSSimNetGlue.compare_rule");
        let float = |v: Variant| v.try_to::<f64>().unwrap_or_default();
        let mut lo = float(declaration.get("min_value"));
        let mut hi = float(declaration.get("max_value"));
        let kind = match int(&declaration.get("type")) {
            0 => 1,
            1..=3 => 2,
            4 => 3,
            5 => 4,
            8 => 5,
            7 => {
                hi = float(declaration.call("_max_speed", &[]));
                lo = -hi;
                5
            }
            6 => {
                hi = float(declaration.call("_extent", &[]));
                lo = -hi;
                5
            }
            11 => 6,
            15 => 7,
            _ => 0,
        };
        let epsilon = float(declaration.get("epsilon"));
        let slack = epsilon.max(float(declaration.call("quantum", &[])) * 1.5);
        let length = float(declaration.get("length"));
        PackedFloat64Array::from(&[f64::from(kind), slack, epsilon, lo, hi, length][..])
    }

    /// Tells the interpolator's core of a config change at run time (a cvar).
    #[func]
    fn match_config(&mut self, native: Variant, mut config: Gd<Object>) {
        crate::calls::hit("GSSimNetGlue.match_config");
        let float = |v: Variant| v.try_to::<f64>().unwrap_or_default();
        let distance = float(config.get("teleport_distance"));
        let property = config.get("teleport_property");
        let cut = (distance, property.to_string());
        let was = self.cut.clone().unwrap_or((0.0, String::new()));
        if cut != was {
            native.call("set_teleport_cut", &[property, distance.to_variant()]);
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
        native.call(
            "buffer_configure",
            &[
                now.adaptive.to_variant(),
                (now.tick_rate as f64).to_variant(),
                float(config.call("ticks_per_snapshot", &[])).to_variant(),
                now.extrapolation.to_variant(),
                now.ease_max.to_variant(),
                now.ease_sec.to_variant(),
            ],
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
    fn encode(
        &self,
        mut registry: Gd<Object>,
        mut message: Gd<Object>,
        writer: Variant,
        mut writer_type: Gd<Object>,
        mut result: Gd<Object>,
        code_invalid: Variant,
    ) -> Variant {
        crate::calls::hit("GSSimNetGlue.encode");
        let name = message.call("type_name", &[]);
        let id = id_in(&mut registry, &name);
        if id < 0 {
            let said = format!("Message type '{name}' is not registered.");
            return fail(&mut result, &code_invalid, &said);
        }
        let body = writer_type.call("new", &[]);
        message.call("write", std::slice::from_ref(&body));
        if prop(&body, "overflowed").booleanize() {
            let said = format!("Message '{name}' is too large to encode.");
            return fail(&mut result, &code_invalid, &said);
        }
        registry.call("_frame", &[writer, id.to_variant(), body]);
        success(&mut result, &id.to_variant())
    }
}

/// The entities the game's strategy wants `peer` sent, in order, within both caps.
fn ranked(
    manager: &mut Gd<Object>,
    peer: &Variant,
    identities: &Variant,
    context: &Variant,
) -> Variant {
    let interest = manager.get("interest");
    let observer = manager.call("_observer_for", std::slice::from_ref(peer));
    let mut relevant = interest.call(
        "relevant_for",
        &[
            observer.clone(),
            identities.clone(),
            peer.clone(),
            context.clone(),
        ],
    );
    if interest.call("thins", &[]).booleanize() {
        let kept = empty_like(identities);
        interest.call(
            "thin_into",
            &[
                kept.clone(),
                observer.clone(),
                relevant,
                peer.clone(),
                context.clone(),
            ],
        );
        relevant = kept;
    }
    let scores = interest.call(
        "scores_for",
        &[observer.clone(), relevant.clone(), context.clone()],
    );
    let config = manager.get("config");
    // Both caps at once (`GSNetConfig.entity_cap`), by prioritise, which pins always_relevant.
    relevant = interest.call(
        "prioritise",
        &[
            observer.clone(),
            relevant,
            config.call("entity_cap", &[]),
            context.clone(),
            peer.clone(),
            scores.clone(),
        ],
    );
    relevant = manager
        .get("budget")
        .call("accumulate", &[peer.clone(), relevant, scores]);
    let limit = int(&prop(&config, "peer_send_budget"));
    if limit <= 0 || len(&relevant) <= limit {
        return relevant;
    }
    // The first `limit`, and every later one the observer's owner owns; those left out keep their
    // accumulated priority and lead a later snapshot.
    let kept = empty_like(identities);
    let owner = if observer.is_nil() {
        -1
    } else {
        int(&prop(&observer, "owner_peer_id"))
    };
    for i in 0..len(&relevant) {
        let identity = at(&relevant, i);
        if i < limit || (owner > 0 && int(&prop(&identity, "owner_peer_id")) == owner) {
            kept.call("append", &[identity]);
        }
    }
    kept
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
    let budget = manager.get("budget");
    let record = budget.call("for_peer", std::slice::from_ref(&peer));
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
    for index in 0..len(&payloads) {
        let payload = at(&payloads, index).to::<PackedByteArray>();
        let size = payload.len() as i64;
        send.call(
            "call",
            &[peer.clone(), payload.to_variant(), unreliable.to_variant()],
        );
        let largest = int(&manager.get("largest_part_bytes")).max(size);
        manager.set("largest_part_bytes", &largest.to_variant());
        budget.call("note_packet", &[peer.clone(), size.to_variant()]);
        let count = counts.as_slice().get(index as usize).copied().unwrap_or(0);
        stats.call("note_sent", &[size.to_variant(), count.to_variant()]);
        probe.call(
            "note",
            &[
                StringName::from("snapshot").to_variant(),
                cost_out.clone(),
                size.to_variant(),
            ],
        );
    }
}
