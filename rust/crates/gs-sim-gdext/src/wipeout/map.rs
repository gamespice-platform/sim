//! One Wipeout map clock. A host steps after progress has been counted,
//! while a client poses the same machinery from the host's base tick.

use godot::builtin::AnyArray;
use godot::classes::Node3D;
use godot::prelude::*;

use super::hands::GSSimWipeoutHands;
use crate::stock::Stock;

type Obj = Gd<Object>;
const NO_BASE: i64 = -2147483648;
const COURSE: i64 = 2;
static IO: Stock = Stock::new(
    "wo_course_io.gd",
    &["step", "pose_at", "_mirror", "mover_of"],
);
static GAME: Stock = Stock::new(
    "wo_game_io.gd",
    &[
        "_step_io",
        "io_body",
        "_on_bodies_asked",
        "_use_io",
        "_protect_from_hurts",
        "_io_move",
        "_io_damage",
        "_io_event",
        "_hurt_on_course",
        "_fell",
    ],
);
static PLAYER: Stock = Stock::new("wo_player.gd", &["is_alive", "place_at"]);
static STAGE: Stock = Stock::new("wo_course_base.gd", &["is_course"]);

pub(super) fn child(o: &Obj, key: &str) -> Option<Obj> {
    o.get(key).try_to().ok()
}
pub(super) fn flag(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}
pub(super) fn num(o: &Obj, key: &str) -> i64 {
    o.get(key).try_to().unwrap_or_default()
}
pub(super) fn real(o: &Obj, key: &str) -> f64 {
    o.get(key).try_to().unwrap_or_default()
}
fn count(game: &Obj, key: &str) {
    let mut stats = game.get("io_log").to::<VarDictionary>();
    let n = stats
        .get(key)
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or_default();
    stats.set(key, n + 1);
}
fn log(game: &Obj, key: &str, value: VarDictionary) {
    let mut rows = game.get(key).to::<VarArray>();
    rows.push(&value.to_variant());
    if rows.len() > 64 {
        rows.pop_front();
    }
}

fn mirror(io: &mut Obj) {
    if IO.own(io) & 4 != 0 {
        io.call("_mirror", &[]);
        return;
    }
    if !io.get("_movers").to::<VarDictionary>().is_empty()
        && let Ok(mut hands) = io.get("_hands").try_to::<Gd<GSSimWipeoutHands>>()
    {
        hands.bind_mut().mirror();
    }
}

pub(super) fn pose(io: &mut Obj, tick: i64) {
    if IO.own(io) & 2 != 0 || !IO.extends(io) {
        io.call("pose_at", &[tick.to_variant()]);
        return;
    }
    stock_pose(io, tick);
}

fn stock_pose(io: &mut Obj, tick: i64) {
    let Some(world) = child(io, "world") else {
        return;
    };
    let base = num(io, "base");
    if flag(io, "authoritative") || base == NO_BASE || tick == num(io, "_posed") {
        return;
    }
    let Some(mut clock) = child(&world, "io") else {
        return;
    };
    io.set("_posed", &tick.to_variant());
    clock.set("now", &(tick - base - 2).to_variant());
    #[cfg(feature = "movers")]
    crate::map_io::advance(&mut clock, 1);
    #[cfg(not(feature = "movers"))]
    clock.call("advance", &[1.to_variant()]);
    mirror(io);
}

fn advance(io: &mut Obj, tick: i64, bodies: &Variant) {
    if IO.own(io) & 1 != 0 || !IO.extends(io) {
        io.call("step", &[tick.to_variant(), bodies.clone()]);
        return;
    }
    advance_stock(io, tick, bodies);
}

fn advance_stock(io: &mut Obj, tick: i64, bodies: &Variant) {
    let Some(mut world) = child(io, "world") else {
        return;
    };
    if !flag(io, "authoritative") || num(io, "base") == NO_BASE {
        return;
    }
    #[cfg(all(feature = "volumes", feature = "movers"))]
    crate::map_volumes::world(&mut world, bodies);
    #[cfg(not(all(feature = "volumes", feature = "movers")))]
    world.call("step", std::slice::from_ref(bodies));
    mirror(io);
    io.set("_posed", &tick.to_variant());
}

pub(super) fn alive(player: &Obj) -> bool {
    if PLAYER.own(player) & 1 != 0 || !PLAYER.extends(player) {
        return player.clone().call("is_alive", &[]).booleanize();
    }
    child(player, "health").is_none_or(|h| flag(&h, "alive"))
}

fn living(player: &Obj) -> bool {
    !flag(player, "watching") && !flag(player, "finished") && alive(player)
}

fn map(game: &Obj) -> Option<Obj> {
    if !flag(game, "authoritative") {
        return None;
    }
    child(game, "stage").and_then(|stage| child(&stage, "io"))
}

fn step(hands: &GSSimWipeoutHands, game: &mut Obj) {
    let Some(mut io) = map(game) else {
        return;
    };
    let mut bodies = game.get("_io_bodies").to::<VarArray>();
    bodies.clear();
    let players = game.get("players").to::<VarDictionary>();
    let mut kept = game.get("_io_kept").to::<VarDictionary>();
    if kept.len() > players.len() {
        kept.clear();
    }
    if num(game, "phase") == COURSE {
        let members = players.values_array();
        if GAME.own(game) & 4 != 0 {
            game.call("_on_bodies_asked", &[]);
        } else if GAME.own(game) & 2 != 0 {
            for player in members
                .iter_shared()
                .filter_map(|v| v.try_to::<Obj>().ok())
                .filter(living)
            {
                bodies.push(&game.call("io_body", &[player.to_variant()]));
            }
        } else {
            hands.bodies(members.upcast_any_array(), kept, bodies.clone());
        }
    }
    let grace = game.get("_hurt_grace").to::<VarDictionary>();
    if !grace.is_empty() {
        hands.release(
            players.upcast_any_dictionary(),
            grace,
            game.get("_hurt_grace_at").to::<VarDictionary>(),
        );
    }
    advance(&mut io, num(game, "_tick"), &bodies.to_variant());
}

fn uses(hands: &mut Gd<GSSimWipeoutHands>, game: &Obj) {
    let Some(mut io) = map(game) else {
        return;
    };
    if num(game, "phase") != COURSE {
        return;
    }
    let Some(space) = game
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|n| n.get_world_3d())
        .and_then(|w| w.get_direct_space_state())
    else {
        return;
    };
    let members = game.get("players").to::<VarDictionary>().values_array();
    let presses = hands
        .bind_mut()
        .uses(members.clone().upcast_any_array(), Some(space), 2.6);
    let Some(mut clock) = child(&io, "world").and_then(|world| child(&world, "io")) else {
        return;
    };
    let movers = io.get("_movers").to::<VarDictionary>();
    for pair in presses.as_slice().as_chunks::<2>().0 {
        let Some(player) = members
            .get(pair[0] as usize)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            continue;
        };
        let target = if IO.own(&io) & 8 != 0 {
            io.call("mover_of", &[pair[1].to_variant()])
        } else {
            movers.get(pair[1]).unwrap_or_default()
        };
        let Ok(mover) = target.try_to::<Obj>() else {
            continue;
        };
        count(game, "uses");
        let index = num(&mover, "index");
        let by = player.get("player_id").stringify().to_variant();
        #[cfg(feature = "movers")]
        crate::map_use::use_index(&mut clock, index, by);
        #[cfg(not(feature = "movers"))]
        clock.call("use", &[index.to_variant(), by]);
    }
}

pub(super) fn protect(game: &Obj, player: &Obj) {
    let id = player.get("player_id");
    let mut grace = game.get("_hurt_grace").to::<VarDictionary>();
    grace.remove(&id);
    game.get("_hurt_grace_at").to::<VarDictionary>().remove(&id);
    let Some(volumes) = map(game)
        .and_then(|io| child(&io, "world"))
        .and_then(|w| child(&w, "volumes"))
    else {
        return;
    };
    let Some(controller) = child(player, "controller") else {
        return;
    };
    let Some(state) = child(&controller, "state") else {
        return;
    };
    let feet = state
        .get("position")
        .try_to::<Vector3>()
        .unwrap_or_default();
    let height = child(&controller, "tunables").map_or(1.8, |t| real(&t, "stand_height"));
    let Ok(nodes) = volumes.get("nodes").try_to::<AnyArray>() else {
        return;
    };
    let mut held = VarDictionary::new();
    for node in nodes.iter_shared().filter_map(|v| v.try_to::<Obj>().ok()) {
        let (Some(volume), Some(entity)) = (child(&node, "volume"), child(&node, "entity")) else {
            continue;
        };
        if volume.get("kind").to_string() != "hurt" {
            continue;
        }
        #[cfg(all(feature = "volumes", feature = "movers"))]
        let hit = crate::map_geometry::touches(&volume, feet, height);
        #[cfg(not(all(feature = "volumes", feature = "movers")))]
        let hit = volume
            .clone()
            .call("touches_column", vslice![feet, height])
            .booleanize();
        if hit {
            held.set(&entity, &node);
        }
    }
    if !held.is_empty() {
        grace.set(&id, &held);
    }
}

pub(super) fn place(player: &mut Obj, at: Vector3, yaw: f64) {
    if PLAYER.own(player) & 2 != 0 || !PLAYER.extends(player) {
        player.call("place_at", vslice![at, yaw]);
    } else {
        place_stock(player, at, yaw);
    }
}

fn place_stock(player: &mut Obj, at: Vector3, yaw: f64) {
    let warps = num(player, "warps") + 1;
    player.set("warps", &warps.to_variant());
    if let Ok(mut node) = player.clone().try_cast::<Node3D>() {
        node.set_global_position(at);
    }
    player.set("knock_hurt_tick", &(-100000i64).to_variant());
    player.set("air_peak", &f64::NEG_INFINITY.to_variant());
    let Some(mut controller) = child(player, "controller") else {
        return;
    };
    #[cfg(feature = "motor")]
    crate::map_warp::teleport(&mut controller, at, yaw, 0.0);
    #[cfg(not(feature = "motor"))]
    controller.call("teleport", vslice![at, yaw, 0.0]);
    if let Some(mut sampler) = child(player, "sampler") {
        #[cfg(feature = "motor")]
        crate::map_warp::look(&mut sampler, yaw, 0.0);
        #[cfg(not(feature = "motor"))]
        sampler.call("look_at_angles", vslice![yaw, 0.0]);
    }
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    let Some(mut cmd) = crate::player_controller::drive::new_command() else {
        return;
    };
    #[cfg(not(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    )))]
    let Some(mut cmd) = godot::tools::try_load::<godot::classes::GDScript>(
        "res://addons/gs_player_controller/fp/core/gs_fps_command.gd",
    )
    .ok()
    .and_then(|mut script| script.call("new", &[]).try_to::<Obj>().ok()) else {
        return;
    };
    cmd.set("yaw", &yaw.to_variant());
    cmd.set("pitch", &0.0.to_variant());
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    crate::controller_turn::give(&controller, &cmd.to_variant());
    #[cfg(not(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    )))]
    controller.call("apply_command", &[cmd.to_variant()]);
}

fn motion(game: &Obj, player: &mut Obj, motion: &Variant) {
    if !flag(game, "authoritative") || flag(player, "finished") || !alive(player) {
        return;
    }
    if let Ok(pose) = motion.try_to::<Transform3D>() {
        count(game, "teleports");
        log(
            game,
            "io_teleported",
            vdict! {"body" => &*player,"to" => pose.origin},
        );
        place(
            player,
            pose.origin,
            pose.basis.get_euler().y.to_degrees() as f64,
        );
        return;
    }
    let Ok(push) = motion.try_to::<Vector3>() else {
        return;
    };
    count(game, "pushes");
    let Some(mut state) = child(player, "controller").and_then(|c| child(&c, "state")) else {
        return;
    };
    let Ok(mut values) = state.get("_f").try_to::<PackedFloat64Array>() else {
        return;
    };
    let row = values.as_mut_slice();
    if row.len() < 10 {
        return;
    }
    row[3] = push.x as f64;
    row[5] = push.z as f64;
    if push.y > 0.1 {
        row[4] = push.y as f64;
        row[9] = 1.0;
    }
    state.set("_f", &values.to_variant());
    #[cfg(feature = "motor")]
    crate::map_warp::stale(&mut state);
    #[cfg(not(feature = "motor"))]
    state.call("mark_dirty", &[]);
}

fn on_course(game: &Obj, player: &Obj, amount: f64) -> bool {
    if amount <= 0.0
        || !flag(game, "authoritative")
        || num(game, "phase") != COURSE
        || flag(player, "finished")
        || !alive(player)
    {
        return false;
    }
    let Some(mut stage) = child(game, "stage") else {
        return false;
    };
    if STAGE.own(&stage) != 0 {
        stage.call("is_course", &[]).booleanize()
    } else {
        flag(&stage, "_course")
    }
}

pub(super) fn hurt(game: &Obj, player: &Obj, amount: f64, why: StringName, dir: Vector3) -> bool {
    if !on_course(game, player, amount)
        || !child(game, "config").is_some_and(|cfg| flag(&cfg, "health_enabled"))
    {
        return false;
    }
    let (Some(mut combat), Some(health), Some(state)) = (
        child(game, "combat"),
        child(player, "health"),
        child(player, "controller").and_then(|c| child(&c, "state")),
    ) else {
        return false;
    };
    let Some(mut damage) =
        crate::gs_combat::direct::make(0, num(player, "entity_id"), amount, Variant::nil())
    else {
        return false;
    };
    damage.set("point", &state.get("position"));
    damage.set("direction", &dir.to_variant());
    damage.set("tick", &game.get("_tick"));
    damage.set(
        "context",
        &vdict! {"why" => &why,"health_before" => &health.get("health")}.to_variant(),
    );
    crate::gs_combat::direct::apply(&mut combat, damage);
    true
}

fn damage(game: &mut Obj, player: &Obj, amount: f64, attacker: &Variant) {
    let grace = game.get("_hurt_grace").to::<VarDictionary>();
    if grace
        .get(&player.get("player_id"))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .is_some_and(|held| held.contains_key(attacker))
    {
        return;
    }
    let Some(health) = child(player, "health") else {
        return;
    };
    if !on_course(game, player, amount) {
        return;
    }
    count(game, "hurts");
    if amount >= real(&health, "max_health") {
        game.call("_fell", &[player.to_variant()]);
    } else if GAME.own(game) & 256 != 0 {
        game.call(
            "_hurt_on_course",
            vslice![*player, amount, StringName::from("struck"), Vector3::ZERO],
        );
    } else {
        hurt(game, player, amount, "struck".into(), Vector3::ZERO);
    }
}

pub(crate) fn callback(game: &mut Obj, method: &StringName, args: &[Variant]) -> bool {
    if !GAME.extends(game) {
        return false;
    }
    match method.to_string().as_str() {
        "_io_move" if GAME.own(game) & 32 == 0 && args.len() == 2 => {
            if let Ok(mut player) = args[0].try_to::<Obj>() {
                motion(game, &mut player, &args[1]);
            }
        }
        "_io_damage" if GAME.own(game) & 64 == 0 && args.len() == 4 => {
            if let Ok(player) = args[0].try_to::<Obj>() {
                damage(
                    game,
                    &player,
                    args[1].try_to().unwrap_or_default(),
                    &args[3],
                );
            }
        }
        "_io_event" if GAME.own(game) & 128 == 0 && args.len() == 2 => {
            log(
                game,
                "io_events",
                vdict! {"kind" => &args[0],"data" => &args[1]},
            );
        }
        _ => return false,
    }
    true
}

#[godot_api(secondary)]
impl GSSimWipeoutHands {
    #[func]
    pub(super) fn map_step(&self, mut game: Obj) {
        step(self, &mut game);
    }
    /// Takes the handle, not `&mut self`: what a use sets off calls back into this object (`_fell` asks `protect`).
    #[func(gd_self)]
    pub(super) fn map_use(mut this: Gd<Self>, game: Obj) {
        uses(&mut this, &game);
    }
    #[func]
    fn protect(&self, game: Obj, player: Obj) {
        protect(&game, &player);
    }
    #[func]
    fn map_motion(&self, game: Obj, mut player: Obj, moving: Variant) {
        motion(&game, &mut player, &moving);
    }
    #[func]
    fn map_damage(&self, mut game: Obj, player: Obj, amount: f64, attacker: Variant) {
        damage(&mut game, &player, amount, &attacker);
    }
    #[func]
    fn map_event(&self, game: Obj, name: GString, data: VarDictionary) {
        log(&game, "io_events", vdict! {"kind" => &name,"data" => &data});
    }
    #[func]
    fn hurt_course(
        &self,
        game: Obj,
        player: Obj,
        amount: f64,
        why: StringName,
        dir: Vector3,
    ) -> bool {
        hurt(&game, &player, amount, why, dir)
    }
    #[func]
    fn place_player(mut player: Obj, at: Vector3, yaw: f64) {
        place_stock(&mut player, at, yaw);
    }
    #[func]
    fn pose_io(mut io: Obj, tick: i64) {
        stock_pose(&mut io, tick);
    }
    #[func]
    fn step_io(mut io: Obj, tick: i64, bodies: Variant) {
        advance_stock(&mut io, tick, &bodies);
    }
    #[func]
    fn ride_io(io: Obj, collider: i64, at: Vector3, tick: i64) -> Vector3 {
        let base = num(&io, "base");
        if base == NO_BASE {
            return Vector3::ZERO;
        }
        let Some(mut node) = io
            .get("_movers")
            .to::<VarDictionary>()
            .get(collider)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            return Vector3::ZERO;
        };
        if !flag(&node, "alive") {
            return Vector3::ZERO;
        }
        let rate = num(&io, "rate");
        #[cfg(feature = "movers")]
        let turn = crate::map_movers::ride(&mut node, tick - base, rate);
        #[cfg(not(feature = "movers"))]
        let turn = {
            let mut pose = |t: i64| {
                node.call("pose_delta", vslice![t, rate])
                    .try_to::<Transform3D>()
                    .unwrap_or_default()
            };
            pose(tick - base) * pose(tick - base - 1).affine_inverse()
        };
        turn * at - at
    }
}
