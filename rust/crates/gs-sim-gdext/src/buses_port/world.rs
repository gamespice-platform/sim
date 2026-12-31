//! Buses from Hell. Covered bodies settle independently of the match clock.
use super::{GSSimBusPilot, tick::GSSimBusesTick};
use crate::buses::GSSimBuses;
use crate::game_frame::{num, obj};
use crate::roster_lanes::GSSimRosterLanes;
use crate::sides::GSSimSides;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{INode, Node};
use godot::prelude::*;

pub(super) type Obj = Gd<Object>;
pub(super) static GAME: Stock = Stock::new(
    "bfh_game.gd",
    &[
        "simulate",
        "_step",
        "_step_bodies_only",
        "_walk_players",
        "_advance_flashlights",
        "_advance_toys",
        "_drive_buses",
        "_check_bus_impacts",
        "_run_clocks",
        "sides_are_playable",
        "sound_horn",
        "tick_once",
        "delta_for_tick",
        "_physics_process",
        "flashlight_conf",
    ],
);
static ROSTER: Stock = Stock::new("bfh_rows.gd", &["ready", "tick", "each", "release"]);
static ROWS: Stock = Stock::new("gs_fps_roster_rows.gd", &["ready", "tick"]);

pub(super) fn flag(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}
pub(super) fn int(o: &Obj, key: &str) -> i64 {
    o.get(key).try_to().unwrap_or_default()
}
fn players(game: &Obj) -> AnyDictionary {
    game.get("players").to()
}
fn sides(game: &Obj) -> Option<Gd<GSSimSides>> {
    game.get("_side_rules").try_to().ok()
}

pub(super) fn before(player: &Obj, delta: f64) -> bool {
    let Ok(node) = player.clone().try_cast::<Node>() else {
        return false;
    };
    if node.is_inside_tree() && !node.can_process() {
        return false;
    }
    if let Some(sampler) = obj(player, "sampler")
        && let Some(controller) = obj(player, "controller")
    {
        let mut at = Some(node.clone());
        let mut open = !flag(player, "input_off");
        while let Some(node) = at {
            if node.has_meta("gs_load_gate")
                && let Ok(gate) = node.get_meta("gs_load_gate").try_to::<Obj>()
            {
                open &= int(&gate, "_state") == 2;
                break;
            }
            at = node.get_parent();
        }
        let command = if open {
            crate::player_controller::sampler::sample_command(sampler, delta)
        } else {
            crate::player_controller::drive::new_command()
        };
        crate::controller_turn::give(&controller, &command.to_variant());
    }
    !flag(player, "riding")
}

fn ready(rows: &Obj) -> bool {
    if !ROWS.extends(rows) || ROWS.own(rows) != 0 {
        return rows.clone().call("ready", &[]).booleanize();
    }
    let Some(walk) = obj(rows, "_walk") else {
        return false;
    };
    if !flag(rows, "native")
        || rows.get("_probe").is_nil()
        || !flag(&walk, "enabled")
        || !flag(&walk, "_available")
        || flag(&walk, "_busy")
        || rows.get("_loop").is_nil()
    {
        return false;
    }
    let (Some(mut motors), Some(mut events)) = (obj(&walk, "_motors"), obj(&walk, "_events"))
    else {
        return false;
    };
    let slots = crate::player_controller::batch_loop::slots(&mut events);
    slots
        && crate::player_controller::batch_rows::start(&mut motors, 1.0, slots)
        && int(&motors, "_loop_flags") & 6 == 6
}

fn run_lanes(rows: &mut Obj, tick: i64, delta: f64) -> Option<PackedInt64Array> {
    let mut walk = obj(rows, "_walk")?;
    let mut motors = obj(&walk, "_motors")?;
    let mut events = obj(&walk, "_events")?;
    let mut lane = rows.get("_loop").try_to::<Gd<GSSimRosterLanes>>().ok()?;
    let server = events
        .get("_native")
        .try_to::<Gd<crate::server_tick::GSSimServerTick>>()
        .ok()?;
    lane.bind_mut().clear_view();
    let slots = crate::player_controller::batch_loop::slots(&mut events);
    crate::player_controller::batch_rows::start(&mut motors, delta, slots);
    let flags = int(&motors, "_loop_flags");
    walk.set("_busy", &true.to_variant());
    let told = GSSimRosterLanes::run(
        lane,
        walk.clone(),
        motors,
        events,
        server,
        tick,
        delta,
        flags,
        rows.get("on").to(),
        rows.get("scales").to(),
        rows.get("views").to(),
        rows.get("after_rows").to(),
        rows.get("grounds").to(),
    );
    walk.set("_busy", &false.to_variant());
    for (key, index) in [("native_rows", 1), ("script_rows", 11)] {
        rows.set(
            key,
            &(int(rows, key) + told.get(index).unwrap_or_default()).to_variant(),
        );
    }
    Some(PackedInt64Array::from(&told.as_slice()[12..]))
}

pub(super) fn lanes(rows: &mut Obj, tick: i64, delta: f64) -> PackedInt64Array {
    if ROWS.extends(rows)
        && ROWS.own(rows) & 2 == 0
        && let Some(due) = run_lanes(rows, tick, delta)
    {
        return due;
    }
    rows.call("tick", vslice![tick, delta])
        .try_to()
        .unwrap_or_default()
}

fn walk(game: &mut Obj, delta: f64) {
    if GAME.own(game) & 8 != 0 {
        game.call("_walk_players", vslice![delta]);
        return;
    }
    let Some(mut roster) = obj(game, "_rows") else {
        return;
    };
    let Ok(native) = roster.get("_native").try_to::<Gd<GSSimBusesTick>>() else {
        return;
    };
    let own = ROSTER.own(&roster);
    let tick = int(game, "_tick");
    let table = players(game);
    let enabled = flag(game, "authoritative")
        && delta > 0.0
        && obj(game, "config").is_some_and(|cfg| flag(&cfg, "native_walk"));
    let rows = obj(&roster, "_rows");
    let batched = enabled
        && rows.as_ref().is_some_and(|rows| {
            if own & 1 != 0 {
                return roster.call("ready", vslice![table]).booleanize();
            }
            if flag(&roster, "_stale") {
                roster.call("_seat", vslice![table]);
            }
            ready(rows)
        });
    if flag(&roster, "_taken") != batched {
        if !batched && own & 8 != 0 {
            roster.call("release", &[]);
        } else {
            roster.call("_take", vslice![batched]);
        }
    }
    if batched {
        if own & 2 != 0 {
            roster.call("tick", vslice![tick, delta]);
        } else if let Some(rows) = rows {
            native
                .bind()
                .tick(rows, roster.get("_seated").to(), tick, delta);
        }
    } else if own & 4 != 0 {
        roster.call("each", vslice![table, tick, delta]);
    } else {
        native.bind().each(table, tick, delta)
    }
}

fn lights(game: &mut Obj) {
    if !flag(game, "authoritative") {
        return;
    }
    let cfg = if GAME.own(game) & (1 << 14) != 0 || game.get("flashlight_config").is_nil() {
        game.call("flashlight_conf", &[]).try_to::<Obj>().ok()
    } else {
        obj(game, "flashlight_config")
    };
    let Some(cfg) = cfg else { return };
    let id = game.get("bowl_id").stringify();
    let table = players(game);
    if game.get("_flashlight_bowl") != id.to_variant() {
        game.set("_flashlight_bowl", &id.to_variant());
        for value in table.values_shared() {
            if let Ok(mut player) = value.try_to::<Obj>() {
                player.set("flashlight_ready", &false.to_variant());
            }
        }
    }
    let Some(sides) = sides(game) else { return };
    let pending = sides.bind().lacking(table, "flashlight_ready".into());
    if pending.is_empty() {
        return;
    }
    let allowed = cfg.get("allowed_maps").to::<PackedStringArray>();
    let town = ["bfh_downtown", "bfh_hill_town", "bfh_suburb"]
        .iter()
        .any(|prefix| id.to_string().starts_with(prefix));
    let mood = GString::from(if town { "city_ruins" } else { "industrial" });
    let starts = flag(&cfg, "enabled")
        && (allowed.is_empty() || allowed.as_slice().contains(&id))
        && match int(&cfg, "default_state") {
            1 => true,
            2 => {
                cfg.get("dark_moods")
                    .to::<PackedStringArray>()
                    .as_slice()
                    .contains(&mood)
                    || num(&cfg, "dark_ambient_floor") > 1.0
            }
            _ => false,
        };
    for value in pending.iter_shared() {
        if let Ok(mut player) = value.try_to::<Obj>() {
            player.set("flashlight_ready", &true.to_variant());
            player.set("flashlight", &starts.to_variant());
        }
    }
}

fn toys(game: &Obj, delta: f64) {
    let Some(mut toys) = obj(game, "toys") else {
        return;
    };
    if toys.get("toys").to::<AnyArray>().is_empty() {
        return;
    }
    if let Ok(gather) = game
        .get("_player_rows")
        .try_to::<Gd<crate::player_rows::GSSimPlayerRows>>()
    {
        let rows = gather.bind().walkers(players(game), None, -1, true);
        crate::toy_box::push_all(
            &mut toys,
            &rows.at(0).to(),
            &rows.at(1).to(),
            &rows.at(2).to(),
            &rows.at(3).to(),
        );
    }
    crate::toy_box::advance(&mut toys, delta);
}

pub(super) fn horn(game: &mut Obj, player: &Obj) -> bool {
    if GAME.own(game) & (1 << 10) != 0 {
        return game.call("sound_horn", vslice![player]).booleanize();
    }
    if !flag(player, "riding") {
        return false;
    }
    let (Some(bus), Some(config)) = (obj(player, "ridden"), obj(game, "config")) else {
        return false;
    };
    let tick = int(game, "_tick");
    let mut deadlines = game.get("_horn_ready").to::<VarDictionary>();
    let key = player.get("player_id");
    if deadlines.get(&key).is_some_and(|v| v.to::<i64>() > tick) {
        return false;
    }
    let interval = num(
        &config,
        if flag(player, "is_bot") {
            "bot_horn_seconds"
        } else {
            "horn_seconds"
        },
    );
    deadlines.set(
        &key,
        tick + (interval * num(game, "tick_rate").max(1.0)) as i64,
    );
    game.emit_signal(
        "noise",
        &[
            StringName::from("bus_horn").to_variant(),
            bus.get("global_position"),
        ],
    );
    true
}

fn drive(game: &mut Obj, delta: f64) {
    let (Some(mut arena), Ok(pilot), Some(medium)) = (
        obj(game, "arena"),
        game.get("_pilot").try_to::<Gd<GSSimBusPilot>>(),
        obj(game, "_medium"),
    ) else {
        return;
    };
    if !flag(game, "_lookout_asked") {
        game.call("_setup_lookout", &[]);
    }
    let have_roads = flag(&arena, "_roads_asked")
        && !arena.get("_roads").is_nil()
        && int(&arena, "_roads_count") == arena.get("_obstacles").to::<AnyArray>().len() as i64
        && flag(&arena, "_roads_ramp") != arena.get("_ramp").is_nil()
        && num(&arena, "radius") == num(&arena, "_roads_radius");
    let roads = if have_roads || arena.call("_has_roads", &[]).booleanize() {
        arena.get("_roads").try_to().ok()
    } else {
        None
    };
    let key = StringName::from("gs_bot_settings");
    let profile = if game.has_meta(&key) {
        game.get_meta(&key)
            .try_to::<Obj>()
            .ok()
            .and_then(|settings| obj(&settings, "profile"))
    } else {
        None
    };
    GSSimBusPilot::drive_game(
        pilot,
        game.clone(),
        roads,
        profile.unwrap_or_else(|| medium.clone()),
        medium,
        delta,
    );
}

pub(super) fn playable(game: &mut Obj) -> bool {
    if GAME.own(game) & 512 != 0 {
        return game.call("sides_are_playable", &[]).booleanize();
    }
    if !flag(game, "authoritative") {
        return flag(game, "remote_playable");
    }
    sides(game).is_some_and(|rules| rules.bind().both(game.get("sides").to(), 1, 2))
}

fn step(game: &mut Obj, delta: f64) {
    let own = GAME.own(game);
    if own & 2 != 0 {
        game.call("_step", vslice![delta]);
        return;
    }
    let elapsed = num(game, "round_elapsed") + delta;
    game.set("round_elapsed", &elapsed.to_variant());
    if own & 16 != 0 {
        game.call("_advance_flashlights", &[]);
    } else {
        lights(game)
    }
    if let Some(sides) = sides(game)
        && let Some(manager) = obj(game, "spectate").and_then(|host| obj(&host, "manager"))
    {
        sides
            .bind()
            .roam(players(game), manager.get("_views").to(), 6);
    }
    walk(game, delta);
    if flag(game, "authoritative") {
        if own & 32 != 0 {
            game.call("_advance_toys", vslice![delta]);
        } else {
            toys(game, delta)
        }
    }
    if own & 64 != 0 {
        game.call("_drive_buses", vslice![delta]);
    } else {
        drive(game, delta)
    }
    if own & 128 != 0 {
        game.call("_check_bus_impacts", vslice![delta]);
    } else {
        if let Ok(turns) = game.get("_turns").try_to::<Gd<GSSimBuses>>() {
            GSSimBuses::take_turns(turns, game.clone());
        }
        if own & 256 != 0 {
            game.call("_run_clocks", vslice![delta]);
        } else if let Ok(pilot) = game.get("_pilot").try_to::<Gd<GSSimBusPilot>>() {
            GSSimBusPilot::run_clocks(pilot, game.clone(), delta);
        }
    }
    let tick = int(game, "_tick");
    if let Some(mut host) = obj(game, "spectate") {
        static HOST: Stock = Stock::new("bfh_spectate.gd", &["tick", "advance"]);
        if HOST.own(&host) == 0
            && HOST.extends(&host)
            && let Some(manager) = obj(&host, "manager")
            && let Some(native) = obj(&manager, "native")
            && let Ok(walk) = native
                .get("_walk")
                .try_to::<Gd<crate::spectate::GSSimSpectate>>()
        {
            crate::spectate::GSSimSpectate::advance(walk, manager, tick);
        } else {
            host.call("tick", vslice![tick]);
        }
    }
    if playable(game)
        && let Some(mut matched) = obj(game, "match_node")
    {
        static MATCH: Stock = Stock::new("gs_match.gd", &["tick"]);
        if MATCH.own(&matched) == 0 && MATCH.extends(&matched) {
            crate::match_tick::tick(&matched, tick);
        } else {
            matched.call("tick", vslice![tick]);
        }
    }
}

pub(super) fn tick_once(game: &mut Obj, tick: i64) {
    if game.get("match_node").is_nil() {
        return;
    }
    game.set("_tick", &tick.to_variant());
    let delta = if GAME.own(game) & 4096 != 0 {
        game.call("delta_for_tick", &[]).to()
    } else {
        1.0 / num(game, "tick_rate").max(1.0)
    };
    step(game, delta);
}

fn simulate(game: &mut Obj, delta: f64) {
    game.set("_tick", &(int(game, "_tick") + 1).to_variant());
    let held = game
        .get("hold_clock")
        .try_to::<Callable>()
        .ok()
        .is_some_and(|c| c.is_valid() && c.call(&[]).booleanize());
    if held {
        if GAME.own(game) & 4 != 0 {
            game.call("_step_bodies_only", vslice![delta]);
        } else {
            walk(game, delta)
        }
    } else {
        step(game, delta)
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimBusesWorld {
    game: Option<Obj>,
}

#[godot_api]
impl INode for GSSimBusesWorld {
    fn physics_process(&mut self, delta: f64) {
        let Some(mut game) = self.game.clone().filter(Gd::is_instance_valid) else {
            return;
        };
        if !flag(&game, "authoritative")
            || game.get("match_node").is_nil()
            || flag(&game, "external_tick")
        {
            return;
        }
        if GAME.own(&game) & 1 != 0 {
            game.call("simulate", vslice![delta]);
        } else {
            simulate(&mut game, delta)
        }
    }
}

#[godot_api(secondary)]
impl GSSimBusesTick {
    #[func]
    fn attach_world(mut game: Gd<Node>) {
        if GAME.own(&game) & 8192 != 0 {
            return;
        }
        let mut ticker = GSSimBusesWorld::new_alloc();
        ticker.bind_mut().game = Some(game.clone().upcast());
        game.add_child(&ticker);
        ticker.set_physics_process(true);
    }
    #[func]
    fn simulate(mut game: Obj, delta: f64) {
        simulate(&mut game, delta)
    }
    #[func]
    fn step_game(mut game: Obj, delta: f64) {
        step(&mut game, delta)
    }
    #[func]
    fn tick_once(mut game: Obj, tick: i64) {
        tick_once(&mut game, tick)
    }
    #[func]
    fn walk_players(mut game: Obj, delta: f64) {
        walk(&mut game, delta)
    }
    #[func]
    fn before_player(player: Obj, delta: f64) -> bool {
        before(&player, delta)
    }
    #[func]
    fn flashlights(mut game: Obj) {
        lights(&mut game)
    }
    #[func]
    fn horn(mut game: Obj, player: Obj) -> bool {
        horn(&mut game, &player)
    }
}

#[godot_api(secondary)]
impl GSSimBusPilot {
    #[func]
    fn drive_buses(mut game: Obj, delta: f64) {
        drive(&mut game, delta)
    }
    #[func]
    fn advance_toys(game: Obj, delta: f64) {
        toys(&game, delta)
    }
}

pub(crate) fn pose(host: &Obj, key: &GString) -> Transform3D {
    let Some(player) = obj(host, "_world")
        .and_then(|world| players(&world).get(StringName::from(key)))
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return Transform3D::IDENTITY;
    };
    let Some(state) = obj(&player, "controller").and_then(|c| obj(&c, "state")) else {
        return Transform3D::IDENTITY;
    };
    if flag(&player, "riding")
        && let Ok(bus) = player.get("ridden").try_to::<Gd<godot::classes::Node3D>>()
        && bus.is_instance_valid()
    {
        let bus = bus.get_global_transform();
        let z = bus.basis.col_c();
        let angles = Vector3::new(-14.0f32.to_radians(), (-z.x).atan2(-z.z), 0.);
        return Transform3D::new(
            Basis::from_euler(godot::builtin::EulerOrder::YXZ, angles),
            bus * Vector3::new(0., 3.8, -1.2),
        );
    }
    let angles = Vector3::new(
        num(&state, "pitch").to_radians() as f32,
        num(&state, "yaw").to_radians() as f32,
        0.,
    );
    Transform3D::new(
        Basis::from_euler(godot::builtin::EulerOrder::YXZ, angles),
        state.get("position").to::<Vector3>() + Vector3::UP * num(host, "eye_height") as f32,
    )
}
