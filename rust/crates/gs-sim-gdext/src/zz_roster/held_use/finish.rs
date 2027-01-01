//! Completion of a held interaction, after the player's use state has cleared.
use crate::{
    game_frame::{num, obj},
    stock::Stock,
    zz_asks::player_for_entity,
    zz_survivor::{feet, is_up, real_health},
    zz_tick::{Obj, int},
};
use godot::prelude::*;

static GAME: Stock = Stock::new(
    "zz_game.gd",
    &[
        "_finish_use",
        "_take_pills",
        "_heal_with_kit",
        "_defib_revive",
    ],
);

pub(in crate::zz_roster) fn pills(game: &mut Obj, player: &mut Obj) {
    if GAME.own(game) & 2 != 0 {
        game.call("_take_pills", vslice![*player]);
        return;
    }
    let count = int(player, "pills");
    let Some(mut health) = obj(player, "health").filter(|_| count > 0) else {
        return;
    };
    let gap = num(&health, "max_health") - num(&health, "health");
    let id = player.get("player_id");
    if gap <= 1. {
        game.emit_signal("refused", vslice![id, "You are not hurt."]);
        return;
    }
    player.set("pills", &(count - 1).to_variant());
    let amount = obj(game, "config").map_or(0., |cfg| num(&cfg, "pills_health"));
    let landed = if crate::zz_own::says_again(player, &["grant_temp"]) {
        player.call("grant_temp", vslice![amount]).to::<f64>()
    } else if is_up(player) && amount > 0. {
        let add = amount.min(gap);
        let health_now = (num(&health, "health") + add).to_variant();
        health.set("health", &health_now);
        let temp_health = (num(player, "temp_health") + add).to_variant();
        player.set(
            "temp_health",
            &temp_health,
        );
        add
    } else {
        0.
    };
    game.emit_signal("player_healed", vslice![id, id, landed]);
}

fn heal(game: &mut Obj, healer: &mut Obj, who: &mut Obj) {
    if GAME.own(game) & 4 != 0 {
        game.call("_heal_with_kit", vslice![*who, *healer]);
        return;
    }
    let count = int(healer, "medkits");
    let Some(mut health) = obj(who, "health").filter(|_| count > 0) else {
        return;
    };
    healer.set("medkits", &(count - 1).to_variant());
    let missing = num(&health, "max_health") - real_health(who);
    who.set("temp_health", &0f64.to_variant());
    let base = real_health(who);
    health.set("health", &base.to_variant());
    let amount = obj(game, "config").map_or(0., |cfg| missing * num(&cfg, "medkit_heal_fraction"));
    let landed = if crate::zz_own::says_again(who, &["heal_real"]) {
        who.call("heal_real", vslice![amount]).to::<f64>()
    } else if is_up(who) && amount > 0. {
        let add = amount.min((num(&health, "max_health") - base).max(0.));
        health.set("health", &(base + add).to_variant());
        add
    } else {
        0.
    };
    who.set("incaps", &0i64.to_variant());
    let other = who != healer;
    if other {
        let points = (int(healer, "points") + 2).to_variant();
        healer.set("points", &points);
    }
    let id = healer.get("player_id");
    let target = who.get("player_id");
    game.emit_signal("player_healed", vslice![target, id, landed]);
    if let Some(mut progress) = obj(game, "progress") {
        if crate::zz_own::says_again(&progress, &["on_healed"]) {
            progress.call("on_healed", vslice![id, target]);
        } else if other {
            #[cfg(all(feature = "figure", feature = "present", feature = "volumes"))]
            crate::zz::progress::event(&mut progress, &id, 4);
            #[cfg(not(all(feature = "figure", feature = "present", feature = "volumes")))]
            progress.call("on_healed", vslice![id, target]);
        }
    }
}

pub(super) fn complete(game: &mut Obj, player: &mut Obj, what: &str, target: i64) -> bool {
    if GAME.own(game) & 1 != 0 {
        return false;
    }
    match what {
        "pills" => pills(game, player),
        "heal" => {
            if let Some(mut who) = player_for_entity(game, target) {
                heal(game, player, &mut who);
            }
        }
        #[cfg(all(feature = "figure", feature = "present", feature = "volumes"))]
        "revive" => {
            if let Some(mut who) = player_for_entity(game, target) {
                crate::zz::life::revive(game, &mut who, Some(player.clone()));
            }
        }
        #[cfg(all(feature = "figure", feature = "present", feature = "volumes"))]
        "defib" => {
            if let Some(mut who) = player_for_entity(game, target) {
                if GAME.own(game) & 8 != 0 {
                    game.call("_defib_revive", vslice![who, *player]);
                } else {
                    crate::zz::life::defib(game, &mut who, player);
                }
            }
        }
        "loot" => {
            if obj(game, "spawners").is_none_or(|mut spawners| {
                crate::zz_prop_carry::actions::can_take(game, &mut spawners, target, player)
            }) && let Some(mut loot) = obj(game, "loot")
            {
                #[cfg(all(feature = "figure", feature = "present", feature = "volumes"))]
                crate::zz::loot::pickup::take(&mut loot, target, player);
                #[cfg(not(all(feature = "figure", feature = "present", feature = "volumes")))]
                loot.call("use", vslice![target, player]);
            }
        }
        #[cfg(all(
            feature = "figure",
            feature = "present",
            feature = "crowd",
            feature = "threat",
            feature = "brain"
        ))]
        "repair" => {
            crate::zz::boards::repair(game, target, Some(player.clone()));
        }
        "deploy" => {
            if let Some(mut boxes) = obj(game, "boxes") {
                if crate::zz_own::says_again(&boxes, &["deploy"]) {
                    boxes.call("deploy", vslice![*player]);
                } else if let Some(id) = crate::zz_asks::list(player, "carried").pop_front() {
                    #[cfg(all(feature = "figure", feature = "present", feature = "volumes"))]
                    crate::zz::loot::opening::open(
                        &mut boxes,
                        id.to(),
                        player,
                        feet(player),
                        false,
                    );
                    #[cfg(not(all(
                        feature = "figure",
                        feature = "present",
                        feature = "volumes"
                    )))]
                    boxes.call("open", vslice![id, player, feet(player)]);
                }
            }
        }
        _ => return false,
    }
    true
}
