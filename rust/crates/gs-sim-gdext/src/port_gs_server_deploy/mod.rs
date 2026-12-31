//! The site's score per player, and the rows a party report carries: one call per report.
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary, VariantType};
use godot::prelude::*;

type Obj = Gd<Object>;

/// What the site accepts; one score outside it would refuse the whole report.
const LIMIT: i64 = 1_000_000;
/// The Tab board fields that are a score, best first.
const FIELDS: [&str; 2] = ["score", "points"];

static BOARD: Stock = Stock::new("gs_scoreboard.gd", &["find"]);
static SERVER: Stock = Stock::new("gs_server.gd", &["playing_sessions"]);
static SESSION: Stock = Stock::new("gs_client_session.gd", &["uid", "connected_seconds"]);

fn whole(value: &Variant) -> Option<i64> {
    match value.get_type() {
        VariantType::INT => value.try_to::<i64>().ok(),
        VariantType::FLOAT => value.try_to::<f64>().ok().map(|v| v as i64),
        _ => None,
    }
}

fn playing(server: &Obj) -> Vec<Obj> {
    if SERVER.own(server) == 0 {
        return crate::session_list::playing(server);
    }
    server
        .clone()
        .call("playing_sessions", &[])
        .try_to::<AnyArray>()
        .map(|all| {
            all.iter_shared()
                .filter_map(|v| v.try_to::<Obj>().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn find(board: &Obj, key: &str) -> Option<Obj> {
    if BOARD.extends(board) && BOARD.own(board) == 0 {
        let records = board.get("_records").try_to::<AnyDictionary>().ok()?;
        return records.get(&key.to_variant())?.try_to::<Obj>().ok();
    }
    board.clone().call("find", vslice![key]).try_to().ok()
}

/// The game's own Tab field first, then its scoreboard (userid, or "u" and the userid), then what the session holds.
fn score(fields: &Callable, board: Option<&Obj>, session: &Obj) -> i64 {
    if fields.is_valid() {
        if let Ok(row) = fields.call(vslice![*session]).try_to::<AnyDictionary>() {
            for key in FIELDS {
                if let Some(value) = row.get(&key.to_variant()).as_ref().and_then(whole) {
                    return value.clamp(-LIMIT, LIMIT);
                }
            }
        }
    }
    let held = |from: &Obj| whole(&from.get("score")).unwrap_or(0);
    let record = board.and_then(|board| {
        let id = whole(&session.get("userid")).unwrap_or(0);
        find(board, &id.to_string()).or_else(|| find(board, &format!("u{id}")))
    });
    record
        .map_or_else(|| held(session), |record| held(&record))
        .clamp(-LIMIT, LIMIT)
}

fn sync(server: &Obj, board: Option<&Obj>) -> Vec<Obj> {
    let fields = server
        .get("scoreboard_fields")
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid());
    let mut sessions = playing(server);
    for session in &mut sessions {
        let points = score(&fields, board, session);
        session.set("score", &points.to_variant());
    }
    sessions
}

fn uid(session: &mut Obj) -> Variant {
    if SESSION.own(session) & 1 != 0 {
        return session.call("uid", &[]);
    }
    obj(session, "identity")
        .map(|identity| identity.get("uid"))
        .filter(|uid| !uid.is_nil())
        .map_or_else(GString::new, |uid| uid.stringify())
        .to_variant()
}

fn seconds(session: &mut Obj, now: i64) -> Variant {
    if SESSION.own(session) & 2 != 0 {
        return session.call("connected_seconds", &[]);
    }
    (now - whole(&session.get("connected_at")).unwrap_or(0)).to_variant()
}

/// The reports a game server host sends to the site. `board` is the running match's scoreboard, or null.
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimSiteReport {}

#[godot_api]
impl GSSimSiteReport {
    /// One session's score, within what the site takes.
    #[func]
    fn score_of(server: Obj, session: Obj, board: Variant) -> i64 {
        let fields = server
            .get("scoreboard_fields")
            .try_to::<Callable>()
            .unwrap_or_else(|_| Callable::invalid());
        score(&fields, board.try_to::<Obj>().ok().as_ref(), &session)
    }

    /// Writes every playing session's score.
    #[func]
    fn sync_scores(server: Obj, board: Variant) {
        crate::calls::hit("GSSimSiteReport.sync_scores");
        sync(&server, board.try_to::<Obj>().ok().as_ref());
    }

    /// Writes the scores and returns a party report's rows: `{name, uid, score, seconds}` per playing session.
    #[func]
    fn party_rows(server: Obj, board: Variant) -> VarArray {
        crate::calls::hit("GSSimSiteReport.party_rows");
        let now = godot::classes::Time::singleton().get_unix_time_from_system() as i64;
        sync(&server, board.try_to::<Obj>().ok().as_ref())
            .into_iter()
            .map(|mut session| {
                let row: VarDictionary = vdict! {
                    "name" => &session.get("display_name"),
                    "uid" => &uid(&mut session),
                    "score" => &session.get("score"),
                    "seconds" => &seconds(&mut session, now),
                };
                row.to_variant()
            })
            .collect()
    }
}
