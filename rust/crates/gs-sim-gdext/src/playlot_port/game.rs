//! Playlot's fixed-step world, including the headless server, offline loop and
//! the client-only timers. The bridge calls the same entry point between receipt
//! of the players' inputs and publication of the snapshot.
use super::{child, flag, number, object, players::GSSimPlaylotPlayers, tick::GSSimPlaylotTick};
use crate::game_frame::GSSimGameModuleNode;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{INode3D, Node, Node3D, Script};
use godot::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "playlot_tick.gd",
    &[
        "tick_once",
        "tick_timers_only",
        "_simulate_tick",
        "_advance_flashlights",
        "_tick_entities",
        "_sync_noclip_permits",
        "_advance_toys",
        "_pane_impacts",
        "_expire_debris",
        "_swing_doors",
        "_liquid_tick",
        "_rebuild_npc_candidates",
    ],
);

static MODULE: Stock = Stock::new("playlot_module.gd", &["_session_may_noclip"]);

#[derive(GodotClass)]
#[class(base=Node3D)]
pub struct GSSimPlaylotGame {
    base: Base<Node3D>,
}

fn int(of: &Obj, field: &str) -> i64 {
    of.get(field).try_to().unwrap_or_default()
}
fn real(of: &Obj, field: &str) -> f64 {
    number(&of.get(field)).unwrap_or_default()
}
fn step(game: &Obj) -> f64 {
    1.0 / int(game, "tick_rate").max(1) as f64
}
/// `PlaylotMaterials.is_swimmable`: the standard surfaces never change, so each is asked for once.
fn swimmable(game: &Obj, material: &Variant) -> bool {
    /// `GSPhysicsSurfaceSet.SWIM_DENSITY`.
    const SWIM_DENSITY: f64 = 1200.0;
    thread_local! {
        static KNOWN: RefCell<HashMap<String, bool>> = RefCell::default();
    }
    let id = material.stringify().to_string();
    if let Some(known) = KNOWN.with_borrow(|known| known.get(&id).copied()) {
        return known;
    }
    let Ok(surface_of) = game.get("_surface_of").try_to::<Callable>() else {
        return false;
    };
    let swims = object(&surface_of.call(&[material.clone()]))
        .is_some_and(|s| flag(&s, "liquid") && real(&s, "density") <= SWIM_DENSITY);
    KNOWN.with_borrow_mut(|known| known.insert(id, swims));
    swims
}
fn players(game: &Obj) -> Option<AnyDictionary> {
    game.get("players").try_to().ok()
}

#[godot_api]
impl INode3D for GSSimPlaylotGame {
    fn init(base: Base<Node3D>) -> Self {
        Self { base }
    }
    fn physics_process(&mut self, delta: f64) {
        let mut game = self.to_gd().upcast::<Object>();
        if flag(&game, "external_tick") {
            return;
        }
        let step = step(&game);
        let mut owed = real(&game, "_accumulator") + delta;
        game.set("_accumulator", &owed.to_variant());
        for _ in 0..8 {
            if owed < step {
                break;
            }
            owed -= step;
            game.set("_accumulator", &owed.to_variant());
            let tick = int(&game, "_tick") + 1;
            game.set("_tick", &tick.to_variant());
            simulate(game.clone(), step);
            owed = real(&game, "_accumulator");
        }
        if owed >= step {
            game.set("_accumulator", &0.0.to_variant());
        }
    }
}

pub(crate) fn tick_once(mut game: Obj, tick: i64) {
    if !GAME.extends(&game) || GAME.own(&game) & 1 != 0 {
        game.call("tick_once", &[tick.to_variant()]);
        return;
    }
    game.set("_tick", &tick.to_variant());
    simulate(game.clone(), step(&game));
    if flag(&game, "authoritative")
        && let Some(stack) = child(&game, "player_stack")
    {
        if let Some(mut roster) = child(&stack, "roster") {
            crate::gs_player::roster_tick(&mut roster, tick);
        }
        if let Some(mut spectate) = child(&stack, "spectate") {
            crate::spectate_camera::host::controls::step_host(&mut spectate, tick);
        }
    }
}

pub(crate) fn timers(mut game: Obj, tick: i64) {
    if !GAME.extends(&game) || GAME.own(&game) & 2 != 0 {
        game.call("tick_timers_only", &[tick.to_variant()]);
        return;
    }
    game.set("_tick", &tick.to_variant());
    if let Some(projectiles) = child(&game, "projectiles") {
        super::flight::turn(projectiles, step(&game));
    }
    timer(&game, tick);
}

/// The run timer, with the positions the moves just made. A timer with a `tick` of its own is asked; the shipped hook
/// has none, and its gs-timer manager takes every player at once.
fn timer(game: &Obj, tick: i64) {
    let Some(mut timer) = child(game, "run_timer") else {
        return;
    };
    if timer.has_method("tick") {
        timer.call("tick", &[tick.to_variant()]);
        return;
    }
    let Some(mut manager) = child(&timer, "manager") else {
        return;
    };
    #[cfg(feature = "runs")]
    if crate::runs::manager::tick_movers(&mut manager).is_some() {
        return;
    }
    manager.call("tick_movers", &[]);
}

fn stage(game: &mut Obj, mask: u32, name: &str, args: &[Variant]) -> bool {
    if GAME.own(game) & mask == 0 {
        return false;
    }
    game.call(name, args);
    true
}

fn flashlight(game: &mut Obj, ticks: &GSSimPlaylotTick, players: &AnyDictionary) {
    if stage(game, 8, "_advance_flashlights", &[]) || !flag(game, "authoritative") {
        return;
    }
    let id = child(game, "maps")
        .and_then(|maps| child(&maps, "current"))
        .map(|map| map.get("id").stringify())
        .unwrap_or_default();
    if game.get("_flashlight_map") != id.to_variant() {
        game.set("_flashlight_map", &id.to_variant());
        for (_, who) in players.iter_shared() {
            if let Some(mut who) = object(&who) {
                who.set("flashlight_ready", &false.to_variant());
            }
        }
    }
    if let Ok(starts) = game.get("_flashlight_starts").try_to::<Callable>() {
        ticks.light_newcomers(players.clone(), starts);
    }
}

/// `senses.update_targets`: the native pass over the stock senses, or a class with its own asked.
fn look(senses: &mut Obj, rows: &Variant, candidates: Variant, now: f64, count: i64) {
    static SENSES: crate::stock::Stock =
        crate::stock::Stock::new("gs_npc_senses.gd", &["update_targets"]);
    #[cfg(feature = "senses")]
    if SENSES.extends(senses)
        && SENSES.own(senses) == 0
        && let (Ok(native), Ok(packed), Ok(npcs), Ok(list)) = (
            senses
                .get("native")
                .try_to::<Gd<crate::gs_npc::GSSimNpcSenses>>(),
            senses.get("_packed").try_to::<Obj>(),
            rows.try_to::<AnyArray>(),
            candidates.try_to::<AnyArray>(),
        )
    {
        native
            .bind()
            .update_targets(senses.clone(), npcs, packed, list, now, count);
        return;
    }
    senses.call(
        "update_targets",
        &[
            rows.clone(),
            candidates,
            now.to_variant(),
            count.to_variant(),
        ],
    );
}

fn senses(
    game: &mut Obj,
    host: &Obj,
    ticks: &GSSimPlaylotTick,
    players: &AnyDictionary,
    delta: f64,
) {
    if !stage(game, 2048, "_rebuild_npc_candidates", &[])
        && let (Ok(armed), Ok(candidate)) = (
            game.get("armed_npcs").try_to::<AnyArray>(),
            host.get("Candidate").try_to::<Gd<Script>>(),
        )
    {
        ticks.rebuild_candidates(
            game.get("npc_candidates"),
            game.get("npc_candidates_all"),
            players.clone(),
            armed,
            candidate,
        );
    }
    let world = child(game, "npc_world");
    if let Some(mut world) = world.clone() {
        let now_value = (real(&world, "_now") + delta).to_variant();
        world.set("_now", &now_value);
    }
    if stage(game, 16, "_tick_entities", &[delta.to_variant()]) {
        return;
    }
    let (Ok(entities), Ok(native)) = (
        game.get("entities").try_to::<AnyArray>(),
        host.get("_entities")
            .try_to::<Gd<super::entities::GSSimPlaylotEntities>>(),
    ) else {
        return;
    };
    if let (Some(world), Some(mut senses)) = (world, child(game, "npc_senses")) {
        let now = real(&world, "_now");
        let rows = host.get("_rows");
        rows.call("clear", &[]);
        native
            .bind()
            .rows_to_sense(entities.clone(), now, int(game, "_tick"), rows.clone());
        if rows.booleanize() {
            let candidates = game.get("npc_candidates_all");
            let count = crate::net_glue::len(&candidates);
            look(&mut senses, &rows, candidates, now, count as i64);
            rows.call("clear", &[]);
        }
    }
    native.bind().tick(entities, delta);
}

/// Whether this player's admin session holds the configured noclip flag, `cheats` or root. A player with no session (a
/// bot) may not.
fn session_may_noclip(module: &Obj, player_id: &str) -> bool {
    let userid: i64 = player_id
        .strip_prefix('u')
        .and_then(|digits| digits.parse().ok())
        .unwrap_or_default();
    let session = child(module, "server").and_then(|server| {
        let peer = read_table(&server, "_by_userid")?.get(userid)?;
        object(&read_table(&server, "_sessions")?.get(&peer)?)
    });
    let Some(session) = session else {
        return false;
    };
    let wanted = child(module, "game")
        .and_then(|game| child(&game, "config"))
        .map_or(GString::from("noclip"), |config| {
            config.get("noclip_flag").stringify()
        });
    wanted.is_empty()
        || session
            .get("permissions")
            .try_to::<PackedStringArray>()
            .unwrap_or_default()
            .as_slice()
            .iter()
            .any(|held| {
                *held == wanted
                    || *held == GString::from("cheats")
                    || *held == GString::from("root")
            })
}

fn read_table(of: &Obj, field: &str) -> Option<AnyDictionary> {
    of.get(field).try_to().ok()
}

#[godot_api(secondary)]
impl GSSimGameModuleNode {
    #[func(gd_self)]
    fn _session_may_noclip(this: Gd<Self>, player_id: StringName) -> bool {
        session_may_noclip(&this.upcast(), &player_id.to_string())
    }
}

fn noclip(game: &mut Obj, players: &AnyDictionary) {
    if !flag(game, "authoritative") || stage(game, 32, "_sync_noclip_permits", &[]) {
        return;
    }
    let policy = game
        .get("noclip_policy")
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid());
    // The server module's own answer, asked here without a call per player; any other policy is a game's own.
    let module = policy.object().filter(|module| {
        policy.method_name() == Some(StringName::from("_session_may_noclip"))
            && module.clone().try_cast::<GSSimGameModuleNode>().is_ok()
            && MODULE.own(module) == 0
    });
    let allowed = |id: Variant| match &module {
        Some(module) => session_may_noclip(module, &id.stringify().to_string()),
        None => policy.call(&[id]).booleanize(),
    };
    let mode = child(game, "config")
        .map(|cfg| cfg.get("noclip").stringify().to_string())
        .unwrap_or_default();
    let permit = StringName::from("admin_noclip_permit");
    let noclip = StringName::from("admin_noclip");
    for (id, player) in players.iter_shared() {
        let Some(mut controller) = object(&player).and_then(|player| child(&player, "controller"))
        else {
            continue;
        };
        let wanted = mode != "off" && (mode == "everyone" || !policy.is_valid() || allowed(id));
        if crate::movement_modifiers::has(&mut controller, &permit) == wanted {
            continue;
        }
        let Some(mut motor) = child(&controller, "motor") else {
            continue;
        };
        if crate::movement_modifiers::index(&mut motor, &noclip) < 0 {
            continue;
        }
        crate::movement_modifiers::change(&mut controller, &permit, wanted);
        if !wanted
            && let Some(mut state) = child(&controller, "state")
            && crate::fps_state::value::<i64>(&state, "mode") == 2
            && !crate::movement_modifiers::has(&mut controller, &noclip)
        {
            state.set("mode", &1i64.to_variant());
            state.set("velocity", &Vector3::ZERO.to_variant());
        }
    }
}

fn world(
    game: &mut Obj,
    host: &Obj,
    ticks: &GSSimPlaylotTick,
    players: &AnyDictionary,
    delta: f64,
) {
    let Some(props) = child(game, "props") else {
        return;
    };
    let cleanup = host.get("Cleanup");
    if !stage(game, 256, "_expire_debris", &[])
        && let Ok(expiry) = game.get("_debris_expiry").try_to::<AnyDictionary>()
        && !expiry.is_empty()
    {
        ticks.expire_debris(
            expiry,
            props.clone(),
            int(game, "_tick") as f64 * step(game),
            cleanup.clone(),
        );
    }
    if !stage(game, 512, "_swing_doors", &[delta.to_variant()])
        && let Ok(doors) = game.get("_doors").try_to::<AnyDictionary>()
        && !doors.is_empty()
        && let Some(io) = child(game, "io")
    {
        ticks.swing_doors(doors, props, io, delta / 0.6);
    }
    if !stage(game, 1024, "_liquid_tick", &[delta.to_variant()])
        && flag(game, "authoritative")
        && let Ok(liquids) = game.get("liquids").try_to::<AnyArray>()
        && !liquids.is_empty()
        && let Ok(surface) = game.get("_surface_of").try_to::<Callable>()
    {
        ticks.liquid_tick(
            game.clone(),
            liquids,
            surface,
            delta,
            real(game, "_gravity"),
            1.0,
            cleanup,
        );
    }
    if !stage(game, 128, "_pane_impacts", &[]) {
        panes(game, host, ticks, players);
    }
}

/// Every mover, however slow, for a `note_body` or `note_walker` a script replaced.
fn note_all(hits: &mut Obj, live: &Variant, players: &AnyDictionary) {
    if let Ok(live) = live.try_to::<AnyArray>() {
        for prop in live.iter_shared() {
            if let Some(body) = object(&prop)
                .and_then(|prop| child(&prop, "node"))
                .and_then(|node| node.try_cast::<godot::classes::RigidBody3D>().ok())
            {
                hits.call("note_body", &[body.to_variant()]);
            }
        }
    }
    for (id, player) in super::rows(players) {
        if let Some(state) = object(&player).and_then(|player| super::state_of(&player)) {
            hits.call(
                "note_walker",
                &[id, crate::fps_state::get(&state, "velocity")],
            );
        }
    }
}

fn panes(game: &mut Obj, host: &Obj, ticks: &GSSimPlaylotTick, players: &AnyDictionary) {
    let Some(mut hits) = child(game, "_pane_hits") else {
        return;
    };
    let panes = game.get("panes");
    if !flag(game, "authoritative") || !flag(game, "panes_break") || !panes.booleanize() {
        hits.call("forget", &[]);
        return;
    }
    static HITS: Stock = Stock::new(
        "gs_prop_pane_impacts.gd",
        &[
            "note_body",
            "note_walker",
            "place_walker",
            "any_fast",
            "sweep",
            "begin",
            "forget",
        ],
    );
    if HITS.extends(&hits)
        && HITS.own(&hits) == 0
        && let Ok(sweep) = hits
            .get("_native")
            .try_to::<Gd<crate::panes::GSSimPaneSweep>>()
    {
        stock_panes(game, host, sweep, &panes, players);
        return;
    }
    if hits.call("any_fast", &[]).booleanize() {
        ticks.place_walkers(hits.clone(), players.clone(), HITS.own(&hits) & 7 != 0);
    }
    let due = crate::net_glue::int(&hits.call("sweep", &[panes]));
    let nodes = hits.get("hit_nodes");
    let damage = hits.get("hit_damage");
    for index in 0..due {
        let Ok(node) = crate::net_glue::at(&nodes, index).try_to::<Gd<Node>>() else {
            continue;
        };
        let amount = number(&crate::net_glue::at(&damage, index)).unwrap_or(0.0);
        super::panes::hurt_pane(game, &node, amount, &StringName::default());
    }
    hits.call("begin", &[]);
    let Some(mut props) = child(game, "props") else {
        return;
    };
    let live = crate::gs_props::live(&mut props);
    // A mod's own pane impacts are shown every mover, fast or not.
    note_all(&mut hits, &live, players);
}

/// [`panes`] with the stock impacts: last tick's fast movers against the panes, then this tick's noted.
fn stock_panes(
    game: &mut Obj,
    host: &Obj,
    mut sweep: Gd<crate::panes::GSSimPaneSweep>,
    panes: &Variant,
    players: &AnyDictionary,
) {
    if sweep.bind().any_fast() {
        let noted = sweep.bind().walker_ids();
        for id in noted.iter_shared() {
            if let Some(state) = players
                .get(&id)
                .and_then(|player| object(&player))
                .and_then(|player| super::state_of(&player))
            {
                sweep
                    .bind_mut()
                    .place_walker(id, crate::fps_state::value::<Vector3>(&state, "position"));
            }
        }
    }
    let due = panes
        .try_to::<AnyDictionary>()
        .map_or(0, |panes| sweep.bind_mut().sweep(panes));
    if due > 0 {
        // Out of the sweep first: a pane that breaks may run anything.
        let (nodes, damage) = (sweep.bind().hit_nodes(), sweep.bind().hit_damage());
        for (node, amount) in nodes.iter_shared().zip(damage.as_slice()) {
            if node.is_instance_valid() {
                super::panes::hurt_pane(game, &node.upcast(), *amount, &StringName::default());
            }
        }
    }
    sweep.bind_mut().begin();
    let Some(mut props) = child(game, "props") else {
        return;
    };
    let live = crate::gs_props::live(&mut props);
    let (Ok(mut native), Ok(live)) = (
        host.get("_native")
            .try_to::<Gd<crate::playlot::GSSimPlaylot>>(),
        live.try_to::<AnyArray>(),
    ) else {
        return;
    };
    // `note_body` and `note_walker` drop the slow ones themselves; these lists only spare them the reads.
    let bodies = native
        .bind_mut()
        .fast_bodies(live.clone(), crate::panes::FAST_SQ);
    let walkers = native
        .bind_mut()
        .fast_walkers(players.clone(), crate::panes::FAST_SQ);
    for index in bodies.as_slice() {
        if let Some(body) = object(&live.at(*index as usize))
            .and_then(|prop| child(&prop, "node"))
            .and_then(|node| node.try_cast::<godot::classes::RigidBody3D>().ok())
        {
            sweep.bind_mut().note_body(body);
        }
    }
    let ids = players.keys_array();
    for index in walkers.as_slice() {
        let id = ids.at(*index as usize);
        if let Some(state) = players
            .get(&id)
            .and_then(|player| object(&player))
            .and_then(|player| super::state_of(&player))
            && let Ok(id) = id.try_to_relaxed::<StringName>()
        {
            sweep
                .bind_mut()
                .note_walker(id, crate::fps_state::value::<Vector3>(&state, "velocity"));
        }
    }
}

fn walk(game: &Obj, tick: i64, delta: f64) {
    let Some(mut rows) = child(game, "player_rows") else {
        return;
    };
    let players = game.get("players");
    let seated = rows.get("_seated");
    if flag(&rows, "_stale") || crate::net_glue::len(&seated) != crate::net_glue::len(&players) {
        rows.call("_build_seats", std::slice::from_ref(&players));
    }
    if let (Ok(walker), Ok(seated), Ok(ids), Ok(own)) = (
        rows.get("_walker").try_to::<Gd<GSSimPlaylotPlayers>>(),
        rows.get("_seated").try_to::<AnyArray>(),
        rows.get("_ids").try_to::<AnyArray>(),
        rows.get("_own").try_to::<PackedByteArray>(),
    ) {
        walker.bind().walk(
            rows.get("_rows"),
            game.clone(),
            players,
            seated,
            ids,
            own,
            tick,
            delta,
        );
    }
}

fn simulate(mut game: Obj, delta: f64) {
    if stage(&mut game, 4, "_simulate_tick", &[delta.to_variant()]) {
        return;
    }
    let (Some(host), Some(players)) = (child(&game, "_tick_native"), players(&game)) else {
        return;
    };
    let Ok(native) = host.get("_ticks").try_to::<Gd<GSSimPlaylotTick>>() else {
        return;
    };
    let ticks = native.bind();
    flashlight(&mut game, &ticks, &players);
    if let Some(mut props) = child(&game, "props") {
        let now_now = (real(&props, "_now") + delta).to_variant();
        props.set("_now", &now_now);
    }
    if let Some(maps) = child(&game, "maps") {
        crate::map_clock::advance(&maps, delta);
    }
    let vehicles = child(&game, "vehicles");
    if let Some(mut vehicles) = vehicles.clone() {
        if let Some(command) = child(&host, "VehicleCommand") {
            ticks.drive_vehicles(Some(vehicles.clone()), players.clone(), command);
        }
        #[cfg(feature = "vehicle")]
        crate::vehicle_fleet::spawner_tick(&mut vehicles, delta);
        #[cfg(not(feature = "vehicle"))]
        vehicles.call("tick", &[delta.to_variant()]);
    }
    senses(&mut game, &host, &ticks, &players, delta);
    noclip(&mut game, &players);
    let tick = int(&game, "_tick");
    walk(&game, tick, delta);
    if !stage(&mut game, 64, "_advance_toys", &[delta.to_variant()])
        && flag(&game, "authoritative")
        && let Some(mut toys) = child(&game, "toys")
    {
        ticks.walk_into(toys.clone(), players.clone(), 70.0);
        #[cfg(feature = "present")]
        crate::toy_box::advance(&mut toys, delta);
        #[cfg(not(feature = "present"))]
        toys.call("advance", &[delta.to_variant()]);
    }
    if let Some(pickup) = child(&game, "pickup")
        && pickup.get("_holds").booleanize()
        && let Ok(carrier) = pickup
            .get("_carrier")
            .try_to::<Gd<super::held::GSSimPlaylotHeld>>()
    {
        carrier.bind().carry(pickup, players.clone(), delta);
    }
    if let Some(layer) = child(&game, "weapon_layer")
        && let Ok(shots) = layer
            .get("_shots")
            .try_to::<Gd<super::shots::GSSimPlaylotShots>>()
    {
        shots.bind().pick_up(layer, 0.5);
    }
    if let Some(projectiles) = child(&game, "projectiles") {
        super::flight::turn(projectiles, delta);
    }
    world(&mut game, &host, &ticks, &players, delta);
    ticks.carry_riders(vehicles, players.clone());
    GSSimPlaylotPlayers::new_gd()
        .bind()
        .drive_characters(players, delta, false);
    timer(&game, tick);
}

#[godot_api]
impl GSSimPlaylotGame {
    /// Gives and takes the noclip permits, as the tick does.
    #[func(gd_self)]
    fn sync_noclip(this: Gd<Self>) {
        let mut game = this.upcast::<Object>();
        if let Some(players) = read_table(&game, "players") {
            noclip(&mut game, &players);
        }
    }

    /// The swimmable surface over (x, z), or NAN where there is none. Asked every physics step by a boat.
    #[func(gd_self)]
    fn water_surface(this: Gd<Self>, x: f64, z: f64) -> f64 {
        crate::calls::hit("GSSimPlaylotGame.water_surface");
        let game = this.upcast::<Object>();
        let mut best = f64::NAN;
        let Ok(liquids) = game.get("liquids").try_to::<AnyArray>() else {
            return best;
        };
        for liquid in liquids.iter_shared() {
            let Ok(liquid) = liquid.try_to::<AnyDictionary>() else {
                continue;
            };
            let Some(area) = liquid.get("box").and_then(|b| b.try_to::<Aabb>().ok()) else {
                continue;
            };
            let (low, high) = (area.position, area.end());
            let over = x >= f64::from(low.x)
                && x <= f64::from(high.x)
                && z >= f64::from(low.z)
                && z <= f64::from(high.z);
            let top = f64::from(high.y);
            if over
                && (best.is_nan() || top > best)
                && let Some(material) = liquid.get("material")
                && swimmable(&game, &material)
            {
                best = top;
            }
        }
        best
    }
    #[func(gd_self)]
    fn tick_once(this: Gd<Self>, tick: i64) {
        let _entered = crate::stock::entered(&this, "tick_once");
        tick_once(this.upcast(), tick)
    }
    #[func(gd_self)]
    fn tick_timers_only(this: Gd<Self>, tick: i64) {
        let _entered = crate::stock::entered(&this, "tick_timers_only");
        timers(this.upcast(), tick)
    }
    #[func(gd_self)]
    fn _simulate_tick(this: Gd<Self>, delta: f64) {
        let _entered = crate::stock::entered(&this, "_simulate_tick");
        simulate(this.upcast(), delta)
    }
}
