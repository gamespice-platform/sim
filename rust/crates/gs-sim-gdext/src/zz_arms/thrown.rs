//! Thrown weapons and launcher rounds on the Zombie Zone server.
use super::GSSimZzArms;
use crate::gs_weapon::grenade::GSSimGrenade;
use crate::zz_own::says_again;
use godot::classes::Script;
use godot::prelude::*;
type Obj = Gd<Object>;

fn definition(game: &Obj, spawn: &Obj) -> Option<Obj> {
    let mut weapons = game
        .get_script()?
        .get_script_constant_map()
        .get("ZzWeapons")
        .and_then(|v| v.try_to::<Gd<Script>>().ok())
        .or_else(|| godot::tools::try_load::<Script>("res://game/zz_weapons.gd").ok())?;
    let mut rows = weapons.get("_by_id").to::<VarDictionary>();
    if rows.is_empty() {
        weapons.call("all_defs", &[]);
        rows = weapons.get("_by_id").to();
    }
    rows.get(&spawn.get("id"))?.try_to().ok()
}

fn cooked(
    game: &mut Obj,
    spawn: &Obj,
    def: &Obj,
    owner: i64,
    amount: f64,
    tags: &Array<StringName>,
) -> bool {
    if spawn.get("fuse_ticks").to::<i64>() > 0
        || spawn.get("velocity").to::<Vector3>() != Vector3::ZERO
        || def.get("fire_mode").to::<i64>() != 3
        || !tags.contains(&StringName::from("thrown"))
        || def
            .get("params")
            .to::<VarDictionary>()
            .get("fuse_ticks")
            .is_none_or(|v| v.to::<i64>() <= 0)
    {
        return false;
    }
    if tags.contains(&StringName::from("molotov")) {
        spawn
            .clone()
            .set("velocity", &(Vector3::DOWN * 6.0).to_variant());
        return false;
    }
    let damage = if tags.contains(&StringName::from("pipe_bomb")) {
        amount.max(300.0)
    } else {
        amount
    };
    let at = spawn.get("origin").to::<Vector3>();
    let radius = spawn.get("splash_radius").to::<f64>();
    #[cfg(all(feature = "figure", feature = "present"))]
    if !says_again(game, &["explode"]) {
        crate::zz::hazards::explode(
            game,
            at,
            radius,
            damage,
            owner,
            "grenade".into(),
            0.5,
            false,
        );
        return true;
    }
    game.call(
        "explode",
        &vslice![at, radius, damage, owner, StringName::from("grenade"), 0.5],
    );
    true
}

fn next(hazards: &mut Obj) -> i64 {
    if says_again(hazards, &["_take_id"]) {
        return hazards.call("_take_id", &[]).to();
    }
    let id = hazards.get("_next_id").to::<i64>();
    hazards.set("_next_id", &(id + 1).to_variant());
    id
}

fn grenade(grenades: &Obj, player: &Obj, spawn: &Obj, def: &Obj) {
    let Ok(game) = grenades.get("game").try_to::<Obj>() else {
        return;
    };
    let Ok(mut hazards) = game.get("hazards").try_to::<Obj>() else {
        return;
    };
    let Ok(rules) = grenades.get("rules").try_to::<Obj>() else {
        return;
    };
    let Ok(class) =
        godot::tools::try_load::<Script>("res://addons/gs_weapon/grenade/gs_grenade.gd")
    else {
        return;
    };
    let mut g = GSSimGrenade::from_spawn(class.upcast(), spawn.clone(), def.clone(), rules);
    g.set(
        "gravity",
        &(18.0 * spawn.get("gravity_scale").to::<f64>()).to_variant(),
    );
    g.set("owner_entity", &player.get("entity_id"));
    let id = next(&mut hazards);
    let mut flying = grenades.get("_flying").to::<VarDictionary>();
    flying.set(id, &vdict! {"g"=>&g,"def"=>def});
    hazards.emit_signal(
        "launched",
        &vslice![
            id,
            StringName::from("grenade"),
            spawn.get("origin"),
            spawn.get("velocity")
        ],
    );
}

pub(super) fn throw(game: &mut Obj, player: &Obj, spawn: &Obj) {
    let def = definition(game, spawn);
    let tags = def
        .as_ref()
        .map_or_else(Array::new, |def| def.get("tags").to::<Array<StringName>>());
    let owner = player.get("entity_id").to::<i64>();
    let mut amount = spawn.get("splash_damage").to::<f64>();
    if amount <= 0.0 {
        amount = spawn.get("damage").to()
    }
    if let Some(def) = def.as_ref()
        && cooked(game, spawn, def, owner, amount, &tags)
    {
        return;
    }
    if let Ok(mut grenades) = game.get("grenades").try_to::<Obj>() {
        let handles = if says_again(&grenades, &["handles"]) {
            grenades.call("handles", &vslice![def]).booleanize()
        } else {
            def.as_ref().is_some_and(|def| {
                def.get("params")
                    .to::<VarDictionary>()
                    .contains_key(&StringName::from("kind"))
            })
        };
        if handles && let Some(def) = def.as_ref() {
            if says_again(&grenades, &["throw"]) {
                grenades.call("throw", &vslice![player, spawn, def]);
            } else {
                grenade(&grenades, player, spawn, def)
            }
            return;
        }
    }
    let mut gravity = spawn.get("gravity_scale").to::<f64>();
    let kind = StringName::from(if tags.contains(&StringName::from("molotov")) {
        amount = amount.max(8.0);
        "molotov"
    } else if tags.contains(&StringName::from("pipe_bomb")) {
        amount = amount.max(300.0);
        "pipe"
    } else if tags.contains(&StringName::from("bile")) {
        "bile"
    } else if gravity < 0.5 {
        gravity = 0.0;
        "rocket"
    } else {
        "grenade"
    });
    let fuse = if kind == "grenade" {
        spawn.get("fuse_ticks").to::<i64>() as f64 / game.get("tick_rate").to::<i64>().max(1) as f64
    } else {
        -1.0
    };
    let radius = spawn.get("splash_radius").to::<f64>();
    let at = spawn.get("origin").to::<Vector3>();
    let velocity = spawn.get("velocity").to::<Vector3>();
    let Ok(mut hazards) = game.get("hazards").try_to::<Obj>() else {
        return;
    };
    if says_again(&hazards, &["launch"]) {
        hazards.call(
            "launch",
            &vslice![kind, at, velocity, owner, amount, fuse, radius, gravity],
        );
        return;
    }
    let now = if says_again(game, &["now"]) {
        game.call("now", &[]).to()
    } else {
        crate::zz_asks::now(game)
    };
    let id = next(&mut hazards);
    let mut flying = hazards.get("flying").to::<VarDictionary>();
    flying.set(
        id,
        &vdict! {
            "kind"=>&kind,"at"=>at,"velocity"=>velocity,"owner"=>owner,"amount"=>amount,
            "since"=>now,"fuse"=>-1.0,"detonate_at"=>if fuse>0.0{now+fuse}else{-1.0},
            "radius"=>if radius>0.0{radius}else{4.0},"gravity"=>gravity,"rest"=>false
        },
    );
    hazards.emit_signal("launched", &vslice![id, kind, at, velocity]);
}

#[godot_api(secondary)]
impl GSSimZzArms {
    #[func]
    fn throw_spawn(mut game: Obj, player: Obj, spawn: Obj) {
        throw(&mut game, &player, &spawn)
    }
    #[func]
    fn throw_grenade(grenades: Obj, player: Obj, spawn: Obj, def: Obj) {
        grenade(&grenades, &player, &spawn, &def)
    }
}
