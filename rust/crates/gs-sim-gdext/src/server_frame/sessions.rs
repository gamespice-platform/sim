use super::{Obj, whole};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::Time;
use godot::prelude::*;

static RUNTIME: Stock = Stock::new(
    "gs_server_runtime.gd",
    &["sessions", "playing_sessions", "player_count"],
);
static WIRE: Stock = Stock::new("gs_server_wire.gd", &["silence_budget"]);
static SIGNON: Stock = Stock::new("gs_server_signon.gd", &["_awaits_swap"]);
static SESSION: Stock = Stock::new(
    "gs_client_session.gd",
    &["is_playing", "idle_seconds", "time_in_state", "state_name"],
);
static CVAR: Stock = Stock::new("gs_convar.gd", &["get_float"]);

pub(crate) fn sessions(server: &mut Obj, playing: bool) -> Vec<Obj> {
    let hooks = RUNTIME.own(server);
    if playing && hooks & 2 != 0 {
        return server
            .call("playing_sessions", &[])
            .to::<AnyArray>()
            .iter_shared()
            .filter_map(|s| s.try_to().ok())
            .collect();
    }
    let rows = if hooks & 1 != 0 {
        server.call("sessions", &[]).to::<AnyArray>()
    } else {
        server
            .get("_sessions")
            .to::<VarDictionary>()
            .values_array()
            .to_variant()
            .to::<AnyArray>()
    };
    rows.iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .filter(|s| {
            if !playing {
                return true;
            }
            if SESSION.own(s) & 1 != 0 {
                s.clone().call("is_playing", &[]).booleanize()
            } else {
                whole(s, "state") == 4
            }
        })
        .collect()
}

pub(super) fn count(server: &mut Obj, players: usize) -> i64 {
    if RUNTIME.own(server) & 4 != 0 {
        server.call("player_count", &[]).to()
    } else {
        players as i64
    }
}

fn silence(server: &mut Obj, session: &Obj) -> f64 {
    if WIRE.own(server) != 0 {
        return server.call("silence_budget", &[session.to_variant()]).to();
    }
    stock_silence(server, Some(session))
}
/// Seconds a session may say nothing: `sv_timeout`, or longer after a granted background announcement.
pub(super) fn stock_silence(server: &Obj, session: Option<&Obj>) -> f64 {
    let mut budget: f64 = obj(server, "_cv_timeout").map_or(0.0, |mut cvar| {
        if CVAR.own(&cvar) != 0 {
            return cvar.call("get_float", &[]).to();
        }
        cvar.get("_value").to_string().parse().unwrap_or_default()
    });
    if let Some(session) = session
        && session.get("backgrounded").booleanize()
    {
        budget = budget.max(num(session, "background_grace_sec"));
    }
    budget
}

fn elapsed(session: &mut Obj, idle: bool) -> f64 {
    if SESSION.own(session) & (if idle { 2 } else { 4 }) != 0 {
        return session
            .call(
                if idle {
                    "idle_seconds"
                } else {
                    "time_in_state"
                },
                &[],
            )
            .to();
    }
    let start = whole(
        session,
        if idle {
            "last_seen_ms"
        } else {
            "_state_entered_ms"
        },
    );
    (Time::singleton().get_ticks_msec() as i64 - start) as f64 / 1000.0
}

pub(super) fn swapping(server: &mut Obj, session: &Obj) -> bool {
    if SIGNON.own(server) != 0 {
        return server
            .call("_awaits_swap", &[session.to_variant()])
            .booleanize();
    }
    let Some(mut games) = obj(server, "games") else {
        return false;
    };
    let key = session.get("content_key").stringify();
    whole(&games, "phase") == 1 && !key.is_empty() && key == super::descriptor::pending(&mut games)
}

pub(super) fn sweep(server: &mut Obj) {
    let Some(config) = obj(server, "config") else {
        return;
    };
    for mut session in sessions(server, false) {
        if session.get("local").booleanize() {
            continue;
        }
        let state = whole(&session, "state");
        let field = match state {
            0 | 1 => {
                let retries = whole(&session, "challenges_sent");
                if state == 1
                    && !session.get("credentials_seen").booleanize()
                    && retries <= 3
                    && elapsed(&mut session, false) >= 3.0 * retries as f64
                {
                    super::signon::resend(server, &mut session);
                }
                "auth_timeout_sec"
            }
            7 => "profile_timeout_sec",
            2 => "download_timeout_sec",
            3 if !swapping(server, &session) => "load_timeout_sec",
            4 => {
                if elapsed(&mut session, true) > silence(server, &session) {
                    let reason = if session.get("backgrounded").booleanize() {
                        "Timed out in the background"
                    } else {
                        "Timed out"
                    };
                    super::signon::kick(server, &mut session, &GString::from(reason), None);
                }
                continue;
            }
            _ => continue,
        };
        let limit = num(&config, field);
        if limit > 0.0 && elapsed(&mut session, false) > limit {
            super::signon::timeout(server, &mut session);
        }
    }
}
