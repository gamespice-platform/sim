//! The world creates and removes pieces atomically with the arena occupancy and wire signals.
use super::{
    Obj, body, flag, monster, num, obj, whole,
    world::{GSSimHungryWorldNode, rules},
};
use crate::{gs_net::moderation, stock::Stock};
use godot::{builtin::AnyArray, prelude::*};
static WORLD: Stock = Stock::new(
    "hungry_world.gd",
    &[
        "add_player",
        "remove_player",
        "spawn",
        "attach_piece",
        "_destroy_piece",
        "forget_piece",
        "_grow",
        "_safe_spawn",
        "_clear_of_layout",
        "_mass_that_fits",
    ],
);
static ARENA: Stock = Stock::new("gs_2d_arena.gd", &["register", "forget", "clamp_position"]);
static MASS: Stock = Stock::new("gs_2d_mass_rules.gd", &["radius_for"]);
static MONSTER: Stock = Stock::new(
    "hungry_monster.gd",
    &[
        "add_piece",
        "remove_piece",
        "clear_pieces",
        "take_item",
        "apply_effect",
    ],
);
fn table(o: &Obj, key: &str) -> VarDictionary {
    o.get(key).to()
}
pub(super) fn add(world: &mut Obj, id: i64, name: GString) -> Option<Obj> {
    if WORLD.own(world) & 1 != 0 {
        return world.call("add_player", vslice![id, name]).try_to().ok();
    }
    let mut game = obj(world, "match_node")?;
    let mut roster = table(world, "_monsters");
    if roster.contains_key(id) {
        return moderation::fail("state", &format!("Player {id} is already here."), "");
    }
    let mut factory = obj(world, "HungryMonster")?;
    let mut monster = factory
        .call("make", vslice![id, name])
        .try_to::<Obj>()
        .ok()?;
    monster.set("predicted", &world.get("predicted"));
    roster.set(id, &monster);
    world.set("_roster", &Variant::nil());
    let actor = GString::from(id.to_string().as_str());
    let added = game
        .call("add_player", vslice![actor, name, whole(world, "_tick")])
        .try_to::<Obj>()
        .ok()?;
    if !flag(&added, "ok") {
        roster.remove(id);
        world.set("_roster", &Variant::nil());
        return Some(added);
    }
    if let Some(mut stack) = obj(world, "player_stack") {
        stack.call("add_player", vslice![id, name]);
    }
    moderation::success(monster.to_variant())
}
fn clear(world: &mut Obj, monster: &Obj) {
    let pieces = monster.get("pieces").to::<AnyArray>();
    let snapshot = pieces.iter_shared().collect::<Vec<_>>();
    for piece in snapshot {
        if let Ok(piece) = piece.try_to::<Obj>() {
            destroy(world, &piece);
        }
    }
}
pub(super) fn remove(world: &mut Obj, id: i64) {
    if WORLD.own(world) & 2 != 0 {
        world.call("remove_player", vslice![id]);
        return;
    }
    let Some(monster) = monster(world, id) else {
        return;
    };
    clear(world, &monster);
    if let Some(mut stack) = obj(world, "player_stack") {
        stack.call("drop_player", vslice![id]);
    }
    if let Some(mut game) = obj(world, "match_node") {
        game.call("remove_player", vslice![id.to_string()]);
    }
    table(world, "_monsters").remove(id);
    world.set("_roster", &Variant::nil());
}
pub(super) fn radius(rules: &Obj, mass: f64) -> f64 {
    if MASS.own(rules) != 0 {
        return rules.clone().call("radius_for", vslice![mass]).to();
    }
    num(rules, "base_radius") * mass.max(0.0001).powf(num(rules, "radius_exponent"))
}
pub(super) fn clamp(arena: &Obj, at: Vector2, radius: f64) -> Vector2 {
    if ARENA.own(arena) & 4 != 0 {
        return arena
            .clone()
            .call("clamp_position", vslice![at, radius])
            .to();
    }
    let rect = arena.get("bounds").to::<Rect2>();
    let delta = Vector2::splat(radius as f32);
    let low = rect.position + delta;
    let high = rect.position + rect.size - delta;
    Vector2::new(at.x.max(low.x).min(high.x), at.y.max(low.y).min(high.y))
}
pub(super) fn mass(monster: &Obj) -> f64 {
    monster
        .get("pieces")
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|piece| obj(&piece.try_to::<Obj>().ok()?, "state"))
        .map(|state| num(&state, "mass"))
        .sum()
}
pub(super) fn set_mass(piece: &Obj, rules: &Obj, mass: f64) {
    static PIECE: Stock = Stock::new("hungry_piece.gd", &["set_mass"]);
    if PIECE.own(piece) != 0 {
        piece.clone().call("set_mass", vslice![mass, rules]);
        return;
    }
    if let Some(mut state) = obj(piece, "state") {
        let mass = mass.max(1.);
        state.set("mass", &mass.to_variant());
        state.set("radius", &radius(rules, mass).to_variant());
    }
}
pub(super) fn grow(world: &mut Obj, piece: &Obj, mut value: f64) {
    if WORLD.own(world) & 64 != 0 {
        world.call("_grow", vslice![piece, value]);
        return;
    }
    let (Some(rules), Some(arena), Some(mut state)) =
        (rules(world), obj(world, "arena"), obj(piece, "state"))
    else {
        return;
    };
    if whole(world, "outgrown") == 1 && value > num(&state, "mass") {
        value = world.call("_mass_that_fits", vslice![piece, value]).to();
    }
    set_mass(piece, &rules, value);
    let at = clamp(&arena, state.get("position").to(), num(&state, "radius"));
    state.set("position", &at.to_variant());
}
fn register(arena: &mut Obj, id: i64, state: &Obj) {
    if ARENA.own(arena) & 1 != 0 {
        arena.call("register", vslice![id, state]);
        return;
    }
    table(arena, "_states").set(id, state);
    if let Some(grid) = obj(arena, "grid") {
        crate::gs_2d::grid::place(&grid, id, state.get("position").to(), num(state, "radius"));
    }
    arena.emit_signal("entity_registered", vslice![id]);
}
pub(super) fn attach(
    world: &mut Obj,
    monster: &Obj,
    at: Vector2,
    value: f64,
    forced: i64,
) -> Option<Obj> {
    if WORLD.own(world) & 8 != 0 {
        return world
            .call("attach_piece", vslice![monster, at, value, forced])
            .try_to()
            .ok();
    }
    let mut monster = monster.clone();
    let next = whole(world, "_next_piece_id");
    let id = if forced > 0 { forced } else { next };
    world.set("_next_piece_id", &next.max(id + 1).to_variant());
    let tick = whole(world, "_tick");
    let mut piece = obj(world, "HungryPiece")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    let mut state = obj(world, "_state_type")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    let mut arena = obj(world, "arena")?;
    let rules = rules(world)?;
    piece.set("id", &id.to_variant());
    piece.set("owner_id", &monster.get("id"));
    piece.set("merge_tick", &tick.to_variant());
    piece.set("born_tick", &tick.to_variant());
    state.set("position", &at.to_variant());
    state.set("radius", &radius(&rules, value).to_variant());
    state.set("mass", &value.to_variant());
    piece.set("state", &state.to_variant());
    if MONSTER.own(&monster) & 1 != 0 {
        monster.call("add_piece", vslice![piece]);
    } else {
        monster.get("pieces").call("append", vslice![piece]);
        monster.set("alive", &true.to_variant());
        let best = num(&monster, "best_mass").max(mass(&monster));
        monster.set("best_mass", &best.to_variant());
    }
    table(world, "_pieces").set(id, &piece);
    register(&mut arena, id, &state);
    if flag(world, "is_authority") {
        let admin = whole(&monster, "admin") & gs_sim_hunger::ADMIN_ALL as i64;
        state.set("admin", &admin.to_variant());
        if admin & gs_sim_hunger::FREEZE as i64 != 0 {
            state.set("velocity", &Vector2::ZERO.to_variant());
        }
    }
    if let Some((_, mut native)) = body(world) {
        let one = world.get("_one");
        one.call("set", vslice![0i64, monster]);
        native.bind_mut().sweep(one.to(), tick);
    }
    world.emit_signal("piece_created", vslice![piece]);
    Some(piece)
}
pub(super) fn destroy(world: &mut Obj, piece: &Obj) {
    if WORLD.own(world) & 16 != 0 {
        world.call("_destroy_piece", vslice![piece]);
        return;
    }
    let id = whole(piece, "id");
    if let Some(mut arena) = obj(world, "arena") {
        if ARENA.own(&arena) & 2 != 0 {
            arena.call("forget", vslice![id]);
        } else if table(&arena, "_states").remove(id).is_some() {
            if let Some(grid) = obj(&arena, "grid") {
                crate::gs_2d::grid::remove(&grid, id);
            }
            arena.emit_signal("entity_forgotten", vslice![id]);
        }
    }
    table(world, "_pieces").remove(id);
    if let Some(mut monster) = monster(world, whole(piece, "owner_id")) {
        if MONSTER.own(&monster) & 2 != 0 {
            monster.call("remove_piece", vslice![id]);
        } else {
            let pieces = monster.get("pieces");
            let index = pieces.call("find", vslice![piece]).to::<i64>();
            if index >= 0 {
                pieces.call("remove_at", vslice![index]);
            }
            if !pieces.booleanize() {
                monster.set("alive", &false.to_variant());
            }
        }
    }
    world.emit_signal("piece_destroyed", vslice![piece]);
}
pub(super) fn forget(world: &mut Obj, id: i64) {
    if WORLD.own(world) & 32 != 0 {
        world.call("forget_piece", vslice![id]);
        return;
    }
    if let Some(piece) = table(world, "_pieces")
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok())
    {
        destroy(world, &piece);
    }
}
pub(super) fn effect(monster: &mut Obj, flag: i64, until: i64) {
    if MONSTER.own(monster) & 16 != 0 {
        monster.call("apply_effect", vslice![flag, until]);
        return;
    }
    let mut effects = table(monster, "effects");
    let previous = effects.get(flag).map_or(0, |v| v.to::<i64>());
    effects.set(flag, until.max(previous));
}
pub(super) fn spawn(world: &mut Obj, id: i64, at: Vector2) {
    if WORLD.own(world) & 4 != 0 {
        world.call("spawn", vslice![id, at]);
        return;
    }
    let Some(mut monster) = monster(world, id) else {
        return;
    };
    clear(world, &monster);
    if MONSTER.own(&monster) & 4 != 0 {
        monster.call("clear_pieces", &[]);
    } else {
        monster.get("pieces").call("clear", &[]);
        monster.set("alive", &false.to_variant());
    }
    table(&monster, "effects").clear();
    let at = if at == Vector2::INF {
        world.call("_safe_spawn", vslice![id]).to()
    } else {
        at
    };
    let start = 22.
        * if monster.get("trait_id").stringify().to_string() == "sturdy" {
            1.15
        } else {
            0.90
        };
    attach(world, &monster, at, start, 0);
    let carried = monster.get("carried");
    carried.call("clear", &[]);
    let item = obj(&monster, "loadout")
        .and_then(|document| table(&document, "entries").get(StringName::from("starter")))
        .map(|v| StringName::from(&v.stringify()))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| StringName::from("pepper"));
    if MONSTER.own(&monster) & 8 != 0 {
        monster.call("take_item", vslice![item]);
    } else {
        carried.call("append", vslice![item]);
    }
    monster.set("best_mass", &start.to_variant());
    let tick = whole(world, "_tick");
    for key in ["split_ready_tick", "throw_ready_tick", "eject_ready_tick"] {
        monster.set(key, &tick.to_variant());
    }
    if let Some(mut game) = obj(world, "match_node") {
        let until = tick + game.call("spawn_protection_ticks", &[]).to::<i64>();
        effect(&mut monster, 64, until);
    }
    world.emit_signal("player_spawned", vslice![id]);
}
#[godot_api(secondary)]
impl GSSimHungryWorldNode {
    #[func(gd_self)]
    fn add_player(this: Gd<Self>, id: i64, display_name: GString) -> Option<Obj> {
        add(&mut this.upcast(), id, display_name)
    }
    #[func(gd_self)]
    fn remove_player(this: Gd<Self>, id: i64) {
        remove(&mut this.upcast(), id)
    }
    #[func(gd_self)]
    fn spawn(this: Gd<Self>, id: i64, #[opt(default=Vector2::INF)] at: Vector2) {
        spawn(&mut this.upcast(), id, at)
    }
    #[func(gd_self)]
    fn attach_piece(
        this: Gd<Self>,
        monster: Obj,
        at: Vector2,
        mass: f64,
        #[opt(default = 0)] forced_id: i64,
    ) -> Option<Obj> {
        attach(&mut this.upcast(), &monster, at, mass, forced_id)
    }
    #[func(gd_self)]
    fn _destroy_piece(this: Gd<Self>, piece: Obj) {
        destroy(&mut this.upcast(), &piece)
    }
    #[func(gd_self)]
    fn _grow(this: Gd<Self>, piece: Obj, mass: f64) {
        grow(&mut this.upcast(), &piece, mass)
    }
    #[func(gd_self)]
    fn forget_piece(this: Gd<Self>, piece_id: i64) {
        forget(&mut this.upcast(), piece_id)
    }
}
