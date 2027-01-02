//! `GSSimNetFrame`: what `GSNetManager` does every frame, tick and snapshot, one call each. The
//! manager's objects keep the state, and what a game may override (`step`, `server_tick`,
//! `client_tick`, `flush_reconcile`, `_send_snapshots`) is called on the manager by name when a
//! game's own class says it again.
// scripts read these properties by their underscore names
#![allow(non_snake_case)]
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use crate::game_frame::{num as number, obj as object};
use crate::gs_net::server_roster::GSSimNetServerTick;
use crate::net_clock_frame::{receive_slip, received, render_alpha, synced};
use crate::net_core::GSSimNetCore;
use crate::net_glue::{add, at, empty_like, flag, int, len, usec, whole};
use crate::net_interest;
use crate::net_packets::{note_probe, roll};
use crate::net_tables;
use crate::stock::Stock;
use godot::classes::Time;
use godot::prelude::*;

/// What a hold of no seconds comes to: never.
const NO_HOLD: i64 = 1 << 30;
/// `begin_snapshot`'s read mode: the core reads every property from its behaviour itself.
const READS_NATIVE: i64 = 1;

/// `GSNetConfig.MAX_SNAPSHOT_PARTS`: the most parts the wire can number.
const MOST_PARTS: i64 = 16;

/// The manager's calls a game may override; each runs here while the class is the stock one.
static PREDICTOR: Stock = Stock::new("gs_net_predictor.gd", &["predict"]);
static INTERPOLATOR: Stock = Stock::new("gs_net_interpolator.gd", &["draw_frame"]);
static MANAGER: Stock = Stock::new(
    "gs_net_manager.gd",
    &[
        "flush_reconcile",
        "predict_tick",
        "interpolate_frame",
        "_send_snapshots",
        "_send_ledger",
        "server_tick",
        "is_running",
        "step",
        "client_tick",
        "_send_ranked",
    ],
);
const OWN_FLUSH: u32 = 1;
const OWN_PREDICT: u32 = 1 << 1;
const OWN_INTERPOLATE: u32 = 1 << 2;
const OWN_SEND: u32 = 1 << 3;
const OWN_LEDGER: u32 = 1 << 4;
const OWN_SERVER: u32 = 1 << 5;
const OWN_RUNNING: u32 = 1 << 6;
const OWN_STEP: u32 = 1 << 7;
const OWN_CLIENT: u32 = 1 << 8;
const OWN_RANKED: u32 = 1 << 9;

/// The manager runs on its own node so its pause mode and physics priority apply unchanged.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimNetManagerNode {
    base: Base<Node>,
    #[var]
    #[init(val=crate::gs_net::receive::GSSimNetReceive::new_gd())]
    _receive: Gd<crate::gs_net::receive::GSSimNetReceive>,
    #[var]
    #[init(val=GSSimNetServerTick::new_gd())]
    _roster: Gd<GSSimNetServerTick>,
    #[var(get=get_send_fn,set=set_send_fn)]
    #[init(val=Callable::invalid())]
    send_fn: Callable,
}

#[godot_api]
impl INode for GSSimNetManagerNode {
    fn physics_process(&mut self, delta: f64) {
        if godot::classes::Engine::singleton().is_editor_hint() {
            return;
        }
        let manager = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        GSSimNetFrame {}.physics(manager, delta);
    }
}

#[godot_api]
impl GSSimNetManagerNode {
    #[func]
    fn get_send_fn(&self) -> Callable {
        crate::calls::hit("GSSimNetManagerNode.get_send_fn");
        let owner = self.to_gd();
        if object(&owner.clone().upcast(), "latency")
            .is_some_and(|latency| number(&latency, "_effective") > 0.0)
        {
            owner.callable("_delayed_send")
        } else {
            self.send_fn.clone()
        }
    }

    #[func]
    fn set_send_fn(&mut self, value: Callable) {
        crate::calls::hit("GSSimNetManagerNode.set_send_fn");
        if value != self.to_gd().callable("_delayed_send") {
            self.send_fn = value;
        }
    }

    #[func(gd_self)]
    fn _delayed_send(this: Gd<Self>, peer_id: i64, payload: PackedByteArray, delivery: i64) {
        let Some(latency) = object(&this.clone().upcast(), "latency") else {
            return;
        };
        let callback = this.callable("_deliver_held").bind(&[
            peer_id.to_variant(),
            payload.to_variant(),
            delivery.to_variant(),
        ]);
        crate::net_latency::hold(&latency, &callback.to_variant());
    }

    #[func(gd_self)]
    fn _deliver_held(this: Gd<Self>, peer_id: i64, payload: PackedByteArray, delivery: i64) {
        let send = this.bind().send_fn.clone();
        if send.is_valid() {
            crate::gs_net::game_io::deliver(&send.to_variant(), peer_id, payload, delivery);
        }
    }

    #[func(gd_self)]
    fn _observer_for(this: Gd<Self>, peer_id: i64) -> Variant {
        net_tables::observer(&this.upcast(), &peer_id.to_variant())
    }

    #[func(gd_self)]
    fn acked_ring(this: Gd<Self>, peer_id: i64) -> PackedInt64Array {
        this.upcast::<Object>()
            .get("_acked_rings")
            .call("get", &[peer_id.to_variant()])
            .try_to()
            .unwrap_or_default()
    }

    #[func(gd_self)]
    fn _core_for_snapshot(this: Gd<Self>) -> Variant {
        crate::net_glue::snapshot_core(&mut this.upcast())
    }

    #[func(gd_self)]
    fn _note_unknown_entity(this: Gd<Self>, net_id: i64) {
        if let Some(log) = object(&this.upcast(), "_packet_log") {
            crate::net_glue::GSSimNetGlue::default().note_unknown_entity(
                log,
                GString::from("net"),
                net_id,
            );
        }
    }

    #[func(gd_self)]
    fn _failed_read(this: Gd<Self>, failed: Variant) -> Variant {
        let manager = this.upcast::<Object>();
        let (Some(stats), Some(result)) = (
            object(&manager, "stats"),
            object(&manager, "_packet_result"),
        ) else {
            return Variant::nil();
        };
        crate::net_glue::GSSimNetGlue::default().failed_read(
            stats,
            failed,
            result,
            "version".to_variant(),
            "parse".to_variant(),
        )
    }

    #[func(gd_self)]
    fn _note_flush_cost(this: Gd<Self>, spent_usec: i64) {
        crate::gs_net::receive::GSSimNetReceive {}.note_flush_cost(
            this.upcast(),
            spent_usec,
            REPLAY_FREE_USEC,
            REPLAY_HOLD_MAX_USEC,
        );
    }

    #[func(gd_self)]
    fn is_running(this: Gd<Self>) -> bool {
        flag(&this.upcast::<Object>(), "_running")
    }

    #[func(gd_self)]
    fn step(this: Gd<Self>, delta: f64) {
        GSSimNetFrame {}.step(this.upcast(), delta);
    }

    #[func(gd_self)]
    fn server_tick(this: Gd<Self>, tick: i64) {
        let manager = this.upcast::<Object>();
        if let Some(costs) = object(&manager, "_frame_cost") {
            GSSimNetFrame {}.server_tick(manager, tick, costs);
        }
    }

    #[func(gd_self)]
    fn snapshot_due(this: Gd<Self>) -> bool {
        let manager = this.upcast::<Object>();
        let Some(config) = object(&manager, "config") else {
            return false;
        };
        let period = net_tables::ticks_per_snapshot(&config);
        (flag(&config, "stagger_snapshots") && period > 1)
            || whole(&manager, "_ticks_since_snapshot") + 1 >= period
    }

    #[func(gd_self)]
    fn client_tick(this: Gd<Self>, tick: i64) {
        predict_now(&mut this.upcast(), tick, &Variant::nil());
    }

    #[func(gd_self)]
    fn predict_tick(
        this: Gd<Self>,
        tick: i64,
        #[opt(default=crate::any_dict::Opt(Variant::nil()))] input: crate::any_dict::Opt<Variant>,
    ) {
        predict_now(&mut this.upcast(), tick, &input.0);
    }

    #[func(gd_self)]
    fn interpolate_frame(this: Gd<Self>, #[opt(default=-1.0)] alpha: f64) {
        interpolate_now(&mut this.upcast(), alpha);
    }

    #[func(gd_self)]
    fn flush_reconcile(this: Gd<Self>) {
        flush_waiting(&mut this.upcast(), REPLAY_FREE_USEC, REPLAY_HOLD_MAX_USEC);
    }

    #[func(gd_self)]
    fn _send_snapshots(
        this: Gd<Self>,
        tick: i64,
        identities: Variant,
        #[opt(default=-1)] phase: i64,
        #[opt(default = 1)] period: i64,
    ) {
        send_now(
            &mut this.upcast(),
            tick,
            &identities,
            (phase, period),
            SHARED,
        );
    }

    #[func(gd_self)]
    fn _send_ledger(
        this: Gd<Self>,
        core: Gd<Object>,
        phase: i64,
        period: i64,
        context: Variant,
    ) -> i64 {
        crate::net_glue::send_ledger(
            &mut this.upcast(),
            core,
            (phase, period),
            &context,
            LEAD_NONE,
        )
    }

    #[func(gd_self)]
    fn _send_ranked(
        this: Gd<Self>,
        core: Gd<Object>,
        identities: Variant,
        phase: i64,
        period: i64,
        context: Variant,
    ) -> i64 {
        let manager = this.upcast::<Object>();
        let Some(probe) = object(&manager, "_packet_probe") else {
            return 0;
        };
        crate::net_glue::GSSimNetGlue::default().send_ranked(
            manager,
            core,
            identities,
            phase,
            period,
            context,
            LEAD_NONE,
            2.to_variant(),
            1.to_variant(),
            probe,
            1.to_variant(),
            1,
        )
    }

    #[func(gd_self)]
    fn _forget_entity(this: Gd<Self>, net_id: i64) {
        let manager = this.upcast::<Object>();
        manager
            .get("_pending_reconcile")
            .call("erase", &[net_id.to_variant()]);
        forget_entity(&manager, net_id);
    }
}

fn forget_entity(manager: &Gd<Object>, id: i64) {
    if let Some(mut interp) = object(manager, "interpolator") {
        static INTERP: Stock = Stock::new("gs_net_interpolator.gd", &["forget"]);
        if INTERP.own(&interp) != 0 {
            interp.call("forget", &[id.to_variant()]);
        } else {
            if let Ok(mut native) = interp
                .get("_native")
                .try_to::<Gd<crate::interp::GSSimInterpolator>>()
            {
                native.bind_mut().forget(id);
            }
            if let Some(mut batch) = object(&interp, "snapshot_batch") {
                static BATCH: Stock = Stock::new("gs_net_snapshot_batch.gd", &["forget"]);
                if BATCH.own(&batch) != 0 {
                    batch.call("forget", &[id.to_variant()]);
                } else {
                    crate::gs_net::batch_calls::forget(&batch, id);
                }
            }
        }
    }
    #[cfg(feature = "predict")]
    if let Some(mut predictor) = object(manager, "predictor") {
        static PREDICT: Stock = Stock::new("gs_net_predictor.gd", &["forget"]);
        if PREDICT.own(&predictor) != 0 {
            predictor.call("forget", &[id.to_variant()]);
        } else if let Ok(native) = predictor
            .get("_native")
            .try_to::<Gd<crate::predict::GSSimPredictor>>()
        {
            native.bind().forget(id);
        }
    }
    forget_history(manager, id);
}

pub(crate) fn forget_history(manager: &Gd<Object>, id: i64) {
    #[cfg(feature = "net_history")]
    if let Some(mut history) = object(manager, "history") {
        static HISTORY: Stock = Stock::new("gs_net_history.gd", &["forget"]);
        if HISTORY.own(&history) != 0 {
            history.call("forget", &[id.to_variant()]);
        } else if let Ok(mut native) = history
            .get("_native")
            .try_to::<Gd<crate::net_history::GSSimNetHistory>>()
        {
            native.bind_mut().forget(id);
        }
    }
}

pub(crate) fn running(manager: &Gd<Object>) -> bool {
    if MANAGER.own(manager) & OWN_RUNNING != 0 || !MANAGER.extends(manager) {
        return manager.clone().call("is_running", &[]).booleanize();
    }
    flag(manager, "_running")
}

pub(crate) fn server_tick(mut manager: Gd<Object>, tick: i64) {
    if MANAGER.own(&manager) & OWN_SERVER != 0 || !MANAGER.extends(&manager) {
        manager.call("server_tick", &[tick.to_variant()]);
        return;
    }
    if let Some(costs) = object(&manager, "_frame_cost") {
        GSSimNetFrame {}.server_tick(manager, tick, costs);
    }
}

/// `GSNetManager.REPLAY_FREE_USEC` and `REPLAY_HOLD_MAX_USEC`.
const REPLAY_FREE_USEC: i64 = 4000;
const REPLAY_HOLD_MAX_USEC: i64 = 250_000;
/// `GSNetIdentity.Authority.SHARED`.
const SHARED: i64 = 2;
/// `GSNetInput.Buffer.LEAD_NONE`.
const LEAD_NONE: i64 = 1 << 30;

/// `manager.flush_reconcile()`.
pub(crate) fn flush_reconcile(manager: &mut Gd<Object>) {
    if MANAGER.own(manager) & OWN_FLUSH != 0 {
        manager.call("flush_reconcile", &[]);
    } else {
        flush_waiting(manager, REPLAY_FREE_USEC, REPLAY_HOLD_MAX_USEC);
    }
}

/// `manager.predict_tick(tick, input)`.
pub(crate) fn predict_tick(manager: &mut Gd<Object>, tick: i64, input: &Variant) {
    if MANAGER.own(manager) & OWN_PREDICT != 0 {
        manager.call("predict_tick", &[tick.to_variant(), input.clone()]);
    } else {
        predict_now(manager, tick, input);
    }
}

/// `manager.interpolate_frame()`, at the clock's own fraction.
pub(crate) fn interpolate_frame(manager: &mut Gd<Object>) {
    interpolate_at(manager, -1.0);
}

pub(crate) fn interpolate_at(manager: &mut Gd<Object>, alpha: f64) {
    if MANAGER.own(manager) & OWN_INTERPOLATE != 0 || !MANAGER.extends(manager) {
        manager.call("interpolate_frame", &[alpha.to_variant()]);
    } else {
        interpolate_now(manager, alpha);
    }
}

/// `manager._send_snapshots(tick, identities, phase, period)`.
fn send_snapshots(manager: &mut Gd<Object>, tick: i64, identities: &Variant, share: (i64, i64)) {
    if MANAGER.own(manager) & OWN_SEND != 0 {
        let args = [
            tick.to_variant(),
            identities.clone(),
            share.0.to_variant(),
            share.1.to_variant(),
        ];
        manager.call("_send_snapshots", &args);
    } else {
        send_now(manager, tick, identities, share, SHARED);
    }
}

/// `manager._send_ledger(core, phase, period, context)`.
fn send_ledger(
    manager: &mut Gd<Object>,
    core: Variant,
    phase: i64,
    period: i64,
    context: Variant,
) -> Variant {
    if MANAGER.own(manager) & OWN_LEDGER == 0
        && let Ok(core) = core.try_to::<Gd<Object>>()
    {
        let sent =
            crate::net_glue::send_ledger(manager, core, (phase, period), &context, LEAD_NONE);
        return sent.to_variant();
    }
    let args = [core, phase.to_variant(), period.to_variant(), context];
    manager.call("_send_ledger", &args)
}

fn predict_now(manager: &mut Gd<Object>, tick: i64, input: &Variant) {
    let Some(clock) = object(manager, "clock") else {
        return;
    };
    if !synced(&clock) {
        return;
    }
    flush_reconcile(manager);
    predict(manager, &clock, tick, input);
}

fn interpolate_now(manager: &mut Gd<Object>, alpha: f64) {
    if flag(manager, "is_server") {
        return;
    }
    let (Some(mut interpolator), Some(clock), Some(mut registry)) = (
        object(manager, "interpolator"),
        object(manager, "clock"),
        object(manager, "registry"),
    ) else {
        return;
    };
    if !synced(&clock) {
        return;
    }
    flush_reconcile(manager);
    let alpha = if alpha < 0.0 {
        render_alpha(&clock, -1.0, -1.0)
    } else {
        alpha
    };
    // The buffer follows its target at a bounded rate, on the frame's own time, so it never
    // moves the render time backwards.
    let now = usec();
    let last = whole(manager, "_last_frame_usec");
    let elapsed = if last == 0 {
        0.0
    } else {
        (now - last) as f64 / 1e6
    };
    put_whole(manager, "_last_frame_usec", now);
    // The receive timeline, not the server's tick: the delay is counted back from the newest
    // snapshot held, plus what re-anchoring moved that the drawing has not followed yet.
    let base = received(&clock) as f64 + alpha.clamp(-1.0, 2.0);
    let time = base + receive_slip(&clock, -1.0, -1.0);
    let identities = net_tables::all(&mut registry);
    if INTERPOLATOR.own(&interpolator) != 0 || !INTERPOLATOR.extends(&interpolator) {
        interpolator.call("draw_frame", vslice![identities, time, elapsed.min(0.25)]);
        return;
    }
    let (Some(config), Ok(mut native), Ok(identities)) = (
        object(&interpolator, "config"),
        interpolator
            .get("_native")
            .try_to::<Gd<crate::interp::GSSimInterpolator>>(),
        identities.try_to::<godot::builtin::AnyArray>(),
    ) else {
        return;
    };
    crate::gs_net::batch_calls::match_interpolator(&interpolator, &config);
    native.bind_mut().frame(identities, time, elapsed.min(0.25));
}

fn flush_waiting(manager: &mut Gd<Object>, free_usec: i64, most_usec: i64) {
    let waiting = manager.get("_pending_reconcile");
    if !waiting.booleanize() {
        return;
    }
    let (Some(receive), Some(roster)) = (
        object(manager, "_receive")
            .and_then(|v| v.try_cast::<crate::gs_net::receive::GSSimNetReceive>().ok()),
        object(manager, "_roster").and_then(|v| {
            v.try_cast::<crate::gs_net::server_roster::GSSimNetServerTick>()
                .ok()
        }),
    ) else {
        return;
    };
    if receive.bind().replays_held(manager.clone()) {
        add(manager, "_flushes_held", 1);
        roster.bind().hold_reconciles(manager.clone());
        return;
    }
    let Ok(mut rows) = waiting.try_to::<godot::builtin::AnyDictionary>() else {
        return;
    };
    let started = usec();
    let spare = manager.get("_reconcile_spare");
    manager.set("_pending_reconcile", &spare);
    roster
        .bind()
        .flush_reconciles(manager.clone(), rows.clone());
    rows.clear();
    manager.set("_reconcile_spare", &waiting);
    receive
        .bind()
        .note_flush_cost(manager.clone(), usec() - started, free_usec, most_usec);
}

fn send_now(
    manager: &mut Gd<Object>,
    tick: i64,
    identities: &Variant,
    share: (i64, i64),
    shared: i64,
) {
    let (phase, period) = share;
    put_whole(manager, "_last_snapshot_tick", tick);
    let (Some(config), Some(mut budget), Some(mut interest)) = (
        object(manager, "config"),
        object(manager, "budget"),
        object(manager, "interest"),
    ) else {
        return;
    };
    let sends = manager.get("send_fn").call("is_valid", &[]).booleanize();
    if !sends || (flag(&config, "skip_idle_snapshots") && !peer_due(manager, phase, period)) {
        manager.emit_signal("snapshot_sent", &[tick.to_variant(), 0.to_variant()]);
        return;
    }
    // The clock read once for the whole snapshot, for interest's cache and every rate limit:
    // read per peer, two peers either side of a millisecond could be answered differently.
    let rate = whole(&config, "tick_rate");
    let now_ms = if flag(&config, "snapshot_clock_from_tick") && rate != 0 {
        tick * 1000 / rate
    } else {
        Time::singleton().get_ticks_msec() as i64
    };
    let mut context = VarDictionary::new();
    context.set("tick", tick);
    context.set("config", &config.to_variant());
    context.set("now_ms", now_ms);
    let context = context.to_variant();
    // The budget's window too, until the snapshot is sent.
    put_whole(&mut budget, "snapshot_now_ms", now_ms);
    let started = usec();
    let core = crate::net_glue::snapshot_core(manager);
    interest.set("native_core", &core);

    // The core ranks a stock strategy itself and then reads positions itself. A strategy a game
    // replaced is asked per peer, and until the thaw every answer is about one instant.
    let ranks = net_interest::ranks(&mut interest);
    if !ranks {
        freeze(identities, true);
    }
    net_interest::prepare(&mut interest, ranks, identities, &context);
    if !ranks {
        net_interest::strategy::index(&mut interest, identities);
    }
    let begin_at = usec();
    add(manager, "_ph_prepare_usec", begin_at - started);
    add(manager, "_ph_snapshots", 1);

    // No world-wide baseline: with interest management no two peers were sent the same
    // entities. The core keeps one per peer.
    let mut ranking = VarDictionary::new();
    if ranks {
        ranking = net_interest::config(&mut interest, &config);
        for name in ["starvation_ticks", "starvation_weight"] {
            ranking.set(name, &budget.get(name));
        }
    }
    let mut native = core.try_to::<Gd<GSSimNetCore>>().ok();
    if let Some(core) = &mut native {
        core.bind_mut().set_interest(ranking.to_variant());
    } else {
        core.call("set_interest", &[ranking.to_variant()]);
    }
    let every = net_tables::ticks_per_snapshot(&config);
    let window = whole(&config, "ack_window_snapshots") * every;
    let threads = workers(&config);
    let asked = PackedInt64Array::from(
        &[
            tick,
            now_ms,
            whole(&config, "mtu"),
            tick - window,
            threads,
            shared,
            READS_NATIVE,
            i64::from(ranks),
            net_tables::part_cap(&config, MOST_PARTS),
        ][..],
    );
    if let Some(core) = &mut native {
        core.bind_mut()
            .begin_snapshot(identities.clone(), asked.to_variant());
    } else {
        core.call("begin_snapshot", &[identities.clone(), asked.to_variant()]);
    }
    add(manager, "_ph_begin_usec", usec() - begin_at);

    let sent_to = if ranks {
        send_ledger(manager, core, phase, period, context)
    } else {
        // A peer's first entity registered during this tick is found as its observer but is
        // not in `identities`: frozen here too, or a worker reads its live position.
        let late = freeze_late_observers(manager);
        let sent = if MANAGER.own(manager) & OWN_RANKED == 0
            && let (Ok(core), Some(probe)) = (
                core.try_to::<Gd<Object>>(),
                object(manager, "_packet_probe"),
            ) {
            crate::net_glue::GSSimNetGlue::default()
                .send_ranked(
                    manager.clone(),
                    core,
                    identities.clone(),
                    phase,
                    period,
                    context,
                    LEAD_NONE,
                    2.to_variant(),
                    1.to_variant(),
                    probe,
                    1.to_variant(),
                    1,
                )
                .to_variant()
        } else {
            manager.call(
                "_send_ranked",
                &[
                    core,
                    identities.clone(),
                    phase.to_variant(),
                    period.to_variant(),
                    context,
                ],
            )
        };
        let thaw_at = usec();
        net_interest::strategy::index(&mut interest, &empty_like(identities));
        freeze(identities, false);
        freeze(&late.to_variant(), false);
        add(manager, "_ph_thaw_usec", usec() - thaw_at);
        sent
    };
    put_whole(&mut budget, "snapshot_now_ms", -1);
    manager.emit_signal("snapshot_sent", &[tick.to_variant(), sent_to]);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetFrame {}

fn put_whole(of: &mut Gd<Object>, name: &str, value: i64) {
    of.set(name, &value.to_variant());
}

/// Seconds as whole ticks at the config's rate, rounded up.
fn hold_ticks(config: &Gd<Object>, seconds: f64) -> i64 {
    if seconds <= 0.0 {
        return NO_HOLD;
    }
    ((seconds * number(config, "tick_rate")).ceil() as i64).max(1)
}

/// Adds [param spent] to the manager's own total and to the frame cost page while it is open.
fn charge(
    manager: &mut Gd<Object>,
    costs: &mut Gd<Object>,
    total: &str,
    section: &str,
    spent: i64,
) {
    add(manager, total, spent);
    if flag(costs, "enabled") {
        crate::fc_process::charge(costs, section, usec() - spent);
    }
}

/// Records the tick for the rewind and sends its snapshots.
fn record_and_send(
    manager: &mut Gd<Object>,
    costs: &mut Gd<Object>,
    identities: &Variant,
    tick: i64,
    share: (i64, i64),
    since: i64,
) {
    if let Some(mut history) = object(manager, "history") {
        static HISTORY: Stock = Stock::new("gs_net_history.gd", &["record"]);
        if HISTORY.own(&history) != 0 || !HISTORY.extends(&history) {
            history.call("record", &[identities.clone(), tick.to_variant()]);
        } else {
            #[cfg(feature = "net_history")]
            crate::gs_net::history_roster::record(history, identities.to(), tick);
        }
    }
    let spent = usec() - since;
    charge(
        manager,
        costs,
        "_perf_server_history_usec",
        "net.history",
        spent,
    );
    send_snapshots(manager, tick, identities, share);
    add(manager, "_perf_server_send_usec", usec() - since);
}

/// Runs the prediction for one tick. [param input] is nil for the tick the clock asks for itself.
fn predict(manager: &mut Gd<Object>, clock: &Gd<Object>, tick: i64, input: &Variant) {
    let started = usec();
    let (Some(config), Some(mut registry), Some(mut predictor)) = (
        object(manager, "config"),
        object(manager, "registry"),
        object(manager, "predictor"),
    ) else {
        return;
    };
    let mut predicted = input.clone();
    if !input.is_nil() {
        // Rounded in place: the server decodes exactly this whether it was sent before or after,
        // and the buffered input is this object, so the replays run on the rounded one too.
        if flag(&config, "predict_wire_input") {
            #[cfg(feature = "net_bits")]
            if let Ok(mut input) = input.try_to::<Gd<Object>>() {
                crate::gs_net::input_path::round_trip(&mut input);
            }
            #[cfg(not(feature = "net_bits"))]
            input.call("round_trip", &[]);
        }
        // The hold predicts on a neutral copy and leaves the caller's input as sent.
        let heard = whole(manager, "_snapshot_heard_tick");
        let hold = number(&config, "prediction_hold_sec");
        if heard >= 0 && tick - heard > hold_ticks(&config, hold) {
            #[cfg(feature = "net_bits")]
            if let Ok(mut input) = input.try_to::<Gd<Object>>() {
                let at = whole(&input, "tick");
                predicted = crate::gs_net::input_path::neutralised(&mut input, at).to_variant();
            }
            #[cfg(not(feature = "net_bits"))]
            {
                predicted = input.call("neutralised", &[prop(input, "tick")]);
            }
            add(manager, "_held_ticks", 1);
        }
    }
    let list = net_tables::predicted(&mut registry);
    let duration = 1.0 / number(clock, "tick_rate");
    if PREDICTOR.own(&predictor) != 0 || !PREDICTOR.extends(&predictor) {
        predictor.call("predict", vslice![list, tick, duration, predicted]);
    } else if flag(&config, "enable_prediction") {
        #[cfg(feature = "predict")]
        if let (Some(native), Ok(identities)) = (
            object(&predictor, "_native")
                .and_then(|n| n.try_cast::<crate::predict::GSSimPredictor>().ok()),
            list.try_to::<godot::builtin::AnyArray>(),
        ) {
            let version =
                object(&predictor, "_layout_statics").map_or(0, |s| whole(&s, "layout_version"));
            native.bind().predict_all(
                predictor, config, identities, version, tick, duration, predicted,
            );
        }
    }
    add(manager, "_perf_predict_usec", usec() - started);
    add(manager, "_perf_client_ticks", 1);
}

/// The threads the core builds this snapshot on; 0 is the calling one.
fn workers(config: &Gd<Object>) -> i64 {
    crate::workers::resolve(whole(config, "snapshot_workers"))
}

/// Keeps every entity's position as it is now, or lets it go, for a strategy a game replaced.
fn freeze(identities: &Variant, on: bool) {
    for i in 0..len(identities) {
        let Ok(mut identity) = at(identities, i).try_to::<Gd<Object>>() else {
            continue;
        };
        identity.set("_position_frozen", &false.to_variant());
        if on {
            let [x, y, z] = crate::net_core::position::entity_position(&identity);
            let position = Vector3::new(x, y, z).to_variant();
            identity.set("_frozen_position", &position);
            identity.set("_position_frozen", &true.to_variant());
        }
    }
}

/// Freezes each peer's observer that [`freeze`] did not reach, and answers them.
fn freeze_late_observers(manager: &Gd<Object>) -> VarArray {
    let peers = manager.get("_peers");
    let mut late = VarArray::new();
    for i in 0..len(&peers) {
        let found = net_tables::observer(manager, &at(&peers, i));
        let frozen = found
            .try_to::<Gd<Object>>()
            .map_or(true, |observer| flag(&observer, "_position_frozen"));
        if !frozen {
            late.push(&found);
        }
    }
    freeze(&late.to_variant(), true);
    late
}

#[godot_api]
impl GSSimNetFrame {
    /// `GSNetManager._physics_process`, outside the editor.
    #[func]
    fn physics(&self, mut manager: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimNetFrame.physics");
        if !flag(&manager, "_running") || !flag(&manager, "auto_tick") {
            return;
        }
        // Unconditional: rolling rates close their window even on a frame with no traffic, or a
        // silent peer keeps reporting its last throughput.
        if let Some(mut stats) = object(&manager, "stats") {
            roll(&mut stats);
        }
        if MANAGER.own(&manager) & OWN_STEP != 0 || !MANAGER.extends(&manager) {
            manager.call("step", &[delta.to_variant()]);
        } else {
            self.step(manager, delta);
        }
    }

    /// `GSNetManager.step`: the ticks this frame owes, each on the manager's own tick function.
    #[func]
    fn step(&self, mut manager: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimNetFrame.step");
        if let Some(mut latency) = object(&manager, "latency")
            && crate::net_latency::busy(&latency)
        {
            crate::net_latency::advance(&mut latency, delta);
        }
        let Some(clock) = object(&manager, "clock") else {
            return;
        };
        let ticks = crate::net_clock_frame::advance(&clock, delta);
        for _ in 0..ticks {
            let tick = whole(&clock, "tick");
            if flag(&manager, "is_server") {
                server_tick(manager.clone(), tick);
            } else if MANAGER.own(&manager) & OWN_CLIENT != 0 || !MANAGER.extends(&manager) {
                manager.call("client_tick", &[tick.to_variant()]);
            } else {
                predict_now(&mut manager, tick, &Variant::nil());
            }
            manager.emit_signal("ticked", &[clock.get("tick")]);
        }
    }

    /// `GSNetManager.server_tick`. [param costs] is the `GSFrameCost` script.
    #[func]
    fn server_tick(&self, mut manager: Gd<Object>, tick: i64, mut costs: Gd<Object>) {
        crate::calls::hit("GSSimNetFrame.server_tick");
        let (Some(mut clock), Some(mut registry), Some(config), Some(roster)) = (
            object(&manager, "clock"),
            object(&manager, "registry"),
            object(&manager, "config"),
            object(&manager, "_roster"),
        ) else {
            return;
        };
        // The clock follows the tick it is driven at: a host that ticks this itself never advanced
        // the server's clock, and every joiner synced from tick 0.
        if flag(&manager, "is_server") {
            let at = whole(&clock, "tick").max(tick);
            put_whole(&mut clock, "tick", at);
        }
        let identities = net_tables::all(&mut registry);
        let simulating = net_tables::simulated(&mut registry, &identities);
        let table = registry.get("_changes");

        let input_started = usec();
        let hold = hold_ticks(&config, number(&config, "starved_input_hold_sec"));
        let Ok(roster) = roster.try_cast::<GSSimNetServerTick>() else {
            return;
        };
        roster.bind().take_inputs(manager.clone(), tick, hold);
        let step = 1.0 / number(&clock, "tick_rate");
        let started = usec();
        add(&mut manager, "_perf_server_ticks", 1);
        charge(
            &mut manager,
            &mut costs,
            "_perf_server_input_usec",
            "net.input",
            started - input_started,
        );

        // The list was taken before anything ran and a behaviour can change the world: a round
        // re-laying its map unregisters entities this walk would then simulate and send after
        // clients were told they were gone.
        roster
            .bind()
            .simulate(registry.clone(), simulating.to(), int(&table), tick, step);
        let check_started = usec();
        let identities = roster
            .bind()
            .still_registered(registry, identities.to(), int(&table));
        let period = net_tables::ticks_per_snapshot(&config);
        let simulated = usec();
        add(&mut manager, "_perf_server_sim_usec", simulated - started);
        charge(
            &mut manager,
            &mut costs,
            "_perf_server_check_usec",
            "net.check",
            simulated - check_started,
        );

        // Staggered: some peers every tick, each on its own phase.
        let share = if flag(&config, "stagger_snapshots") && period > 1 {
            (tick.rem_euclid(period), period)
        } else {
            let waited = whole(&manager, "_ticks_since_snapshot") + 1;
            let due = waited >= period;
            let left = if due { 0 } else { waited };
            put_whole(&mut manager, "_ticks_since_snapshot", left);
            if !due {
                return;
            }
            (-1, 1)
        };
        record_and_send(
            &mut manager,
            &mut costs,
            &identities,
            tick,
            share,
            simulated,
        );
    }

    /// `GSNetManager.client_tick` and `predict_tick`. Predicting before the clock is aligned makes
    /// inputs for ticks the server has already passed, every one of which is discarded.
    #[func]
    fn predict_tick(&self, mut manager: Gd<Object>, tick: i64, input: Variant) {
        crate::calls::hit("GSSimNetFrame.predict_tick");
        predict_now(&mut manager, tick, &input);
    }

    /// `GSNetManager.interpolate_frame`; [param alpha] below 0 is the clock's own.
    #[func]
    fn interpolate(&self, mut manager: Gd<Object>, alpha: f64) {
        crate::calls::hit("GSSimNetFrame.interpolate");
        interpolate_now(&mut manager, alpha);
    }

    /// `GSNetManager.flush_reconcile`: the replays waiting, unless they are held to a later frame.
    #[func]
    fn flush(&self, mut manager: Gd<Object>, free_usec: i64, most_usec: i64) {
        crate::calls::hit("GSSimNetFrame.flush");
        flush_waiting(&mut manager, free_usec, most_usec);
    }

    /// `GSNetManager._send_snapshots`. [param shared] is `GSNetIdentity.Authority.SHARED`.
    #[func]
    fn send_snapshots(
        &self,
        mut manager: Gd<Object>,
        tick: i64,
        identities: Variant,
        phase: i64,
        period: i64,
        shared: i64,
    ) {
        crate::calls::hit("GSSimNetFrame.send_snapshots");
        send_now(&mut manager, tick, &identities, (phase, period), shared);
    }

    /// `GSNetManager._ledger_apply`: what the core built for every peer, sent and counted.
    /// [param budget_script] and [param probe] are the `GSNetBudget` and `GSNetCostProbe` scripts.
    #[func]
    pub(crate) fn ledger_apply(
        &self,
        mut manager: Gd<Object>,
        result: Variant,
        context: Variant,
        mut budget_script: Gd<Object>,
        mut probe: Gd<Object>,
        unreliable: i64,
    ) {
        crate::calls::hit("GSSimNetFrame.ledger_apply");
        let (Some(config), Some(mut interest), Some(mut stats)) = (
            object(&manager, "config"),
            object(&manager, "interest"),
            object(&manager, "stats"),
        ) else {
            return;
        };
        let row = |i: i64| -> PackedInt64Array { at(&result, i).try_to().unwrap_or_default() };
        for edge in row(3).as_slice().as_chunks::<5>().0 {
            budget_script.call(
                "log_starving",
                &[
                    edge[0].to_variant(),
                    (edge[1] != 0).to_variant(),
                    edge[2].to_variant(),
                    edge[3].to_variant(),
                    config.get("per_client_budget"),
                    edge[4].to_variant(),
                ],
            );
        }
        let caps = row(4);
        if !caps.is_empty() {
            let cap = net_tables::entity_cap(&config);
            let pairs = caps.as_slice().as_chunks::<2>().0;
            net_interest::note_caps(&mut interest, pairs, cap, &context);
        }
        let totals = row(2);
        let totals = totals.as_slice();
        if totals.len() < 9 {
            return;
        }
        add(&mut manager, "snapshots_split", totals[0]);
        add(&mut manager, "unchanged_listed", totals[1]);
        add(&mut manager, "unchanged_bytes_saved", totals[2]);
        add(&mut manager, "input_leads_sent", totals[3]);
        if totals[4] >= 0 && !flag(&manager, "_warned_oversize") {
            manager.call(
                "_warn_oversize",
                &[totals[4].to_variant(), totals[5].to_variant()],
            );
        }
        let largest = whole(&manager, "largest_part_bytes").max(totals[6]);
        put_whole(&mut manager, "largest_part_bytes", largest);
        let to = row(0);
        if to.is_empty() {
            return;
        }
        crate::net_packets::sent(&mut stats, totals[7], to.len() as i64, totals[8]);
        let payloads = at(&result, 1);
        let send = manager.get("send_fn");
        for (i, peer) in to.as_slice().iter().enumerate() {
            let payload = at(&payloads, i as i64);
            if let Ok(bytes) = payload.try_to::<PackedByteArray>() {
                crate::gs_net::game_io::deliver(&send, *peer, bytes, unreliable);
            }
            let name = StringName::from("snapshot").to_variant();
            note_probe(&mut probe, &name, true, len(&payload));
        }
    }
}

/// Whether any peer gets this snapshot: one at all, or, staggered, one whose id falls on the phase.
fn peer_due(manager: &Gd<Object>, phase: i64, period: i64) -> bool {
    let peers = manager.get("_peers");
    if phase < 0 {
        return peers.booleanize();
    }
    period > 0 && (0..len(&peers)).any(|i| int(&at(&peers, i)).rem_euclid(period) == phase)
}
