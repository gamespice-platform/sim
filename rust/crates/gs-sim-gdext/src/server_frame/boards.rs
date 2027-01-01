//! Scoreboard row ownership, wire budgets and per-sequence page caching.
use super::{Obj, nodes::GSSimServerFrameNode, session_api, sessions, whole};
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::{Crypto, DirAccess, FileAccess, Time, file_access::ModeFlags};
use godot::global::var_to_bytes;
use godot::prelude::*;

static WIRE: Stock = Stock::new(
    "gs_server_wire.gd",
    &[
        "_send_scoreboard",
        "scoreboard_snapshot",
        "scoreboard_pages",
        "_build_scoreboard_pages",
        "_fit_scoreboard",
        "scoreboard_max_rows",
        "_send_scoreboard_pages",
        "player_key",
        "_key_salt",
        "_warn_scoreboard_cut",
    ],
);
static SESSION: Stock = Stock::new(
    "gs_client_session.gd",
    &["connected_seconds", "is_admin", "uid"],
);
static GAME: Stock = Stock::new("gs_game_manager_state.gd", &["current", "reported_map"]);

fn limit(server: &Obj, name: &str, fallback: i64) -> i64 {
    obj(server, "console").map_or(fallback, |mut console| {
        console.call("get_int", vslice![name, fallback]).to()
    })
}

fn max_rows(server: &mut Obj) -> i64 {
    if WIRE.own(server) & 32 != 0 {
        server.call("scoreboard_max_rows", &[]).to()
    } else {
        stock_max_rows(server)
    }
}
fn stock_max_rows(server: &Obj) -> i64 {
    limit(server, "sv_scoreboard_max_rows", 1024)
}

/// `GSLog.warn` on the server's channel; only for what is already rate limited.
fn log(message: &str, fields: &VarDictionary) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        log.call("warn", vslice!["server", message, *fields]);
    }
}

fn warning(server: &mut Obj, name: &str, data: VarDictionary) {
    if WIRE.own(server) & 512 != 0 {
        server.call("_warn_scoreboard_cut", vslice![name, data]);
    } else {
        warn_cut(server, name, data);
    }
}
/// A board that left players out says so, at most every 10 s per cvar (it is built twice a second).
fn warn_cut(server: &Obj, name: &str, mut data: VarDictionary) {
    let mut warned = server.get("_sb_cut_warned_ms").to::<VarDictionary>();
    let mut skipped = server.get("_sb_cut_skipped").to::<VarDictionary>();
    let now = Time::singleton().get_ticks_msec() as i64;
    let last = warned.get(name).map_or(-1, |v| v.to::<i64>());
    let cuts = skipped.get(name).map_or(0, |v| v.to::<i64>());
    if last >= 0 && now - last < 10000 {
        skipped.set(name, cuts + 1);
        return;
    }
    warned.set(name, now);
    skipped.set(name, 0i64);
    data.set("cut_since_last_warning", cuts);
    log(
        &format!("scoreboard left players out; raise {name} (0 = unlimited)"),
        &data,
    );
}

fn uid(session: &mut Obj) -> GString {
    if SESSION.own(session) & 4 != 0 {
        session.call("uid", &[]).stringify()
    } else {
        session_api::name(session, "uid")
    }
}

/// The secret a player's key is digested with, read or made once per server. Never logged or sent.
fn salt(server: &mut Obj) -> GString {
    if WIRE.own(server) & 256 != 0 {
        return server.call("_key_salt", &[]).stringify();
    }
    stock_salt(server)
}
fn stock_salt(server: &mut Obj) -> GString {
    let held = server.get("_player_key_salt").stringify();
    if !held.is_empty() {
        return held;
    }
    let path = server.get("player_key_salt_path").stringify();
    if FileAccess::file_exists(&path) {
        let read = FileAccess::get_file_as_string(&path).to_string();
        let read = read.trim_matches(|c: char| c <= ' ');
        if read.chars().count() >= 16 {
            let read = GString::from(read);
            server.set("_player_key_salt", &read.to_variant());
            return read;
        }
    }
    let made = Crypto::new_gd()
        .generate_random_bytes(16)
        .to_variant()
        .call("hex_encode", &[])
        .stringify();
    server.set("_player_key_salt", &made.to_variant());
    let _ = DirAccess::make_dir_recursive_absolute(&path.get_base_dir());
    if let Some(mut file) = FileAccess::open(&path, ModeFlags::WRITE) {
        file.store_string(&made);
        file.close();
    } else {
        // Kept for this process: keys stay stable until a restart, which only costs a client's mutes falling back to
        // matching by name.
        let error = godot::global::error_string(i64::from(FileAccess::get_open_error().ord()));
        log(
            "could not keep the player key salt; keys change on restart",
            &vdict! {"path"=>&path,"error"=>&error},
        );
    }
    made
}

/// The first 20 hex digits of the salted SHA-256 of the account; empty for a bot and without an identity.
fn stock_key(server: &mut Obj, session: &mut Obj) -> GString {
    if session.get("local").booleanize() {
        return GString::new();
    }
    let uid = uid(session);
    if uid.is_empty() {
        return GString::new();
    }
    let digest = GString::from(&format!("{}|{uid}", salt(server)))
        .to_variant()
        .call("sha256_text", &[])
        .stringify()
        .to_string();
    GString::from(&digest[..digest.len().min(20)])
}
fn key(server: &mut Obj, session: &mut Obj) -> GString {
    if WIRE.own(server) & 128 != 0 {
        return server
            .call("player_key", vslice![session.clone()])
            .stringify();
    }
    stock_key(server, session)
}

fn size(data: &VarDictionary) -> i64 {
    var_to_bytes(&data.to_variant()).len() as i64
}

fn trim(
    server: &mut Obj,
    mut rows: Vec<VarDictionary>,
    own: Option<usize>,
    minimal: VarDictionary,
) -> VarArray {
    let mut out = VarArray::new();
    let budget = limit(server, "sv_scoreboard_max_bytes", 16384);
    let mut sizes = rows.iter().map(size).collect::<Vec<_>>();
    let total = sizes.iter().sum::<i64>();
    if budget <= 0 || total <= budget {
        for row in rows {
            out.push(&row.to_variant());
        }
        return out;
    }
    if let Some(i) = own
        && sizes[i] > budget
    {
        sizes[i] = size(&minimal);
        rows[i] = minimal;
    }
    let mut order = (0..rows.len()).collect::<Vec<_>>();
    order.sort_by_key(|i| {
        (
            Some(*i) != own,
            std::cmp::Reverse(
                rows[*i]
                    .get("score")
                    .and_then(|v| v.try_to_relaxed::<i64>().ok())
                    .unwrap_or_default(),
            ),
        )
    });
    let mut keep = vec![false; rows.len()];
    let mut used = 0;
    for i in order {
        if Some(i) == own || used + sizes[i] <= budget {
            keep[i] = true;
            used += sizes[i];
        }
    }
    for (i, row) in rows.iter().enumerate() {
        if keep[i] {
            out.push(&row.to_variant());
        }
    }
    warning(
        server,
        "sv_scoreboard_max_bytes",
        vdict! {"rows"=>rows.len() as i64,"sent"=>out.len() as i64,"bytes"=>total,"max_bytes"=>budget,"own_kept"=>own.is_some()},
    );
    out
}

fn row(server: &mut Obj, session: &mut Obj, fields: &Callable) -> VarDictionary {
    let hooks = SESSION.own(session);
    let seconds = if hooks & 1 != 0 {
        session.call("connected_seconds", &[]).to::<i64>()
    } else {
        godot::classes::Time::singleton().get_unix_time_from_system() as i64
            - whole(session, "connected_at")
    };
    let admin = if hooks & 2 != 0 {
        session.call("is_admin", &[]).booleanize()
    } else {
        !session
            .get("permissions")
            .call("is_empty", &[])
            .booleanize()
    };
    let local = session.get("local").booleanize();
    let mut data = vdict! {"id"=>&session.get("userid"),"name"=>&session.get("display_name"),"score"=>&session.get("score"),
    "ping"=>&session.get("ping_ms"),"seconds"=>seconds,"bot"=>local,"admin"=>admin,
    "key"=>&key(server,session),"peer"=>&session.get("peer_id")};
    if !local && !session.get("identity").is_nil() && session.call("is_account", &[]).booleanize() {
        data.set("user_id", &uid(session));
    }
    if fields.is_valid()
        && let Ok(extra) = fields
            .call(&[session.to_variant()])
            .try_to::<VarDictionary>()
    {
        data.extend_dictionary(&extra, true);
    }
    data
}

pub(super) fn snapshot(server: &mut Obj, viewer: Option<&Obj>, fit: bool) -> VarDictionary {
    let players = sessions::sessions(server, true);
    let count = players.len();
    let max = max_rows(server);
    let capped = max > 0 && count as i64 > max;
    let mut remaining = max - 1;
    let mut rows = Vec::new();
    let mut own = None;
    let mut minimal = VarDictionary::new();
    let fields = server.get("scoreboard_fields").to::<Callable>();
    if capped {
        warning(
            server,
            "sv_scoreboard_max_rows",
            vdict! {"players"=>count as i64,"max_rows"=>max},
        );
    }
    for mut session in players {
        let self_row = viewer == Some(&session);
        if capped && !self_row {
            if remaining <= 0 {
                continue;
            }
            remaining -= 1;
        }
        let data = row(server, &mut session, &fields);
        if self_row {
            own = Some(rows.len());
            minimal = vdict! {"id"=>&session.get("userid"),"name"=>&session.get("display_name"),"score"=>&session.get("score")};
        }
        rows.push(data);
    }
    let rows = if fit && WIRE.own(server) & 16 != 0 {
        let mut all = VarArray::new();
        for row in rows {
            all.push(&row.to_variant());
        }
        server
            .call(
                "_fit_scoreboard",
                vslice![all, own.map_or(-1, |i| i as i64), minimal],
            )
            .to::<VarArray>()
    } else if fit {
        trim(server, rows, own, minimal)
    } else {
        let mut all = VarArray::new();
        for row in rows {
            all.push(&row.to_variant());
        }
        all
    };
    let mut game = GString::new();
    let mut map = GString::new();
    if let Some(mut manager) = obj(server, "games") {
        let hooks = GAME.own(&manager);
        let current = if hooks & 1 != 0 {
            manager.call("current", &[]).try_to::<Obj>().ok()
        } else {
            obj(&manager, "_current")
        };
        if let Some(descriptor) = current.as_ref() {
            game = descriptor.get("display_name").stringify();
        }
        map = if hooks & 2 != 0 {
            manager.call("reported_map", &[]).stringify()
        } else {
            manager.get("_current_map").stringify()
        };
        if map.len() == 0
            && let Some(descriptor) = current
        {
            map = super::descriptor::display(&descriptor);
        }
    }
    let config = obj(server, "config").unwrap();
    let head = vdict! {"name"=>&config.get("hostname"),"game"=>&game,"map"=>&map,"players"=>sessions::count(server,count),
    "max"=>&config.get("max_players"),"tickrate"=>&config.get("tickrate")};
    let mut result =
        vdict! {"server"=>&head,"you"=>viewer.map_or(0,|v|whole(v,"userid")),"players"=>&rows};
    let extra = server.get("scoreboard_extra").to::<Callable>();
    if extra.is_valid()
        && let Ok(data) = extra.call(&[]).try_to::<VarDictionary>()
    {
        result.extend_dictionary(&data, false);
    }
    result
}

fn build(server: &mut Obj, viewer: Option<&Obj>, seq: i64, budget: i64) -> Array<VarDictionary> {
    let session = viewer.map_or_else(Variant::nil, |v| v.to_variant());
    if WIRE.own(server) & 8 != 0 {
        return server
            .call("_build_scoreboard_pages", vslice![session, seq, budget])
            .to();
    }
    let mut epoch = whole(server, "_sb_epoch");
    if epoch == 0 {
        epoch = (godot::global::randi() as i64).max(1);
        server.set("_sb_epoch", &epoch.to_variant());
    }
    let mut head = if WIRE.own(server) & 2 != 0 {
        server
            .call("scoreboard_snapshot", vslice![session, false])
            .to::<VarDictionary>()
    } else {
        snapshot(server, viewer, false)
    };
    let rows = head.at("players").to::<VarArray>();
    head.remove("players");
    let skeleton = vdict! {"v"=>2i64,"ep"=>epoch,"seq"=>seq,"page"=>9999i64,"pages"=>9999i64,"players"=>&VarArray::new()};
    let rest = budget - size(&skeleton);
    let mut room = rest - size(&head);
    let mut chunks = vec![VarArray::new()];
    for row in rows.iter_shared() {
        let bytes = var_to_bytes(&row).len() as i64;
        if room < bytes && (chunks.len() == 1 || !chunks.last().unwrap().is_empty()) {
            chunks.push(VarArray::new());
            room = rest;
        }
        chunks.last_mut().unwrap().push(&row);
        room -= bytes;
    }
    let mut pages = Array::new();
    let count = chunks.len() as i64;
    for (i, chunk) in chunks.into_iter().enumerate() {
        let mut page = vdict! {"v"=>2i64,"ep"=>epoch,"seq"=>seq,"page"=>i as i64,"pages"=>count,"players"=>&chunk};
        if i == 0 {
            page.extend_dictionary(&head, false);
        }
        pages.push(&page);
    }
    pages
}

pub(super) fn pages(server: &mut Obj, viewer: Option<&Obj>, seq: i64) -> Array<VarDictionary> {
    let budget = limit(server, "sv_scoreboard_page_bytes", 1100).clamp(256, 1300);
    let count = sessions::sessions(server, true).len() as i64;
    let maximum = max_rows(server);
    if maximum > 0 && count > maximum {
        return build(server, viewer, seq, budget);
    }
    let key = varray![seq, budget, count].to_variant();
    if server.get("_sb_cache_key") != key {
        server.set("_sb_cache_key", &key);
        let fresh = build(server, None, seq, budget);
        server.set("_sb_cache", &fresh.to_variant());
    }
    let mut out = server
        .get("_sb_cache")
        .to::<Array<VarDictionary>>()
        .duplicate_shallow();
    if let Some(viewer) = viewer
        && let Some(first) = out.get(0)
    {
        let mut copy = first.duplicate_shallow();
        copy.set("you", &viewer.get("userid"));
        out.set(0, &copy);
    }
    out
}

pub(super) fn publish(server: &mut Obj, session: &Obj, bump: bool) {
    let seq = whole(server, "_scoreboard_seq") + i64::from(bump);
    if bump {
        server.set("_scoreboard_seq", &seq.to_variant())
    }
    let hooks = WIRE.own(server);
    let peer = whole(session, "peer_id");
    let kind = StringName::from("scoreboard");
    if session.get("scoreboard_paged").booleanize() {
        if hooks & 64 != 0 {
            server.call("_send_scoreboard_pages", vslice![*session]);
            return;
        }
        let packets = if hooks & 4 != 0 {
            server
                .call("scoreboard_pages", vslice![*session, seq])
                .to::<Array<VarDictionary>>()
        } else {
            pages(server, Some(session), seq)
        };
        for packet in packets.iter_shared() {
            super::packets::send(server, peer, &kind, packet, 1);
        }
    } else {
        let mut data = if hooks & 2 != 0 {
            server
                .call("scoreboard_snapshot", vslice![*session])
                .to::<VarDictionary>()
        } else {
            snapshot(server, Some(session), true)
        };
        data.set("seq", seq);
        super::packets::send(server, peer, &kind, data, 1);
    }
}
pub(super) fn broadcast(server: &mut Obj) {
    let seq = whole(server, "_scoreboard_seq") + 1;
    server.set("_scoreboard_seq", &seq.to_variant());
    let hooks = WIRE.own(server);
    for session in sessions::sessions(server, true) {
        if !session.get("wants_scoreboard").booleanize() || session.get("local").booleanize() {
            continue;
        }
        if hooks & 1 != 0 {
            server.call("_send_scoreboard", vslice![session, false]);
        } else {
            publish(server, &session, false)
        }
    }
}

/// What the thin methods of `gs_server_wire.gd` answer with.
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn _board_key(this: Gd<Self>, session: Option<Obj>) -> GString {
        session.map_or_else(GString::new, |mut session| {
            stock_key(&mut this.upcast(), &mut session)
        })
    }
    #[func(gd_self)]
    fn _board_max_rows(this: Gd<Self>) -> i64 {
        stock_max_rows(&this.upcast())
    }
    #[func(gd_self)]
    fn _key_salt(this: Gd<Self>) -> GString {
        stock_salt(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _warn_scoreboard_cut(this: Gd<Self>, cvar_name: GString, detail: VarDictionary) {
        warn_cut(&this.upcast(), &cvar_name.to_string(), detail);
    }
    /// The scoreboard as the pages one viewer is sent.
    #[func(gd_self)]
    fn board_pages(
        this: Gd<Self>,
        viewer: Option<Obj>,
        seq: i64,
        budget: i64,
    ) -> Array<VarDictionary> {
        build(&mut this.upcast(), viewer.as_ref(), seq, budget)
    }
    /// The rows that fit in `sv_scoreboard_max_bytes`; `own` is the viewer's row, -1 for none.
    #[func(gd_self)]
    fn fit_board(this: Gd<Self>, rows: VarArray, own: i64, minimal: VarDictionary) -> VarArray {
        let rows = rows
            .iter_shared()
            .map(|row| row.to::<VarDictionary>())
            .collect();
        trim(
            &mut this.upcast(),
            rows,
            usize::try_from(own).ok(),
            minimal,
        )
    }
}
