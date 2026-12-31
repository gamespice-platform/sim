use super::map::{child, flag, num};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new("wo_game.gd", &["_begin_finale", "_set_phase", "side_name"]);
static STAGE: Stock = Stock::new("wo_course_base.gd", &["is_course"]);
static CONFIG: Stock = Stock::new("wo_config.gd", &["teams"]);

pub(crate) fn begin_finale(game: &mut Obj) -> bool {
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        return false;
    }
    if GAME.own(game) & 2 != 0 {
        game.call("_set_phase", vslice![4i64]);
    } else if num(game, "phase") != 4 {
        let previous = num(game, "phase");
        game.set("phase", &4i64.to_variant());
        game.set("phase_elapsed", &0f64.to_variant());
        if let Some(mut stage) = child(game, "stage") {
            if previous == 2 && child(&stage, "io").is_some() {
                game.call("_disarm_all", &[]);
            }
            let course = if STAGE.own(&stage) != 0 {
                stage.call("is_course", &[]).booleanize()
            } else {
                flag(&stage, "_course")
            };
            if course {
                stage.set("gate_closed", &false.to_variant());
            }
        }
        game.emit_signal("phase_changed", vslice![4i64]);
    }
    let players = game.get("players").to::<VarDictionary>();
    for (_, player) in players.iter_shared() {
        if let Ok(player) = player.try_to::<Obj>()
            && !flag(&player, "watching")
            && let Some(mut health) = child(&player, "health")
        {
            health.set("invulnerable", &false.to_variant());
        }
    }
    true
}

pub(crate) fn side_name(game: &Obj, side: i64) -> Option<GString> {
    if !GAME.extends(game) || GAME.own(game) & 4 != 0 {
        return None;
    }
    let mut config = child(game, "config")?;
    let count = num(&config, "team_count");
    let teams = if CONFIG.own(&config) != 0 {
        config.call("teams", &[]).booleanize()
    } else {
        count >= 2
    };
    if teams && (1..=count).contains(&side) {
        let palette = ["Red", "Blue", "Green", "Yellow", "Violet", "Orange"];
        return Some(palette.get((side - 1) as usize).map_or_else(
            || GString::from(&format!("Team {side}")),
            |name| GString::from(*name),
        ));
    }
    let players = game.get("players").to::<VarDictionary>();
    for (id, team) in game.get("sides").to::<VarDictionary>().iter_shared() {
        if team.try_to::<i64>().ok() != Some(side) {
            continue;
        }
        if let Some(player) = players.get(&id).and_then(|v| v.try_to::<Obj>().ok()) {
            return Some(player.get("display_name").to::<GString>());
        }
    }
    Some(GString::from("nobody"))
}
