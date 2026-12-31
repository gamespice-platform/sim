//! `GSSimServerFrame`: what GameSpice Server's nodes do every frame, one call each. The state stays the scripts' fields,
//! and a script method runs only when a client, a line of input or a timer is due.

mod boards;
pub(crate) mod chat;
mod client_packets;
mod events;
pub(crate) mod nodes;
pub(crate) mod notice;
mod packets;
mod replicated;
mod services;
mod sessions;
mod transport;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{TcpServer, Time};
use godot::prelude::*;

use crate::game_frame::{num, obj};

type Obj = Gd<Object>;

/// `GSServerState.State`.
const RUNNING: i64 = 2;
const HIBERNATING: i64 = 3;
/// How much of a new frame time goes into the averages: about the last twenty frames.
const EASE: f64 = 0.05;
/// Seconds between two looks for a client stuck in a stage.
const SWEEP_SEC: f64 = 1.0;
/// `gs_stdin_console.gd`: seconds between two reads of the helper's file.
const TAP_POLL_SEC: f64 = 0.1;
/// Milliseconds an RCON client may hold a slot without authenticating.
const UNAUTHED_MS: i64 = 30_000;
/// `StreamPeerTCP.Status` and `WebSocketPeer.State`.
const TCP_CONNECTING: i64 = 1;
const TCP_CONNECTED: i64 = 2;
const WS_OPEN: i64 = 1;
const WS_CLOSED: i64 = 3;

fn whole(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to::<i64>().unwrap_or_default()
}
fn put(of: &mut Obj, name: &str, value: f64) {
    of.set(name, &value.to_variant());
}
fn ease(from: f64, to: f64) -> f64 {
    from + (to - from) * EASE
}
/// [param clock] of [param of] moved on by [param delta]; true, and back to 0, when [param every] has passed.
fn due(of: &mut Obj, clock: &str, delta: f64, every: f64) -> bool {
    let at = num(of, clock) + delta;
    let due = at >= every;
    put(of, clock, if due { 0.0 } else { at });
    due
}
fn asked(of: &mut Obj, method: &str) -> i64 {
    let answer = of.call(method, &[]);
    answer.try_to::<i64>().unwrap_or_default()
}
fn client_part(client: &VarDictionary, name: &str) -> Option<Obj> {
    let held = client.get(name)?;
    held.try_to::<Option<Obj>>().ok().flatten()
}

/// Whether nothing happened with one RCON client: no bytes, no unsent reply, not closed and not overdue. Its sockets are
/// polled here.
fn quiet(client: &VarDictionary, now_ms: i64) -> bool {
    let authed = client.get("authed").is_some_and(|v| v.booleanize());
    let since = client.get("connected_at").unwrap_or_default();
    let since = since.try_to::<i64>().unwrap_or_default();
    if !authed && now_ms - since > UNAUTHED_MS {
        return false;
    }
    if client.get("is_websocket").is_some_and(|v| v.booleanize()) {
        let Some(mut ws) = client_part(client, "ws") else {
            return false;
        };
        ws.call("poll", &[]);
        return match asked(&mut ws, "get_ready_state") {
            WS_CLOSED => false,
            WS_OPEN => asked(&mut ws, "get_available_packet_count") <= 0,
            _ => true,
        };
    }
    let Some(mut tcp) = client_part(client, "tcp") else {
        return false;
    };
    tcp.call("poll", &[]);
    match asked(&mut tcp, "get_status") {
        TCP_CONNECTING => true,
        TCP_CONNECTED => {
            let unsent = client_part(client, "out").is_some_and(|out| {
                let pending = out.get("_pending").try_to::<PackedByteArray>();
                pending.is_ok_and(|p| !p.is_empty())
            });
            !unsent && asked(&mut tcp, "get_available_bytes") <= 0
        }
        _ => false,
    }
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimServerFrame {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimServerFrame {
    /// `GSServer`'s frame: the frame time's averages, the look for clients stuck in a stage and the scoreboards.
    #[func(gd_self)]
    fn server(_this: Gd<Self>, mut server: Obj, delta: f64) {
        crate::calls::hit("GSSimServerFrame.server");
        let state = whole(&server, "state");
        if state != RUNNING && state != HIBERNATING {
            return;
        }
        let ms = delta * 1000.0;
        let mut mean = num(&server, "_frame_ms");
        if mean <= 0.0 {
            mean = ms;
        }
        let spread = ease(num(&server, "_frame_dev_ms"), (ms - mean).abs());
        put(&mut server, "_frame_dev_ms", spread);
        put(&mut server, "_frame_ms", ease(mean, ms));
        if due(&mut server, "_sweep_accum", delta, SWEEP_SEC) {
            static TICK: Stock = Stock::new("gs_server_tick.gd", &["_sweep_timeouts"]);
            if TICK.extends(&server) && TICK.own(&server) == 0 {
                sessions::sweep(&mut server);
            } else {
                server.call("_sweep_timeouts", &[]);
            }
        }
        let every = num(&server, "scoreboard_interval_sec");
        if due(&mut server, "_scoreboard_accum", delta, every) {
            static WIRE: Stock = Stock::new("gs_server_wire.gd", &["_send_scoreboards"]);
            if WIRE.extends(&server) && WIRE.own(&server) == 0 {
                boards::broadcast(&mut server);
            } else {
                server.call("_send_scoreboards", &[]);
            }
        }
    }

    /// The console's frame: the statements waiting in its buffer, as many as a frame may run. `wait` stops the drain for
    /// that many frames; it is handled here because only the buffer can suspend itself.
    #[func(gd_self)]
    fn console(_this: Gd<Self>, mut console: Obj) {
        crate::calls::hit("GSSimServerFrame.console");
        let wait = whole(&console, "_wait_frames");
        if wait > 0 {
            console.set("_wait_frames", &(wait - 1).to_variant());
            return;
        }
        let waiting = |console: &Obj| {
            let buffer = console.get("_buffer").try_to::<AnyArray>();
            buffer.map_or(0, |b| b.len() as i64)
        };
        let held = waiting(&console);
        if held == 0 {
            return;
        }
        let most = whole(&console, "commands_per_frame");
        let budget = if most > 0 { most } else { held };
        let mut ran = 0;
        // The buffer is read anew each time: a statement may add to it or clear it.
        while ran < budget && waiting(&console) > 0 {
            let statement = console.get("_buffer").call("pop_front", &[]);
            ran += 1;
            let tokens = console.call("tokenize", std::slice::from_ref(&statement));
            let tokens = tokens.try_to::<PackedStringArray>().unwrap_or_default();
            let first = tokens.get(0).map(|t| t.to_string().to_lowercase());
            if first.as_deref() == Some("wait") {
                let frames = tokens.get(1).map_or(1, |t| {
                    let frames = t.to_variant().call("to_int", &[]);
                    frames.try_to::<i64>().unwrap_or(1)
                });
                console.set("_wait_frames", &frames.max(1).to_variant());
                return;
            }
            console.call("_execute_one", &[statement, Variant::nil()]);
        }
    }

    /// The terminal's frame: the helper's file is read when its poll is due, and a finished reader thread is collected.
    #[func(gd_self)]
    fn stdin(_this: Gd<Self>, mut stdin: Obj, delta: f64) {
        crate::calls::hit("GSSimServerFrame.stdin");
        if whole(&stdin, "_tap_pid") > 0 {
            if due(&mut stdin, "_tap_clock", delta, TAP_POLL_SEC) {
                stdin.call("_read_tap", &[]);
            }
            return;
        }
        if let Some(mut reader) = obj(&stdin, "_thread")
            && !reader.call("is_alive", &[]).booleanize()
        {
            stdin.call("_collect", &[]);
        }
    }

    /// The event bus's frame: its flood count starts again.
    #[func(gd_self)]
    fn events(_this: Gd<Self>, mut bus: Obj) {
        crate::calls::hit("GSSimServerFrame.events");
        if whole(&bus, "_fired_this_frame") != 0 {
            bus.set("_fired_this_frame", &0i64.to_variant());
        }
    }

    /// The RCON server's frame: a waiting connection is accepted, and the clients are handled when one of them has bytes,
    /// an unsent reply, a closed socket or no login in time.
    #[func(gd_self)]
    fn rcon(_this: Gd<Self>, mut rcon: Obj) {
        crate::calls::hit("GSSimServerFrame.rcon");
        for (name, websocket) in [("_tcp", false), ("_ws", true)] {
            let listener = obj(&rcon, name).and_then(|l| l.try_cast::<TcpServer>().ok());
            if let Some(listener) = listener
                && listener.is_connection_available()
            {
                let args = [listener.to_variant(), websocket.to_variant()];
                rcon.call("_accept_from", &args);
            }
        }
        let Ok(clients) = rcon.get("_clients").try_to::<Array<VarDictionary>>() else {
            return;
        };
        if clients.is_empty() {
            return;
        }
        let now_ms = Time::singleton().get_ticks_msec() as i64;
        let mut idle = true;
        for client in clients.iter_shared() {
            idle &= quiet(&client, now_ms);
        }
        if !idle {
            rcon.call("_poll_clients", &[]);
        }
    }
}
