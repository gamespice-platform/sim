//! Live network and frame statistics. A long frame closes one bucket.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod clock;
mod paint;
use crate::{
    game_frame::{float, num, obj},
    stat_graph::GSSimStatGraph,
    stock::Stock,
};
use clock::GSSimMenuFrameClock;
use godot::{
    classes::{Control, IControl, RenderingServer, Time, rendering_server::RenderingInfo},
    prelude::*,
};
type Obj = Gd<Object>;
type Graph = Gd<GSSimStatGraph>;
fn int(o: &Obj, key: &str) -> i64 {
    o.get(key).try_to().unwrap_or_default()
}
fn flag(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}
fn set(o: &mut Obj, key: &str, value: impl ToGodot) {
    o.set(key, &value.to_variant())
}
fn dict(o: &Obj, key: &str) -> VarDictionary {
    crate::any_dict::element(&o.get(key))
}
fn graph(o: &Obj) -> Option<Graph> {
    o.get("_graph").try_to().ok()
}
fn now() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

#[derive(GodotClass)]
#[class(base=Control,init)]
pub struct GSSimMenuNetStatNode {
    base: Base<Control>,
}
#[godot_api]
impl IControl for GSSimMenuNetStatNode {
    fn process(&mut self, _delta: f64) {
        let mut panel = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let mut o = panel.clone().upcast::<Object>();
        if int(&o, "level") == 0 {
            return;
        }
        let time = now();
        let period = (num(&o, "bucket_sec") * 1e6) as i64;
        let due = int(&o, "_bucket_due");
        if due == 0 {
            set(&mut o, "_bucket_due", time + period);
            return;
        }
        if time < due {
            return;
        }
        set(
            &mut o,
            "_bucket_due",
            if time < due + period * 4 {
                due + period
            } else {
                time + period
            },
        );
        let meter = source(&mut panel);
        push(&mut panel, meter);
        panel.queue_redraw();
    }
    fn draw(&mut self) {
        let mut panel = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        if int(&panel.clone().upcast(), "level") != 0 {
            paint::draw(&mut panel);
        }
    }
}

#[godot_api]
impl GSSimMenuNetStatNode {
    #[func(gd_self)]
    fn stock_frame(this: Gd<Self>, wall: i64, physics: i64, script: i64, render: i64, _steps: i64) {
        let mut o = this.upcast::<Object>();
        let worst = o
            .get("_bucket_worst")
            .try_to::<PackedInt32Array>()
            .unwrap_or_default();
        if wall > worst.get(0).unwrap_or_default() as i64 {
            set(
                &mut o,
                "_bucket_worst",
                PackedInt32Array::from([wall as i32, physics as i32, script as i32, render as i32]),
            );
        }
    }
    #[func(gd_self)]
    fn stock_push(this: Gd<Self>, meter: Option<Obj>) {
        push(&mut this.upcast(), meter)
    }
    #[func(gd_self)]
    fn stock_paint(this: Gd<Self>) {
        paint::draw(&mut this.upcast())
    }
}

fn source(panel: &mut Gd<Control>) -> Option<Obj> {
    static PANEL: Stock = Stock::new("gs_menu_net_stat.gd", &["sample_source"]);
    if PANEL.own(panel) != 0 {
        return panel.call("sample_source", &[]).try_to().ok();
    }
    if let Ok(cb) = panel.get("source").try_to::<Callable>()
        && cb.is_valid()
    {
        return cb.call(&[]).try_to().ok();
    }
    if !panel.is_inside_tree() {
        return None;
    }
    let peer = panel.get_multiplayer()?.get_multiplayer_peer()?;
    peer.is_class("GSSimMeteredPeer").then(|| peer.upcast())
}
fn transport(meter: &mut Obj) -> (GString, VarDictionary, f64) {
    static METER: Stock = Stock::new(
        "gs_metered_peer.gd",
        &["transport_name", "rtt", "transport_stats"],
    );
    if METER.extends(meter) && METER.own(meter) != 0
        || !meter.is_class("GSSimMeteredPeer") && !METER.extends(meter)
    {
        let name = meter.call("transport_name", &[]).stringify();
        let link = crate::any_dict::element(&meter.call("transport_stats", &[]));
        let rtt = float(&meter.call("rtt", &[]));
        return (name, link, rtt);
    }
    let Some(mut peer) = obj(meter, "inner") else {
        return (GString::new(), VarDictionary::new(), num(meter, "rtt_ms"));
    };
    let name = peer.get_class().to_string();
    let name = if name.starts_with("ENet") {
        "enet"
    } else if name.starts_with("WebSocket") {
        "websocket"
    } else {
        &name
    };
    let mut info = VarDictionary::new();
    if peer.has_method("get_peer")
        && let Ok(mut link) = peer.call("get_peer", vslice![1i64]).try_to::<Obj>()
    {
        if link.has_method("get_statistic") {
            let mut read = |id: i64| float(&link.call("get_statistic", vslice![id]));
            info.set("rtt_ms", read(3));
            info.set("rtt_var_ms", read(4));
            info.set("loss", (read(0) / 65536.).clamp(0., 1.));
            info.set("throttle", (read(7) / 32.).clamp(0., 1.));
        } else if link.has_method("get_current_outbound_buffered_amount") {
            info.set(
                "queued",
                &link.call("get_current_outbound_buffered_amount", &[]),
            );
        }
    }
    let time = float(&info.get_or_nil("rtt_ms"));
    (
        GString::from(name),
        info,
        if time > 0. {
            time
        } else {
            num(meter, "rtt_ms")
        },
    )
}

fn difference(current: &PackedInt64Array, base: &Variant) -> PackedInt64Array {
    let base = base.try_to::<PackedInt64Array>().unwrap_or_default();
    current
        .as_slice()
        .iter()
        .enumerate()
        .map(|(i, v)| (*v - base.get(i).unwrap_or_default()).max(0))
        .collect()
}

fn push(panel: &mut Gd<Control>, mut meter: Option<Obj>) {
    let mut o = panel.clone().upcast::<Object>();
    let worst = o
        .get("_bucket_worst")
        .try_to::<PackedInt32Array>()
        .unwrap_or_default();
    set(&mut o, "_bucket_worst", PackedInt32Array::from([0; 4]));
    let mut buckets = o
        .get("_buckets")
        .try_to::<Array<VarDictionary>>()
        .unwrap_or_default();
    let same = meter.to_variant() == o.get("_meter");
    let mut arrived = PackedInt64Array::new();
    let mut departed = PackedInt64Array::new();
    let (mut pin, mut pout) = (0, 0);
    let mut rtt = -1.;
    let mut fresh = false;
    let mut link = VarDictionary::new();
    let mut name = GString::new();
    let mut ping = -1.;
    if !same {
        o.set("_meter", &meter.to_variant());
    }
    if let Some(m) = meter.as_mut() {
        let incoming = m
            .get("bytes_in_by_channel")
            .try_to::<PackedInt64Array>()
            .unwrap_or_default();
        let outgoing = m
            .get("bytes_out_by_channel")
            .try_to::<PackedInt64Array>()
            .unwrap_or_default();
        let (p, q) = (int(m, "packets_in"), int(m, "packets_out"));
        (name, link, ping) = transport(m);
        if same {
            arrived = difference(&incoming, &o.get("_base_in"));
            departed = difference(&outgoing, &o.get("_base_out"));
            pin = p - int(&o, "_base_pin");
            pout = q - int(&o, "_base_pout");
            rtt = ping;
            let previous = buckets
                .get(buckets.len().wrapping_sub(1))
                .map_or(-1., |row| float(&row.get_or_nil("rtt")));
            fresh = rtt >= 0. && (rtt - previous).abs() > 0.00001f64.max(rtt.abs() * 0.00001);
        }
        set(&mut o, "_base_in", incoming.clone());
        set(&mut o, "_base_out", outgoing.clone());
        set(&mut o, "_base_pin", p);
        set(&mut o, "_base_pout", q);
    }
    let bucket = vdict! {"in" => &arrived,"out" => &departed,"pin" => pin,"pout" => pout,"frame_ms" => worst.get(0).unwrap_or_default() as f64/1000.,"parts" => &worst,"rtt" => rtt,"fresh" => fresh};
    buckets.push(&bucket);
    let capacity = int(&o, "_capacity").max(1);
    while buckets.len() > capacity as usize {
        buckets.pop_front();
    }
    let Some(mut graph) = graph(&o) else {
        return;
    };
    let period = num(&o, "bucket_sec");
    let window = ((1. / period).round() as i64).clamp(1, buckets.len() as i64);
    let sums = {
        let mut graph = graph.bind_mut();
        graph.push(
            arrived,
            departed,
            Vector2i::new(pin as i32, pout as i32),
            worst,
            rtt,
            fresh,
            capacity,
        );
        graph.figures(window, period)
    };
    let seconds = window as f64 * period;
    let clock = o
        .get("frames")
        .try_to::<Gd<GSSimMenuFrameClock>>()
        .map(|mut clock| clock.bind_mut().summary(1.))
        .unwrap_or_default();
    let rs = RenderingServer::singleton();
    let mut f = vdict! {"connected" => meter.is_some(),"fps" => &clock.get_or_nil("fps"),"frame_ms" => &clock.get_or_nil("mean_ms"),
    "clock" => &clock,"draw_calls" => rs.get_rendering_info(RenderingInfo::TOTAL_DRAW_CALLS_IN_FRAME) as i64,
    "objects" => rs.get_rendering_info(RenderingInfo::TOTAL_OBJECTS_IN_FRAME) as i64,
    "primitives" => rs.get_rendering_info(RenderingInfo::TOTAL_PRIMITIVES_IN_FRAME) as i64,
    "pixels_3d" => pixels(panel),"in_rate" => sums[0]/seconds,"out_rate" => sums[1]/seconds,
    "in_pps" => sums[2]/seconds,"out_pps" => sums[3]/seconds};
    prediction(&mut o, &mut f);
    if let Some(m) = meter.as_ref() {
        f.set("transport", &name);
        f.set("rtt", ping);
        f.set(
            "jitter",
            link.get("rtt_var_ms")
                .map_or_else(|| num(m, "rtt_jitter_ms"), |v| float(&v)),
        );
        f.set("link", &link);
        f.set("remote", &m.get("remote"));
        f.set("largest", int(m, "largest_in"));
    }
    let changed = dict(&o, "_fig").get_or_nil("connected").booleanize() != meter.is_some();
    set(&mut o, "_fig", f);
    if changed {
        o.call("_relayout", &[]);
    }
    for (field, index, headroom, minimum) in [
        ("_in_scale", 4, 1.6, 1024.),
        ("_out_scale", 5, 1.6, 512.),
        ("_rtt_scale", 6, 1.2, 50.),
    ] {
        let target = nice((sums[index] * headroom).max(minimum));
        let current = num(&o, field);
        set(
            &mut o,
            field,
            if target >= current {
                target
            } else {
                current + (target - current) * 0.04
            },
        );
    }
}

fn nice(val: f64) -> f64 {
    let p = 10f64.powf(val.max(1.).log10().floor());
    [1., 2., 5., 10.]
        .into_iter()
        .map(|k| k * p)
        .find(|n| val <= *n)
        .unwrap_or(10. * p)
}

fn pixels(panel: &Gd<Control>) -> i64 {
    let Some(view) = panel.get_viewport() else {
        return 0;
    };
    let size = view.get_window().map_or_else(
        || view.get_visible_rect().size,
        |window| {
            let size = window.get_size();
            Vector2::new(size.x as f32, size.y as f32)
        },
    );
    let scale = view.get_scaling_3d_scale();
    (size.x * scale * size.y * scale) as i64
}

fn manager(o: &mut Obj) -> Option<Obj> {
    static PANEL: Stock = Stock::new("gs_menu_net_stat.gd", &["net_manager"]);
    if PANEL.own(o) != 0 {
        return o.call("net_manager", &[]).try_to().ok();
    }
    if let Ok(cb) = o.get("net_source").try_to::<Callable>()
        && cb.is_valid()
    {
        return cb.call(&[]).try_to().ok();
    }
    let registry = obj(o, "_registry")?;
    let mut managers: Vec<_> = dict(&registry, "_services")
        .iter_shared()
        .filter_map(|(key, v)| {
            let name = key.stringify().to_string();
            if !name.starts_with("gs_net_manager") {
                return None;
            }
            let engine = v.try_to::<Obj>().ok()?;
            (engine.is_instance_valid()
                && engine.has_method("perf_counters")
                && !flag(&engine, "is_server"))
            .then_some((name, engine))
        })
        .collect();
    managers.sort_by(|a, b| a.0.cmp(&b.0));
    managers.into_iter().next().map(|(_, o)| o)
}

fn counters(manager: &mut Obj) -> VarDictionary {
    static NET: Stock = Stock::new("gs_net_manager.gd", &["perf_counters"]);
    if !NET.extends(manager) || NET.own(manager) != 0 {
        return crate::any_dict::element(&manager.call("perf_counters", &[]));
    }
    let mut row = VarDictionary::new();
    for key in [
        "snapshots",
        "snapshot_usec",
        "reconciles",
        "reconcile_usec",
        "replayed_ticks",
        "predict_usec",
    ] {
        row.set(key, int(manager, &format!("_perf_{key}")));
    }
    #[cfg(feature = "net_core")]
    let lead = obj(manager, "clock").map_or(0, |clock| {
        crate::net_clock_frame::input_tick(&clock) - crate::net_clock_frame::received(&clock)
    });
    #[cfg(not(feature = "net_core"))]
    let lead = 0i64;
    row.set("lead_ticks", lead);
    row
}

fn prediction(o: &mut Obj, fig: &mut VarDictionary) {
    let mut marks = o.get("_net_marks").try_to::<VarArray>().unwrap_or_default();
    let Some(mut m) = (int(o, "level") >= 3).then(|| manager(o)).flatten() else {
        marks.clear();
        return;
    };
    let current = counters(&mut m);
    let time = now();
    marks.push(&varray![time, &current].to_variant());
    while marks.len() > 2 && marks.at(1).to::<VarArray>().at(0).to::<i64>() <= time - 1_000_000 {
        marks.pop_front();
    }
    let then = marks.at(0).to::<VarArray>();
    let seconds = (time - then.at(0).to::<i64>()) as f64 / 1e6;
    if seconds <= 0. {
        return;
    }
    let earlier = then.at(1).to::<VarDictionary>();
    let per =
        |key: &str| (float(&current.get_or_nil(key)) - float(&earlier.get_or_nil(key))) / seconds;
    fig.set("net",&vdict!{"snapshots" => per("snapshots"),"snapshot_ms" => per("snapshot_usec")/1000.,
        "reconciles" => per("reconciles"),"reconcile_ms" => per("reconcile_usec")/1000.,
        "replayed" => per("replayed_ticks"),"predict_ms" => per("predict_usec")/1000.,"lead" => &current.get_or_nil("lead_ticks")});
}
