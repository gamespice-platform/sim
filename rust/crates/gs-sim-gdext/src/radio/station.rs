//! The server runs its queue and clock independently of the clients' audio devices.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use crate::net_glue::{flag, whole};
use godot::classes::{INode, Node, RandomNumberGenerator};

static HOST: Stock = Stock::new("gs_radio_http.gd", &["poll"]);
static API: Stock = Stock::new("gs_radio_api.gd", &["update"]);
static STATION: Stock = Stock::new(
    "gs_radio_station.gd",
    &[
        "update",
        "now",
        "_end",
        "_advance",
        "_planned",
        "_bump",
        "peek_next",
        "now_playing",
    ],
);
static LIBRARY: Stock = Stock::new("gs_radio_library.gd", &["get_track", "has"]);
fn now(station: &mut Obj) -> f64 {
    if STATION.own(station) & 2 != 0 {
        return station.call("now", &[]).to();
    }
    let clock = station.get("clock").to::<Callable>();
    if clock.is_valid() {
        float(&clock.call(&[]))
    } else {
        Time::singleton().get_unix_time_from_system()
    }
}
fn track(station: &Obj, id: &GString) -> Option<VarDictionary> {
    let mut library = obj(station, "library")?;
    let hooks = LIBRARY.own(&library);
    if hooks & 2 != 0 && !library.call("has", vslice![*id]).booleanize() {
        return None;
    }
    if hooks & 1 != 0 {
        let row = library
            .call("get_track", vslice![*id])
            .to::<VarDictionary>();
        return (!row.is_empty()).then_some(row);
    }
    library
        .get("_tracks")
        .to::<VarDictionary>()
        .get(id)
        .and_then(|v| v.try_to().ok())
}

fn end(station: &mut Obj) -> f64 {
    if STATION.own(station) & 4 != 0 {
        return station.call("_end", &[]).to();
    }
    let current = station.get("_current").stringify();
    let span = track(station, &current)
        .and_then(|item| item.get("duration"))
        .map_or(0., |v| float(&v));
    num(station, "_started") + span
}

fn planned(station: &mut Obj) -> GString {
    if STATION.own(station) & 16 != 0 {
        return station.call("_planned", &[]).stringify();
    }
    let ids = station.get("playlist").to::<Array<GString>>();
    if ids.is_empty() {
        return GString::new();
    }
    let last = station.get("_last_list_id").stringify();
    let repeat = flag(station, "loop");
    if !flag(station, "shuffle") {
        let i = ids
            .iter_shared()
            .position(|id| id == last)
            .map_or(0, |i| i + 1);
        return if i < ids.len() {
            ids.at(i)
        } else if repeat {
            ids.at(0)
        } else {
            GString::new()
        };
    }
    let mut bag = station.get("_bag").to::<Array<GString>>();
    if bag.is_empty() && (repeat || !flag(station, "_bag_built")) {
        bag = ids.duplicate_shallow();
        let mut rng = station.get("_rng").to::<Gd<RandomNumberGenerator>>();
        for i in (1..bag.len()).rev() {
            let j = rng.randi_range(0, i as i32) as usize;
            let first = bag.at(i);
            bag.set(i, &bag.at(j));
            bag.set(j, &first);
        }
        if bag.len() > 1 && bag.at(0) == last {
            let first = bag.remove(0);
            bag.push(&first);
        }
        station.set("_bag", &bag.to_variant());
        station.set("_bag_built", &true.to_variant());
    }
    bag.get(0).unwrap_or_default()
}
fn queue(station: &Obj) -> Array<VarDictionary> {
    station.get("queue").to()
}
fn next(station: &mut Obj) -> GString {
    if STATION.own(station) & 64 != 0 {
        return station.call("peek_next", &[]).stringify();
    }
    let mut pending = queue(station);
    while !pending.is_empty() {
        let id = pending.at(0).at("id").stringify();
        if track(station, &id).is_some() {
            return id;
        }
        pending.remove(0);
    }
    planned(station)
}

fn rating(station: &Obj, id: &GString) -> VarDictionary {
    static RATINGS: Stock = Stock::new("gs_radio_station.gd", &["rating_of"]);
    if RATINGS.own(station) != 0 {
        return station.clone().call("rating_of", vslice![*id]).to();
    }
    let ratings = station
        .get("_ratings")
        .to::<VarDictionary>()
        .get(id)
        .and_then(|r| r.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let mut up = 0;
    let mut down = 0;
    for (_, score) in ratings.iter_shared() {
        let n = crate::net_glue::int(&score);
        if n > 0 {
            up += 1;
        } else if n < 0 {
            down += 1;
        }
    }
    vdict! {"up" => up,"down" => down,"score" => up-down}
}

fn playing(station: &mut Obj, at: f64) -> VarDictionary {
    if STATION.own(station) & 128 != 0 {
        return station.call("now_playing", vslice![at]).to();
    }
    let t = if at < 0. { now(station) } else { at };
    let mut out = vdict! {"running" => flag(station,"running"),"server_time" => t,"rev" => whole(station,"rev"),
    "shuffle" => flag(station,"shuffle"),"loop" => flag(station,"loop"),"queue_length" => queue(station).len() as i64};
    let id = station.get("_current").stringify();
    let Some(row) = track(station, &id).filter(|_| !id.is_empty()) else {
        out.set("id", "");
        return out;
    };
    out.set("id", &id);
    for key in ["title", "artist", "kind", "size", "sha256", "duration"] {
        out.set(key, &row.at(key));
    }
    out.set(
        "album",
        &row.get("album").unwrap_or_else(|| "".to_variant()),
    );
    out.set(
        "cover",
        row.get("cover").is_some_and(|v| !v.stringify().is_empty()),
    );
    let start = num(station, "_started");
    out.set("started_at", start);
    out.set("position", t - start);
    out.set("rating", &rating(station, &id));
    let id = next(station);
    if !id.is_empty()
        && let Some(n) = track(station, &id)
    {
        let mut following =
            vdict! {"id" => &id,"starts_in" => end(station)+num(station,"gap_sec")-t};
        for key in ["title", "artist", "kind", "size", "sha256", "duration"] {
            following.set(key, &n.at(key));
        }
        out.set("next", &following);
    }
    out
}

fn advance(station: &mut Obj, start: f64) {
    let hooks = STATION.own(station);
    if hooks & 8 != 0 {
        station.call("_advance", vslice![start]);
        return;
    }
    let mut id = GString::new();
    let mut pending = queue(station);
    while !pending.is_empty() {
        let wanted = pending.remove(0).at("id").stringify();
        if track(station, &wanted).is_some() {
            id = wanted;
            station.emit_signal("queue_changed", &[]);
            station.call("_persist", &[]);
            break;
        }
    }
    if id.is_empty() {
        id = planned(station);
        if !id.is_empty() {
            let mut bag = station.get("_bag").to::<Array<GString>>();
            if flag(station, "shuffle") && !bag.is_empty() {
                bag.remove(0);
            }
            station.set("_last_list_id", &id.to_variant());
        }
    }
    station.set("_current", &id.to_variant());
    station.set("_started", &start.to_variant());
    if hooks & 32 != 0 {
        station.call("_bump", &[]);
    } else {
        let rev_now = (whole(station, "rev") + 1).to_variant();
        station.set("rev", &rev_now);
    }
    if id.is_empty() {
        station.set("running", &false.to_variant());
    }
    let status = playing(station, -1.);
    station.emit_signal("track_changed", vslice![status]);
}

fn update(station: &mut Obj) -> bool {
    if STATION.own(station) & 1 != 0 {
        return station.call("update", &[]).booleanize();
    }
    if !flag(station, "running") {
        return false;
    }
    let t = now(station);
    if station.get("_current").stringify().is_empty() {
        advance(station, t);
        return !station.get("_current").stringify().is_empty();
    }
    let mut changed = false;
    for _ in 0..64 {
        if station.get("_current").stringify().is_empty() {
            return changed;
        }
        let finish = end(station);
        if t < finish {
            return changed;
        }
        advance(station, finish + num(station, "gap_sec"));
        changed = true;
    }
    if !station.get("_current").stringify().is_empty() && t >= end(station) {
        advance(station, t);
    }
    changed
}

fn poll(host: &mut Obj) {
    if HOST.own(host) != 0 {
        host.call("poll", &[]);
        return;
    }
    static HTTP: Stock = Stock::new("gs_http_server.gd", &["poll"]);
    if let Some(mut server) = obj(host, "server") {
        if HTTP.own(&server) != 0 {
            server.call("poll", &[]);
        } else {
            crate::gs_net::game_runtime::http::poll(&mut server);
        }
    }
    if let Some(mut api) = obj(host, "api") {
        if API.own(&api) != 0 {
            api.call("update", &[]);
        } else if let Some(mut station) = obj(&api, "station") {
            update(&mut station);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTmcRadio {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimTmcRadio {
    fn process(&mut self, _delta: f64) {
        let host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if let Some(mut http) = obj(&host, "http") {
            poll(&mut http);
        }
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimRadioStation {}
#[godot_api]
impl GSSimRadioStation {
    #[func(gd_self)]
    fn update(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "update");
        update(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _advance(this: Gd<Self>, start_at: f64) {
        let _entered = crate::stock::entered(&this, "_advance");
        advance(&mut this.upcast(), start_at);
    }
    #[func(gd_self)]
    fn _end(this: Gd<Self>) -> f64 {
        let _entered = crate::stock::entered(&this, "_end");
        end(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _planned(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "_planned");
        planned(&mut this.upcast())
    }
    #[func(gd_self)]
    fn peek_next(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "peek_next");
        next(&mut this.upcast())
    }
    #[func(gd_self)]
    fn now_playing(this: Gd<Self>, #[opt(default=-1.0)] at: f64) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "now_playing");
        playing(&mut this.upcast(), at)
    }
}
