//! One authority move, then collisions, merges, projectiles, field and scoring.
//! Mode overrides still receive their own stage or individual mover.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{AnyArray, AnyDictionary, Obj, body, flag, monster, monsters, num, obj, place, whole};
use crate::grid2d::GSSimGrid2D;
use crate::hunger::feast::GSSimHungerFeast;
use crate::stock::Stock;
use godot::prelude::*;
static WORLD: Stock = Stock::new(
    "hungry_world.gd",
    &[
        "_simulate_monsters",
        "_resolve_field",
        "_resolve_pieces",
        "_resolve_merges",
        "_resolve_projectiles",
        "_refill_field",
        "_sync_flags",
        "_sync_scores",
        "_shed_outgrown",
    ],
);
static ARENA: Stock = Stock::new("gs_2d_arena.gd", &["sync_grid"]);
const EDIBLE: i64 = 1_000_000;
const MAW: f64 = 0.80;
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimHungryWorldNode {
    base: Base<Node>,
}

pub(super) fn sync_grid(world: &Obj) {
    let Some(mut arena) = obj(world, "arena") else {
        return;
    };
    if ARENA.own(&arena) != 0 {
        arena.call("sync_grid", &[]);
    } else if let Some(grid) = obj(&arena, "grid") {
        crate::gs_2d::grid::sync(&grid, arena.get("_states").to::<AnyDictionary>());
    }
}

pub(super) fn grid(world: &Obj) -> Option<Gd<GSSimGrid2D>> {
    let mut grid = obj(&obj(world, "arena")?, "grid")?;
    if let Ok(native) = grid.get("_native").try_to::<Gd<GSSimGrid2D>>() {
        return Some(native);
    }
    grid.call("native", &[]).try_to().ok()
}
pub(super) fn rules(world: &Obj) -> Option<Obj> {
    obj(&obj(world, "tunables")?, "mass_rules")
}
fn simulate(world: &mut Obj, commands: AnyDictionary, delta: f64) {
    let Some((wrapper, mut native)) = place(world, delta) else {
        return;
    };
    let all = monsters(world);
    let authority = flag(world, "is_authority");
    let asked = native
        .bind_mut()
        .orders(all.clone(), commands.clone(), 1200., authority);
    for &[at, pressed] in asked.as_slice().as_chunks::<2>().0 {
        let monster = all.at(at as usize).to::<Obj>();
        let Some(command) = commands.get(whole(&monster, "id")) else {
            continue;
        };
        if let Ok(command) = command.try_to::<Obj>() {
            super::actions::buttons(world, &monster, &command, pressed);
        }
    }
    if flag(&wrapper, "roams_itself") {
        for row in all.iter_shared() {
            let monster = row.to::<Obj>();
            if flag(&monster, "alive") {
                world.call(
                    "_roam",
                    &[row, monster.get("last_command"), delta.to_variant()],
                );
            }
        }
    } else {
        let top = obj(world, "tunables").map_or(0., |by| num(&by, "max_speed"));
        native.bind_mut().roam_all(
            all,
            wrapper.get("_speeds").to::<AnyDictionary>(),
            top,
            whole(world, "_tick"),
            authority,
        );
    }
    if WORLD.own(world) & 256 != 0 {
        world.call("_shed_outgrown", &[]);
    } else if whole(world, "outgrown") == 2 && authority {
        super::actions::shed(world);
    }
}

fn meals(world: &mut Obj) {
    let (Some((_, mut native)), Some(grid), Some(rules)) = (body(world), grid(world), rules(world))
    else {
        return;
    };
    let meals = native
        .bind_mut()
        .meals(grid, monsters(world), num(&rules, "eat_overlap"), EDIBLE);
    let pieces = world.get("_pieces").to::<AnyDictionary>();
    let mut touched = false;
    for &[piece, id] in meals.as_slice().as_chunks::<2>().0 {
        let Some(piece) = pieces.get(piece).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        let Some(monster) = monster(world, whole(&piece, "owner_id")) else {
            continue;
        };
        touched |= super::meals::eat(world, &monster, &piece, id);
    }
    if touched {
        world.emit_signal("field_changed", &[]);
    }
}

fn feast(world: &mut Obj) {
    let Ok(feast) = world.get("_feast").try_to::<Gd<GSSimHungerFeast>>() else {
        return;
    };
    let (Some((_, mut native)), Some(grid), Some(rules)) = (body(world), grid(world), rules(world))
    else {
        return;
    };
    let tick = whole(world, "_tick");
    let prey = native.bind_mut().prey_pairs(
        grid,
        monsters(world),
        tick,
        num(&rules, "eat_overlap"),
        num(&rules, "eat_ratio"),
        MAW,
        EDIBLE,
    );
    if !prey.is_empty() {
        feast.bind().feast(world.clone(), prey, tick, MAW);
    }
}

fn merge(world: &mut Obj, monster: &Obj, tick: i64) -> bool {
    let pieces = monster.get("pieces").to::<AnyArray>();
    for i in 0..pieces.len() {
        let first = pieces.at(i).to::<Obj>();
        if whole(&first, "merge_tick") > tick {
            continue;
        }
        let Some(a) = obj(&first, "state") else {
            continue;
        };
        for j in i + 1..pieces.len() {
            let second = pieces.at(j).to::<Obj>();
            if whole(&second, "merge_tick") > tick {
                continue;
            }
            let Some(b) = obj(&second, "state") else {
                continue;
            };
            let distance = a
                .get("position")
                .to::<Vector2>()
                .distance_to(b.get("position").to::<Vector2>());
            if f64::from(distance) > num(&a, "radius").max(num(&b, "radius")) {
                continue;
            }
            let (keeper, absorbed, state) = if num(&a, "mass") >= num(&b, "mass") {
                (&first, &second, &a)
            } else {
                (&second, &first, &b)
            };
            super::pieces::grow(world, keeper, num(&a, "mass") + num(&b, "mass"));
            let flags = whole(state, "flags") & !(1 << 7);
            state.clone().set("flags", &flags.to_variant());
            super::pieces::destroy(world, absorbed);
            return true;
        }
    }
    false
}
fn merges(world: &mut Obj) {
    let Some((_, mut native)) = body(world) else {
        return;
    };
    let tick = whole(world, "_tick");
    let candidates = native.bind_mut().merging(monsters(world), tick);
    for row in candidates.iter_shared() {
        let monster = row.to::<Obj>();
        while merge(world, &monster, tick) {}
    }
}
fn shots(world: &mut Obj) {
    let shots = world.get("_shots").to::<AnyDictionary>();
    if shots.is_empty() {
        return;
    }
    let (Some((_, mut native)), Some(grid), Some(arena)) =
        (body(world), grid(world), obj(world, "arena"))
    else {
        return;
    };
    let mut ids = shots
        .keys_array()
        .iter_shared()
        .map(|v| v.to::<i64>())
        .collect::<Vec<_>>();
    ids.sort_unstable();
    let mut rows = VarArray::new();
    for id in ids {
        if let Some(shot) = shots.get(id) {
            rows.push(&shot);
        }
    }
    let rows = rows.upcast_any_array();
    let tick = whole(world, "_tick");
    let rate = whole(world, "tick_rate");
    let landed = native.bind_mut().landings(
        grid,
        rows.clone(),
        monsters(world),
        arena.get("bounds").to::<Rect2>(),
        Vector2i::new(tick as i32, rate as i32),
        Vector3::new(900., 1150., 13.),
        StringName::from("lure"),
        EDIBLE,
    );
    for &[at, hit, player] in landed.as_slice().as_chunks::<3>().0 {
        let shot = rows.at(at as usize).to::<Obj>();
        let mut point = super::adopt::position(&shot, tick, rate);
        if hit == 0 {
            point = super::pieces::clamp(&arena, point, 13.);
        }
        super::actions::land(world, shot, point, player);
    }
}

fn flags(world: &mut Obj) {
    if let Some((_, mut native)) = body(world) {
        let masses = native
            .bind_mut()
            .sweep(monsters(world), whole(world, "_tick"));
        world.set("_masses", &masses.to_variant());
    }
}
fn scores(world: &Obj) {
    let Some((_, mut native)) = body(world) else {
        return;
    };
    let Some(board) = obj(world, "match_node").and_then(|game| obj(&game, "scoreboard")) else {
        return;
    };
    native.bind_mut().scores(
        monsters(world),
        world.get("_masses").to::<PackedFloat64Array>(),
        board.get("_records").to::<AnyDictionary>(),
    );
}

/// The roster's timeouts and the spawn protection's, on the authority.
fn stack(players: &mut Obj, tick: i64) {
    static STACK: Stock = Stock::new("hungry_player_stack.gd", &["tick"]);
    if STACK.own(players) != 0 {
        players.call("tick", vslice![tick]);
        return;
    }
    let Some(mut roster) = obj(players, "roster").filter(|roster| flag(roster, "authoritative"))
    else {
        return;
    };
    crate::gs_player::roster_tick(&mut roster, tick);
    if let Some(mut protection) =
        obj(players, "spawns").and_then(|spawns| obj(&spawns, "protection"))
    {
        crate::spawn_clock::protection_tick(&mut protection, tick);
    }
}

pub(super) fn tick(world: &mut Obj, commands: AnyDictionary) {
    let tick = whole(world, "_tick") + 1;
    world.set("_tick", &tick.to_variant());
    let delta = 1. / whole(world, "tick_rate") as f64;
    if let Some((_, mut native)) = body(world) {
        native.bind_mut().expire(monsters(world), tick);
    }
    let own = WORLD.own(world);
    if own & 1 != 0 {
        world.call(
            "_simulate_monsters",
            &[commands.to_variant(), delta.to_variant()],
        );
    } else {
        simulate(world, commands, delta);
    }
    sync_grid(world);
    if !flag(world, "is_authority") {
        return;
    }
    for (bit, method, stage) in [
        (2, "_resolve_field", meals as fn(&mut Obj)),
        (4, "_resolve_pieces", feast),
        (8, "_resolve_merges", merges),
        (16, "_resolve_projectiles", shots),
    ] {
        if own & bit != 0 {
            world.call(method, &[]);
        } else {
            stage(world);
        }
    }
    if own & 32 != 0 {
        world.call("_refill_field", &[]);
    } else {
        super::field::refill(world);
    }
    if own & 64 != 0 {
        world.call("_sync_flags", &[]);
    } else {
        flags(world);
    }
    if own & 128 != 0 {
        world.call("_sync_scores", &[]);
    } else {
        scores(world);
    }
    if let Some(mut spectate) = obj(world, "spectate") {
        super::spectate::tick(&mut spectate, tick, delta);
    }
    if let Some(mut players) = obj(world, "player_stack") {
        stack(&mut players, tick);
    }
    if let Some(mut game) = obj(world, "match_node") {
        #[cfg(feature = "rank")]
        {
            static MATCH: Stock = Stock::new("gs_match.gd", &["tick"]);
            if MATCH.extends(&game) && MATCH.own(&game) == 0 {
                crate::match_tick::GSSimMatchTick::tick(game, tick);
                return;
            }
        }
        game.call("tick", &[tick.to_variant()]);
    }
}

pub(super) fn simulate_piece(
    world: &Obj,
    piece: Obj,
    monster: Option<Obj>,
    command: Option<Obj>,
    delta: f64,
    tick: i64,
) {
    if let Some((wrapper, mut native)) = place(world, delta) {
        let top = obj(world, "tunables").map_or(0., |by| num(&by, "max_speed"));
        native.bind_mut().roam_piece(
            piece,
            monster,
            command,
            wrapper.get("_speeds").to::<AnyDictionary>(),
            top,
            tick,
        );
    }
}
pub(super) fn separate_local(world: &Obj, monster: Option<Obj>, delta: f64) {
    if let Some(monster) = monster {
        let pieces = monster.get("pieces").to::<AnyArray>();
        if pieces.len() > 1
            && let Some((_, mut native)) = place(world, delta)
        {
            native.bind_mut().separate(pieces, whole(world, "_tick"));
        }
    }
}
#[godot_api]
impl GSSimHungryWorldNode {
    #[func(gd_self)]
    fn tick(
        this: Gd<Self>,
        #[opt(default=crate::any_dict::Opt(crate::any_dict::no_dict()))]
        commands: crate::any_dict::Opt<AnyDictionary>,
    ) {
        let _entered = crate::stock::entered(&this, "tick");
        tick(&mut this.upcast(), commands.0);
    }
    #[func(gd_self)]
    fn client_tick(this: Gd<Self>, tick_value: i64) {
        let _entered = crate::stock::entered(&this, "client_tick");
        super::client_world(&mut this.upcast(), tick_value);
    }
    #[func(gd_self)]
    fn simulate_piece(
        this: Gd<Self>,
        piece: Option<Obj>,
        monster: Option<Obj>,
        command: Option<Obj>,
        delta: f64,
        tick_value: i64,
    ) {
        if let Some(piece) = piece {
            simulate_piece(&this.upcast(), piece, monster, command, delta, tick_value);
        }
    }
    #[func(gd_self)]
    fn separate_local(this: Gd<Self>, monster: Option<Obj>, delta: f64) {
        separate_local(&this.upcast(), monster, delta);
    }
    #[func(gd_self)]
    fn _simulate_monsters(this: Gd<Self>, commands: AnyDictionary, delta: f64) {
        simulate(&mut this.upcast(), commands, delta);
    }
    #[func(gd_self)]
    fn _resolve_field(this: Gd<Self>) {
        meals(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _resolve_pieces(this: Gd<Self>) {
        feast(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _resolve_merges(this: Gd<Self>) {
        merges(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _resolve_projectiles(this: Gd<Self>) {
        shots(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _sync_flags(this: Gd<Self>) {
        flags(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _sync_scores(this: Gd<Self>) {
        scores(&this.upcast());
    }
}
