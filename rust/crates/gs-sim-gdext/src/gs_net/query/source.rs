//! Snapshot revision and section selection are shared between DQP, WebSocket and A2S.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
static SOURCE: Stock = Stock::new(
    "gs_query_source.gd",
    &[
        "snapshot",
        "note_query",
        "sign",
        "_config",
        "_build",
        "_stamp_revision",
        "_build_players",
        "_build_rules",
    ],
);
static SNAP: Stock = Stock::new(
    "gs_query_snapshot.gd",
    &["to_dict", "to_unchanged_dict", "has_section", "section"],
);
static STATS: Stock = Stock::new("gs_query_stats.gd", &["note_query"]);
const SECTIONS: [&str; 10] = [
    "info",
    "players",
    "rules",
    "game",
    "teams",
    "rotation",
    "perf",
    "build",
    "stats",
    "player_stats",
];

fn config(source: &mut Obj) -> Option<Obj> {
    if SOURCE.own(source) & 8 != 0 {
        return source.call("_config", &[]).try_to().ok();
    }
    obj(source, "server").and_then(|server| obj(&server, "config"))
}
fn cached(source: &mut Obj, force: bool) -> Option<Obj> {
    let now = millis();
    let span = config(source).map_or(0, |c| (num(&c, "query_cache_sec").max(0.) * 1000.) as i64);
    if !force
        && now - number(source, "_built_ms") < span
        && let Some(snapshot) = obj(source, "_snapshot")
    {
        return Some(snapshot);
    }
    let snapshot = if SOURCE.own(source) & 16 != 0 {
        source.call("_build", &[]).try_to::<Obj>().ok()?
    } else {
        build(source)?
    };
    source.set("_snapshot", &snapshot.to_variant());
    source.set("_built_ms", &now.to_variant());
    source.emit_signal("snapshot_rebuilt", &[snapshot.to_variant()]);
    Some(snapshot)
}
pub(super) fn snapshot(host: &Obj) -> Option<Obj> {
    let mut source = obj(host, "source")?;
    if !SOURCE.extends(&source) || SOURCE.own(&source) & 1 != 0 {
        return source.call("snapshot", &[]).try_to().ok();
    }
    cached(&mut source, false)
}
fn count(source: &Obj) {
    let Some(mut stats) = obj(source, "stats") else {
        return;
    };
    if !STATS.extends(&stats) || STATS.own(&stats) != 0 {
        stats.call("note_query", &[]);
    } else {
        bump(&mut stats, "_queries_answered");
    }
}
pub(super) fn note(host: &Obj) {
    let Some(mut source) = obj(host, "source") else {
        return;
    };
    if !SOURCE.extends(&source) || SOURCE.own(&source) & 2 != 0 {
        source.call("note_query", &[]);
    } else {
        count(&source);
    }
}
fn stamp(source: &mut Obj, body: VarDictionary) -> VarDictionary {
    let Some(config) = config(source) else {
        return body;
    };
    let secret = config.get("query_secret").to::<GString>();
    admission::sign(&secret, body)
}
fn unchanged(snap: &Obj) -> VarDictionary {
    vdict! {"rev"=>&snap.get("rev"),"etag"=>&snap.get("etag"),"ts"=>&snap.get("built_at"),"unchanged"=>true}
}
fn requested(snap: &mut Obj, mut sections: PackedStringArray) -> VarDictionary {
    if sections.is_empty() {
        sections.push(&GString::from("info"));
    }
    let hooks = SNAP.own(snap);
    let mut body = VarDictionary::new();
    let mut unknown = VarArray::new();
    for name in sections.as_slice() {
        let field = name.to_string();
        let known = if hooks & 4 != 0 {
            snap.call("has_section", vslice![*name]).booleanize()
        } else {
            SECTIONS.contains(&field.as_str())
        };
        if !known {
            unknown.push(&name.to_variant());
            continue;
        }
        let data = if hooks & 8 != 0 {
            snap.call("section", vslice![*name])
        } else {
            snap.get(field.as_str())
        };
        body.set(name, &data);
    }
    let mut out = vdict! {"rev"=>&snap.get("rev"),"etag"=>&snap.get("etag"),"ts"=>&snap.get("built_at"),"sections"=>&body};
    if !unknown.is_empty() {
        out.set("unknown", &unknown);
    }
    let truncated = snap.get("truncated").to::<PackedStringArray>();
    if !truncated.is_empty() {
        let mut list = VarArray::new();
        for name in truncated.as_slice() {
            list.push(&name.to_variant());
        }
        out.set("truncated", &list);
    }
    out
}
pub(super) fn sections(request: &VarDictionary) -> PackedStringArray {
    let mut out = PackedStringArray::new();
    if let Some(list) = request
        .get("sections")
        .and_then(|v| v.try_to::<AnyArray>().ok())
    {
        for value in list.iter_shared() {
            let name = value.stringify();
            if !out.as_slice().contains(&name) {
                out.push(&name);
            }
            if out.len() >= 16 {
                break;
            }
        }
    }
    if out.is_empty() {
        out.push(&GString::from("info"));
    }
    out
}
pub(super) fn body(
    host: &mut Obj,
    request: &VarDictionary,
    sections: PackedStringArray,
) -> VarDictionary {
    let (Some(mut snap), Some(mut source)) = (snapshot(host), obj(host, "source")) else {
        return VarDictionary::new();
    };
    let rev = request.get("if_rev").map_or(0, |v| float(&v) as i64);
    let hooks = SNAP.own(&snap);
    let body = if rev > 0 && rev == number(&snap, "rev") {
        bump(host, "_unchanged");
        if hooks & 2 != 0 {
            snap.call("to_unchanged_dict", &[]).to()
        } else {
            unchanged(&snap)
        }
    } else if hooks & 1 != 0 {
        snap.call("to_dict", vslice![sections]).to()
    } else {
        requested(&mut snap, sections)
    };
    if SOURCE.own(&source) & 4 != 0 {
        source.call("sign", vslice![body]).to()
    } else {
        stamp(&mut source, body)
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimQuerySource {
    base: Base<Node>,
}
#[godot_api]
impl GSSimQuerySource {
    #[func(gd_self)]
    fn _build(this: Gd<Self>) -> Option<Obj> {
        build(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _stamp_revision(this: Gd<Self>, mut snap: Obj) {
        revision(&mut this.upcast(), &mut snap);
    }
    #[func(gd_self)]
    fn _build_players(this: Gd<Self>, mut snap: Obj) -> VarArray {
        players(&mut this.upcast(), &mut snap)
    }
    #[func(gd_self)]
    fn _build_rules(this: Gd<Self>) -> VarDictionary {
        rules(&mut this.upcast())
    }
    #[func(gd_self)]
    fn snapshot(this: Gd<Self>, #[opt(default = false)] force: bool) -> Option<Obj> {
        cached(&mut this.upcast(), force)
    }
    #[func(gd_self)]
    fn note_query(this: Gd<Self>) {
        count(&this.upcast());
    }
    #[func(gd_self)]
    fn sign(this: Gd<Self>, body: VarDictionary) -> VarDictionary {
        stamp(&mut this.upcast(), body)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimQuerySnapshot {}
#[godot_api]
impl GSSimQuerySnapshot {
    #[func(gd_self)]
    fn to_dict(
        this: Gd<Self>,
        #[opt(default=&PackedStringArray::new())] sections: PackedStringArray,
    ) -> VarDictionary {
        requested(&mut this.upcast(), sections)
    }
    #[func(gd_self)]
    fn to_unchanged_dict(this: Gd<Self>) -> VarDictionary {
        unchanged(&this.upcast())
    }
}

fn revision(source: &mut Obj, snap: &mut Obj) {
    let mut info = snap
        .get("info")
        .call("duplicate", vslice![true])
        .to::<VarDictionary>();
    info.remove("uptime");
    let mut players = VarArray::new();
    for row in snap.get("players").to::<AnyArray>().iter_shared() {
        let mut player = row.call("duplicate", vslice![true]).to::<VarDictionary>();
        player.remove("duration");
        player.remove("ping");
        players.push(&player.to_variant());
    }
    let mut stable = vdict! {"info"=>&info,"players"=>&players};
    for section in [
        "rules",
        "game",
        "teams",
        "rotation",
        "build",
        "stats",
        "player_stats",
    ] {
        stable.set(section, &snap.get(section));
    }
    let digest = godot::classes::Json::stringify(&stable.to_variant())
        .to_variant()
        .call("sha256_text", &[]);
    if source.get("_last_etag") != digest {
        bump(source, "_rev");
        source.set("_last_etag", &digest);
    }
    snap.set("rev", &source.get("_rev"));
    snap.set("etag", &digest);
}
fn players(source: &mut Obj, snap: &mut Obj) -> VarArray {
    let mut out = VarArray::new();
    let (Some(mut server), Some(config)) = (obj(source, "server"), config(source)) else {
        return out;
    };
    let detail = source.call("player_detail", &[]).stringify().to_string();
    if matches!(detail.as_str(), "none" | "count") {
        return out;
    }
    let cap = number(&config, "query_max_players_listed").max(1) as usize;
    static SERVER: Stock = Stock::new("gs_server.gd", &["playing_sessions", "sessions"]);
    static SESSION: Stock = Stock::new(
        "gs_client_session.gd",
        &["is_playing", "connected_seconds", "state_name"],
    );
    let hooks = SERVER.own(&server);
    let custom = hooks != 0 || !SERVER.extends(&server);
    let rows = if custom {
        server
            .call("playing_sessions", &[])
            .to::<AnyArray>()
            .iter_shared()
            .collect::<Vec<_>>()
    } else {
        server
            .get("_sessions")
            .to::<VarDictionary>()
            .values_array()
            .iter_shared()
            .collect::<Vec<_>>()
    };
    let now = Time::singleton().get_unix_time_from_system() as i64;
    for row in rows {
        let Ok(mut session) = row.try_to::<Obj>() else {
            continue;
        };
        let hooks = SESSION.own(&session);
        if !custom {
            let playing = if hooks & 1 != 0 {
                session.call("is_playing", &[]).booleanize()
            } else {
                number(&session, "state") == 4
            };
            if !playing {
                continue;
            }
        }
        if out.len() >= cap {
            snap.call("mark_truncated", vslice!["players"]);
            break;
        }
        let seconds = if hooks & 2 != 0 {
            session.call("connected_seconds", &[]).to()
        } else {
            now - number(&session, "connected_at")
        };
        let mut entry = vdict! {"name"=>&session.get("display_name"),"score"=>&session.get("score"),"duration"=>seconds};
        if detail == "full" {
            entry.set("userid", &session.get("userid"));
            entry.set("ping", &session.get("ping_ms"));
            entry.set("bot", false);
            let state = if hooks & 4 != 0 {
                session.call("state_name", &[]).call("to_lower", &[])
            } else {
                "spawned".to_variant()
            };
            entry.set("state", &state);
        }
        out.push(&entry.to_variant());
    }
    out
}
fn rules(source: &mut Obj) -> VarDictionary {
    let mut out = VarDictionary::new();
    let (Some(config), Some(mut console)) = (
        config(source),
        obj(source, "server").and_then(|server| obj(&server, "console")),
    ) else {
        return out;
    };
    if !config.get("query_rules").booleanize() {
        return out;
    }
    let extra = config.get("query_extra_rules");
    let names = console.call("cvar_names", &[]);
    for i in 0..names.call("size", &[]).to::<i64>() {
        let name = names.call("get", &[i.to_variant()]);
        let Ok(mut cvar) = console
            .call("find_cvar", std::slice::from_ref(&name))
            .try_to::<Obj>()
        else {
            continue;
        };
        static CVAR: Stock = Stock::new("gs_convar.gd", &["has_flag", "get_string"]);
        let hooks = CVAR.own(&cvar);
        let flags = number(&cvar, "flags");
        let has = |bit: i64| {
            if hooks & 1 != 0 {
                cvar.clone()
                    .call("has_flag", &[bit.to_variant()])
                    .booleanize()
            } else {
                flags & bit != 0
            }
        };
        if has(16) || has(128) {
            continue;
        }
        if !extra.call("has", &[cvar.get("name")]).booleanize() && !has(8) && !has(4) {
            continue;
        }
        let text = if hooks & 2 != 0 {
            cvar.call("get_string", &[])
        } else {
            cvar.get("_value")
        };
        out.set(&name, &text);
    }
    out
}
fn build(source: &mut Obj) -> Option<Obj> {
    let mut snap = obj(source, "_snapshot_type")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    let hooks = SOURCE.own(source);
    snap.set("info", &source.call("_build_info", &[]));
    let playing = if hooks & 64 != 0 {
        source.call("_build_players", vslice![snap])
    } else {
        players(source, &mut snap).to_variant()
    };
    snap.set("players", &playing);
    let vars = if hooks & 128 != 0 {
        source.call("_build_rules", &[])
    } else {
        rules(source).to_variant()
    };
    snap.set("rules", &vars);
    for (name, method) in [
        ("teams", "_build_teams"),
        ("rotation", "_build_rotation"),
        ("perf", "_build_perf"),
        ("build", "_build_build"),
    ] {
        snap.set(name, &source.call(method, &[]));
    }
    if let Some(mut stats) = obj(source, "stats") {
        let stats_now = stats.call("build_stats", vslice![snap]);
        snap.set("stats", &stats_now);
        let player_stats = stats.call("build_player_stats", vslice![snap]);
        snap.set("player_stats", &player_stats);
    }
    for value in source.get("_providers").to::<AnyArray>().iter_shared() {
        let Ok(mut provider) = value.try_to::<Obj>() else {
            continue;
        };
        if provider.has_method("_contribute") {
            provider.call("_contribute", vslice![snap]);
        } else if provider.has_method("contribute") {
            provider.call("contribute", vslice![snap]);
        }
    }
    if hooks & 32 != 0 {
        source.call("_stamp_revision", vslice![snap]);
    } else {
        revision(source, &mut snap);
    }
    Some(snap)
}
