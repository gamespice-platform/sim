//! Priority of a survivor's fire and use keys. Each lookup honors the
//! game's own callbacks when it overrides that part of the interaction.
use super::*;
use crate::game_frame::float;
use crate::zz_asks::{dict, list, now, world_mask};

static ACTIONS: Stock = Stock::new(
    "zz_game.gd",
    &[
        "_throw_prop",
        "_begin_use",
        "_looked_at_survivor",
        "_body_to_defib",
        "_start",
        "barricade_to_mend",
        "current_objective",
        "wall_ray",
        "clear_between",
    ],
);
static LOOT: Stock = Stock::new("zz_loot.gd", &["looked_at", "use_seconds", "kind_of"]);
static MECHANICS: Stock = Stock::new("zz_mechanics.gd", &["try_press"]);

pub(crate) fn throw_prop(game: &mut Obj, player: &Obj) {
    if !ACTIONS.extends(game) || ACTIONS.own(game) & 1 != 0 {
        game.call("_throw_prop", vslice![*player]);
        return;
    }
    let Some(mut carry) = obj(game, "prop_carry") else {
        return;
    };
    let id = player.get("player_id");
    if !carrying(&mut carry, &id) {
        return;
    }
    let Some(box_) = obj(game, "map").and_then(|map| obj(&map, "toys")) else {
        return;
    };
    let Some((_, direction)) = sight(player) else {
        return;
    };
    let scale = crate::zz_shot_hits::props::multiplier(
        game,
        &"throw".to_variant(),
        &"default".to_variant(),
    );
    throw_held(&mut carry, &box_, &id, direction, scale);
}

#[cfg(all(
    feature = "brain",
    feature = "threat",
    feature = "seek",
    feature = "figure",
    feature = "present"
))]
fn ray(game: &Obj) -> Option<Gd<crate::sight::GSSimSightRay>> {
    crate::zz::bots::wall_ray(game)
}

fn seen(game: &mut Obj, from: Vector3, to: Vector3) -> bool {
    #[cfg(all(
        feature = "brain",
        feature = "threat",
        feature = "seek",
        feature = "figure",
        feature = "present"
    ))]
    if let Some(ray) = ray(game) {
        return ray.bind().line(from, to);
    }
    crate::zz_asks::clear(game, from, to)
}

fn looked_at(game: &mut Obj, loot: &mut Obj, eye: Vector3, aim: Vector3, reach: f64) -> i64 {
    if !LOOT.extends(loot) || LOOT.own(loot) & 1 != 0 {
        return loot.call("looked_at", vslice![eye, aim, reach]).to();
    }
    let mut best = -1;
    let mut score = f32::INFINITY;
    for (id, row) in dict(loot, "entries").iter_shared() {
        let Ok(row) = row.try_to::<VarDictionary>() else {
            continue;
        };
        if row.get("kind").is_some_and(|v| v.stringify() == "bomb") {
            continue;
        }
        let Some(at) = row.get("at").and_then(|v| v.try_to::<Vector3>().ok()) else {
            continue;
        };
        let at = at + Vector3::UP * 0.25;
        let to = at - eye;
        let along = to.dot(aim);
        if along < 0. || f64::from(along) > reach + 0.3 {
            continue;
        }
        let off = (to - aim * along).length();
        if off > 0.55 + along * 0.08 {
            continue;
        }
        let next = off + along * 0.1;
        if next < score && seen(game, eye, at + Vector3::UP * 0.1) {
            score = next;
            best = id.to();
        }
    }
    best
}

fn seconds(game: &Obj, config: &Obj, loot: &mut Obj, id: i64) -> f64 {
    if LOOT.own(loot) & 6 != 0 || !LOOT.extends(loot) {
        return float(&loot.call("use_seconds", vslice![id]));
    }
    let Some(row) = dict(loot, "entries")
        .get(id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return 0.;
    };
    if row.get("kind").is_none_or(|kind| kind.stringify() != "box") || int(config, "box_carry") > 0
    {
        return 0.;
    }
    let own = obj(game, "boxes")
        .and_then(|boxes| dict(&boxes, "types").get(&row.get("item")?))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .and_then(|row| row.get("open_seconds"))
        .map_or(0., |v| float(&v));
    if own > 0. {
        own
    } else {
        num(config, "box_open_seconds")
    }
}

pub(crate) fn aimed(game: &mut Obj, player: &Obj, reach: f64, down: bool) -> Option<Obj> {
    #[cfg(all(
        feature = "brain",
        feature = "interp",
        feature = "threat",
        feature = "seek",
        feature = "figure",
        feature = "present"
    ))]
    if ACTIONS.own(game) & 4 == 0
        && let Ok(roster) = game
            .get("roster")
            .try_to::<Gd<crate::zz_team::GSSimZzTeam>>()
    {
        return crate::zz_team::GSSimZzTeam::aimed_at(
            roster,
            dict(game, "players"),
            dict(game, "sides"),
            1,
            player.clone(),
            i64::from(down),
            reach,
            0.82,
            ray(game),
            game.callable("clear_between"),
        );
    }
    game.call("_looked_at_survivor", vslice![*player, reach, down])
        .try_to()
        .ok()
}

fn body(game: &mut Obj, player: &Obj, config: &Obj) -> Option<Obj> {
    #[cfg(all(feature = "brain", feature = "interp"))]
    if ACTIONS.own(game) & 8 == 0
        && let Ok(roster) = game
            .get("roster")
            .try_to::<Gd<crate::zz_team::GSSimZzTeam>>()
    {
        if int(player, "defibs") <= 0 {
            return None;
        }
        return roster.bind().nearest_dead(
            dict(game, "players"),
            dict(game, "sides"),
            1,
            player.clone(),
            num(config, "defib_range"),
        );
    }
    game.call("_body_to_defib", vslice![*player]).try_to().ok()
}

pub(crate) fn start(game: &mut Obj, player: &mut Obj, what: &str, target: i64, seconds: f64) {
    let name = StringName::from(what);
    if ACTIONS.own(game) & 16 != 0 {
        game.call("_start", vslice![*player, name, target, seconds]);
        return;
    }
    player.set("using", &name.to_variant());
    player.set("use_target", &target.to_variant());
    player.set("use_started", &now(game).to_variant());
    player.set("use_needs", &seconds.max(0.01).to_variant());
    player.set("use_fraction", &0.0.to_variant());
    #[cfg(all(feature = "figure", feature = "present"))]
    crate::zz::hazards::hits::modify(player, "zz_busy".into());
    #[cfg(not(all(feature = "figure", feature = "present")))]
    if let Some(mut controller) = obj(player, "controller") {
        controller.call("add_modifier", vslice![StringName::from("zz_busy")]);
    }
    if what == "revive"
        && let Some(mut target) = crate::zz_asks::player_for_entity(game, target)
    {
        target.set("helped_fraction", &0.0.to_variant());
    }
}

fn objective(game: &mut Obj, player: &mut Obj, eye: Vector3) -> bool {
    let index = if ACTIONS.own(game) & 64 != 0 {
        game.call("current_objective", &[]).to()
    } else {
        crate::zz_asks::current_objective(game)
    };
    if index < 0 || int(game, "phase") != 2 {
        return false;
    }
    if list(game, "objective_states")
        .get(index as usize)
        .is_none_or(|v| v.stringify() != "waiting")
    {
        return false;
    }
    let Some(row) = dict(game, "map_doc")
        .get("objectives")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .and_then(|a| a.get(index as usize))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return false;
    };
    if row.get("kind").is_none_or(|v| v.stringify() != "use") {
        return false;
    }
    let Some(at) = row.get("at") else {
        return false;
    };
    let position = at
        .try_to::<Vector3>()
        .ok()
        .or_else(|| {
            let values = at.try_to::<AnyArray>().ok()?;
            Some(Vector3::new(
                float(&values.get(0)?) as f32,
                float(&values.get(1)?) as f32,
                float(&values.get(2)?) as f32,
            ))
        })
        .unwrap_or_default();
    let value = |key: &str| row.get(key).map_or(0., |v| float(&v));
    if f64::from(eye.distance_to(position)) > value("radius") + 0.6 {
        return false;
    }
    start(game, player, "objective", index, value("seconds"));
    true
}

fn press(game: &Obj, map: &Obj, eye: Vector3, aim: Vector3, reach: f64) -> bool {
    let Some(mut mechanics) = obj(map, "mechanics") else {
        return false;
    };
    let tick = int(game, "_tick");
    #[cfg(all(feature = "figure", feature = "present", feature = "volumes"))]
    if MECHANICS.extends(&mechanics)
        && MECHANICS.own(&mechanics) == 0
        && let Ok(native) = mechanics
            .get("native")
            .try_to::<Gd<crate::zz::mechanics::GSSimZzMechanics>>()
    {
        return crate::zz::mechanics::GSSimZzMechanics::try_press(
            native, mechanics, eye, aim, reach, tick,
        );
    }
    mechanics
        .call("try_press", vslice![eye, aim, reach, tick])
        .booleanize()
}

pub(crate) fn mend(game: &mut Obj, map: &Obj, player: &Obj, eye: Vector3, reach: f64) -> i64 {
    #[cfg(feature = "present")]
    if ACTIONS.own(game) & 32 == 0 {
        let list = dict(game, "map_doc")
            .get("barricades")
            .and_then(|v| v.try_to::<AnyArray>().ok())
            .unwrap_or_else(crate::any_dict::no_array);
        return crate::zz_onlookers::GSSimZzOnlookers::to_mend(
            list,
            dict(game, "barricades"),
            dict(map, "_barricades"),
            eye,
            reach + 0.6,
        );
    }
    game.call("barricade_to_mend", vslice![*player]).to()
}

static DEFIB: Stock = Stock::new(
    "zz_game.gd",
    &[
        "_defib_ready_for",
        "_begin_defib",
        "_defib_check",
        "_defib_of",
    ],
);

pub(crate) fn defib_problem(
    game: &mut Obj,
    player: &Obj,
    body: &Obj,
    config: &Obj,
) -> Option<GString> {
    if DEFIB.own(game) & 12 != 0 {
        let result = game
            .call("_defib_check", vslice![*player, *body])
            .try_to::<Obj>()
            .ok()?;
        if flag(&result, "ok") {
            return None;
        }
        return obj(&result, "error").map(|error| error.get("message").stringify());
    }
    if int(player, "defibs") <= 0 {
        return Some("The defibrillator is spent.".into());
    }
    let at = now(game);
    if at < num(player, "defib_ready_at") {
        return Some("The defibrillator is recharging.".into());
    }
    let distance = crate::zz_survivor::feet(player).distance_to(crate::zz_survivor::feet(body));
    if f64::from(distance) > num(config, "defib_range") {
        return Some("Too far from the body.".into());
    }
    let limit = num(config, "defib_max_body_age");
    let death = num(body, "died_at");
    if death >= 0. && limit > 0. && at - death > limit {
        return Some("Too late: the body is past saving.".into());
    }
    None
}

pub(crate) fn ready(game: &mut Obj, player: &Obj) -> bool {
    if DEFIB.own(game) & 1 != 0 {
        return game.call("_defib_ready_for", vslice![*player]).booleanize();
    }
    let Some(config) = obj(game, "config") else {
        return false;
    };
    body(game, player, &config)
        .is_some_and(|body| defib_problem(game, player, &body, &config).is_none())
}

pub(crate) fn can_take(game: &mut Obj, spawners: &mut Obj, id: i64, player: &Obj) -> bool {
    static SPAWN: Stock = Stock::new("zz_spawners.gd", &["may_use", "refusal", "price_of"]);
    if !SPAWN.extends(spawners) || SPAWN.own(spawners) != 0 {
        return spawners.call("may_use", vslice![id, *player]).booleanize();
    }
    let price = dict(spawners, "_price_of")
        .get(id)
        .map_or(0, |price| price.to::<i64>());
    let reason = if dict(spawners, "_shelf").contains_key(id) && !flag(spawners, "_open") {
        "The trader is closed.".to_owned()
    } else if price > 0 && int(player, "points") < price {
        format!("That costs {price} points.")
    } else {
        return true;
    };
    game.emit_signal("refused", vslice![player.get("player_id"), reason]);
    false
}

pub(crate) fn begin_use(game: &mut Obj, player: &mut Obj) {
    if !ACTIONS.extends(game) || ACTIONS.own(game) & 2 != 0 {
        game.call("_begin_use", vslice![*player]);
        return;
    }
    let id = player.get("player_id");
    let map = obj(game, "map");
    let box_ = map.as_ref().and_then(|map| obj(map, "toys"));
    let mut carry = obj(game, "prop_carry");
    if let Some(carry) = carry.as_mut()
        && carrying(carry, &id)
    {
        put_down(carry, box_.as_ref(), &id);
        return;
    }
    let Some(config) = obj(game, "config") else {
        return;
    };
    if let Some(downed) = aimed(game, player, num(&config, "revive_range") + 0.4, true) {
        start(
            game,
            player,
            "revive",
            int(&downed, "entity_id"),
            num(&config, "revive_seconds"),
        );
        return;
    }
    if let Some(body) = body(game, player, &config) {
        if DEFIB.own(game) & 2 != 0 {
            game.call("_begin_defib", vslice![*player, body]);
        } else if let Some(reason) = defib_problem(game, player, &body, &config) {
            game.emit_signal("refused", vslice![player.get("player_id"), reason]);
        } else {
            start(
                game,
                player,
                "defib",
                int(&body, "entity_id"),
                num(&config, "defib_charge_seconds"),
            );
            let use_origin = crate::zz_survivor::feet(player).to_variant();
            player.set("use_origin", &use_origin);
        }
        return;
    }
    let Some((eye, aim)) = sight(player) else {
        return;
    };
    let reach = num(&config, "use_reach");
    if let Some(mut loot) = obj(game, "loot") {
        let thing = looked_at(game, &mut loot, eye, aim, reach);
        if thing >= 0 {
            let needs = seconds(game, &config, &mut loot, thing);
            if let Some(mut spawners) = obj(game, "spawners")
                && !can_take(game, &mut spawners, thing, player)
            {
                return;
            }
            if needs <= 0. {
                #[cfg(all(
                    feature = "figure",
                    feature = "present",
                    feature = "volumes",
                    feature = "weapon"
                ))]
                crate::zz::loot::pickup::take(&mut loot, thing, player);
                #[cfg(not(all(
                    feature = "figure",
                    feature = "present",
                    feature = "volumes",
                    feature = "weapon"
                )))]
                loot.call("use", vslice![thing, player]);
            } else {
                start(game, player, "loot", thing, needs);
            }
            return;
        }
    }
    if let (Some(carry), Some(box_)) = (carry.as_mut(), box_.as_ref())
        && pick_up(carry, box_, &id, eye, aim, world_mask(game)) >= 0
    {
        return;
    }
    if objective(game, player, eye) {
        return;
    }
    let Some(map) = map else { return };
    if press(game, &map, eye, aim, reach) {
        return;
    }
    let index = mend(game, &map, player, eye, reach);
    if index >= 0 {
        start(
            game,
            player,
            "repair",
            index,
            num(&config, "barricade_repair_seconds"),
        );
    }
}

#[godot_api(secondary)]
impl GSSimZzPropCarry {
    #[func]
    fn throw_from_game(mut game: Obj, player: Obj) {
        let _entered = crate::stock::entered(&game, "_throw_prop");
        throw_prop(&mut game, &player);
    }
    #[func]
    fn begin_use_in_game(mut game: Obj, mut player: Obj) {
        let _entered = crate::stock::entered(&game, "_begin_use");
        begin_use(&mut game, &mut player);
    }
}
