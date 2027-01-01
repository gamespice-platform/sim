//! All food and creature encounters commit to the same field and roster used by snapshots.
use super::{
    Obj, actions, field, flag, monster, num, obj, pieces, whole, world::GSSimHungryWorldNode,
};
use crate::{net_glue::add, stock::Stock};
use godot::prelude::*;
static WORLD: Stock = Stock::new(
    "hungry_world.gd",
    &[
        "_eat_food",
        "_eat_fruit",
        "_take_item",
        "_absorb",
        "devour_piece",
        "feed_player",
    ],
);
static RULES: Stock = Stock::new("gs_2d_mass_rules.gd", &["absorb"]);
static MONSTER: Stock = Stock::new("hungry_monster.gd", &["take_item"]);
static FIELD: Stock = Stock::new("hungry_field.gd", &["fruit_kind_of", "item_id_of"]);
fn score(monster: &mut Obj) {
    let best = num(monster, "best_mass").max(pieces::mass(monster));
    monster.set("best_mass", &best.to_variant());
}
fn remove(world: &Obj, field: &mut Obj, id: i64) -> bool {
    if !field::consume(field, id) {
        return false;
    }
    if let Some(grid) = obj(world, "arena").and_then(|arena| obj(&arena, "grid")) {
        crate::gs_2d::grid::remove(&grid, id);
    }
    true
}
fn food(world: &mut Obj, monster: &mut Obj, piece: &Obj, id: i64) -> bool {
    if WORLD.own(world) & 1 != 0 {
        return world
            .call("_eat_food", vslice![*monster, *piece, id])
            .booleanize();
    }
    let (Some(mut field), Some(state)) = (obj(world, "field"), obj(piece, "state")) else {
        return false;
    };
    let gained = field::food_mass(&mut field, id)
        * if monster.get("trait_id").stringify().to_string() == "greedy" {
            1.15
        } else {
            1.
        };
    if !remove(world, &mut field, id) {
        return false;
    }
    pieces::grow(world, piece, num(&state, "mass") + gained);
    add(monster, "food_eaten", 1);
    score(monster);
    world.emit_signal("food_eaten", vslice![whole(monster, "id"), id, gained]);
    true
}
fn fruit(world: &mut Obj, monster: &mut Obj, piece: &Obj, id: i64) -> bool {
    if WORLD.own(world) & 2 != 0 {
        return world
            .call("_eat_fruit", vslice![*monster, *piece, id])
            .booleanize();
    }
    let (Some(mut field), Some(state)) = (obj(world, "field"), obj(piece, "state")) else {
        return false;
    };
    let kind = if FIELD.own(&field) & 1 != 0 {
        field.call("fruit_kind_of", vslice![id]).to::<i64>()
    } else {
        (field::variety(&field, id) * 3.) as i64 % 3
    };
    if !remove(world, &mut field, id) {
        return false;
    }
    pieces::grow(world, piece, num(&state, "mass") + 90.);
    let seconds =
        actions::settings(world).map_or(8., |settings| num(&settings, "fruit_effect_sec"));
    let until = whole(world, "_tick") + (seconds * num(world, "tick_rate")) as i64;
    if (0..3).contains(&kind) {
        pieces::effect(monster, 2i64 << kind, until);
    }
    add(monster, "fruit_eaten", 1);
    score(monster);
    world.emit_signal("fruit_eaten", vslice![whole(monster, "id"), id, kind]);
    true
}
fn item(world: &mut Obj, monster: &mut Obj, id: i64) -> bool {
    if WORLD.own(world) & 4 != 0 {
        return world.call("_take_item", vslice![*monster, id]).booleanize();
    }
    if monster.get("carried").to::<Array<StringName>>().len() >= 3 {
        return false;
    }
    let (Some(mut field), Some(mut items)) = (obj(world, "field"), obj(world, "items")) else {
        return false;
    };
    let item = if FIELD.own(&field) & 2 != 0 {
        field.call("item_id_of", vslice![id]).to::<StringName>()
    } else {
        StringName::from(
            ["pepper", "frost", "lure"][(field::variety(&field, id) * 3.) as usize % 3],
        )
    };
    static CATALOGUE: Stock = Stock::new(
        "gs_item_catalogue.gd",
        &["find", "_ensure_indexed", "reindex"],
    );
    let exists = if !CATALOGUE.extends(&items) || CATALOGUE.own(&items) != 0 {
        !items.call("find", vslice![item]).is_nil()
    } else {
        let mut indexed = items.get("_by_id").to::<VarDictionary>();
        if !items.get("_indexed").booleanize() {
            indexed.clear();
            for row in items
                .get("items")
                .to::<godot::builtin::AnyArray>()
                .iter_shared()
            {
                if let Ok(row) = row.try_to::<Obj>()
                    && let Ok(id) = row.get("id").try_to_relaxed::<StringName>()
                    && !id.is_empty()
                {
                    indexed.set(&id, &row);
                }
            }
            items.set("_indexed", &true.to_variant());
        }
        indexed.contains_key(&item)
    };
    if !exists {
        godot_warn!("Unknown item drop {}", item);
        return false;
    }
    if !remove(world, &mut field, id) {
        return false;
    }
    if MONSTER.own(monster) != 0 {
        monster.call("take_item", vslice![item]);
    } else {
        super::creatures::carry(monster, &item);
    }
    world.emit_signal("item_taken", vslice![whole(monster, "id"), id, item]);
    true
}
pub(super) fn eat(world: &mut Obj, monster: &Obj, piece: &Obj, id: i64) -> bool {
    let mut monster = monster.clone();
    match id / 1_000_000 {
        2 => fruit(world, &mut monster, piece, id),
        3 => item(world, &mut monster, id),
        _ => food(world, &mut monster, piece, id),
    }
}
pub(crate) fn absorb(world: &mut Obj, eater: &Obj, victim: &Obj, rules: &Obj) {
    if !WORLD.extends(world) || WORLD.own(world) & 8 != 0 {
        world.call("_absorb", vslice![*eater, *victim, *rules]);
        return;
    }
    let (Some(a), Some(b)) = (obj(eater, "state"), obj(victim, "state")) else {
        return;
    };
    let gained = num(&b, "mass");
    let own = num(&a, "mass");
    let ratio = own / gained.max(0.001);
    let away = b.get("position").to::<Vector2>() - a.get("position").to::<Vector2>();
    let next = if RULES.own(rules) != 0 {
        rules.clone().call("absorb", vslice![own, gained]).to()
    } else {
        own + gained * num(rules, "absorb_fraction")
    };
    pieces::grow(world, eater, next);
    let (id, other) = (whole(eater, "owner_id"), whole(victim, "owner_id"));
    let mut winner = monster(world, id);
    let mut loser = monster(world, other);
    if let Some(winner) = winner.as_mut() {
        score(winner);
    }
    world.emit_signal("piece_eaten", vslice![id, other, gained]);
    pieces::destroy(world, victim);
    let Some(loser) = loser.as_mut().filter(|monster| !flag(monster, "alive")) else {
        return;
    };
    if let Some(winner) = winner.as_mut() {
        add(winner, "players_eaten", 1);
    }
    if let Some(mut game) = obj(world, "match_node") {
        game.call(
            "report_kill",
            vslice![
                id.to_string(),
                other.to_string(),
                StringName::from("devoured"),
                whole(world, "_tick")
            ],
        );
    }
    let death = world.call(
        "decide_death",
        vslice![
            other,
            ratio >= 4.,
            ((ratio - 2.) / 16.).clamp(0., 1.),
            gained,
            away
        ],
    );
    loser.set("death", &death);
    world.emit_signal("player_died", vslice![other, id]);
}
pub(super) fn devour(world: &mut Obj, id: i64, from: Vector2) -> bool {
    if WORLD.own(world) & 16 != 0 {
        return world.call("devour_piece", vslice![id, from]).booleanize();
    }
    let Some(piece) = world
        .get("_pieces")
        .to::<VarDictionary>()
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return false;
    };
    let Some(state) = obj(&piece, "state") else {
        return false;
    };
    let owner = whole(&piece, "owner_id");
    let target = monster(world, owner);
    let lost = num(&state, "mass");
    let at = state.get("position").to::<Vector2>();
    pieces::destroy(world, &piece);
    if let Some(mut monster) = target
        && !monster.get("pieces").booleanize()
        && flag(&monster, "alive")
    {
        monster.set("alive", &false.to_variant());
        let away = if from.x.is_nan() {
            Vector2::ZERO
        } else {
            at - from
        };
        let death = world.call("decide_death", vslice![owner, false, 0f64, lost, away]);
        monster.set("death", &death);
        world.emit_signal("player_died", vslice![owner, 0i64]);
    }
    world.emit_signal("piece_eaten", vslice![0i64, owner, lost]);
    true
}
pub(super) fn feed(world: &mut Obj, id: i64, mass: f64) -> bool {
    if WORLD.own(world) & 32 != 0 {
        return world.call("feed_player", vslice![id, mass]).booleanize();
    }
    let Some(mut monster) = monster(world, id).filter(|m| flag(m, "alive")) else {
        return false;
    };
    let Some(piece) = actions::rider(&monster) else {
        return false;
    };
    let Some(state) = obj(&piece, "state") else {
        return false;
    };
    pieces::grow(world, &piece, num(&state, "mass") + mass);
    score(&mut monster);
    true
}
#[godot_api(secondary)]
impl GSSimHungryWorldNode {
    #[func(gd_self)]
    fn _eat_food(this: Gd<Self>, mut monster: Obj, piece: Obj, grid_id: i64) -> bool {
        let _entered = crate::stock::entered(&this, "_eat_food");
        food(&mut this.upcast(), &mut monster, &piece, grid_id)
    }
    #[func(gd_self)]
    fn _eat_fruit(this: Gd<Self>, mut monster: Obj, piece: Obj, grid_id: i64) -> bool {
        let _entered = crate::stock::entered(&this, "_eat_fruit");
        fruit(&mut this.upcast(), &mut monster, &piece, grid_id)
    }
    #[func(gd_self)]
    fn _take_item(this: Gd<Self>, mut monster: Obj, grid_id: i64) -> bool {
        let _entered = crate::stock::entered(&this, "_take_item");
        item(&mut this.upcast(), &mut monster, grid_id)
    }
    #[func(gd_self)]
    fn _absorb(this: Gd<Self>, eater: Obj, victim: Obj, rules: Obj) {
        let _entered = crate::stock::entered(&this, "_absorb");
        absorb(&mut this.upcast(), &eater, &victim, &rules)
    }
    #[func(gd_self)]
    fn devour_piece(
        this: Gd<Self>,
        piece_id: i64,
        #[opt(default=Vector2::splat(f32::NAN))] from: Vector2,
    ) -> bool {
        let _entered = crate::stock::entered(&this, "devour_piece");
        devour(&mut this.upcast(), piece_id, from)
    }
    #[func(gd_self)]
    fn feed_player(this: Gd<Self>, player_id: i64, mass: f64) -> bool {
        let _entered = crate::stock::entered(&this, "feed_player");
        feed(&mut this.upcast(), player_id, mass)
    }
}
