//! Key edges for weapon cycling, lights and medkits.
use crate::any_dict::AnySet as _;
use super::{CYCLE, FIRE_MODE, FLASHLIGHT, GIVE_KIT, GIVE_PILLS, HEAL, PILLS};
use crate::{
    game_frame::{float, num, obj},
    stock::Stock,
    zz_asks::{dict, list, now},
    zz_prop_carry::actions,
    zz_survivor::{feet, real_health},
    zz_tick::{Obj, flag, int},
};
use godot::prelude::*;

static GAME: Stock = Stock::new(
    "zz_game.gd",
    &[
        "_weapon_keys",
        "_flashlight_hands",
        "_share_keys",
        "_begin_deploy",
        "_begin_heal",
    ],
);

pub(super) fn weapons(game: &mut Obj, player: &mut Obj, pressed: i64) {
    if GAME.own(game) & 1 != 0 {
        game.call("_weapon_keys", vslice![*player, pressed]);
        return;
    }
    let Some(mut arsenal) = obj(player, "weapons").and_then(|w| obj(&w, "arsenal")) else {
        return;
    };
    if crate::zz_turn::hands_held(player) {
        return;
    }
    if pressed & CYCLE != 0 && !flag(player, "cooking") {
        crate::zz_hands::cycle(&mut arsenal, int(game, "_tick"));
    }
    if pressed & FIRE_MODE != 0 {
        if crate::zz_own::says_again(&arsenal, &["cycle_fire_mode"]) {
            arsenal.call("cycle_fire_mode", &[]);
        } else {
            crate::gs_weapon::turn::GSSimArsenalTurn::cycle_fire_mode(arsenal);
        }
    }
}

fn mood(game: &Obj, doc: &godot::builtin::AnyDictionary, id: &GString) -> GString {
    if let Some(value) = doc.get("ambient").filter(|v| !v.is_nil()) {
        let text = if let Ok(row) = value.try_to::<VarDictionary>() {
            row.get("mood").map_or_else(GString::new, |v| v.stringify())
        } else {
            value.stringify()
        };
        if !text.is_empty() {
            return text;
        }
    }
    let mut script = game.get_script();
    while let Some(class) = script {
        if let Some(value) = class.get_script_constant_map().get("ZzFlashlight")
            && let Ok(light) = value.try_to::<Gd<godot::classes::Script>>()
            && let Some(value) = light.get_script_constant_map().get("ZzAudio")
            && let Ok(audio) = value.try_to::<Gd<godot::classes::Script>>()
        {
            return audio
                .get_script_constant_map()
                .get("MAP_MOOD")
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                .and_then(|row| row.get(&StringName::from(id)))
                .map_or_else(GString::new, |value| value.stringify());
        }
        script = class.get_base_script();
    }
    GString::new()
}

pub(super) fn light(game: &mut Obj, player: &mut Obj, pressed: i64) {
    if GAME.own(game) & 2 != 0 {
        game.call("_flashlight_hands", vslice![*player, pressed]);
        return;
    }
    let Some(cfg) =
        obj(game, "flashlight_config").or_else(|| game.call("flashlight_conf", &[]).try_to().ok())
    else {
        return;
    };
    let doc = dict(game, "map_doc");
    let id = doc.get("id").map_or_else(GString::new, |v| v.stringify());
    let maps = cfg.get("allowed_maps").to::<PackedStringArray>();
    let allowed = flag(&cfg, "enabled") && (maps.is_empty() || maps.as_slice().contains(&id));
    if !flag(player, "flashlight_ready") {
        player.set("flashlight_ready", &true.to_variant());
        let on = allowed
            && match int(&cfg, "default_state") {
                1 => true,
                2 => {
                    let ambient = doc
                        .get("environment")
                        .and_then(|v| v.try_to::<VarDictionary>().ok())
                        .and_then(|env| env.get("ambient_energy"))
                        .map_or(0.55, |v| float(&v));
                    let named = mood(game, &doc, &id);
                    ambient < num(&cfg, "dark_ambient_floor")
                        || !named.is_empty()
                            && cfg
                                .get("dark_moods")
                                .to::<PackedStringArray>()
                                .as_slice()
                                .contains(&named)
                }
                _ => false,
            };
        player.set("flashlight", &on.to_variant());
    }
    if allowed && pressed & FLASHLIGHT != 0 {
        let flashlight = (!flag(player, "flashlight")).to_variant();
        player.set("flashlight", &flashlight);
    }
}

fn watch(consumables: &mut Obj, player: &Obj) {
    if crate::zz_own::says_again(consumables, &["watch"]) {
        consumables.call("watch", vslice![*player]);
    } else {
        dict(consumables, "_health_at").set(&player.get("player_id"), real_health(player));
    }
}

#[cfg(all(
    feature = "figure",
    feature = "present",
    feature = "volumes",
    feature = "brain",
    feature = "interp",
    feature = "threat",
    feature = "seek"
))]
fn give(game: &mut Obj, kits: &mut Obj, player: &mut Obj, pills: bool) -> bool {
    static KITS: Stock = Stock::new("zz_consumables.gd", &["give", "aimed_friend"]);
    let item = if pills { "pills" } else { "medkit" };
    if !KITS.extends(kits) || KITS.own(kits) != 0 {
        return kits
            .call("give", vslice![*player, StringName::from(item)])
            .booleanize();
    }
    if !crate::zz_survivor::is_up(player) || flag(player, "watching") {
        return false;
    }
    let refuse = |game: &mut Obj, text: &str| {
        game.emit_signal("refused", vslice![player.get("player_id"), text]);
        false
    };
    let enabled = if pills { "give_pills" } else { "give_medkits" };
    if !flag(kits, enabled) {
        return refuse(game, "Handing that over is off.");
    }
    let field = if pills { "pills" } else { "medkits" };
    let count = int(player, field);
    if count <= 0 {
        return refuse(game, "You have none to give.");
    }
    let Some(cfg) = obj(game, "config") else {
        return false;
    };
    let Ok(roster) = game
        .get("roster")
        .try_to::<Gd<crate::zz_team::GSSimZzTeam>>()
    else {
        return false;
    };
    let who = crate::zz_team::GSSimZzTeam::aimed_at(
        roster.clone(),
        dict(game, "players"),
        dict(game, "sides"),
        1,
        player.clone(),
        2,
        num(kits, "give_range"),
        num(&cfg, "heal_aim_dot"),
        crate::zz::bots::wall_ray(game),
        game.callable("clear_between"),
    );
    let Some(mut who) = who else {
        let why = if roster.get("blocked").booleanize() {
            "No line of sight."
        } else if roster.get("seen_far").booleanize() {
            "Nobody in reach."
        } else {
            "Nobody there."
        };
        return refuse(game, why);
    };
    if !crate::zz_survivor::is_up(&who) {
        return refuse(game, "They are down.");
    }
    if !crate::zz::loot::pickup::kit(game, &mut who, pills, false) {
        return refuse(game, "They cannot carry more.");
    }
    player.set(field, &(count - 1).to_variant());
    let held = if pills { "pills" } else { "a medkit" };
    game.emit_signal(
        "refused",
        vslice![
            who.get("player_id"),
            format!("{} gave you {held}.", player.get("display_name"))
        ],
    );
    true
}

pub(super) fn share(game: &mut Obj, player: &mut Obj, pressed: i64) {
    if GAME.own(game) & 4 != 0 {
        game.call("_share_keys", vslice![*player, pressed]);
        return;
    }
    let Some(mut consumables) = obj(game, "consumables") else {
        return;
    };
    if pressed & PILLS != 0 {
        if crate::zz_own::says_again(&consumables, &["begin_pills"]) {
            consumables.call("begin_pills", vslice![*player]);
        } else if int(player, "pills") > 0
            && player.get("using").stringify().is_empty()
            && let Some(health) = obj(player, "health")
        {
            let seconds = num(&consumables, "pills_seconds");
            if num(&health, "health") >= num(&health, "max_health") - 1. {
                game.emit_signal(
                    "refused",
                    vslice![player.get("player_id"), "You are not hurt."],
                );
            } else if seconds <= 0. {
                super::super::held_use::finish::pills(game, player);
            } else {
                actions::start(game, player, "pills", int(player, "entity_id"), seconds);
                watch(&mut consumables, player);
            }
        }
    }
    for (key, item) in [(GIVE_PILLS, "pills"), (GIVE_KIT, "medkit")] {
        if pressed & key != 0 {
            #[cfg(all(
                feature = "figure",
                feature = "present",
                feature = "volumes",
                feature = "brain",
                feature = "interp",
                feature = "threat",
                feature = "seek"
            ))]
            give(game, &mut consumables, player, item == "pills");
            #[cfg(not(all(
                feature = "figure",
                feature = "present",
                feature = "volumes",
                feature = "brain",
                feature = "interp",
                feature = "threat",
                feature = "seek"
            )))]
            consumables.call("give", vslice![player, StringName::from(item)]);
        }
    }
}

pub(super) fn deploy(game: &mut Obj, player: &mut Obj) {
    if GAME.own(game) & 8 != 0 {
        game.call("_begin_deploy", vslice![*player]);
        return;
    }
    if list(player, "carried").is_empty() {
        game.emit_signal(
            "refused",
            vslice![player.get("player_id"), "You are not carrying a box."],
        );
        return;
    }
    let duration = obj(game, "config").map_or(0., |cfg| num(&cfg, "box_deploy_seconds"));
    player.set("using", &StringName::from("deploy").to_variant());
    player.set("use_target", &0i64.to_variant());
    player.set("use_started", &now(game).to_variant());
    player.set("use_needs", &duration.max(0.01).to_variant());
    player.set("use_fraction", &0f64.to_variant());
    let use_origin = feet(player).to_variant();
    player.set("use_origin", &use_origin);
}

pub(super) fn heal(game: &mut Obj, player: &mut Obj) {
    if GAME.own(game) & 16 != 0 {
        game.call("_begin_heal", vslice![*player]);
        return;
    }
    let Some(mut kits) = obj(game, "consumables") else {
        return;
    };
    let injured = |who: &Obj| {
        obj(who, "health")
            .is_some_and(|health| real_health(who) < num(&health, "max_health") * 0.95)
    };
    let friend = if flag(&kits, "heal_others") {
        actions::aimed(game, player, num(&kits, "heal_range"), false).filter(injured)
    } else {
        None
    };
    if friend.is_none() && !injured(player) {
        game.emit_signal(
            "refused",
            vslice![player.get("player_id"), "You are not hurt."],
        );
        let previous_actions = (int(player, "previous_actions") & !HEAL).to_variant();
        player.set(
            "previous_actions",
            &previous_actions,
        );
        return;
    }
    let duration = obj(game, "config").map_or(0., |cfg| num(&cfg, "medkit_seconds"));
    let target = int(friend.as_ref().unwrap_or(player), "entity_id");
    actions::start(game, player, "heal", target, duration);
    watch(&mut kits, player);
}
