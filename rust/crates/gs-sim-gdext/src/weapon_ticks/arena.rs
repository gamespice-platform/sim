//! The end arena in Deathrun and the hunters in Prop Hunt use the same
//! floor-gun lifecycle, including the inventory difference on a pickup.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, drops, pickup, spawn};
use crate::{
    game_frame::{num, obj},
    gs_weapon::inventory,
    net_glue::{flag, whole},
    stock::Stock,
};
use godot::{builtin::AnyArray, prelude::*};
static PH: Stock = Stock::new(
    "ph_weapon_layer.gd",
    &[
        "tick",
        "throw_for",
        "drop_dead",
        "_may_carry",
        "_held",
        "_take_gun",
        "_entity",
        "clear",
    ],
);
static DR: Stock = Stock::new(
    "dr_weapon_layer.gd",
    &[
        "tick",
        "throw_for",
        "drop_dead",
        "_may_carry",
        "_held",
        "_take_gun",
        "_entity",
        "clear",
    ],
);
static PLAYER: Stock = Stock::new(
    "dr_player.gd",
    &["aim_direction", "eye_position", "is_alive"],
);
static HUNTER: Stock = Stock::new(
    "ph_player.gd",
    &["aim_direction", "eye_position", "is_alive"],
);
static TABLE: Stock = Stock::new("gs_entity_table.gd", &["id_for_key"]);
static ARSENAL: Stock = Stock::new("gs_weapon_arsenal.gd", &["weapons_in", "_shelf_of"]);
static RULES: Stock = Stock::new("gs_weapon_drop_rules.gd", &["resolve"]);
fn hooks(layer: &Obj) -> u32 {
    if PH.extends(layer) {
        PH.own(layer)
    } else if DR.extends(layer) {
        DR.own(layer)
    } else {
        u32::MAX
    }
}
fn person(game: &Obj, id: &StringName) -> Option<Obj> {
    game.get("players")
        .to::<VarDictionary>()
        .get(id)?
        .try_to()
        .ok()
}
fn state(player: &Obj) -> Option<Obj> {
    obj(player, "controller").and_then(|c| obj(&c, "state"))
}
fn arsenal(player: &Obj) -> Option<Obj> {
    obj(player, "weapons")
        .filter(Gd::is_instance_valid)
        .and_then(|rig| obj(&rig, "arsenal"))
}
fn may_carry(layer: &mut Obj, game: &Obj, player: &Obj) -> bool {
    if hooks(layer) & 8 != 0 {
        return layer.call("_may_carry", vslice![*player]).booleanize();
    }
    if flag(player, "watching") {
        return false;
    }
    let hunter = PH.extends(layer);
    let stock = if hunter { &HUNTER } else { &PLAYER };
    let alive = if stock.own(player) & 4 != 0 {
        player.clone().call("is_alive", &[]).booleanize()
    } else {
        obj(player, "health").is_none_or(|health| flag(&health, "alive"))
    };
    if !alive {
        return false;
    }
    if hunter {
        whole(game, "phase") == 2
            && game
                .get("sides")
                .to::<VarDictionary>()
                .get(&player.get("player_id"))
                .is_some_and(|v| v.to::<i64>() == 2)
    } else {
        matches!(whole(game, "phase"), 2 | 3) && flag(player, "at_end")
    }
}
fn held(layer: &mut Obj, player: &Obj) -> Array<StringName> {
    if hooks(layer) & 16 != 0 {
        return layer.call("_held", vslice![*player]).to();
    }
    let mut out = Array::new();
    let Some(mut arsenal) = arsenal(player) else {
        return out;
    };
    let custom = !ARSENAL.extends(&arsenal) || ARSENAL.own(&arsenal) != 0;
    let shelves = arsenal.get("_shelf").to::<VarDictionary>();
    for slot in 1..=15 {
        if custom {
            for row in arsenal
                .call("weapons_in", vslice![slot])
                .to::<AnyArray>()
                .iter_shared()
            {
                if let Ok(weapon) = row.try_to::<Obj>() {
                    out.push(&inventory::slot_id(&weapon));
                }
            }
            continue;
        }
        let Some(weapon) = inventory::front(&arsenal, slot) else {
            continue;
        };
        out.push(&inventory::slot_id(&weapon));
        if let Some(shelf) = shelves.get(slot) {
            for row in shelf.to::<AnyArray>().iter_shared() {
                if let Ok(weapon) = row.try_to::<Obj>() {
                    out.push(&inventory::slot_id(&weapon));
                }
            }
        }
    }
    out
}
fn take(layer: &mut Obj, player: &Obj) -> VarDictionary {
    if hooks(layer) & 32 != 0 {
        return layer.call("_take_gun", vslice![*player]).to();
    }
    arsenal(player).map_or_else(VarDictionary::new, |mut arsenal| {
        inventory::drop_current(&mut arsenal, &crate::any_dict::no_array())
    })
}
fn entity(layer: &mut Obj, game: &Obj, id: &StringName) -> i64 {
    if hooks(layer) & 64 != 0 {
        return layer.call("_entity", vslice![*id]).to();
    }
    let Some(mut table) = obj(game, "entities") else {
        return 0;
    };
    if !TABLE.extends(&table) || TABLE.own(&table) != 0 {
        return table.call("id_for_key", vslice![*id]).to();
    }
    table
        .get("_by_key")
        .to::<VarDictionary>()
        .get(id)
        .map_or(0, |v| v.to())
}
fn aim(player: &mut Obj, state: &Obj, stock: &Stock) -> Vector3 {
    if stock.own(player) & 1 != 0 {
        return player.call("aim_direction", &[]).to();
    }
    let angles = Vector3::new(
        num(state, "pitch").to_radians() as f32,
        crate::fps_state::value::<f64>(state, "yaw").to_radians() as f32,
        0.,
    );
    -Basis::from_euler(EulerOrder::YXZ, angles).col_c()
}
fn drop(layer: &mut Obj, id: &StringName, dead: bool) -> i64 {
    let (Some(game), Some(mut drops)) = (obj(layer, "game"), obj(layer, "drops")) else {
        return 0;
    };
    let (Some(mut rules), Some(mut player)) = (obj(&game, "drop_rules"), person(&game, id)) else {
        return 0;
    };
    if !RULES.extends(&rules) || RULES.own(&rules) != 0 {
        let Ok(resolved) = rules
            .call("resolve", vslice![Variant::nil()])
            .try_to::<Obj>()
        else {
            return 0;
        };
        rules = resolved;
    }
    if !flag(&rules, "enabled") {
        return 0;
    }
    let blocked = if dead {
        !flag(&rules, "on_death")
    } else {
        !flag(&rules, "key_enabled") || !may_carry(layer, &game, &player)
    };
    if blocked {
        return 0;
    }
    let Some(state) = state(&player) else {
        return 0;
    };
    let data = take(layer, &player);
    if data.is_empty() {
        return 0;
    }
    let stock = if PH.extends(layer) { &HUNTER } else { &PLAYER };
    let aim = aim(&mut player, &state, stock);
    let feet = state.get("position").to::<Vector3>();
    let velocity = state.get("velocity").to::<Vector3>();
    let (origin, motion) = if dead {
        (feet + Vector3::UP, velocity * 0.5 + Vector3::UP * 2. + aim)
    } else {
        let eye = if stock.own(&player) & 2 != 0 {
            player.call("eye_position", &[]).to::<Vector3>()
        } else {
            feet + Vector3::UP * 1.6
        };
        (
            eye + aim * 0.6,
            velocity
                + aim * num(&rules, "throw_force") as f32
                + Vector3::UP * num(&rules, "throw_up") as f32,
        )
    };
    let owner = entity(layer, &game, id);
    let weapon = data.at("id").to::<StringName>();
    let dropped = spawn::spawn(
        &mut drops,
        data,
        origin,
        motion,
        owner,
        &rules,
        Vector3::ZERO,
    );
    layer.emit_signal("lost", vslice![*id, weapon]);
    dropped
}
pub(crate) fn drop_dead(layer: &mut Obj, id: &StringName) {
    if hooks(layer) & 4 != 0 {
        layer.call("drop_dead", vslice![*id]);
        return;
    }
    drop(layer, id, true);
}
pub(crate) fn throw(layer: &mut Obj, id: &StringName) -> i64 {
    if hooks(layer) & 2 != 0 {
        return layer.call("throw_for", vslice![*id]).to();
    }
    drop(layer, id, false)
}
pub(crate) fn tick(layer: &mut Obj) {
    if hooks(layer) & 1 != 0 {
        layer.call("tick", &[]);
        return;
    }
    let (Some(game), Some(mut drops)) = (obj(layer, "game"), obj(layer, "drops")) else {
        return;
    };
    if !flag(&drops, "is_authority") || drops::count(&mut drops) == 0 {
        return;
    }
    let Some(rules) = obj(&drops, "rules") else {
        return;
    };
    let players = game.get("players").to::<godot::builtin::AnyDictionary>();
    for key in crate::drop_reach::players_in_reach(&mut drops, &rules, players, 0.5).iter_shared() {
        let id = key.to::<StringName>();
        let Some(player) = person(&game, &id) else {
            continue;
        };
        if !may_carry(layer, &game, &player) {
            continue;
        }
        let (Some(arsenal), Some(state)) = (arsenal(&player), state(&player)) else {
            continue;
        };
        let at = state.get("position").to::<Vector3>() + Vector3::UP * 0.5;
        let before = held(layer, &player);
        let taker = entity(layer, &game, &id);
        if pickup::take_for(&mut drops, Some(arsenal), at, taker, &Variant::nil()) == 0 {
            continue;
        }
        for weapon in held(layer, &player).iter_shared() {
            if !before.contains(&weapon) {
                layer.emit_signal("picked", vslice![id, weapon]);
            }
        }
    }
}
fn clear(layer: &mut Obj) {
    if hooks(layer) & 128 != 0 {
        layer.call("clear", &[]);
        return;
    }
    let Some(mut drops) = obj(layer, "drops") else {
        return;
    };
    static DROPS: Stock = Stock::new("gs_weapon_drops.gd", &["clear"]);
    if !DROPS.extends(&drops) || DROPS.own(&drops) != 0 {
        drops.call("clear", &[]);
        return;
    }
    for key in drops::entries(&drops).keys_array().iter_shared() {
        drops::remove(&mut drops, key.to(), 0, true);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimArenaWeaponLayer {
    base: Base<Node>,
}
#[godot_api]
impl GSSimArenaWeaponLayer {
    #[func(gd_self)]
    fn tick(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "tick");
        tick(&mut this.upcast())
    }
    #[func(gd_self)]
    fn throw_for(this: Gd<Self>, player_id: StringName) -> i64 {
        let _entered = crate::stock::entered(&this, "throw_for");
        throw(&mut this.upcast(), &player_id)
    }
    #[func(gd_self)]
    fn drop_dead(this: Gd<Self>, player_id: StringName) {
        let _entered = crate::stock::entered(&this, "drop_dead");
        drop_dead(&mut this.upcast(), &player_id);
    }
    #[func(gd_self)]
    fn clear(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "clear");
        clear(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _may_carry(this: Gd<Self>, player: Obj) -> bool {
        let _entered = crate::stock::entered(&this, "_may_carry");
        let mut layer = this.upcast();
        obj(&layer, "game").is_some_and(|game| may_carry(&mut layer, &game, &player))
    }
    #[func(gd_self)]
    fn _take_gun(this: Gd<Self>, player: Obj) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "_take_gun");
        take(&mut this.upcast(), &player)
    }
    #[func(gd_self)]
    fn _held(this: Gd<Self>, player: Obj) -> Array<StringName> {
        let _entered = crate::stock::entered(&this, "_held");
        held(&mut this.upcast(), &player)
    }
    #[func(gd_self)]
    fn _entity(this: Gd<Self>, player_id: StringName) -> i64 {
        let _entered = crate::stock::entered(&this, "_entity");
        let mut layer = this.upcast();
        obj(&layer, "game").map_or(0, |game| entity(&mut layer, &game, &player_id))
    }
}
