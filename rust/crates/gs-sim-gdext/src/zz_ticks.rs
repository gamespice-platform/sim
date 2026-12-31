//! game-zombie-zone's tick, interval and nav-build loops: the bridge's server and client ticks, the crates, floor loot
//! and restock walks, held map UIs, the choke notes and the navigation build's stepping. Every method is static and
//! works on the script object it is given, so a script callback may call back in.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{AStar3D, Node, Time};
use godot::prelude::*;

use crate::gs_net::input_path;
#[path = "zz_ticks/net.rs"]
pub(crate) mod net;
mod shelves;

type Obj = Gd<Object>;

fn as_obj(v: Variant) -> Option<Obj> {
    v.try_to::<Option<Obj>>()
        .ok()
        .flatten()
        .filter(|o| o.is_instance_valid())
}
fn obj(of: &Obj, name: &str) -> Option<Obj> {
    as_obj(of.get(name))
}
fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}
fn real(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to::<i64>().unwrap_or_default() as f64)
}
fn num(of: &Obj, name: &str) -> f64 {
    real(&of.get(name))
}
fn int(of: &Obj, name: &str) -> i64 {
    let v = of.get(name);
    v.try_to::<i64>()
        .unwrap_or_else(|_| v.try_to::<f64>().unwrap_or_default() as i64)
}
fn list(v: Variant) -> Vec<Variant> {
    v.try_to::<AnyArray>()
        .map(|a| a.iter_shared().collect())
        .unwrap_or_default()
}
fn keys(v: &Variant) -> Vec<Variant> {
    v.try_to::<AnyDictionary>()
        .map(|d| d.iter_shared().map(|(k, _)| k).collect())
        .unwrap_or_default()
}
fn at(dict: &Variant, key: &Variant) -> Option<Variant> {
    dict.try_to::<AnyDictionary>().ok().and_then(|d| d.get(key))
}
fn empty(v: &Variant) -> bool {
    v.try_to::<AnyDictionary>()
        .map(|d| d.is_empty())
        .unwrap_or(true)
}
fn key(name: &str) -> Variant {
    StringName::from(name).to_variant()
}
fn text(name: &str) -> Variant {
    GString::from(name).to_variant()
}

// The steps of `ZzNavJob.Step`, in its order.
const CACHE: i64 = 0;
const STRICT: i64 = 1;
const KEPT: i64 = 2;
const REACH_KEPT: i64 = 3;
const TRY: i64 = 4;
const SAVE: i64 = 5;
const DONE: i64 = 6;

/// The current builder for `heights`, made first when there is none; true when it finished.
fn drive(job: &mut Obj, heights: VarArray, deadline: i64) -> bool {
    let mut builder = match obj(job, "_builder") {
        Some(builder) => builder,
        None => {
            let Ok(make) = job.get("make_builder").try_to::<Callable>() else {
                return false;
            };
            let info = job.get("_info");
            let Some(mut made) = as_obj(make.call(&[heights.to_variant(), info.clone()])) else {
                return false;
            };
            made.set("workers", &job.get("workers"));
            made.set("log_summary", &false.to_variant());
            made.call("begin", &[job.get("map_id"), job.get("digest")]);
            let mut lock = obj(job, "_lock");
            if let Some(lock) = lock.as_mut() {
                lock.call("lock", &[]);
            }
            job.set("_builder", &made.to_variant());
            if int(job, "_builds_done") == 0 {
                // Links were dropped, so the later passes may build again: the bar is shared out up front.
                let rejected = at(&info, &text("rejected"))
                    .map(|v| real(&v))
                    .unwrap_or(0.0);
                job.set(
                    "_builds_expected",
                    &(if rejected == 0.0 { 1i64 } else { 3 }).to_variant(),
                );
            }
            if let Some(lock) = lock.as_mut() {
                lock.call("unlock", &[]);
            }
            made
        }
    };
    let mut budget = 0.0;
    if deadline >= 0 {
        let now = Time::singleton().get_ticks_usec() as i64;
        budget = ((deadline - now) as f64 / 1000.0).max(0.05);
    }
    builder.call("step", &[budget.to_variant()]).booleanize()
}

fn built(job: &mut Obj) -> Variant {
    let result = obj(job, "_builder")
        .map(|mut b| b.call("result", &[]))
        .unwrap_or_default();
    job.call("_after_build", &[]);
    result
}

fn set_step(job: &mut Obj, step: i64) {
    job.set("_step", &step.to_variant());
}

/// The strictest link test that loses no post and under 1% of the ground, else the loose graph.
fn do_try(job: &mut Obj, deadline: i64) {
    let mut tried = job.get("_strict");
    if int(job, "_try") == 1 {
        let strictest: VarArray = list(job.get("strict_heights"))
            .last()
            .into_iter()
            .cloned()
            .collect();
        if !drive(job, strictest, deadline) {
            return;
        }
        tried = built(job);
    }
    let Ok(reach) = job.get("reach").try_to::<Callable>() else {
        return;
    };
    let found: Vector2i = reach.call(&[tried.clone()]).try_to().unwrap_or_default();
    let kept: Vector2i = job.get("_kept_reach").try_to().unwrap_or_default();
    if found.x >= kept.x && found.y as i64 * 100 >= kept.y as i64 * 99 {
        job.set("nav", &tried);
        set_step(job, SAVE);
        return;
    }
    let tries = int(job, "_try") + 1;
    job.set("_try", &tries.to_variant());
    if tries > 1 {
        let loose = job.get("_kept");
        job.set("nav", &loose);
        set_step(job, SAVE);
    }
}

/// Sets point `i`'s weight on `astar` (`with`'s search) to what `on`'s bad points say now.
fn sync_weight(
    data: &mut Obj,
    bad: &Variant,
    with: &mut Option<Obj>,
    astar: &mut Gd<AStar3D>,
    i: i64,
) {
    if !astar.has_point(i) {
        return;
    }
    let mut now = match with.as_mut() {
        None => 1.0,
        Some(with) => {
            let point = [i.to_variant()];
            let (area, flags) = (data.call("area_of", &point), data.call("flags_of", &point));
            real(&with.call("cost_multiplier", &[area, flags]))
        }
    };
    if let Some(mark) = at(bad, &i.to_variant())
        && let Some(factor) = list(mark).get(1)
    {
        now *= real(factor);
    }
    if godot::global::is_equal_approx(astar.get_point_weight_scale(i) as f64, now) {
        return;
    }
    astar.set_point_weight_scale(i, now as f32);
    // What `GSNpcNavNativeSearch` keeps on the graph: its gs-sim copy, or false.
    if astar.has_meta("gs_search")
        && let Some(mut sim) = as_obj(astar.get_meta("gs_search"))
    {
        let weight = astar.get_point_weight_scale(i);
        sim.call("set_weight", &[i.to_variant(), weight.to_variant()]);
    }
}

fn tell_one(
    bridge: &mut Obj,
    net: &mut Obj,
    event: &mut Obj,
    peer: i64,
    kind: i64,
    body: &PackedByteArray,
) {
    // Not before READY: a client builds `Server/ZombieZone` after signon.
    let ready = at(&bridge.get("_ready_peers"), &peer.to_variant()).is_some();
    if flag(net, "is_server") && !ready {
        let dropped = int(bridge, "unready_dropped") + 1;
        bridge.set("unready_dropped", &dropped.to_variant());
        return;
    }
    net::send_message(net, event, peer, kind, body, false);
}

fn broadcast_body(bridge: &mut Obj, event: &mut Obj, kind: i64, body: &PackedByteArray) {
    let Some(mut net) = obj(bridge, "net") else {
        return;
    };
    if !flag(&net, "is_server") || body.is_empty() {
        return;
    }
    for peer in keys(&bridge.get("_ready_peers")) {
        let peer = real(&peer) as i64;
        if peer > 0 {
            tell_one(bridge, &mut net, event, peer, kind, body);
        }
    }
}

fn ticked(bridge: &mut Obj, tick: i64, seat_wire: &mut Obj, toy: &mut Obj) {
    if int(bridge, "_game_ticked_for") == tick {
        return;
    }
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    bridge.set("_game_ticked_for", &tick.to_variant());
    let behaviours = bridge.get("_behaviours");
    #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
    let wire = seat_wire
        .clone()
        .try_cast::<crate::seat::GSSimSeatWire>()
        .ok();
    #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
    if let Some(wire) = &wire {
        wire.bind().commands(behaviours.to());
    } else {
        seat_wire.call("commands", std::slice::from_ref(&behaviours));
    }
    #[cfg(not(all(feature = "motor", feature = "net_pack", feature = "weapon_net")))]
    seat_wire.call("commands", std::slice::from_ref(&behaviours));
    static GAME: crate::stock::Stock = crate::stock::Stock::new("zz_game.gd", &["tick_once"]);
    if GAME.extends(&game) && GAME.own(&game) == 0 {
        crate::zz_tick::GSSimZzTick::tick_once(game, tick);
    } else {
        game.call("tick_once", &[tick.to_variant()]);
    }
    // Everything as the tick left it, before the snapshot: the toys, the zombies and the survivors.
    if let Ok(mirror) = toy
        .clone()
        .try_cast::<crate::body_mirror::GSSimBodyMirror>()
    {
        let mirror = mirror.bind();
        mirror.pull_list(bridge.get("_toy_nets").to());
        mirror.pull_all(bridge.get("_zombie_nets").to());
    } else if let Some(mut mirror) = as_obj(toy.call("mirror", &[])) {
        mirror.call("pull_list", &[bridge.get("_toy_nets")]);
        mirror.call("pull_all", &[bridge.get("_zombie_nets")]);
    }
    #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
    if let Some(wire) = wire {
        let scale = obj(bridge, "_seat_scale").map_or(1.0, |sync| num(&sync, "timer_scale"));
        wire.bind().pull_all(behaviours.to(), scale);
        return;
    }
    seat_wire.call("pull_all", &[behaviours]);
}

/// Walks the choke `at` index out of the load table.
fn release(load: &mut VarDictionary, i: i64) {
    if i >= 0 {
        let n = load.get(i).map(|v| real(&v) as i64).unwrap_or(0);
        load.set(i, (n - 1).max(0));
    }
}

fn flat(a: Vector3, b: Vector3) -> f64 {
    Vector2::new(a.x - b.x, a.z - b.z).length() as f64
}

fn choke_at(choke: &Variant) -> Vector3 {
    at(choke, &text("at"))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzTicks {}

#[godot_api]
impl GSSimZzTicks {
    /// `ZzNetBridge.ensure_game_ticked`: gs-net's player work asks for it behaviour by behaviour, the game runs once
    /// a tick. `ctx` is `server_tick`'s.
    #[func]
    fn ensure_game_ticked(mut bridge: Obj, tick: i64, ctx: AnyDictionary) {
        crate::calls::hit("GSSimZzTicks.ensure_game_ticked");
        let v = |k: &str| ctx.get(k).unwrap_or_default();
        if let (Some(mut seat_wire), Some(mut toy)) = (as_obj(v("seat_wire")), as_obj(v("toy"))) {
            ticked(&mut bridge, tick, &mut seat_wire, &mut toy);
        }
    }

    /// `ZzNetBridge.server_tick`. `ctx` holds the script's preloads and constants.
    #[func]
    fn server_tick(mut bridge: Obj, tick: i64, ctx: AnyDictionary) {
        crate::calls::hit("GSSimZzTicks.server_tick");
        let v = |k: &str| ctx.get(k).unwrap_or_default();
        let (Some(mut event), Some(mut seat_wire), Some(mut toy), Some(_events)) = (
            as_obj(v("event")),
            as_obj(v("seat_wire")),
            as_obj(v("toy")),
            as_obj(v("events")),
        ) else {
            return;
        };
        bridge.set("_tick", &tick.to_variant());
        bridge.set("_game_ticked_for", &(-1i64).to_variant());

        // Possession is built when play begins, after attach; hear it from then on.
        if let Some(mut possession) = obj(&bridge, "game").and_then(|g| obj(&g, "possession")) {
            let heard = Callable::from_object_method(&bridge, "_on_possession_changed");
            if !possession.is_connected("changed", &heard) {
                possession.connect("changed", &heard);
            }
        }

        if let Some(mut net) = obj(&bridge, "net") {
            bridge.set("_in_server_tick", &true.to_variant());
            crate::net_frame::server_tick(net.clone(), tick);
            bridge.set("_in_server_tick", &false.to_variant());
            let gone = bridge.get("_unregistered_in_tick");
            let ids = list(gone.clone());
            if !ids.is_empty() {
                if let (Some(mut registry), Some(mut history)) =
                    (obj(&net, "registry"), obj(&net, "history"))
                {
                    for id in ids {
                        if !registry.call("has", std::slice::from_ref(&id)).booleanize() {
                            history.call("forget", &[id]);
                        }
                    }
                }
                gone.call("clear", &[]);
            }
        }

        // `net.server_tick` drives the entities, but a server with nobody on it has no behaviours, and its round clock
        // must still run.
        ticked(&mut bridge, tick, &mut seat_wire, &mut toy);

        if tick % real(&v("clock_every")).max(1.0) as i64 == 0 {
            let clock = net::clock_body(&mut bridge);
            broadcast_body(
                &mut bridge,
                &mut event,
                real(&v("clock_kind")) as i64,
                &clock,
            );
            net::broadcast_nav(&mut bridge, &mut event);
            let held = obj(&bridge, "game")
                .map(|g| net::survival_state(&g))
                .unwrap_or_default();
            if !empty(&held) {
                let body = net::survival_body(&held);
                broadcast_body(
                    &mut bridge,
                    &mut event,
                    real(&v("survival_kind")) as i64,
                    &body,
                );
            }
        }
    }

    /// `body` to every ready peer.
    #[func]
    fn broadcast(mut bridge: Obj, mut event: Obj, kind: i64, body: PackedByteArray) {
        crate::calls::hit("GSSimZzTicks.broadcast");
        broadcast_body(&mut bridge, &mut event, kind, &body);
    }

    /// `body` to one peer, counted and dropped before it is ready.
    #[func]
    fn tell(mut bridge: Obj, mut event: Obj, peer: i64, kind: i64, body: PackedByteArray) {
        crate::calls::hit("GSSimZzTicks.tell");
        if peer <= 0 || body.is_empty() {
            return;
        }
        if let Some(mut net) = obj(&bridge, "net") {
            tell_one(&mut bridge, &mut net, &mut event, peer, kind, &body);
        }
    }

    /// `ZzNetBridge.client_tick`: the command into the history, sent, and predicted once.
    #[func]
    fn client_tick(
        mut bridge: Obj,
        tick: i64,
        command: Variant,
        slot: i64,
        actions: i64,
        ctx: AnyDictionary,
    ) {
        crate::calls::hit("GSSimZzTicks.client_tick");
        let v = |k: &str| ctx.get(k).unwrap_or_default();
        let Some(mut net) = obj(&bridge, "net") else {
            return;
        };
        let Some(mut game) = obj(&bridge, "game") else {
            return;
        };
        if flag(&net, "is_server") {
            return;
        }
        let (Some(mut packet_script), Some(mut command_script)) =
            (as_obj(v("packet")), as_obj(v("command")))
        else {
            return;
        };
        bridge.set("_tick", &tick.to_variant());
        let Some(clock) = obj(&net, "clock") else {
            return;
        };
        let duration = crate::net_clock_frame::tick_duration(&clock);
        let wanted = if command.is_nil() {
            command_script.call("new", &[])
        } else {
            command
        };
        let Some(mut packet) = as_obj(packet_script.call("new", &[])) else {
            return;
        };
        packet.set("tick", &tick.to_variant());
        packet.set("delta", &duration.to_variant());
        packet.set("move", &wanted);
        packet.set("slot", &slot.to_variant());
        packet.set("actions", &actions.to_variant());

        // Into the local history before predicting: reconciliation replays it.
        let Some(mut inputs) = obj(&net, "_local_inputs") else {
            return;
        };
        crate::gs_net::input_path::keep(&mut inputs, &packet);

        let mine = at(&bridge.get("_behaviours"), &bridge.get("local_player_id")).and_then(as_obj);
        if let Some(mut mine) = mine {
            mine.set("last_move", &wanted);
            mine.set("last_slot", &slot.to_variant());
            if let Some(mut player) = obj(&mine, "player") {
                player.set("wanted_slot", &slot.to_variant());
            }
        }

        if let Some(mut link) = obj(&bridge, "link") {
            let copies = real(&v("copies")) as i64;
            let payload = input_path::kept_on(&mut bridge)
                .bind()
                .packet(&net, &packet, copies);
            crate::gs_net::game_link::send(
                &mut link,
                crate::gs_net::game_link::Route::Input,
                1,
                payload,
            );
        }

        // One predicted player; everybody else is drawn from snapshots.
        if int(&bridge, "_client_ticked_for") == tick {
            return;
        }
        bridge.set("_client_ticked_for", &tick.to_variant());
        crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());

        // The clocks a client shows, advanced between the messages that correct them.
        let elapsed = num(&game, "phase_elapsed") + duration;
        game.set("phase_elapsed", &elapsed.to_variant());
        if int(&game, "phase") == real(&v("play_phase")) as i64
            && crate::zz_asks::is_survival(&game)
        {
            let elapsed = num(&game, "survival_elapsed") + duration;
            game.set("survival_elapsed", &elapsed.to_variant());
        }
        for name in ["remote_seconds_left", "remote_next_round"] {
            let left = num(&game, name);
            if left > 0.0 {
                game.set(name, &(left - duration).max(0.0).to_variant());
            }
        }
        let survival = game.get("remote_survival");
        if let Ok(mut survival) = survival.try_to::<VarDictionary>() {
            let left = survival.get("left").map(|v| real(&v)).unwrap_or(-1.0);
            if left > 0.0 {
                survival.set("left", (left - duration).max(0.0));
            }
        }
    }

    /// `ZzNetBridge._process`: the server follows its interest settings; a client hides, four times a second, the
    /// zombies the server stopped sending.
    #[func]
    fn bridge_frame(mut bridge: Obj, delta: f64, ctx: AnyDictionary) {
        crate::calls::hit("GSSimZzTicks.bridge_frame");
        let v = |k: &str| ctx.get(k).unwrap_or_default();
        let Some(net) = obj(&bridge, "net") else {
            return;
        };
        if flag(&net, "is_server") {
            let config = obj(&bridge, "game").and_then(|g| obj(&g, "config"));
            if let (Some(config), Some(interest)) = (config, obj(&net, "interest")) {
                net::interest(&mut bridge, interest, config);
            }
            return;
        }
        let waited = num(&bridge, "_stale_clock") + delta;
        if waited < 0.25 {
            bridge.set("_stale_clock", &waited.to_variant());
            return;
        }
        bridge.set("_stale_clock", &0.0f64.to_variant());
        let mine = at(&bridge.get("_behaviours"), &bridge.get("local_player_id")).and_then(as_obj);
        let Some(player) = mine.and_then(|m| obj(&m, "player")) else {
            return;
        };
        let Some(mut mirrors) = obj(&bridge, "_mirrors") else {
            return;
        };
        let here = player.get("global_position");
        let limits = Vector2::new(real(&v("stale_msec")) as f32, real(&v("near_kept")) as f32);
        let ticks = Time::singleton().get_ticks_msec();
        #[cfg(all(feature = "survivors", feature = "interp"))]
        if let Ok(native) = mirrors
            .clone()
            .try_cast::<crate::zz_mirrors::GSSimZzMirrors>()
        {
            native.bind().hide_unheard(
                bridge.get("_zombie_mirrors").to(),
                obj(&net, "interpolator"),
                here.to(),
                ticks as i64,
                limits,
                v("brute").to(),
            );
            return;
        }
        mirrors.call(
            "hide_unheard",
            &[
                bridge.get("_zombie_mirrors"),
                net.get("interpolator"),
                here,
                (ticks as i64).to_variant(),
                limits.to_variant(),
                v("brute"),
            ],
        );
    }

    /// The box rules as the config has them now; `lost` is `GSPropBodyBox.LostMode`'s (REMOVE, LAST_REST).
    #[func]
    fn box_rules(mut body_box: Obj, config: Obj, lost: Vector2i) {
        crate::calls::hit("GSSimZzTicks.box_rules");
        if let Some(mut rules) = obj(&body_box, "rules") {
            rules.set("enabled", &flag(&config, "physics_crates").to_variant());
            rules.set(
                "max_awake",
                &int(&config, "crate_max_active").max(1).to_variant(),
            );
            rules.set("push_scale", &config.get("crate_push"));
        }
        body_box.set("sleep_after", &config.get("crate_sleep_seconds"));
        body_box.set("fall_limit", &config.get("crate_fall_limit"));
        let mode = if int(&config, "crate_lost") == 1 {
            lost.x
        } else {
            lost.y
        };
        body_box.set("lost_mode", &mode.to_variant());
    }

    /// `ZzCrates.tick`: due bombs, the pushes on the crates, and the moved ones out at the sync rate.
    #[func]
    pub(crate) fn crates_tick(mut crates: Obj, delta: f64, move_epsilon: f64, lost: Vector2i) {
        crate::calls::hit("GSSimZzTicks.crates_tick");
        let Some(mut game) = obj(&crates, "game") else {
            return;
        };
        if !empty(&crates.get("_bombs")) {
            let now = crate::zz_asks::now(&game);
            let due = obj(&crates, "_timers")
                .map(|mut t| {
                    t.call(
                        "keys_due",
                        &[crates.get("_bombs"), text("at_time"), now.to_variant()],
                    )
                })
                .unwrap_or_default();
            for id in list(due) {
                // An earlier one's blast may have ended the round and cleared this one.
                let Some(live) = at(&crates.get("_bombs"), &id).and_then(as_obj) else {
                    continue;
                };
                let Some(mut loot) = obj(&game, "loot") else {
                    break;
                };
                let spot = loot.call("position_of", std::slice::from_ref(&id));
                loot.call("remove", &[id]);
                game.call(
                    "explode",
                    &[
                        spot,
                        live.get("radius"),
                        live.get("damage"),
                        live.get("owner"),
                        key("box"),
                        1.0f64.to_variant(),
                    ],
                );
            }
        }

        let toys = crates.get("_toys");
        if empty(&toys) {
            return;
        }
        let Some(body_box) = obj(&crates, "_box") else {
            return;
        };
        if !body_box
            .clone()
            .try_cast::<Node>()
            .is_ok_and(|n| n.is_inside_tree())
        {
            return;
        }
        let (Some(config), Some(loot), Some(mut walkers)) = (
            obj(&game, "config"),
            obj(&game, "loot"),
            obj(&crates, "_walkers"),
        ) else {
            return;
        };
        let mut body_box = body_box;
        Self::box_rules(body_box.clone(), config.clone(), lost);
        if !obj(&body_box, "rules").is_some_and(|r| flag(&r, "enabled")) {
            return;
        }
        walkers.call(
            "push_survivors",
            &[game.get("players"), body_box.to_variant()],
        );
        if flag(&config, "crate_zombie_push")
            && let Some(mut spawner) = obj(&game, "horde").and_then(|h| obj(&h, "spawner"))
        {
            let npcs = spawner.call("all_npcs", &[]);
            walkers.call("push_zombies", &[npcs, body_box.to_variant()]);
        }
        body_box.call("advance", &[delta.to_variant()]);

        let (entries, sent, pending) = (
            loot.get("entries"),
            crates.get("_sent"),
            crates.get("_pending"),
        );
        walkers.call(
            "note_moved",
            &[
                toys.clone(),
                entries.clone(),
                sent.clone(),
                pending.clone(),
                move_epsilon.to_variant(),
            ],
        );
        let since = num(&crates, "_since_sync") + delta;
        crates.set("_since_sync", &since.to_variant());
        if empty(&pending) || since < 1.0 / num(&config, "crate_sync_hz").max(1.0) {
            return;
        }
        crates.set("_since_sync", &0.0f64.to_variant());
        let batch = walkers.call("take_moved", &[toys, entries, sent, pending]);
        if batch.try_to::<AnyArray>().is_ok_and(|b| !b.is_empty()) {
            crates.emit_signal("moved_many", &[batch]);
        }
    }

    /// `ZzLoot.tick`: what has lain past its end goes.
    #[func]
    pub(crate) fn loot_tick(mut loot: Obj) {
        crate::calls::hit("GSSimZzTicks.loot_tick");
        let Some(game) = obj(&loot, "game") else {
            return;
        };
        let now = crate::zz_asks::now(&game);
        if now < num(&loot, "_next_end") {
            return;
        }
        loot.set("_next_end", &f64::INFINITY.to_variant());
        for id in keys(&loot.get("entries")) {
            let Some(entry) = at(&loot.get("entries"), &id) else {
                continue;
            };
            let until = at(&entry, &text("until")).map(|v| real(&v)).unwrap_or(0.0);
            if until > 0.0 && now >= until {
                #[cfg(all(
                    feature = "survivors",
                    feature = "zombie",
                    feature = "volumes",
                    feature = "figure",
                    feature = "present"
                ))]
                crate::zz::loot::remove(&mut loot, id.to(), StringName::new());
                #[cfg(not(all(
                    feature = "survivors",
                    feature = "zombie",
                    feature = "volumes",
                    feature = "figure",
                    feature = "present"
                )))]
                loot.call("remove", &[id, key("")]);
            } else if until > 0.0 {
                let next = num(&loot, "_next_end").min(until);
                loot.set("_next_end", &next.to_variant());
            }
        }
    }

    /// `ZzSpawners.tick`: the weapon spawner, the trader's window, and the shelves due a restock.
    #[func]
    pub(crate) fn spawners_tick(mut spawners: Obj, mut log: Obj) {
        crate::calls::hit("GSSimZzTicks.spawners_tick");
        let Some(mut game) = obj(&spawners, "game") else {
            return;
        };
        let now = crate::zz_asks::now(&game);
        if let Some(mut spawner) = obj(&spawners, "spawner") {
            static SPAWN: crate::stock::Stock =
                crate::stock::Stock::new("gs_weapon_spawner.gd", &["tick"]);
            if SPAWN.extends(&spawner)
                && SPAWN.own(&spawner) == 0
                && let Ok(native) = spawner
                    .get("_ticks")
                    .try_to::<Gd<crate::weapon_ticks::GSSimWeaponTicks>>()
            {
                crate::weapon_ticks::GSSimWeaponTicks::spawner(native, spawner, now);
            } else {
                spawner.call("tick", vslice![now]);
            }
        }

        let open = shelves::window(&mut spawners, &game)
            && crate::zz_asks::trader(&spawners, "trader_enabled", "enabled");
        if open != flag(&spawners, "_open") {
            spawners.set("_open", &open.to_variant());
            let mut said = VarDictionary::new();
            said.set("open", open);
            log.call(
                "debug",
                &[
                    text("zz.spawners"),
                    text("the trader changed"),
                    said.to_variant(),
                ],
            );
            game.emit_signal("shop_changed", &[]);
        }
        let present = flag(&spawners, "_open")
            || !crate::zz_asks::trader(&spawners, "trader_despawn", "despawn");
        if present != flag(&spawners, "_present") {
            spawners.set("_present", &present.to_variant());
            if present {
                shelves::stock_all(&mut spawners);
            } else {
                crate::zz_asks::list(&spawners, "_restock").clear();
                if let Some(mut loot) = obj(&game, "loot") {
                    for id in keys(&spawners.get("_shelf")) {
                        #[cfg(all(
                            feature = "survivors",
                            feature = "zombie",
                            feature = "present",
                            feature = "figure",
                            feature = "volumes"
                        ))]
                        crate::zz::loot::remove(&mut loot, id.to(), StringName::new());
                        #[cfg(not(all(
                            feature = "survivors",
                            feature = "zombie",
                            feature = "present",
                            feature = "figure",
                            feature = "volumes"
                        )))]
                        loot.call("remove", &[id, key("")]);
                    }
                }
            }
        }

        let mut restock = crate::zz_asks::list(&spawners, "_restock");
        let mut due = Vec::new();
        for (index, row) in restock.iter_shared().enumerate() {
            if let Ok(row) = row.try_to::<VarDictionary>()
                && real(&row.at("at")) <= now
            {
                due.push((
                    index,
                    row.at("site").to::<StringName>(),
                    row.at("slot").to::<i64>(),
                ));
            }
        }
        for (index, _, _) in due.iter().rev() {
            restock.remove(*index);
        }
        for (_, site, slot) in due {
            shelves::stock(&mut spawners, &site, slot);
        }
    }

    /// What each held map UI's player is pressing, to the map's logic. `bits` is (fire, aim, use, jump).
    #[func]
    fn feed_uis(mut logic: Obj, mut game: Obj, bits: PackedInt32Array) {
        crate::calls::hit("GSSimZzTicks.feed_uis");
        let [fire, aim, using, jump] = [0, 1, 2, 3].map(|i| bits.get(i).unwrap_or_default() as i64);
        #[cfg(feature = "movers")]
        let entities = crate::map_io::active_uis(&mut logic);
        #[cfg(not(feature = "movers"))]
        let entities = list(logic.call("active_uis", &[]))
            .into_iter()
            .filter_map(as_obj)
            .collect::<Vec<_>>();
        for entity in entities {
            let index = entity.get("index");
            let holder = at(&game.get("ui_holders"), &index).unwrap_or_else(|| key(""));
            let player = crate::zz_asks::player(&game, &holder);
            let mut held = VarDictionary::new();
            let command = player
                .as_ref()
                .and_then(|p| obj(p, "controller"))
                .and_then(|c| obj(&c, "current_command"));
            if let (Some(player), Some(mut command)) = (player.as_ref(), command) {
                let stick: Vector2 = command.get("move").try_to().unwrap_or_default();
                let actions = int(player, "actions");
                let carrying = obj(&game, "prop_carry").is_some_and(|c| {
                    crate::zz_asks::dict(&c, "held").contains_key(&player.get("player_id"))
                });
                held.set("forward", stick.y > 0.3);
                held.set("back", stick.y < -0.3);
                held.set("right", stick.x > 0.3);
                held.set("left", stick.x < -0.3);
                // The attack key throws a held prop, it does not fire the gun.
                static COMMAND: crate::stock::Stock =
                    crate::stock::Stock::new("gs_fps_command.gd", &["is_pressed"]);
                let mut pressed = |bits: i64| {
                    if COMMAND.extends(&command) && COMMAND.own(&command) == 0 {
                        int(&command, "buttons") & bits != 0
                    } else {
                        command.call("is_pressed", vslice![bits]).booleanize()
                    }
                };
                held.set("attack", pressed(fire) && !carrying);
                held.set("attack2", actions & aim != 0);
                held.set("jump", pressed(jump));
                held.set("use", actions & using != 0);
            }
            #[cfg(feature = "movers")]
            crate::map_io::feed_ui(&mut logic, entity, held);
            #[cfg(not(feature = "movers"))]
            logic.call("feed_ui", &[index, held.to_variant()]);
        }
    }

    /// The held map UIs of `game`'s map, when there are any.
    #[func]
    pub(crate) fn feed_map_uis(game: Obj, bits: PackedInt32Array) {
        crate::calls::hit("GSSimZzTicks.feed_map_uis");
        if empty(&game.get("ui_holders")) {
            return;
        }
        let logic = obj(&game, "map")
            .and_then(|m| obj(&m, "mechanics"))
            .and_then(|m| obj(&m, "_logic"));
        if let Some(logic) = logic {
            Self::feed_uis(logic, game, bits);
        }
    }

    /// Where the zombie keyed `id` at `from` should go on its way to `goal`: a choke it was given, the least used of
    /// those on the way, until it is through; the goal when none. `ready` is `ZzNavNotes.State.READY`.
    #[func]
    pub(crate) fn choke_waypoint(
        notes: Obj,
        id: Variant,
        from: Vector3,
        goal: Vector3,
        ready: i64,
    ) -> Vector3 {
        crate::calls::hit("GSSimZzTicks.choke_waypoint");
        if int(&notes, "state") != ready {
            return goal;
        }
        let chokes = list(notes.get("chokes"));
        if chokes.is_empty() {
            return goal;
        }
        let (Ok(mut assigned), Ok(mut load)) = (
            notes.get("_assigned").try_to::<VarDictionary>(),
            notes.get("_load").try_to::<VarDictionary>(),
        ) else {
            return goal;
        };
        let time = num(&notes, "_time");
        let mut entry = match assigned
            .get(&id)
            .and_then(|e| e.try_to::<VarDictionary>().ok())
        {
            Some(entry) => entry,
            None => {
                // The least loaded choke ahead: a detour of a third and eight metres at most. Near its quarry, none.
                let direct = flat(from, goal);
                let mut best: i64 = -1;
                let mut best_score = f64::INFINITY;
                if direct >= 14.0 {
                    for (i, choke) in chokes.iter().enumerate() {
                        let spot = choke_at(choke);
                        let (there, onward) = (flat(from, spot), flat(spot, goal));
                        if there + onward > direct * 1.33 + 8.0 || onward > direct {
                            continue;
                        }
                        let used = load.get(i as i64).map(|v| real(&v)).unwrap_or(0.0);
                        let score = used * 6.0 + (there + onward - direct);
                        if score < best_score {
                            best_score = score;
                            best = i as i64;
                        }
                    }
                }
                let mut entry = VarDictionary::new();
                entry.set("at", best);
                entry.set("seen", time);
                assigned.set(&id, &entry);
                if best >= 0 {
                    let n = load.get(best).map(|v| real(&v) as i64).unwrap_or(0);
                    load.set(best, n + 1);
                    if let Ok(mut chosen) = notes.get("chosen").try_to::<VarDictionary>() {
                        let n = chosen.get(best).map(|v| real(&v) as i64).unwrap_or(0);
                        chosen.set(best, n + 1);
                    }
                }
                entry
            }
        };
        entry.set("seen", time);
        let i = entry.get("at").map(|v| real(&v) as i64).unwrap_or(-1);
        let Some(choke) = usize::try_from(i).ok().and_then(|i| chokes.get(i)) else {
            return goal;
        };
        let spot = choke_at(choke);
        // Through it: nearer the goal than the choke is, or at it.
        if flat(from, spot) < 3.5 || flat(from, goal) < flat(spot, goal) {
            release(&mut load, i);
            entry.set("at", -1i64);
            return goal;
        }
        spot
    }

    /// `ZzNavNotes.update`: forgets zombies not asked about for a while, and reads which chokes are overrun.
    #[func]
    pub(crate) fn nav_notes_update(mut notes: Obj, delta: f64, mut horde: Obj, ready: i64) {
        crate::calls::hit("GSSimZzTicks.nav_notes_update");
        let time = num(&notes, "_time") + delta;
        notes.set("_time", &time.to_variant());
        if int(&notes, "state") != ready || time < num(&notes, "_next_scan") {
            return;
        }
        let chokes_value = notes.get("chokes");
        let chokes = list(chokes_value.clone());
        if chokes.is_empty() {
            return;
        }
        notes.set("_next_scan", &(time + 0.5).to_variant());
        let limit = obj(&notes, "_config")
            .map(|c| int(&c, "bot_hold_overrun"))
            .unwrap_or(0);

        if let (Ok(mut assigned), Ok(mut load)) = (
            notes.get("_assigned").try_to::<VarDictionary>(),
            notes.get("_load").try_to::<VarDictionary>(),
        ) {
            let stale: Vec<(Variant, i64)> = assigned
                .iter_shared()
                .filter_map(|(id, entry)| {
                    let seen = at(&entry, &text("seen")).map(|v| real(&v)).unwrap_or(0.0);
                    let i = at(&entry, &text("at"))
                        .map(|v| real(&v) as i64)
                        .unwrap_or(-1);
                    (time - seen > 2.0).then_some((id, i))
                })
                .collect();
            for (id, i) in stale {
                release(&mut load, i);
                assigned.remove(&id);
            }
        }

        static HORDE: crate::stock::Stock =
            crate::stock::Stock::new("zz_horde.gd", &["choke_counts"]);
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain"
        ))]
        let near = if HORDE.extends(&horde) && HORDE.own(&horde) == 0 {
            let (Ok(mut tables), Ok(grid)) = (
                horde
                    .get("tables")
                    .try_to::<Gd<crate::zz::horde::GSSimZzHorde>>(),
                horde.get("crowd").try_to(),
            ) else {
                return;
            };
            tables.bind_mut().choke_counts(
                grid,
                chokes_value.to(),
                4.5,
                notes.get("_passed").to(),
                notes.get("visited").to(),
            )
        } else {
            horde
                .call(
                    "choke_counts",
                    &[chokes_value, notes.get("_passed"), notes.get("visited")],
                )
                .try_to()
                .unwrap_or_default()
        };
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain"
        )))]
        let near: PackedInt32Array = horde
            .call(
                "choke_counts",
                &[chokes_value, notes.get("_passed"), notes.get("visited")],
            )
            .try_to()
            .unwrap_or_default();
        for (i, choke) in chokes.iter().enumerate() {
            let Ok(mut choke) = choke.try_to::<VarDictionary>() else {
                continue;
            };
            let count = near.get(i).unwrap_or_default() as i64;
            let over = choke.get("overrun").is_some_and(|v| v.booleanize());
            choke.set("overrun", count >= limit || (over && count > limit / 2));
        }
    }

    /// Hands `copy`'s search for `with` to `on`, with the bad points' weights as `on` has them now. Nothing when the
    /// copy built none or `on` has its own already.
    #[func]
    fn take_search(mut on: Obj, copy: Obj, with: Variant) {
        crate::calls::hit("GSSimZzTicks.take_search");
        let search_key = on.call("_native_key", std::slice::from_ref(&with));
        let Some(mut astar) = at(&copy.get("_native"), &search_key)
            .and_then(as_obj)
            .and_then(|a| a.try_cast::<AStar3D>().ok())
        else {
            return;
        };
        if at(&on.get("_native"), &search_key).is_some() {
            return;
        }
        let Some(mut data) = obj(&on, "data") else {
            return;
        };
        let mut with = as_obj(with);
        let bad = on.get("_bad");
        for i in keys(&bad) {
            sync_weight(&mut data, &bad, &mut with, &mut astar, real(&i) as i64);
        }
        for i in keys(&copy.get("_bad")) {
            if at(&bad, &i).is_none() {
                sync_weight(&mut data, &bad, &mut with, &mut astar, real(&i) as i64);
            }
        }
        if let Ok(mut native) = on.get("_native").try_to::<VarDictionary>() {
            native.set(&search_key, &astar);
        }
        if let Ok(mut patched) = on.get("_patched").try_to::<VarDictionary>() {
            patched.set(astar.instance_id().to_i64(), true);
        }
    }

    /// `ZzNavJob.step`: works for about `budget_ms` (0 = to the end); true when finished.
    #[func]
    pub(crate) fn nav_step(mut job: Obj, budget_ms: f64) -> bool {
        crate::calls::hit("GSSimZzTicks.nav_step");
        let deadline = if budget_ms > 0.0 {
            Time::singleton().get_ticks_usec() as i64 + (budget_ms * 1000.0) as i64
        } else {
            -1
        };
        loop {
            let step = int(&job, "_step");
            if step == DONE {
                return true;
            }
            if flag(&job, "_cancelled") {
                return false;
            }
            match step {
                CACHE => {
                    job.call("_do_cache", &[]);
                }
                STRICT => {
                    let heights: VarArray = list(job.get("strict_heights")).into_iter().collect();
                    if drive(&mut job, heights, deadline) {
                        let strict = built(&mut job);
                        job.set("_strict", &strict);
                        let rejected = at(&job.get("_info"), &text("rejected"))
                            .map(|v| real(&v))
                            .unwrap_or(0.0);
                        if rejected == 0.0 {
                            job.set("nav", &strict);
                            set_step(&mut job, SAVE);
                        } else {
                            set_step(&mut job, KEPT);
                        }
                    }
                }
                KEPT => {
                    if drive(&mut job, VarArray::new(), deadline) {
                        let loose = built(&mut job);
                        job.set("_kept", &loose);
                        set_step(&mut job, REACH_KEPT);
                    }
                }
                REACH_KEPT => {
                    if let Ok(reach) = job.get("reach").try_to::<Callable>() {
                        let found = reach.call(&[job.get("_kept")]);
                        job.set("_kept_reach", &found);
                    }
                    set_step(&mut job, TRY);
                }
                TRY => do_try(&mut job, deadline),
                SAVE => {
                    job.call("_do_save", &[]);
                    job.set("_stage_name", &text("done"));
                    set_step(&mut job, DONE);
                }
                _ => return false,
            }
            if deadline >= 0
                && Time::singleton().get_ticks_usec() as i64 >= deadline
                && int(&job, "_step") != DONE
            {
                return false;
            }
        }
    }
}
