//! The authority picks one reaction and sends it with the death event.
use crate::any_dict::AnySet as _;
use super::{GSSimPhGame, Obj, flag, num, obj, players, sides, whole};
use crate::{gs_player::death, stock::Stock};
use godot::{builtin::AnyDictionary, classes::Node3D, prelude::*};
static PROGRESS: Stock = Stock::new("ph_progress.gd", &["on_died"]);
static GAME: Stock = Stock::new("ph_game.gd", &["decide_death"]);
fn position(player: &Obj) -> Option<Vector3> {
    let state = obj(&obj(player, "controller")?, "state")?;
    state.get("position").try_to().ok()
}
fn reaction(game: &Obj, player: &Obj, damage: &Obj, shooter: Option<&Obj>) -> Option<Obj> {
    let mut direction = damage.get("direction").to::<Vector3>();
    if direction.length_squared() < 0.0001
        && let Some(other) = shooter.filter(|p| *p != player)
        && let (Some(to), Some(from)) = (position(player), position(other))
    {
        direction = to - from;
        direction.y = 0.;
    }
    let id = damage.get("weapon_id").to::<StringName>();
    let weapon = shooter
        .filter(|_| !id.is_empty())
        .and_then(|other| obj(other, "weapons"))
        .and_then(|guns| obj(&guns, "arsenal"))
        .and_then(|arsenal| crate::gs_weapon::inventory::definition(&arsenal, &id));
    death::decide(
        crate::zz_tick::global("GSPlayerDeath"),
        death::reactions(game),
        damage.get("hit_group").stringify() == "head",
        num(damage, "amount"),
        direction,
        whole(player, "entity_id"),
        whole(game, "_tick"),
        weapon.as_ref(),
    )
}
fn attacker(game: &Obj, damage: &Obj) -> StringName {
    obj(game, "entities").map_or_else(StringName::default, |mut table| {
        crate::gs_entity::key_for_id(&mut table, whole(damage, "attacker"))
    })
}
fn team(sides: &AnyDictionary, id: &StringName) -> i64 {
    sides.get(id).map_or(0, |v| v.to())
}
fn progress(progress: &mut Obj, id: &StringName, by: &StringName, why: &StringName) {
    if !PROGRESS.extends(progress) || PROGRESS.own(progress) != 0 {
        progress.call("on_died", vslice![*id, *by, *why]);
        return;
    }
    progress.call("record", vslice![*id, StringName::from("ph.deaths")]);
    if why == &StringName::from("decoy") {
        progress.call("record", vslice![*id, StringName::from("ph.decoy_deaths")]);
        return;
    }
    let sides = progress.get("sides").to::<AnyDictionary>();
    if team(&sides, id) != 1 {
        return;
    }
    progress.call("record", vslice![*id, StringName::from("ph.times_found")]);
    if by.is_empty() || by == id || !players(progress).contains_key(by) || team(&sides, by) != 2 {
        return;
    }
    progress.call("record", vslice![*by, StringName::from("ph.props_found")]);
    let mut found = progress.get("_round_found").to::<AnyDictionary>();
    let count = found.get(by).map_or(0, |v| v.to::<i64>());
    found.set(by, count + 1);
}
fn died(game: &mut Obj, mut player: Obj, damage: Obj) {
    let id = player.get("player_id").to::<StringName>();
    let by = attacker(game, &damage);
    let why = damage
        .get("context")
        .to::<AnyDictionary>()
        .get("why")
        .map_or_else(|| StringName::from("shot"), |v| v.to());
    let tick = whole(game, "_tick");
    let authority = flag(game, "authoritative");
    let shooter = players(game).get(&by).and_then(|v| v.try_to::<Obj>().ok());
    if authority {
        if let Some(mut spectate) = obj(game, "spectate") {
            let mut point = damage.get("point").to::<Vector3>();
            if point == Vector3::ZERO
                && let Ok(node) = player.clone().try_cast::<Node3D>()
            {
                point = node.get_global_position();
            }
            let deck = obj(game, "map")
                .map_or(-30., |mut map| map.call("kill_height", &[]).to::<f64>())
                + 8.;
            spectate.call(
                "on_died",
                vslice![id, by, why == StringName::from("fell"), point, deck, tick],
            );
        }
        let sides = sides(game);
        if !by.is_empty()
            && team(&sides, &by) == 2
            && team(&sides, &id) == 1
            && let (Some(mut hunter), Some(config)) = (shooter.clone(), obj(game, "config"))
        {
            let total = whole(&hunter, "points") + whole(&config, "find_points");
            hunter.set("points", &total.to_variant());
        }
    }
    if let Some(mut stats) = obj(game, "progress") {
        progress(&mut stats, &id, &by, &why);
        if !by.is_empty() && shooter.is_some() {
            stats.call("report_kill", vslice![by, id]);
        }
    }
    player.set("marked", &false.to_variant());
    if whole(&player, "entity_id") / 1_000_000_000_000 == 1
        && let Some(mut matched) = obj(game, "match_node")
    {
        #[cfg(feature = "rank")]
        crate::match_tick::score::report(
            &mut matched,
            GString::from(&by),
            GString::from(&id),
            why.clone(),
            tick,
            false,
        );
        #[cfg(not(feature = "rank"))]
        matched.call(
            "report_kill",
            vslice![GString::from(&by), GString::from(&id), &why, tick],
        );
    }
    if authority && let Some(mut layer) = obj(game, "weapon_layer") {
        #[cfg(feature = "weapon")]
        crate::weapon_ticks::arena::drop_dead(&mut layer, &id);
        #[cfg(not(feature = "weapon"))]
        layer.call("drop_dead", vslice![&id]);
    }
    let fall = if GAME.own(game) != 0 {
        game.call("decide_death", vslice![player, damage])
    } else {
        reaction(game, &player, &damage, shooter.as_ref()).to_variant()
    };
    player.set("death", &fall);
    game.emit_signal(
        "player_died",
        vslice![id, by, why, damage.get("weapon_id")],
    );
}
#[godot_api(secondary)]
impl GSSimPhGame {
    #[func(gd_self)]
    fn _ph_health_died(this: Gd<Self>, damage: Obj, player: Obj) {
        died(&mut this.upcast(), player, damage);
    }
    #[func(gd_self)]
    fn _on_player_died(this: Gd<Self>, player: Obj, damage: Obj) {
        died(&mut this.upcast(), player, damage);
    }
    #[func(gd_self)]
    fn decide_death(this: Gd<Self>, player: Obj, damage: Obj) -> Option<Obj> {
        let game = this.upcast::<Object>();
        let shooter = players(&game)
            .get(&attacker(&game, &damage))
            .and_then(|v| v.try_to::<Obj>().ok());
        reaction(&game, &player, &damage, shooter.as_ref())
    }
    #[func]
    fn progress_died(mut stats: Obj, id: StringName, by: StringName, why: StringName) {
        let _entered = crate::stock::entered(&stats, "on_died");
        progress(&mut stats, &id, &by, &why);
    }
}
