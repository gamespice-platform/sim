//! The buffer half of `GSSimInterpolator`: what gs-net's `GSNetInterpolator` asks once per snapshot and once per frame.

use crate::interp::GSSimInterpolator;
use godot::classes::Time;
use godot::prelude::*;

use super::buffer::Settings;

#[godot_api(secondary)]
impl GSSimInterpolator {
    /// Starts the buffer at `snapshots` (`GSNetConfig.interpolation_buffer`).
    #[func]
    fn buffer_start(&mut self, snapshots: f64) {
        crate::calls::hit("GSSimInterpolator.buffer_start");
        self.buffer.start(snapshots);
    }

    /// The buffer's settings, in `GSNetConfig` order: adaptive, tick rate, ticks per snapshot, longest extrapolation
    /// (seconds), and the resume ease's longest gap and length.
    #[func]
    pub(crate) fn buffer_configure(
        &mut self,
        adaptive: bool,
        tick_rate: f64,
        ticks_per_snapshot: f64,
        max_extrapolation_sec: f64,
        ease_max: f64,
        ease_sec: f64,
    ) {
        crate::calls::hit("GSSimInterpolator.buffer_configure");
        self.buffer.settings = Settings {
            adaptive,
            tick_rate,
            ticks_per_snapshot,
            max_extrapolation_sec,
            ease_max,
            ease_sec,
        };
    }

    /// A snapshot arrived. Whether the drawn delay crossed a whole snapshot.
    #[func]
    pub(crate) fn note_arrival(&mut self) -> bool {
        crate::calls::hit("GSSimInterpolator.note_arrival");
        let now = Time::singleton().get_ticks_msec() as i64;
        self.buffer.arrival(now).is_some()
    }

    /// The snapshot of `tick` was read with the receive timeline at `received`. Returns as `note_arrival`.
    #[func]
    pub(crate) fn note_lateness(&mut self, tick: i64, received: i64) -> bool {
        crate::calls::hit("GSSimInterpolator.note_lateness");
        self.buffer.late(tick, received).is_some()
    }

    /// Moves the drawn delay toward its target by what `elapsed` seconds of frame allow.
    #[func]
    fn advance(&mut self, elapsed: f64) {
        crate::calls::hit("GSSimInterpolator.advance");
        self.buffer.advance(elapsed);
    }

    /// One frame: `advance`, then every identity drawn the delay behind `server_tick`. A negative `elapsed` leaves the
    /// delay where it is. Returns how many entities were sampled.
    #[func]
    pub(crate) fn frame(&mut self, identities: AnyArray, server_tick: f64, elapsed: f64) -> i64 {
        crate::calls::hit("GSSimInterpolator.frame");
        if elapsed >= 0.0 {
            self.buffer.advance(elapsed);
        }
        let s = self.buffer.settings;
        self.apply_all(
            identities,
            server_tick,
            server_tick - self.buffer.delay_ticks(),
            self.buffer.frame_elapsed,
            self.buffer.max_ticks(),
            s.ease_max,
            s.ease_sec,
        )
    }

    /// Draws one entity as `frame` does, without moving the delay.
    #[func]
    fn draw_one(&mut self, net_id: i64, behaviours: AnyArray, server_tick: f64) -> bool {
        crate::calls::hit("GSSimInterpolator.draw_one");
        let s = self.buffer.settings;
        self.apply(
            net_id,
            behaviours,
            server_tick,
            server_tick - self.buffer.delay_ticks(),
            self.buffer.frame_elapsed,
            self.buffer.max_ticks(),
            s.ease_max,
            s.ease_sec,
        )
    }

    /// The snapshot ticks around `render`, `(-1, -1)` before the oldest held.
    #[func]
    pub(crate) fn bracket_at(&self, render: f64) -> Vector2i {
        crate::calls::hit("GSSimInterpolator.bracket_at");
        let (older, newer) = self.buffer.bracket(render);
        Vector2i::new(older as i32, newer as i32)
    }

    #[func]
    fn delay_snapshots(&self) -> f64 {
        crate::calls::hit("GSSimInterpolator.delay_snapshots");
        self.buffer.delay
    }

    #[func]
    fn buffer_hold(&mut self, snapshots: f64) {
        crate::calls::hit("GSSimInterpolator.buffer_hold");
        self.buffer.delay = snapshots;
        self.buffer.target = snapshots;
    }

    #[func]
    pub(crate) fn delay_ticks(&self) -> f64 {
        crate::calls::hit("GSSimInterpolator.delay_ticks");
        self.buffer.delay_ticks()
    }

    #[func]
    fn delay_ms(&self) -> f64 {
        crate::calls::hit("GSSimInterpolator.delay_ms");
        self.buffer.delay_ms()
    }

    /// For a console: `[target delay, 95th percentile lateness in ticks, snapshots lost in the window, arrival interval
    /// ms, arrival jitter ms]`.
    #[func]
    fn buffer_state(&mut self) -> PackedFloat64Array {
        crate::calls::hit("GSSimInterpolator.buffer_state");
        let late = self.buffer.late_ticks();
        PackedFloat64Array::from([
            self.buffer.target,
            late,
            self.buffer.lost_in_window() as f64,
            self.buffer.interval_ms,
            self.buffer.jitter_ms,
        ])
    }
}

/// GameSpice Net's public interpolation calls. The caller owns the configuration and
/// the core, so an updated cvar takes effect on the next draw or snapshot.
#[cfg(feature = "net_core")]
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetInterpolatorHost {}

#[cfg(feature = "net_core")]
fn core(host: &Gd<Object>) -> Option<Gd<GSSimInterpolator>> {
    host.get("_native").try_to().ok()
}

#[cfg(feature = "net_core")]
fn configured(host: &Gd<Object>) -> Option<Gd<GSSimInterpolator>> {
    let config = crate::game_frame::obj(host, "config")?;
    super::batch_calls::match_interpolator(host, &config);
    core(host)
}

#[cfg(feature = "net_core")]
#[godot_api]
impl GSSimNetInterpolatorHost {
    #[func(gd_self)]
    fn note_arrival(this: Gd<Self>) {
        crate::net_say::note_timing(&mut this.upcast(), "note_arrival", &[]);
    }

    #[func(gd_self)]
    fn note_lateness(this: Gd<Self>, tick: i64, received_tick: i64) {
        crate::net_say::note_timing(
            &mut this.upcast(),
            "note_lateness",
            vslice![tick, received_tick],
        );
    }

    #[func(gd_self)]
    fn advance(this: Gd<Self>, elapsed_sec: f64) {
        if let Some(mut native) = configured(&this.upcast()) {
            native.bind_mut().advance(elapsed_sec);
        }
    }

    #[func(gd_self)]
    fn push(this: Gd<Self>, net_id: i64, tick: i64, values: AnyDictionary) {
        if let Some(mut native) = configured(&this.upcast()) {
            native
                .bind_mut()
                .push_values(net_id, tick, &crate::any_dict::read(values));
        }
    }

    #[func(gd_self)]
    fn apply(this: Gd<Self>, identity: Option<Gd<Object>>, server_tick: f64) {
        let Some(mut identity) = identity else { return };
        static IDENTITY: crate::stock::Stock =
            crate::stock::Stock::new("gs_net_identity.gd", &["is_predicted"]);
        let predicted = if IDENTITY.own(&identity) != 0 {
            identity.call("is_predicted", &[]).booleanize()
        } else {
            identity.get("predicted").booleanize()
        };
        if predicted {
            return;
        }
        if let Some(mut native) = configured(&this.upcast()) {
            native.bind_mut().draw_one(
                identity.get("net_id").to(),
                identity.get("behaviours").to(),
                server_tick,
            );
        }
    }

    #[func(gd_self)]
    fn draw_frame(this: Gd<Self>, identities: AnyArray, server_tick: f64, elapsed_sec: f64) {
        if let Some(mut native) = configured(&this.upcast()) {
            native
                .bind_mut()
                .frame(identities, server_tick, elapsed_sec);
        }
    }

    #[func(gd_self)]
    fn apply_frame(this: Gd<Self>, identities: AnyArray, server_tick: f64) {
        let mut host = this.upcast::<Object>();
        static DRAW: crate::stock::Stock =
            crate::stock::Stock::new("gs_net_interpolator.gd", &["draw_frame"]);
        if DRAW.own(&host) != 0 {
            host.call("draw_frame", vslice![identities, server_tick, -1.0]);
        } else if let Some(mut native) = configured(&host) {
            native.bind_mut().frame(identities, server_tick, -1.0);
        }
    }

    #[func(gd_self)]
    fn sample(this: Gd<Self>, net_id: i64, server_tick: f64) -> VarDictionary {
        let host = this.upcast::<Object>();
        let Some(config) = crate::game_frame::obj(&host, "config") else {
            return VarDictionary::new();
        };
        let Some(mut native) = core(&host) else {
            return VarDictionary::new();
        };
        let mut native = native.bind_mut();
        let render = server_tick - native.delay_ticks();
        let max_ticks = crate::game_frame::num(&config, "max_extrapolation_sec")
            * crate::game_frame::num(&config, "tick_rate");
        native.sample(net_id, render, max_ticks)
    }

    #[func(gd_self)]
    fn bind_mirror(
        this: Gd<Self>,
        behaviour: Gd<Object>,
        node: Gd<Node3D>,
        chain: PackedStringArray,
        pairs: AnyDictionary,
        position: StringName,
    ) -> bool {
        let Some(mut native) = core(&this.upcast()) else {
            return false;
        };
        native
            .bind_mut()
            .bind_mirror(behaviour, node, chain, pairs, position);
        true
    }

    #[func(gd_self)]
    fn forget(this: Gd<Self>, net_id: i64) {
        let host = this.upcast::<Object>();
        if let Some(mut native) = core(&host) {
            native.bind_mut().forget(net_id);
        }
        if let Some(batch) = crate::game_frame::obj(&host, "snapshot_batch")
            && let Ok(native) = batch
                .get("_native")
                .try_to::<Gd<crate::snapshot_batch::GSSimSnapshotBatch>>()
        {
            native.bind().forget(net_id);
        }
    }

    #[func(gd_self)]
    fn clear(this: Gd<Self>) {
        let host = this.upcast::<Object>();
        if let Some(mut native) = core(&host) {
            native.bind_mut().clear();
        }
        if let Some(batch) = crate::game_frame::obj(&host, "snapshot_batch")
            && let Ok(native) = batch
                .get("_native")
                .try_to::<Gd<crate::snapshot_batch::GSSimSnapshotBatch>>()
        {
            native.bind().clear();
        }
    }
    #[func(gd_self)]
    fn drawn_at(this: Gd<Self>, net_id: i64, property: StringName) -> Variant {
        let Some(mut native) = core(&this.upcast()) else {
            return Variant::nil();
        };
        native.bind_mut().drawn_at(net_id, property)
    }
    #[func(gd_self)]
    fn near_ids(
        this: Gd<Self>,
        net_ids: PackedInt64Array,
        property: StringName,
        at: Vector3,
        reach_sq: f64,
    ) -> PackedInt32Array {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().near_ids(net_ids, property, at, reach_sq)
    }
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn near_between(
        this: Gd<Self>,
        net_ids: PackedInt64Array,
        property: StringName,
        at: Vector3,
        near_sq: f64,
        reach_sq: f64,
        older: i64,
        newer: i64,
        render_tick: f64,
        #[opt(default = 0.0)] cut: f64,
    ) -> PackedFloat64Array {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().near_between(
            net_ids,
            property,
            at,
            near_sq,
            reach_sq,
            older,
            newer,
            render_tick,
            cut,
        )
    }
    #[func(gd_self)]
    fn value_at(
        this: Gd<Self>,
        net_id: i64,
        property: StringName,
        render_tick: f64,
        #[opt(default = 0.0)] cut: f64,
    ) -> Variant {
        let Some(native) = core(&this.upcast()) else {
            return Variant::nil();
        };
        native.bind().value_at(net_id, property, render_tick, cut)
    }
    #[func(gd_self)]
    fn value_between(
        this: Gd<Self>,
        net_id: i64,
        property: StringName,
        older_tick: i64,
        newer_tick: i64,
        render_tick: f64,
        #[opt(default = 0.0)] cut: f64,
    ) -> Variant {
        let Some(native) = core(&this.upcast()) else {
            return Variant::nil();
        };
        native
            .bind()
            .value_between(net_id, property, older_tick, newer_tick, render_tick, cut)
    }
    #[func(gd_self)]
    fn bracket_at(this: Gd<Self>, render_tick: f64) -> Vector2i {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().bracket_at(render_tick)
    }
    #[func(gd_self)]
    fn unbind_mirror(this: Gd<Self>, behaviour: Gd<Object>) {
        let Some(mut native) = core(&this.upcast()) else {
            return;
        };
        native.bind_mut().unbind_mirror(behaviour)
    }
    #[func(gd_self)]
    fn mirror_count(this: Gd<Self>) -> i64 {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().mirror_count()
    }
    #[func(gd_self)]
    fn hold_delay(this: Gd<Self>, snapshots: f64) {
        let Some(mut native) = core(&this.upcast()) else {
            return;
        };
        native.bind_mut().buffer_hold(snapshots)
    }
    #[func(gd_self)]
    fn delay_ticks(this: Gd<Self>) -> f64 {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().delay_ticks()
    }
    #[func(gd_self)]
    fn delay_ms(this: Gd<Self>) -> f64 {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().delay_ms()
    }
    #[func(gd_self)]
    fn delay_snapshots(this: Gd<Self>) -> f64 {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().delay_snapshots()
    }
    #[func(gd_self)]
    fn reset_counts(this: Gd<Self>) {
        let Some(mut native) = core(&this.upcast()) else {
            return;
        };
        native.bind_mut().reset_counts()
    }
    #[func(gd_self)]
    fn sample_count(this: Gd<Self>) -> i64 {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().sample_count()
    }
    #[func(gd_self)]
    fn settled_count(this: Gd<Self>) -> i64 {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().settled_count()
    }
    #[func(gd_self)]
    fn stall_count(this: Gd<Self>) -> i64 {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().stall_count()
    }
    #[func(gd_self)]
    fn extrapolation_count(this: Gd<Self>) -> i64 {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().extrapolation_count()
    }
    #[func(gd_self)]
    fn track_count(this: Gd<Self>) -> i64 {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().track_count()
    }
    #[func(gd_self)]
    fn newest_tick(this: Gd<Self>, net_id: i64) -> i64 {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().newest_tick(net_id)
    }
    #[func(gd_self)]
    fn track_samples(this: Gd<Self>, net_id: i64) -> VarArray {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native.bind().samples(net_id)
    }
    #[func(gd_self)]
    fn prune(this: Gd<Self>, live_ids: PackedInt64Array) {
        let Some(mut native) = core(&this.upcast()) else {
            return;
        };
        native.bind_mut().prune(live_ids)
    }
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn view_targets(
        this: Gd<Self>,
        net_ids: PackedInt64Array,
        bodies: PackedVector3Array,
        feet: PackedVector3Array,
        property: StringName,
        eye: Vector3,
        aim: Vector3,
        shot: PackedFloat64Array,
    ) -> VarArray {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native
            .bind()
            .view_targets(net_ids, bodies, feet, property, eye, aim, shot)
    }
    #[func(gd_self)]
    fn view_roster_targets(
        this: Gd<Self>,
        roster: Gd<crate::view_targets::GSSimViewRoster>,
        property: StringName,
        eye: Vector3,
        aim: Vector3,
        shot: PackedFloat64Array,
    ) -> VarArray {
        let Some(native) = core(&this.upcast()) else {
            return Default::default();
        };
        native
            .bind()
            .view_roster_targets(roster, property, eye, aim, shot)
    }
}

#[cfg(feature = "net_core")]
pub(crate) fn stock_interpolator(host: &Gd<Object>, hook: u32) -> Option<Gd<GSSimInterpolator>> {
    static INTERPOLATOR: crate::stock::Stock = crate::stock::Stock::new(
        "gs_net_interpolator.gd",
        &[
            "delay_ticks",
            "bracket_at",
            "view_roster_targets",
            "newest_tick",
            "value_at",
            "value_between",
        ],
    );
    if !INTERPOLATOR.extends(host) || INTERPOLATOR.own(host) & hook != 0 {
        return None;
    }
    core(host)
}
