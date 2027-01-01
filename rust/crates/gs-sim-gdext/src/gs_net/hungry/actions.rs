//! Command edges and projectile impacts share the same split, growth and field state.
use super::{
    Obj, body, field, flag, monster, num, obj, pieces, whole,
    world::{GSSimHungryWorldNode, rules},
};
use crate::stock::Stock;
use godot::{builtin::AnyArray, prelude::*};
static WORLD: Stock = Stock::new(
    "hungry_world.gd",
    &[
        "_split",
        "_throw",
        "_eject",
        "_land",
        "burst",
        "_delay_merge",
        "can_be_harmed",
    ],
);
static MOTOR: Stock = Stock::new("gs_2d_motor.gd", &["impulse"]);
static RULES: Stock = Stock::new("gs_2d_mass_rules.gd", &["can_split"]);
static MONSTER: Stock = Stock::new("hungry_monster.gd", &["rider_piece", "spend_item"]);
thread_local! {
    static MEASURE:Gd<crate::hunger::body::GSSimHungerBody>=crate::hunger::body::GSSimHungerBody::new_gd();
}
pub(super) fn settings(world: &Obj) -> Option<Obj> {
    let mut tuning = obj(world, "HungryTuning")?;
    // Loaded once by `settings()`, which is asked only until it has been.
    obj(&tuning, "server").or_else(|| tuning.call("settings", &[]).try_to().ok())
}
pub(super) fn rider(monster: &Obj) -> Option<Obj> {
    if MONSTER.own(monster) & 1 != 0 {
        return monster.clone().call("rider_piece", &[]).try_to().ok();
    }
    let pieces = monster.get("pieces").to::<AnyArray>();
    let i = MEASURE.with(|measure| measure.bind().heaviest(pieces.clone()));
    if i < 0 {
        return None;
    }
    pieces.at(i as usize).try_to().ok()
}
fn count(monster: &Obj) -> i64 {
    monster.get("pieces").to::<AnyArray>().len() as i64
}
fn current(monster: &Obj) -> Vec<Obj> {
    monster
        .get("pieces")
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|v| v.try_to().ok())
        .collect()
}
fn delay(world: &mut Obj, parent: &Obj, child: &Obj, rules: &Obj) {
    if WORLD.own(world) & 32 != 0 {
        world.call("_delay_merge", vslice![*parent, *child]);
        return;
    }
    let until =
        whole(world, "_tick") + (num(rules, "merge_delay_sec") * num(world, "tick_rate")) as i64;
    for piece in [parent, child] {
        piece.clone().set("merge_tick", &until.to_variant());
    }
}
fn impulse(world: &Obj, child: &Obj, direction: Vector2, strength: f64) {
    let (Some(mut state), Some(mut motor)) = (obj(child, "state"), obj(world, "motor")) else {
        return;
    };
    if MOTOR.own(&motor) != 0 {
        motor.call("impulse", vslice![state, direction, strength]);
        return;
    }
    if direction == Vector2::ZERO {
        return;
    }
    let velocity = state.get("velocity").to::<Vector2>() + direction.normalized() * strength as f32;
    state.set("velocity", &velocity.to_variant());
}
fn split(world: &mut Obj, monster: &mut Obj, command: &Obj) -> i64 {
    if WORLD.own(world) & 1 != 0 {
        return world.call("_split", vslice![*monster, *command]).to();
    }
    let tick = whole(world, "_tick");
    let aim = command.get("aim").to::<Vector2>();
    if tick < whole(monster, "split_ready_tick") || aim == Vector2::ZERO {
        return 0;
    }
    let (Some(mut rules), Some(arena), Some(predicted)) =
        (rules(world), obj(world, "arena"), obj(world, "predicted"))
    else {
        return 0;
    };
    let mut made = 0;
    for piece in current(monster) {
        let amount = count(monster);
        if amount >= whole(&rules, "max_pieces") {
            break;
        }
        let Some(state) = obj(&piece, "state") else {
            continue;
        };
        let mass = num(&state, "mass");
        let possible = if RULES.own(&rules) != 0 {
            rules.call("can_split", vslice![mass, amount]).booleanize()
        } else {
            mass >= num(&rules, "min_split_mass")
        };
        if !possible {
            continue;
        }
        let half = mass * 0.5;
        pieces::set_mass(&piece, &rules, half);
        let offset = aim.normalized() * (num(&state, "radius") as f32 + 2.);
        let at = pieces::clamp(
            &arena,
            state.get("position").to::<Vector2>() + offset,
            pieces::radius(&rules, half),
        );
        let Some(child) = pieces::attach(world, monster, at, half, 0) else {
            continue;
        };
        impulse(world, &child, aim, num(&rules, "split_impulse"));
        delay(world, &piece, &child, &rules);
        made += 1;
    }
    if made > 0 {
        monster.set(
            "split_ready_tick",
            &(tick + whole(&predicted, "split_cooldown_ticks")).to_variant(),
        );
    }
    made
}
fn direction(monster: &Obj, command: &Obj, state: &Obj) -> Vector2 {
    let aim = command.get("aim").to::<Vector2>();
    let pointer = super::client::centre(monster) + aim * num(command, "reach") as f32;
    let delta = pointer - state.get("position").to::<Vector2>();
    if delta.length_squared() > 0.000001 {
        delta.normalized()
    } else {
        aim.normalized()
    }
}
pub(super) fn projectile(
    owner: &Obj,
    id: i64,
    thrower: i64,
    item: StringName,
    origin: Vector2,
    aim: Vector2,
    tick: i64,
) -> Option<Obj> {
    let mut shot = obj(owner, "HungryProjectile")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    let direction = if aim.length_squared() > 0.000001 {
        aim.normalized()
    } else {
        Vector2::RIGHT
    };
    shot.set("id", &id.to_variant());
    shot.set("thrower_id", &thrower.to_variant());
    shot.set("item", &item.to_variant());
    shot.set("origin", &origin.to_variant());
    shot.set("direction", &direction.to_variant());
    shot.set("spawn_tick", &tick.to_variant());
    Some(shot)
}
fn throw(world: &mut Obj, monster: &mut Obj, command: &Obj) -> Option<Obj> {
    if WORLD.own(world) & 2 != 0 {
        return world
            .call("_throw", vslice![*monster, *command])
            .try_to()
            .ok();
    }
    let tick = whole(world, "_tick");
    let carried = monster.get("carried");
    if tick < whole(monster, "throw_ready_tick")
        || command.get("aim").to::<Vector2>() == Vector2::ZERO
        || !carried.booleanize()
    {
        return None;
    }
    let state = obj(&rider(monster)?, "state")?;
    let item = if MONSTER.own(monster) & 2 != 0 {
        monster.call("spend_item", &[])
    } else {
        super::creatures::spend(monster).to_variant()
    };
    let cooldown = settings(world).map_or(24, |settings| whole(&settings, "throw_cooldown_ticks"));
    monster.set("throw_ready_tick", &(tick + cooldown).to_variant());
    let direction = direction(monster, command, &state);
    let origin =
        state.get("position").to::<Vector2>() + direction * (num(&state, "radius") as f32 + 13.);
    let id = whole(world, "_next_shot_id");
    let shot = projectile(
        world,
        id,
        whole(monster, "id"),
        item.to(),
        origin,
        direction,
        tick,
    )?;
    world.set("_next_shot_id", &(id + 1).to_variant());
    world.get("_shots").to::<VarDictionary>().set(id, &shot);
    world.emit_signal("projectile_thrown", vslice![shot]);
    Some(shot)
}
fn plant(world: &mut Obj, at: Vector2, count: i64, tier: i64) -> i64 {
    let (Some(mut field), Some(arena)) = (obj(world, "field"), obj(world, "arena")) else {
        return 0;
    };
    let Some(mut grid) = obj(&arena, "grid") else {
        return 0;
    };
    let ids = field::plant(&mut field, at, count, tier, arena.get("bounds").to());
    for id in ids.iter_shared() {
        field::place(&mut grid, &mut field, id);
    }
    ids.len() as i64
}
fn eject(world: &mut Obj, monster: &mut Obj, command: &Obj) -> i64 {
    if WORLD.own(world) & 4 != 0 {
        return world.call("_eject", vslice![*monster, *command]).to();
    }
    let tick = whole(world, "_tick");
    if tick < whole(monster, "eject_ready_tick")
        || command.get("aim").to::<Vector2>() == Vector2::ZERO
    {
        return 0;
    }
    let (Some(piece), Some(arena), Some(predicted)) =
        (rider(monster), obj(world, "arena"), obj(world, "predicted"))
    else {
        return 0;
    };
    let Some(state) = obj(&piece, "state") else {
        return 0;
    };
    let mass = num(&state, "mass");
    if mass < 90. {
        return 0;
    }
    let direction = direction(monster, command, &state);
    if direction == Vector2::ZERO {
        return 0;
    }
    pieces::grow(world, &piece, mass - 32.);
    monster.set(
        "eject_ready_tick",
        &(tick + whole(&predicted, "eject_cooldown_ticks")).to_variant(),
    );
    crate::net_glue::add(monster, "ejected", 1);
    let at =
        state.get("position").to::<Vector2>() + direction * (num(&state, "radius") as f32 + 42.);
    let placed = plant(world, pieces::clamp(&arena, at, 17.), 1, 3);
    world.emit_signal("field_changed", &[]);
    placed
}
pub(super) fn buttons(world: &mut Obj, monster: &Obj, command: &Obj, pressed: i64) {
    let mut monster = monster.clone();
    if pressed & 8 != 0 {
        split(world, &mut monster, command);
    }
    if pressed & 1 != 0 {
        throw(world, &mut monster, command);
    }
    if pressed & 16 != 0 {
        eject(world, &mut monster, command);
    }
}
pub(super) fn shed(world: &mut Obj) {
    let (Some((_, mut native)), Some(arena), Some(layout)) =
        (body(world), obj(world, "arena"), obj(world, "layout"))
    else {
        return;
    };
    let blocks = layout.get("blocks").to::<PackedVector3Array>();
    if blocks.is_empty() {
        return;
    }
    let pieces = world
        .get("_pieces")
        .to::<VarDictionary>()
        .values_array()
        .upcast_any_array();
    let wedged = native
        .bind_mut()
        .wedged(pieces.clone(), arena.get("bounds").to(), blocks);
    for &index in wedged.as_slice() {
        if index < 0 || index as usize >= pieces.len() {
            continue;
        }
        let Some(piece) = pieces.at(index as usize).try_to::<Obj>().ok() else {
            continue;
        };
        let Some(state) = obj(&piece, "state") else {
            continue;
        };
        let mass = num(&state, "mass");
        if mass <= 90. {
            continue;
        }
        pieces::grow(world, &piece, (mass - 32.).max(90.));
        let at = pieces::clamp(&arena, state.get("position").to(), 17.);
        if plant(world, at, 1, 3) > 0 {
            world.emit_signal("field_changed", &[]);
        }
    }
}
pub(super) fn burst(world: &mut Obj, monster: &mut Obj, by: i64, into: i64) -> i64 {
    if WORLD.own(world) & 16 != 0 {
        return world.call("burst", vslice![*monster, by, into]).to();
    }
    if !flag(monster, "alive") {
        return 0;
    }
    let mut effects = monster.get("effects").to::<VarDictionary>();
    if effects
        .get(8i64)
        .is_some_and(|v| v.to::<i64>() > whole(world, "_tick"))
    {
        effects.remove(8i64);
        return 0;
    }
    let (Some(rules), Some(arena)) = (rules(world), obj(world, "arena")) else {
        return 0;
    };
    let mut made = 0;
    let maximum = whole(&rules, "max_pieces");
    for piece in current(monster) {
        let amount = count(monster);
        if amount >= maximum {
            break;
        }
        let Some(state) = obj(&piece, "state") else {
            continue;
        };
        let mass = num(&state, "mass");
        if mass < 60. {
            continue;
        }
        let total = (if into >= 2 { into } else { 5 }).min(maximum - amount + 1);
        if total < 2 {
            continue;
        }
        let share = mass / total as f64;
        let origin = state.get("position").to::<Vector2>();
        pieces::set_mass(&piece, &rules, share);
        for i in 1..total {
            let angle = std::f64::consts::TAU * i as f64 / total as f64 + num(&piece, "id") * 0.37;
            let direction = Vector2::new(angle.cos() as f32, angle.sin() as f32);
            let at = origin + direction * (num(&state, "radius") as f32 + 3.);
            let at = pieces::clamp(&arena, at, pieces::radius(&rules, share));
            let Some(child) = pieces::attach(world, monster, at, share, 0) else {
                continue;
            };
            if let Some(mut child_state) = obj(&child, "state") {
                let flags = (whole(&child_state, "flags") | 128).to_variant();
                child_state.set("flags", &flags);
            }
            impulse(
                world,
                &child,
                direction,
                num(&rules, "split_impulse") * 0.85,
            );
            delay(world, &piece, &child, &rules);
            made += 1;
        }
    }
    if made > 0 {
        crate::net_glue::add(monster, "times_burst", 1);
        world.emit_signal("monster_burst", vslice![whole(monster, "id"), by, made]);
    }
    made
}
/// False only while the player's client is behind its loading cover.
fn harmable(world: &Obj, id: i64) -> bool {
    world
        .get("loading_fn")
        .try_to::<Callable>()
        .ok()
        .is_none_or(|loading| !crate::port_gs_game::loading::is_loading(&loading, &id.to_variant()))
}
fn verdict(world: &mut Obj, shot: &Obj, at: Vector2, hit: i64) -> Option<i64> {
    if hit == 0 {
        return Some(0);
    }
    if WORLD.own(world) & 64 != 0 {
        if !world.call("can_be_harmed", vslice![hit]).booleanize() {
            return None;
        }
    } else if !harmable(world, hit) {
        return None;
    }
    if let Ok(gate) = world.get("damage_gate").try_to::<Callable>()
        && gate.is_valid()
    {
        let distance = shot.get("origin").to::<Vector2>().distance_to(at);
        if let Some(mut combat) = gate.object().filter(super::combat::stock)
            && gate.method_name().is_some_and(|name| name == "gate")
        {
            let (allowed, pieces) = super::combat::decide(
                &mut combat,
                whole(shot, "thrower_id"),
                hit,
                &StringName::from(&shot.get("item").stringify()),
                distance as f64,
            );
            return allowed.then_some(pieces);
        }
        if let Ok(result) = gate
            .call(vslice![
                shot.get("thrower_id"),
                hit,
                shot.get("item"),
                distance
            ])
            .try_to::<VarDictionary>()
        {
            if result.get("allowed").is_some_and(|v| !v.booleanize()) {
                return None;
            }
            return Some(result.get("pieces").map_or(0, |v| v.to::<i64>()));
        }
    }
    Some(0)
}
pub(super) fn land(world: &mut Obj, mut shot: Obj, at: Vector2, hit: i64) {
    if WORLD.own(world) & 8 != 0 {
        world.call("_land", vslice![shot, at, hit]);
        return;
    }
    shot.set("resolved", &true.to_variant());
    world
        .get("_shots")
        .to::<VarDictionary>()
        .remove(whole(&shot, "id"));
    let Some(into) = verdict(world, &shot, at, hit) else {
        world.emit_signal("projectile_impact", vslice![shot, at, 0i64]);
        return;
    };
    match shot.get("item").stringify().to_string().as_str() {
        "pepper" if hit != 0 => {
            if let Some(mut victim) = monster(world, hit) {
                burst(world, &mut victim, whole(&shot, "thrower_id"), into);
            }
        }
        "frost" if hit != 0 => {
            if let Some(mut victim) = monster(world, hit) {
                let seconds = settings(world).map_or(0., |settings| num(&settings, "frost_sec"));
                pieces::effect(
                    &mut victim,
                    16,
                    whole(world, "_tick") + (seconds * num(world, "tick_rate")) as i64,
                );
            }
        }
        "lure" => {
            let count = settings(world).map_or(26, |settings| whole(&settings, "lure_food_count"));
            plant(world, at, count, 1);
            world.emit_signal("field_changed", &[]);
        }
        _ => {}
    }
    world.emit_signal("projectile_impact", vslice![shot, at, hit]);
}
#[godot_api(secondary)]
impl GSSimHungryWorldNode {
    /// Whether `player_id` may be eaten, burst, hit or hunted now. A bot, or a world with no `loading_fn`, always is.
    #[func(gd_self)]
    fn can_be_harmed(this: Gd<Self>, player_id: i64) -> bool {
        harmable(&this.upcast(), player_id)
    }
    #[func(gd_self)]
    fn _split(this: Gd<Self>, mut monster: Obj, command: Obj) -> i64 {
        let _entered = crate::stock::entered(&this, "_split");
        split(&mut this.upcast(), &mut monster, &command)
    }
    #[func(gd_self)]
    fn _throw(this: Gd<Self>, mut monster: Obj, command: Obj) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_throw");
        throw(&mut this.upcast(), &mut monster, &command)
    }
    #[func(gd_self)]
    fn _eject(this: Gd<Self>, mut monster: Obj, command: Obj) -> i64 {
        let _entered = crate::stock::entered(&this, "_eject");
        eject(&mut this.upcast(), &mut monster, &command)
    }
    #[func(gd_self)]
    fn _land(this: Gd<Self>, shot: Obj, at: Vector2, hit_player: i64) {
        let _entered = crate::stock::entered(&this, "_land");
        land(&mut this.upcast(), shot, at, hit_player)
    }
    #[func(gd_self)]
    fn burst(
        this: Gd<Self>,
        monster: Option<Obj>,
        by_player: i64,
        #[opt(default = 0)] into: i64,
    ) -> i64 {
        let _entered = crate::stock::entered(&this, "burst");
        monster.map_or(0, |mut m| {
            burst(&mut this.upcast(), &mut m, by_player, into)
        })
    }
    #[func(gd_self)]
    fn _delay_merge(this: Gd<Self>, parent: Obj, child: Obj) {
        let _entered = crate::stock::entered(&this, "_delay_merge");
        let mut world = this.upcast();
        if let Some(rules) = rules(&world) {
            delay(&mut world, &parent, &child, &rules);
        }
    }
    #[func(gd_self)]
    fn _shed_outgrown(this: Gd<Self>) {
        let mut world = this.upcast();
        if whole(&world, "outgrown") == 2 && flag(&world, "is_authority") {
            shed(&mut world)
        }
    }
}
