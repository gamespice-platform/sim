//! Fatal Contact's use key and spectator prompt. The ray and the press agree
//! on the Source side even when Day of Defeat swaps red and blue.

use crate::map_io::GSSimMapIo;
use godot::builtin::AnyArray;
use godot::prelude::*;

use crate::fc_tick::who;
use crate::map_movers::{flag, number, whole};
use crate::map_use;
use crate::stock::Stock;

type Obj = Gd<Object>;
static FC: Stock = Stock::new(
    "fc_map_io.gd",
    &[
        "aim_from",
        "aim_of",
        "press_for",
        "release_for",
        "near_use",
        "source_team_of",
    ],
);
static GAME: Stock = Stock::new("fc_game_combat.gd", &["team_def"]);

fn side(fc: &Obj, id: i64) -> i64 {
    let Ok(mut game) = fc.get("game").try_to::<Obj>() else {
        return 0;
    };
    if id == 0 {
        return 0;
    }
    let team = who::side(&mut game, id);
    if FC.own(fc) & 32 != 0 {
        return fc
            .clone()
            .call("source_team_of", &[team.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    if team == 0 {
        return 0;
    }
    let side = if GAME.own(&game) != 0 {
        game.call("team_def", &[team.to_variant()])
            .try_to::<Obj>()
            .ok()
    } else {
        who::sides(&mut game)
            .try_to::<AnyArray>()
            .ok()
            .and_then(|sides| {
                sides
                    .iter_shared()
                    .filter_map(|v| v.try_to::<Obj>().ok())
                    .find(|side| whole(side, "id") == team)
            })
    };
    let Some(side) = side else {
        return 0;
    };
    match (side.get("spawn_tag").to_string().as_str(), flag(fc, "_dod")) {
        ("red", false) | ("blue", true) => 2,
        ("blue", false) | ("red", true) => 3,
        _ => 0,
    }
}

fn aimed(fc: &Obj, from: Vector3, dir: Vector3, id: i64) -> VarDictionary {
    let Ok(rules) = fc.get("use").try_to::<Obj>() else {
        return VarDictionary::new();
    };
    let Ok(world) = fc.get("world").try_to::<Gd<Node3D>>() else {
        return VarDictionary::new();
    };
    if !fc
        .clone()
        .try_cast::<Node>()
        .is_ok_and(|node| node.is_inside_tree())
    {
        return VarDictionary::new();
    }
    let Some(space) = world
        .get_world_3d()
        .and_then(|w| w.get_direct_space_state())
    else {
        return VarDictionary::new();
    };
    map_use::aim(&rules, space, from, dir, Array::new(), side(fc, id))
}

pub(crate) fn aim(fc: &Obj, from: Vector3, dir: Vector3, id: i64) -> VarDictionary {
    if FC.own(fc) & 1 != 0 || !FC.extends(fc) {
        return fc
            .clone()
            .call("aim_from", vslice![from, dir, id])
            .try_to()
            .unwrap_or_default();
    }
    aimed(fc, from, dir, id)
}

fn press_stock(fc: &Obj, player: &Obj, id: i64) -> bool {
    if !flag(fc, "is_authority") {
        return false;
    }
    let Ok(mut rules) = fc.get("use").try_to::<Obj>() else {
        return false;
    };
    let info = if FC.own(fc) & 2 != 0 {
        fc.clone()
            .call("aim_of", &[player.to_variant()])
            .try_to::<VarDictionary>()
            .unwrap_or_default()
    } else {
        aim(
            fc,
            who::muzzle(&mut player.clone()),
            who::player_aim(player),
            whole(player, "player_id"),
        )
    };
    if !info.get("in_range").is_some_and(|v| v.booleanize()) {
        return false;
    }
    let index = info.at("index").to::<i64>();
    let at = info.at("at").to::<Vector3>();
    map_use::press_entity(
        &mut rules,
        index,
        id.to_variant(),
        id.to_variant(),
        at,
        side(fc, id),
    );
    true
}

pub(crate) fn press(fc: &mut Obj, player: &Obj, id: i64) -> bool {
    if FC.own(fc) & 4 != 0 || !FC.extends(fc) {
        return fc.call("press_for", vslice![*player, id]).booleanize();
    }
    press_stock(fc, player, id)
}

fn release_stock(fc: &Obj, id: i64) {
    if flag(fc, "is_authority")
        && let Ok(mut rules) = fc.get("use").try_to::<Obj>()
    {
        map_use::release(&mut rules, id.to_variant());
    }
}

pub(crate) fn release(fc: &mut Obj, id: i64) {
    if FC.own(fc) & 8 != 0 || !FC.extends(fc) {
        fc.call("release_for", &[id.to_variant()]);
    } else {
        release_stock(fc, id);
    }
}

pub(crate) fn hold_owner(check: &Callable) -> Option<Obj> {
    if check.method_name()?.to_string() != "near_use" || check.get_bound_arguments_count() != 0 {
        return None;
    }
    let owner = check.object()?;
    (FC.extends(&owner) && FC.own(&owner) & 16 == 0).then_some(owner)
}

pub(crate) fn near(fc: &Obj, id: i64, node: &Obj) -> bool {
    let Ok(mut game) = fc.get("game").try_to::<Obj>() else {
        return false;
    };
    let Some(mut player) = who::player_of(&mut game, id) else {
        return false;
    };
    if !who::living(&mut player) {
        return false;
    }
    let Ok(world) = fc.get("world").try_to::<Obj>() else {
        return false;
    };
    let Ok(io) = world.get("io").try_to::<Obj>() else {
        return false;
    };
    let Ok(rules) = fc.get("use").try_to::<Obj>() else {
        return false;
    };
    let point = crate::map_entities::origin(&mut node.clone(), &io);
    who::muzzle(&mut player).distance_to(point) <= number(&rules, "reach") as f32 + 0.5
}

#[godot_api(secondary)]
impl GSSimMapIo {
    #[func]
    fn fc_aim(&self, fc: Obj, from: Vector3, dir: Vector3, id: i64) -> VarDictionary {
        crate::calls::hit("GSSimMapIo.fc_aim");
        aimed(&fc, from, dir, id)
    }
    #[func]
    fn fc_press(&self, fc: Obj, player: Obj, id: i64) -> bool {
        crate::calls::hit("GSSimMapIo.fc_press");
        press_stock(&fc, &player, id)
    }
    #[func]
    fn fc_release(&self, fc: Obj, id: i64) {
        crate::calls::hit("GSSimMapIo.fc_release");
        release_stock(&fc, id)
    }
    #[func]
    fn fc_near(&self, fc: Obj, id: i64, node: Obj) -> bool {
        crate::calls::hit("GSSimMapIo.fc_near");
        near(&fc, id, &node)
    }
}
