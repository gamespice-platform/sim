//! The net bridge's server tick: what the clients asked, the flag, side and score messages, the players' net tick, the
//! game's one tick with everybody's commands, and the pulls the snapshot is made from.

use std::cell::{Cell, RefCell};

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::bridge_commands::Commands;
use super::net::{GSSimFcTickNet, answer_asks, flush_hits};
use super::probe::Probe;
use super::{as_object, float, global, int, killview_tick, object, path};
use crate::stock::Stock;

static BRIDGE: Stock = Stock::new(
    "fc_net_bridge.gd",
    &["server_tick", "ensure_game_ticked", "announce_match_state"],
);

pub(crate) fn ensure_game_ticked(bridge: &mut Gd<Object>, tick: i64) {
    if BRIDGE.own(bridge) & 2 != 0 || !BRIDGE.extends(bridge) {
        bridge.call("ensure_game_ticked", &[tick.to_variant()]);
    } else if let Some(native) =
        object(bridge, "_bridge_native").and_then(|n| n.try_cast::<GSSimFcBridge>().ok())
    {
        native.bind().game_tick(bridge, tick);
    }
}

pub(crate) fn announce(bridge: &mut Gd<Object>) {
    if BRIDGE.own(bridge) & 4 != 0 || !BRIDGE.extends(bridge) {
        bridge.call("announce_match_state", &[]);
        return;
    }
    match_state(bridge, 0);
}

pub(crate) fn match_state(bridge: &Gd<Object>, peer: i64) {
    let Some(events) = object(bridge, "FcEvents") else {
        return;
    };
    let kind = int(&events.get("Kind").call("get", &["MATCH".to_variant()]));
    super::side_bits::GSSimFcSideBits {}.send_match_state(
        bridge.clone(),
        peer,
        events.to_variant(),
        kind,
    );
}

pub(crate) fn advance(mut bridge: Gd<Object>, tick: i64) {
    if BRIDGE.own(&bridge) & 1 != 0 || !BRIDGE.extends(&bridge) {
        bridge.call("server_tick", &[tick.to_variant()]);
        return;
    }
    let Some(native) =
        object(&bridge, "_bridge_native").and_then(|b| b.try_cast::<GSSimFcBridge>().ok())
    else {
        godot_error!("Fatal Contact has no server bridge");
        return;
    };
    native.bind().server_tick(bridge, tick);
}

/// FcNativePhases.US_PULL and SNAPSHOTS.
const US_PULL: i64 = 2;
const SNAPSHOTS: i64 = 5;
/// Ticks between two looks of a sender that found nothing to say.
const LOOK: i64 = 15;
/// The scores' look, on another tick than the sides'.
const SCORE_LOOK: i64 = 8;
/// A flag state that did not change is said again after this many seconds.
const REPEAT_SECONDS: i64 = 2;

const WIRE_TEXT: u32 = 1;
static OBJECTIVES: Stock = Stock::new("fc_objectives.gd", &["ctf_wire_text"]);

/// The `FcEvents` numbers the bridge sends and answers.
#[derive(Clone, Copy)]
struct Kinds {
    ctf: i64,
    team: i64,
    score: i64,
    hit: i64,
    killview: i64,
    killview_bytes: i64,
    ready: i64,
    respawn: i64,
}

/// The scoreboard's table and what each sender last saw of it.
#[derive(Default)]
struct Scores {
    board: Option<Gd<Object>>,
    table: Option<Gd<Object>>,
    ids: Variant,
    scores: Option<i64>,
    sides: Option<i64>,
}

/// Fatal Contact's net bridge tick: one per bridge.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcBridge {
    kinds: Cell<Option<Kinds>>,
    scores: RefCell<Scores>,
    commands: Commands,
    mirror: RefCell<Option<Gd<Object>>>,
    pulls: RefCell<Option<Gd<GSSimFcTickNet>>>,
}

#[godot_api]
impl GSSimFcBridge {
    /// One authoritative tick, in order: the asks, the state messages, gs-net's tick (which runs the game when the first
    /// player simulates), the game when no player ran it, and the hits.
    #[func]
    pub(crate) fn server_tick(&self, mut bridge: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimFcBridge.server_tick");
        let Some(mut probe) = object(&bridge, "FcFrameProbe").map(Probe::new) else {
            return;
        };
        bridge.set("_tick", &tick.to_variant());
        bridge.set("_game_ticked_for", &(-1).to_variant());
        bridge.set("settled_tick", &(-1).to_variant());
        let since = Probe::now();
        if let Some(mut gate) = path(&bridge, &["game", "tick_gate"]) {
            static GATE: Stock = Stock::new("gs_tick_gate.gd", &["open"]);
            if !GATE.extends(&gate) || GATE.own(&gate) != 0 {
                gate.call("open", &[]);
            } else {
                let pending = gate.get("_calls").to::<Array<Callable>>();
                if !pending.is_empty() {
                    gate.set("_calls", &Array::<Callable>::new().to_variant());
                    for call in pending.iter_shared().filter(Callable::is_valid) {
                        call.call(&[]);
                    }
                }
                gate.emit_signal("opened", &[]);
            }
        }
        let kinds = self.kinds(&bridge);
        if let Some(kinds) = kinds {
            answer_asks(&mut bridge, kinds.ready, kinds.respawn);
        }
        let watch = object(&bridge, "_layer_watch");
        if watch.is_none_or(|mut watch| {
            #[cfg(feature = "net_core")]
            if let Ok(mut native) = watch
                .clone()
                .try_cast::<crate::layer_watch::GSSimLayerWatch>()
            {
                return native.bind_mut().changed(bridge.clone().cast());
            }
            watch.call("changed", &[bridge.to_variant()]).booleanize()
        }) {
            #[cfg(all(feature = "net_core", feature = "vehicle"))]
            if let Some(side) = object(&bridge, "_vehicle_net").or_else(|| {
                let game = object(&bridge, "game")?;
                if !game.get("vehicles_on").booleanize() {
                    return None;
                }
                as_object(&bridge.call("_vehicles", &[]))
            }) {
                crate::vehicle_game::wire::watch(side);
            }
            #[cfg(all(feature = "present", feature = "net_core"))]
            crate::fatal_contact::event_wire::layers::changed(&mut bridge);
            #[cfg(not(all(feature = "present", feature = "net_core")))]
            bridge.call("on_layers_changed", &[]);
        }
        self.ctf(&mut bridge, 0, tick, false);
        self.teams(&mut bridge, 0, tick, false);
        self.score(&mut bridge, 0, tick, false);
        probe.add("srv_pre", since);
        let since = Probe::now();
        if let Some(net) = object(&bridge, "net") {
            #[cfg(feature = "net_core")]
            crate::net_frame::server_tick(net, tick);
            #[cfg(not(feature = "net_core"))]
            net.clone().call("server_tick", &[tick.to_variant()]);
        }
        probe.add("srv_net", since);
        self.game_tick(&mut bridge, tick);
        let since = Probe::now();
        if let (Some(kinds), Some(mut events)) = (kinds, object(&bridge, "FcEvents")) {
            flush_hits(&mut bridge, &mut events, kinds.hit);
        }
        probe.add("srv_hits", since);
    }

    /// Runs the whole game for `tick`, at most once: the first player to simulate asks for it.
    #[func]
    pub(crate) fn ensure_game_ticked(&self, mut bridge: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimFcBridge.ensure_game_ticked");
        self.game_tick(&mut bridge, tick);
    }

    /// The physics props that moved, to every peer that is ready.
    #[func]
    pub(crate) fn send_props(bridge: Gd<Object>, bytes: PackedByteArray) {
        crate::calls::hit("GSSimFcBridge.send_props");
        let Some(mut link) = object(&bridge, "link") else {
            return;
        };
        let ready = bridge.get("_ready_peers");
        let mut send = |peer: Variant| {
            #[cfg(feature = "net_core")]
            crate::gs_net::game_link::send(
                &mut link,
                crate::gs_net::game_link::Route::Props,
                int(&peer),
                bytes.clone(),
            );
            #[cfg(not(feature = "net_core"))]
            link.call("send_props", &[peer, bytes.to_variant()]);
        };
        if let Ok(peers) = ready.try_to::<AnyDictionary>() {
            for (peer, _) in peers.iter_shared() {
                send(peer);
            }
        } else if let Ok(peers) = ready.try_to::<AnyArray>() {
            for peer in peers.iter_shared() {
                send(peer);
            }
        }
    }

    /// The flag state to `peer` (0: everyone) when it changed, at once to one peer or when `force`.
    #[func]
    pub(crate) fn send_ctf(&self, mut bridge: Gd<Object>, peer: i64, tick: i64, force: bool) {
        crate::calls::hit("GSSimFcBridge.send_ctf");
        self.ctf(&mut bridge, peer, tick, force);
    }

    /// Who is on which side, to `peer` (0: everyone) on the tick it changed.
    #[func]
    pub(crate) fn send_teams(&self, mut bridge: Gd<Object>, peer: i64, tick: i64, force: bool) {
        crate::calls::hit("GSSimFcBridge.send_teams");
        self.teams(&mut bridge, peer, tick, force);
    }

    /// Every player's counters and the team scores, to `peer` (0: everyone) when they changed.
    #[func]
    pub(crate) fn send_scores(&self, mut bridge: Gd<Object>, peer: i64, tick: i64, force: bool) {
        crate::calls::hit("GSSimFcBridge.send_scores");
        self.score(&mut bridge, peer, tick, force);
    }

    /// The objectives' replicated state as JSON when it changed or is due again, else "".
    #[func]
    fn ctf_wire_text(objectives: Gd<Object>, tick: i64, force: bool) -> GString {
        crate::calls::hit("GSSimFcBridge.ctf_wire_text");
        wire_text(objectives, tick, force)
    }
}

impl GSSimFcBridge {
    fn kinds(&self, bridge: &Gd<Object>) -> Option<Kinds> {
        if self.kinds.get().is_none() {
            let events = object(bridge, "FcEvents")?;
            let kind = events.get("Kind").try_to::<AnyDictionary>().ok()?;
            let ask = events.get("Ask").try_to::<AnyDictionary>().ok()?;
            let of = |all: &AnyDictionary, name: &str| all.get(name).map(|v| int(&v));
            self.kinds.set(Some(Kinds {
                ctf: of(&kind, "CTF")?,
                team: of(&kind, "TEAM")?,
                score: of(&kind, "SCORE")?,
                hit: of(&kind, "HIT")?,
                killview: of(&kind, "KILLVIEW")?,
                killview_bytes: int(&events.get("KILLVIEW_BYTES")),
                ready: of(&ask, "READY")?,
                respawn: of(&ask, "RESPAWN")?,
            }));
        }
        self.kinds.get()
    }

    fn game_tick(&self, bridge: &mut Gd<Object>, tick: i64) {
        let Some(mut game) = object(bridge, "game") else {
            return;
        };
        if int(&bridge.get("_game_ticked_for")) == tick || bridge.get("host_paused").booleanize() {
            return;
        }
        let Some(mut probe) = object(bridge, "FcFrameProbe").map(Probe::new) else {
            return;
        };
        bridge.set("_game_ticked_for", &tick.to_variant());
        let since = Probe::now();
        let commands = self.commands.make(bridge, &mut game, &mut probe, tick);
        probe.add("srv_bots", since);
        let since = Probe::now();
        super::driver::advance(game.clone(), commands);
        self.commands.close(bridge);
        probe.add("srv_game", since);
        let since = Probe::now();
        if let Some(kinds) = self.kinds(bridge) {
            killview_tick::run(
                bridge,
                &mut game,
                &mut probe,
                kinds.killview,
                kinds.killview_bytes,
            );
        }
        probe.add("srv_killview", since);
        // The toys where the physics left them, after every player's turn and before the snapshot.
        let since = Probe::now();
        if let Some(mut mirror) = self.mirror(bridge) {
            if let Ok(stock) = mirror
                .clone()
                .try_cast::<crate::body_mirror::GSSimBodyMirror>()
            {
                let stock = stock.bind();
                stock.pull_list(bridge.get("_toy_nets").to());
                stock.pull_all(bridge.get("_monster_nets").to());
            } else {
                mirror.call("pull_list", &[bridge.get("_toy_nets")]);
                mirror.call("pull_all", &[bridge.get("_monster_nets")]);
            }
        }
        probe.add("srv_pulls", since);
        let since = Probe::now();
        self.pull_players(bridge, tick);
        probe.add("srv_netpull", since);
        bridge.set("settled_tick", &tick.to_variant());
    }

    fn mirror(&self, bridge: &Gd<Object>) -> Option<Gd<Object>> {
        if let Some(known) = self.mirror.borrow().clone() {
            return Some(known);
        }
        let made = as_object(&object(bridge, "FcNpcNet")?.call("mirror", &[]))?;
        *self.mirror.borrow_mut() = Some(made.clone());
        Some(made)
    }

    fn pull_players(&self, bridge: &Gd<Object>, tick: i64) {
        let Some(mut batch) = object(bridge, "FcNetPullBatch") else {
            return;
        };
        if object(&batch, "_roster").is_none()
            && let Some(mut roster) = object(&batch, "FcNetPullRoster")
        {
            let made = roster.call("new", &[]);
            batch.set("_roster", &made);
        }
        let (Some(roles), Some(phases), Ok(nets)) = (
            object(&batch, "Roles"),
            object(&batch, "FcNativePhases"),
            bridge.get("_behaviours").try_to::<AnyDictionary>(),
        ) else {
            return;
        };
        let native = pull_batch(&mut batch);
        let scale = global("GSFpsNetSync").map_or(0.0, |sync| float(&sync.get("timer_scale")));
        let mut all = VarArray::new();
        for net in nets.values_shared() {
            all.push(&net);
        }
        let mut pulls = self
            .pulls
            .borrow_mut()
            .get_or_insert_with(GSSimFcTickNet::new_gd)
            .clone();
        let args = [
            batch.get("_roster"),
            native,
            all.to_variant(),
            tick.to_variant(),
            scale.to_variant(),
            roles.to_variant(),
            phases.to_variant(),
            US_PULL.to_variant(),
            SNAPSHOTS.to_variant(),
        ];
        if let Ok(roster) = args[0].try_to::<Gd<Object>>() {
            pulls.bind_mut().pull_all(
                roster,
                args[1].clone(),
                args[2].to(),
                tick,
                scale,
                roles,
                phases,
                US_PULL,
                SNAPSHOTS,
            );
        }
    }

    fn ctf(&self, bridge: &mut Gd<Object>, peer: i64, tick: i64, force: bool) {
        let Some(mut objectives) = path(bridge, &["game", "objectives"]) else {
            return;
        };
        if object(&objectives, "ctf").is_none() && !captures(&objectives) {
            return;
        }
        let force = force || peer != 0;
        let text = if OBJECTIVES.own(&objectives) & WIRE_TEXT == 0 {
            wire_text(objectives, tick, force)
        } else {
            objectives
                .call("ctf_wire_text", &[tick.to_variant(), force.to_variant()])
                .stringify()
        };
        if let Some(kinds) = self.kinds(bridge).filter(|_| !text.is_empty()) {
            send(
                bridge,
                peer,
                kinds.ctf,
                &PackedByteArray::from(text.to_string().as_bytes()),
            );
        }
    }

    fn teams(&self, bridge: &mut Gd<Object>, peer: i64, tick: i64, force: bool) {
        let Some(mut game) = object(bridge, "game") else {
            return;
        };
        let due = peer != 0 || force || tick % LOOK == 0;
        let open = self.open(&mut game);
        let rev = open.as_ref().map(|table| revision(table, "sides_rev"));
        let moved = rev.is_some() && rev != self.scores.borrow().sides;
        if !moved && !due {
            return;
        }
        let split = super::who::has_sides(&mut game);
        let mut text = GString::new();
        if split {
            let Some(mut table) = open else {
                return;
            };
            if peer == 0 {
                if !moved {
                    return;
                }
                self.scores.borrow_mut().sides = rev;
            }
            #[cfg(feature = "rank")]
            if let Ok(native) = table
                .clone()
                .try_cast::<crate::score_table::GSSimScoreTable>()
            {
                text = GString::from(native.bind().table.sides_text().as_str());
            } else {
                text = table.call("sides_text", &[]).stringify();
            }
            #[cfg(not(feature = "rank"))]
            {
                text = table.call("sides_text", &[]).stringify();
            }
        } else if !due {
            return;
        }
        if peer == 0 {
            if bridge.get("_teams_wire").stringify() == text {
                return;
            }
            bridge.set("_teams_wire", &text.to_variant());
        } else if text.is_empty() {
            return;
        }
        if let Some(kinds) = self.kinds(bridge) {
            send(
                bridge,
                peer,
                kinds.team,
                &PackedByteArray::from(text.to_string().as_bytes()),
            );
        }
    }

    fn score(&self, bridge: &mut Gd<Object>, peer: i64, tick: i64, force: bool) {
        if peer == 0 && !force && tick % LOOK != SCORE_LOOK {
            return;
        }
        let Some(mut table) = object(bridge, "game").and_then(|mut game| self.open(&mut game))
        else {
            return;
        };
        if peer == 0 {
            let rev = Some(revision(&table, "scores_rev"));
            if self.scores.borrow().scores == rev {
                return;
            }
            self.scores.borrow_mut().scores = rev;
        }
        let body = score_body(&mut table);
        if peer == 0 {
            if bridge.get("_scores_wire").try_to::<PackedByteArray>().ok() == Some(body.clone()) {
                return;
            }
            bridge.set("_scores_wire", &body.to_variant());
        }
        if let Some(kinds) = self.kinds(bridge) {
            send(bridge, peer, kinds.score, &body);
        }
    }

    /// The scoreboard's table with the roster listed in it, `None` without one.
    fn open(&self, game: &mut Gd<Object>) -> Option<Gd<Object>> {
        let mut board = path(game, &["match_node", "scoreboard"])?;
        if self.scores.borrow().board.as_ref() != Some(&board) {
            static SCOREBOARD: Stock = Stock::new("gs_scoreboard.gd", &["score_table"]);
            let table = if SCOREBOARD.extends(&board) && SCOREBOARD.own(&board) == 0 {
                object(&board, "_table")
            } else {
                as_object(&board.call("score_table", &[]))
            };
            if table.is_none() {
                godot_error!(
                    "GSSimFcBridge: the scoreboard has no table: no scores or sides are sent"
                );
            }
            *self.scores.borrow_mut() = Scores {
                board: Some(board),
                table,
                ..Scores::default()
            };
        }
        let mut table = self.scores.borrow().table.clone()?;
        // A roster change replaces the array, so the same array is the same roster.
        let ids = super::driver::roster_ids(game);
        if !godot::global::is_same(&ids, &self.scores.borrow().ids) {
            let listed: PackedInt64Array = ids
                .try_to::<AnyArray>()
                .map(|ids| ids.iter_shared().map(|id| int(&id)).collect())
                .unwrap_or_default();
            #[cfg(feature = "rank")]
            if let Ok(mut native) = table
                .clone()
                .try_cast::<crate::score_table::GSSimScoreTable>()
            {
                native.bind_mut().table.seat(listed.as_slice());
            } else {
                table.call("seat", &[listed.to_variant()]);
            }
            #[cfg(not(feature = "rank"))]
            table.call("seat", &[listed.to_variant()]);
            self.scores.borrow_mut().ids = ids;
        }
        Some(table)
    }
}

fn pull_batch(batch: &mut Gd<Object>) -> Variant {
    if batch.get("_native_tried").booleanize() {
        return batch.get("_native");
    }
    #[cfg(feature = "net_pull_batch")]
    if batch
        .clone()
        .try_cast::<godot::classes::Script>()
        .is_ok_and(|script| {
            script
                .get_path()
                .to_string()
                .ends_with("/fc_net_pull_batch.gd")
        })
    {
        let native = crate::net_pull_batch::GSSimFpsNetPullBatch::new_gd().to_variant();
        batch.set("_native_tried", &true.to_variant());
        batch.set("_native", &native);
        return native;
    }
    batch.call("native", &[])
}

fn score_body(table: &mut Gd<Object>) -> PackedByteArray {
    #[cfg(feature = "rank")]
    if let Ok(native) = table
        .clone()
        .try_cast::<crate::score_table::GSSimScoreTable>()
    {
        return PackedByteArray::from(native.bind().table.score_body().as_slice());
    }
    table.call("score_body", &[]).try_to().unwrap_or_default()
}

pub(crate) fn weapon_ids(bridge: &Gd<Object>) -> Array<StringName> {
    let Some(mut roles) = path(bridge, &["_wire_content", "Roles"]) else {
        return Array::new();
    };
    super::player_net::wire_ids(&mut roles)
}

#[cfg(feature = "interp")]
pub(crate) fn shot_roster(
    targets: &Gd<Object>,
    registry: Gd<Object>,
    behaviours: AnyDictionary,
) -> Variant {
    super::side_bits::shot_roster(targets, registry, behaviours)
}

pub(crate) fn weapon_places(content: &Gd<Object>) -> VarDictionary {
    let Some(mut roles) = object(content, "Roles") else {
        return VarDictionary::new();
    };
    let stale = object(&roles, "Packs").is_some_and(|packs| packs.get("stale").booleanize());
    if stale || !roles.get("_scanned").booleanize() {
        roles.call("ensure", &[]);
    }
    let (Ok(mut table), Ok(packs), Ok(all)) = (
        roles
            .get("_native")
            .try_to::<Gd<super::roles::GSSimFcRoles>>(),
        roles.get("pack_ids").try_to::<Array<StringName>>(),
        roles.get("_all_ids").try_to::<Array<StringName>>(),
    ) else {
        return VarDictionary::new();
    };
    table.bind_mut().wire_places(packs, all)
}

fn revision(table: &Gd<Object>, name: &str) -> i64 {
    #[cfg(feature = "rank")]
    if let Ok(native) = table
        .clone()
        .try_cast::<crate::score_table::GSSimScoreTable>()
    {
        let bound = native.bind();
        return if name == "sides_rev" {
            bound.table.sides_rev()
        } else {
            bound.table.scores_rev()
        };
    }
    int(&table.clone().call(name, &[]))
}

fn send(bridge: &mut Gd<Object>, peer: i64, kind: i64, body: &PackedByteArray) {
    crate::fatal_contact::send::event(bridge, peer, kind, body.clone());
}

/// Whether the objectives are capture points; the points use the flags' message, the two never run together.
fn captures(objectives: &Gd<Object>) -> bool {
    objectives.get("layout").stringify() == "cp"
}

fn wire_text(mut objectives: Gd<Object>, tick: i64, force: bool) -> GString {
    let none = GString::new();
    let points = captures(&objectives);
    let (Some(game), Some(mut state)) = (
        object(&objectives, "game"),
        object(&objectives, if points { "manager" } else { "ctf" }),
    ) else {
        return none;
    };
    if !game.get("is_authority").booleanize() {
        return none;
    }
    let rate = int(&game.get("tick_rate"));
    let since = tick - int(&objectives.get("_wire_tick"));
    if !force && since < (rate / 8).max(1) {
        return none;
    }
    let wire = if points {
        let mut wire = VarDictionary::new();
        wire.set("cp", &state.call("to_wire", &[]));
        wire
    } else {
        let Ok(mut wire) = state.call("to_json_wire", &[]).try_to::<VarDictionary>() else {
            return none;
        };
        flag_parts(&objectives, &game, &mut wire);
        wire
    };
    let text = godot::classes::Json::stringify(&wire.to_variant());
    if !force && since < rate * REPEAT_SECONDS && text == objectives.get("_last_wire").stringify() {
        return none;
    }
    objectives.set("_last_wire", &text.to_variant());
    objectives.set("_wire_tick", &tick.to_variant());
    text
}

/// The server's flag view, its carry rule and which flags fly.
fn flag_parts(objectives: &Gd<Object>, game: &Gd<Object>, wire: &mut VarDictionary) {
    let bit = |of: Option<Gd<Object>>, name: &str| {
        i64::from(of.is_some_and(|of| of.get(name).booleanize()))
    };
    let shown = object(game, "ctf_view");
    let mut view = VarDictionary::new();
    view.set("i", &bit(shown.clone(), "indicator").to_variant());
    view.set("x", &bit(shown, "see_through").to_variant());
    wire.set("view", &view.to_variant());
    let mut moving = VarArray::new();
    if let Ok(motion) = objectives.get("flag_motion").try_to::<AnyDictionary>() {
        for (team, at) in motion.iter_shared() {
            if at.try_to::<Vector3>().is_ok_and(|at| at != Vector3::INF) {
                moving.push(&team);
            }
        }
    }
    let mut carry = VarDictionary::new();
    carry.set(
        "oh",
        &bit(object(objectives, "FcFlagCarry"), "one_hand").to_variant(),
    );
    carry.set("mv", &moving.to_variant());
    wire.set("fc", &carry.to_variant());
}
