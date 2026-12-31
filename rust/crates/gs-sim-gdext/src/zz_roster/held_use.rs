//! What a survivor holds a key for: whether it may go on, how far it is, and its end.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use super::{KEYS, Scene, hands};
use crate::names::{alive, read, write};
use crate::zz_survivor::{aim, is_pinned, is_up, read as say, stand};

/// `ZzPlayer.Life.DOWN`.
const DOWN: i64 = 1;

/// `ZzGame.player_for_entity`.
pub(super) mod finish;

fn by_entity(scene: &Scene, entity: i64) -> Option<Gd<Object>> {
    KEYS.with(|k| {
        scene
            .players
            .iter_shared()
            .filter_map(|(_, player)| player.try_to::<Gd<Object>>().ok())
            .find(|player| {
                player.is_instance_valid() && read::<i64>(player, &k.entity_id) == entity
            })
    })
}

/// How far along the floor the survivor is from where they began.
fn drift(player: &Gd<Object>) -> Option<f32> {
    let (feet, _) = stand(player)?;
    let from: Vector3 = KEYS.with(|k| read(player, &k.use_origin));
    Some(((feet - from) * Vector3::new(1.0, 0.0, 1.0)).length())
}

/// `ZzConsumables.hold_ok`: not hurt since they began.
fn hold_ok(player: &Gd<Object>, consumables: &Gd<Object>) -> bool {
    let health = crate::zz_survivor::object(player.get("health"))
        .map_or(0.0, |health| say::<f64>(&health, "health"));
    let real = (health - say::<f64>(player, "temp_health")).max(0.0);
    let at: AnyDictionary = consumables
        .get("_health_at")
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_dict());
    let id = KEYS.with(|k| player.get(&k.player_id));
    let began = at
        .get(&id)
        .and_then(|v| v.try_to::<f64>().ok())
        .unwrap_or(0.0);
    real >= began - 0.01
}

/// `ZzConsumables.heal_ok`: unhurt, and for somebody else near them with the aim on them and nothing between.
fn heal_ok(
    scene: &mut Scene,
    player: &Gd<Object>,
    who: &Gd<Object>,
    consumables: &Gd<Object>,
) -> bool {
    if !hold_ok(player, consumables) {
        return false;
    }
    if player == who {
        return true;
    }
    if !say::<bool>(consumables, "heal_others") {
        return false;
    }
    let (Some((_, eye)), Some((feet, _)), Some(aim)) = (stand(player), stand(who), aim(player))
    else {
        return false;
    };
    let middle = feet + Vector3::UP;
    if f64::from(eye.distance_to(middle)) > say::<f64>(consumables, "heal_range") + 0.8 {
        return false;
    }
    let to = middle - eye;
    let to = if to.length_squared() > 0.0 {
        to.normalized()
    } else {
        Vector3::ZERO
    };
    f64::from(to.dot(aim)) >= scene.setting("heal_hold_dot")
        && scene
            .game
            .call("clear_between", &[eye.to_variant(), middle.to_variant()])
            .try_to()
            .unwrap_or(false)
}

/// Whether what is held may go on; none when that is a rule the game's script keeps.
pub(super) fn valid_here(scene: &mut Scene, player: &Gd<Object>) -> Option<bool> {
    let (what, target, consumables) = KEYS.with(|k| {
        (
            player.get(&k.using).to_string(),
            read::<i64>(player, &k.use_target),
            alive::<Object>(&scene.game, &k.consumables),
        )
    });
    Some(match what.as_str() {
        "revive" => {
            let downed = by_entity(scene, target)?;
            let ((feet, _), (own, _)) = (stand(&downed)?, stand(player)?);
            say::<i64>(&downed, "life") == DOWN
                && !is_pinned(&downed)
                && f64::from(feet.distance_to(own)) <= scene.setting("revive_range") + 0.6
        }
        "heal" => {
            let who = by_entity(scene, target)?;
            KEYS.with(|k| read::<i64>(player, &k.medkits)) > 0
                && is_up(&who)
                && heal_ok(scene, player, &who, &consumables?)
        }
        "pills" => {
            KEYS.with(|k| read::<i64>(player, &k.pills)) > 0 && hold_ok(player, &consumables?)
        }
        "deploy" => {
            hands::carries(player)
                && f64::from(drift(player)?) <= scene.setting("box_deploy_radius")
        }
        "defib" => {
            let body = by_entity(scene, target)?;
            let config = scene.config.as_ref()?;
            say::<i64>(&body, "life") == crate::zz_survivor::DEAD
                && crate::zz_prop_carry::actions::defib_problem(
                    &mut scene.game,
                    player,
                    &body,
                    config,
                )
                .is_none()
                && f64::from(drift(player)?) <= scene.setting("defib_move_tolerance")
        }
        "loot" => {
            let loot = crate::game_frame::obj(&scene.game, "loot")?;
            let entry = crate::zz_asks::dict(&loot, "entries")
                .get(target)?
                .try_to::<VarDictionary>()
                .ok()?;
            let at = entry.get("at")?.try_to::<Vector3>().ok()?;
            f64::from(at.distance_to(stand(player)?.1)) <= scene.setting("use_reach") + 0.8
        }
        "objective" => {
            crate::zz_asks::current_objective(&scene.game) == target
                && crate::zz_asks::list(&scene.game, "objective_states")
                    .get(target as usize)
                    .is_some_and(|v| v.stringify() == "waiting")
        }
        "repair" => {
            let map = crate::game_frame::obj(&scene.game, "map")?;
            let reach = scene.setting("use_reach");
            crate::zz_prop_carry::actions::mend(
                &mut scene.game,
                &map,
                player,
                stand(player)?.1,
                reach,
            ) == target
        }
        _ => return None,
    })
}

/// `ZzGame._use_still_valid`. The game's script answers for the uses its rules decide (defib, loot, objective, repair).
fn still_valid(scene: &mut Scene, player: &Gd<Object>, what: &str) -> bool {
    if scene.theirs.valid
        || !matches!(
            what,
            "revive" | "heal" | "pills" | "deploy" | "defib" | "loot" | "objective" | "repair"
        )
    {
        return scene
            .tell("_use_still_valid", &[player.to_variant()])
            .try_to()
            .unwrap_or(false);
    }
    valid_here(scene, player).unwrap_or(false)
}

/// One tick of what is held: it goes on while its key is down and it is still valid, and ends when its time is up.
pub(super) fn advance(scene: &mut Scene, player: &Gd<Object>, held: i64, fire_now: bool) {
    let mut player = player.clone();
    let what = KEYS.with(|k| player.get(&k.using).to_string());
    let key = match what.as_str() {
        "heal" => hands::HEAL,
        "pills" => hands::PILLS,
        "deploy" => hands::DEPLOY,
        _ => hands::USE,
    };
    let keyed = held & key != 0 || (what == "deploy" && fire_now);
    if !keyed || !still_valid(scene, &player, &what) {
        if keyed
            && what == "heal"
            && let Some(mut consumables) =
                KEYS.with(|k| alive::<Object>(&scene.game, &k.consumables))
        {
            if crate::zz_own::says_again(&consumables, &["lock"]) {
                consumables.call("lock", &[player.to_variant()]);
            } else {
                crate::zz_asks::dict(&consumables, "_locked").set(player.get("player_id"), true);
            }
        }
        scene.cancel(&player);
        return;
    }
    let (target, done) = KEYS.with(|k| {
        let began: f64 = read(&player, &k.use_started);
        let needs: f64 = read(&player, &k.use_needs);
        let done = ((scene.now() - began) / needs).clamp(0.0, 1.0);
        write(&mut player, &k.use_fraction, done);
        (read::<i64>(&player, &k.use_target), done)
    });
    if matches!(what.as_str(), "revive" | "heal")
        && let Some(mut other) = by_entity(scene, target)
        && other != player
    {
        KEYS.with(|k| write(&mut other, &k.helped_fraction, done));
    }
    if done < 1.0 {
        return;
    }
    scene.cancel(&player);
    #[cfg(feature = "survivors")]
    if what == "objective" && crate::zz_rules::objective::finish_hold(&mut scene.game, target) {
        return;
    }
    if finish::complete(&mut scene.game, &mut player, &what, target) {
        return;
    }
    let args = [
        player.to_variant(),
        StringName::from(what.as_str()).to_variant(),
        target.to_variant(),
    ];
    scene.tell("_finish_use", &args);
}
