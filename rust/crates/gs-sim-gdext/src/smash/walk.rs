//! Crew steps. A roster owns the carry while batched, and the controller's
//! simulated signal owns it when a custom hull view or the load gate takes over.

use crate::copter::GSSimCopter;
use super::game::{GAME, Obj, flag, int, players, sim};
use crate::game_frame::obj;
use crate::roster_step::GSSimRosterStep;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Node, RefCounted};
use godot::prelude::*;

static ROWS: Stock = Stock::new("sc_rows.gd", &["ready", "tick", "release"]);
static VIEW: Stock = Stock::new("sc_hull_view.gd", &["around"]);
static PLAYER: Stock = Stock::new(
    "sc_player.gd",
    &[
        "simulate",
        "before_tick",
        "step_controller",
        "_tick_controller",
        "is_alive",
        "pace_scale",
    ],
);

fn take(rows: &mut Obj, taken: bool) {
    if flag(rows, "_taken") == taken {
        return;
    }
    rows.set("_taken", &taken.to_variant());
    for v in rows.get("_seated").to::<AnyArray>().iter_shared() {
        let Ok(player) = v.try_to::<Obj>() else {
            continue;
        };
        let (Some(mut controller), Ok(carry)) = (
            obj(&player, "controller"),
            player.get("_carry").try_to::<Callable>(),
        ) else {
            continue;
        };
        // The carry is the roster's while it walks everybody, and the controller's signal's otherwise.
        if controller.is_connected("simulated", &carry) == taken {
            if taken {
                controller.disconnect("simulated", &carry);
            } else {
                controller.connect("simulated", &carry);
            }
        }
    }
}

fn reseat(rows: &mut Obj, game: &Obj) {
    let seating = rows.get("_seated").to::<AnyArray>();
    let current = players(game);
    if seating.len() == current.len()
        && seating
            .iter_shared()
            .zip(current.iter_shared())
            .all(|(a, (_, b))| a == b)
    {
        return;
    }
    take(rows, false);
    rows.call("_seat", vslice![current]);
}

fn batch(game: &Obj, rows: &mut Obj, tick: i64, delta: f64) -> Option<()> {
    let view = obj(game, "hull_view");
    let rules = obj(game, "body_rules")?;
    let mut roster = obj(rows, "_rows")?;
    let step = rows.get("_step").try_to::<Gd<GSSimRosterStep>>().ok()?;
    let sim = sim(game)?;
    if view
        .as_ref()
        .is_some_and(|v| !VIEW.extends(v) || VIEW.own(v) != 0)
    {
        return None;
    }
    reseat(rows, game);
    let seated = rows.get("_seated").to::<AnyArray>();
    let shared = view.as_ref().and_then(|v| obj(v, "view"));
    let behaviours = view
        .as_ref()
        .map(|v| v.get("_behaviours"))
        .unwrap_or_default();
    roster.set("view", &shared.to_variant());
    roster.set("rules", &rules.to_variant());
    roster.set("bodies", &game.get("players"));
    let mut walk = obj(&roster, "_walk")?;
    if !flag(&roster, "native")
        || roster.get("_probe").is_nil()
        || !flag(&walk, "enabled")
        || !flag(&walk, "_available")
        || flag(&walk, "_busy")
    {
        return None;
    }
    let mut motors = obj(&walk, "_motors")?;
    let mut events = obj(&walk, "_events")?;
    let mut lane = roster
        .get("_loop")
        .try_to::<Gd<crate::roster_lanes::GSSimRosterLanes>>()
        .ok()?;
    let server = events
        .get("_native")
        .try_to::<Gd<crate::server_tick::GSSimServerTick>>()
        .ok()?;
    if let Some(view) = shared
        .as_ref()
        .filter(|_| flag(&rules, "solid") && flag(&rules, "unlag"))
    {
        if !flag(view, "is_server") {
            return None;
        }
        let native = view
            .get("_native")
            .try_to::<Gd<crate::hull_view::GSSimHullView>>()
            .ok()?;
        lane.bind_mut().set_view(
            native,
            players(game),
            view.get("snap_fn").to(),
            crate::game_frame::num(view, "teleport_cut"),
            crate::game_frame::num(view, "reach"),
        );
    } else {
        lane.bind_mut().clear_view();
    }
    let slots = crate::player_controller::batch_loop::slots(&mut events);
    if !slots
        || !crate::player_controller::batch_rows::start(&mut motors, 1.0, slots)
        || int(&motors, "_loop_flags") & 6 != 6
    {
        return None;
    }
    take(rows, true);
    let gathered = step
        .bind()
        .crew(seated.clone(), rows.get("_ids").to(), delta, behaviours);
    for (key, column) in ["on", "scales", "after_rows", "views"]
        .into_iter()
        .zip(gathered.iter_shared())
    {
        roster.set(key, &column);
    }
    crate::player_controller::batch_rows::start(&mut motors, delta, slots);
    let flags = int(&motors, "_loop_flags");
    walk.set("_busy", &true.to_variant());
    let told = crate::roster_lanes::GSSimRosterLanes::run(
        lane,
        walk.clone(),
        motors,
        events,
        server,
        tick,
        delta,
        flags,
        gathered.at(0).to(),
        gathered.at(1).to(),
        gathered.at(3).to(),
        gathered.at(2).to(),
        roster.get("grounds").to(),
    );
    walk.set("_busy", &false.to_variant());
    let counts = told.as_slice();
    for (key, index) in [("native_rows", 1), ("script_rows", 11)] {
        let raised = (int(&roster, key) + counts[index]).to_variant();
        roster.set(key, &raised);
    }
    if let Some(mut view) = shared {
        let moved_total = (int(&view, "moved_total") + counts[6]).to_variant();
        view.set(
            "moved_total",
            &moved_total,
        );
        let mut totals = view.get("counts").to::<VarDictionary>();
        for (name, index) in [("ring", 7), ("teleport", 9), ("none", 10)] {
            let last = totals
                .get(name)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or_default();
            totals.set(name, last + counts[index]);
        }
        if counts[8] > 0
            && let Ok(native) = view
                .get("_native")
                .try_to::<Gd<crate::hull_view::GSSimHullView>>()
        {
            crate::hull_view::GSSimHullView::count_miss(
                native,
                view.try_cast::<RefCounted>().ok()?,
                counts[8],
            );
        }
    }
    let platforms = seated
        .get(0)
        .and_then(|v| v.try_to::<Obj>().ok())
        .map(|p| p.get("platforms"))
        .unwrap_or_default();
    sim.bind()
        .carry_all(seated, PackedInt64Array::from(&counts[12..]), platforms);
    Some(())
}

fn gate_open(node: &Gd<Node>) -> bool {
    let mut at = Some(node.clone());
    while let Some(node) = at {
        if node.has_meta("gs_load_gate")
            && let Ok(gate) = node.get_meta("gs_load_gate").try_to::<Obj>()
        {
            return int(&gate, "_state") == 2;
        }
        at = node.get_parent();
    }
    true
}

pub(crate) fn before(player: &Obj, delta: f64) -> bool {
    let Ok(node) = player.clone().try_cast::<Node>() else {
        return false;
    };
    if node.is_inside_tree() && !node.can_process() {
        return false;
    }
    if let Some(sampler) = obj(player, "sampler")
        && let Some(controller) = obj(player, "controller")
    {
        let sampled = if !node.is_inside_tree() || gate_open(&node) {
            crate::player_controller::sampler::sample_command(sampler, delta)
        } else {
            crate::player_controller::drive::new_command()
        };
        if let Some(command) = sampled {
            if let Ok(stamp) = player.get("command_stamp").try_to::<Callable>()
                && stamp.is_valid()
            {
                stamp.call(vslice![command]);
            }
            crate::controller_turn::give(&controller, &command.to_variant());
        }
    }
    !flag(player, "riding")
}

pub(crate) fn controller(player: &mut Obj, tick: i64, delta: f64, served: bool) {
    let Some(controller) = obj(player, "controller") else {
        return;
    };
    let tuned = obj(&controller, "motor")
        .and_then(|m| obj(&m, "tunables"))
        .or_else(|| obj(&controller, "tunables"));
    let pace = if PLAYER.own(player) & 32 != 0 {
        player.call("pace_scale", &[]).to::<f64>()
    } else {
        crate::roster_step::crew_pace(player)
    };
    let mut restore = None;
    if pace < 1.0
        && let Some(mut tunables) = tuned
    {
        let kept = tunables.get("max_speed");
        tunables.set(
            "max_speed",
            &(crate::game_frame::float(&kept) * pace).to_variant(),
        );
        restore = Some((tunables, kept));
    }
    if PLAYER.own(player) & 8 != 0 {
        player.call("_tick_controller", vslice![tick, delta, served]);
    } else if served
        && obj(player, "config").is_some_and(|c| flag(&c, "native_walk"))
        && let Some(walker) = obj(player, "walk")
    {
        if !crate::player_controller::drive::walk_one(walker, controller.clone(), tick, delta) {
            crate::controller_turn::tick(&controller, tick, delta);
        }
    } else {
        crate::controller_turn::tick(&controller, tick, delta)
    }
    if let Some((mut tunables, kept)) = restore {
        tunables.set("max_speed", &kept);
    }
}

fn one(player: &mut Obj, tick: i64, delta: f64) {
    let own = PLAYER.own(player);
    if own & 1 != 0 || !PLAYER.extends(player) {
        player.call("simulate", vslice![tick, delta]);
        return;
    }
    let moves = if own & 2 != 0 {
        player.call("before_tick", vslice![delta]).booleanize()
    } else {
        before(player, delta)
    };
    if !moves {
        return;
    }
    if own & 4 != 0 {
        player.call("step_controller", vslice![tick, delta, true]);
    } else {
        controller(player, tick, delta, true)
    }
}

pub(super) fn run(game: &mut Obj, delta: f64, covered: bool) {
    let own = GAME.own(game);
    if own & 8 != 0 {
        game.call("_walk", vslice![delta, covered]);
        return;
    }
    let tick = int(game, "_tick");
    let view = obj(game, "hull_view");
    if let Some(mut rows) = obj(game, "rows") {
        let use_rows = !covered
            && flag(game, "authoritative")
            && obj(game, "config").is_some_and(|c| flag(&c, "native_walk"));
        if use_rows {
            if ROWS.own(&rows) & 3 != 0 {
                if rows
                    .call(
                        "ready",
                        &[
                            game.get("players"),
                            game.get("hull_view"),
                            game.get("body_rules"),
                        ],
                    )
                    .booleanize()
                {
                    rows.call(
                        "tick",
                        &[tick.to_variant(), delta.to_variant(), game.get("hull_view")],
                    );
                    return;
                }
            } else if batch(game, &mut rows, tick, delta).is_some() {
                return;
            }
        }
        if ROWS.own(&rows) & 4 != 0 {
            rows.call("release", &[]);
        } else {
            take(&mut rows, false)
        }
    }
    let hulls = view.filter(|_| {
        obj(game, "body_rules").is_some_and(|r| flag(&r, "solid") && flag(&r, "unlag"))
    });
    for (id, v) in players(game).iter_shared() {
        let Ok(mut player) = v.try_to::<Obj>() else {
            continue;
        };
        if covered && !super::world::alive(&player) {
            continue;
        }
        if let Some(mut view) = hulls.clone() {
            let shared = obj(&view, "view");
            if !VIEW.extends(&view) || VIEW.own(&view) != 0 || shared.is_none() {
                let work =
                    Callable::from_object_method(&player, "simulate").bind(vslice![tick, delta]);
                view.call("around", &[id, tick.to_variant(), work.to_variant()]);
                continue;
            }
            let shared = shared.unwrap();
            if let Ok(mut native) = shared
                .get("_native")
                .try_to::<Gd<crate::hull_view::GSSimHullView>>()
                && let Ok(owner) = shared.try_cast::<RefCounted>()
            {
                crate::hull_view::GSSimHullView::rewind_view(
                    native.clone(),
                    owner,
                    id,
                    players(game),
                    tick,
                    Variant::nil(),
                );
                one(&mut player, tick, delta);
                native.bind_mut().restore();
                continue;
            }
        }
        one(&mut player, tick, delta)
    }
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn before_player(player: Obj, delta: f64) -> bool {
        before(&player, delta)
    }
    #[func]
    fn move_player(mut player: Obj, tick: i64, delta: f64, served: bool) {
        controller(&mut player, tick, delta, served)
    }
    /// Bound to its player and connected to the controller's `simulated`: whoever moved rides what
    /// they stand on, which can only be asked after the move.
    #[func]
    fn carry_signal(tick: i64, state: Option<Obj>, mut player: Obj) {
        let Some(state) = state else {
            return;
        };
        let own = crate::copter::AFTER.own(&player);
        if own & 2 != 0 {
            player.call("_on_simulated", vslice![tick, state]);
            return;
        }
        if own != 0 {
            player.call("after_tick", &[]);
            return;
        }
        let Some(native) =
            obj(&player, "_native").and_then(|n| n.get("sim").try_to::<Gd<Self>>().ok())
        else {
            return;
        };
        let platforms = obj(&player, "platforms");
        if platforms.is_none() {
            player.set("standing_on", &(-1i64).to_variant());
        }
        let Ok(mut node) = player.try_cast::<godot::classes::Node3D>() else {
            return;
        };
        let Some(platforms) = platforms else {
            node.set_global_position(state.get("position").to());
            return;
        };
        native.bind().carry(
            node,
            state,
            platforms.get("_by_body").to(),
            platforms.get("decks").to(),
        );
    }
}
