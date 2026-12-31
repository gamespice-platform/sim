//! A survivor's shove, crowd knockback, and the pins broken by it.
use crate::{
    game_frame::{float, num, obj},
    gs_npc_ai::npc,
    stock::Stock,
    zz_asks::{dict, holder_of, now, npc_id, player as lookup},
    zz_survivor::{aim, feet, is_pinned, is_up},
    zz_tick::{GSSimZzTick, Obj, int},
};
use godot::prelude::*;

static GAME: Stock = Stock::new("zz_game.gd", &["_shove"]);
static HORDE: Stock = Stock::new("zz_horde.gd", &["shove"]);
static PINS: Stock = Stock::new("zz_pins.gd", &["shoved", "kind_of", "holder_of"]);

fn push(npc: &Obj, away: Vector3, time: f64, force: f64) {
    let Some(mut brain) = obj(npc, "brain").filter(|brain| brain.has_method("stagger")) else {
        return;
    };
    #[cfg(all(feature = "brain", feature = "threat", feature = "crowd"))]
    if super::pack_brain::stagger_stock(&mut brain, away, time, force) {
        return;
    }
    brain.call("stagger", vslice![away, time, force]);
}

fn free(pins: &mut Obj, id: &Variant) -> bool {
    if !PINS.extends(pins) || PINS.own(pins) != 0 {
        return pins.call("shoved", std::slice::from_ref(id)).booleanize();
    }
    let Some(row) = dict(pins, "pins")
        .get(id)
        .and_then(|entry| entry.try_to::<VarDictionary>().ok())
    else {
        return false;
    };
    if matches!(
        row.at("kind").stringify().to_string().as_str(),
        "" | "carry" | "eat"
    ) {
        return false;
    }
    let holder = holder_of(pins, id);
    crate::zz_pins::release(pins, id, "shoved");
    if let Some(holder) = holder.filter(npc::is_alive)
        && let Some(victim) = obj(pins, "game").and_then(|game| lookup(&game, id))
    {
        push(&holder, npc::position(&holder) - feet(&victim), 1.4, 6.);
    }
    true
}

fn release(game: &mut Obj, player: &mut Obj, reach: f64) {
    let Some(mut pins) = obj(game, "pins") else {
        return;
    };
    let id = player.get("player_id");
    if is_pinned(player) {
        free(&mut pins, &id);
    }
    let origin = feet(player);
    for victim in dict(&pins, "pins").keys_array().iter_shared() {
        let Some(friend) = lookup(game, &victim).filter(|other| other != player) else {
            continue;
        };
        let near = f64::from(feet(&friend).distance_to(origin)) <= reach
            || holder_of(&pins, &victim).is_some_and(|holder| {
                f64::from(npc::position(&holder).distance_to(origin)) <= reach
            });
        if !near || !free(&mut pins, &victim) {
            continue;
        }
        player.set("points", &(int(player, "points") + 2).to_variant());
        if let Some(mut progress) = obj(game, "progress") {
            #[cfg(feature = "volumes")]
            super::progress::event(&mut progress, &id, 3);
            #[cfg(not(feature = "volumes"))]
            progress.call("on_saved", std::slice::from_ref(&id));
        }
    }
}

fn crowd(
    horde: &mut Obj,
    origin: Vector3,
    facing: Vector3,
    reach: f64,
    angle: f64,
    attacker: i64,
    damage: f64,
) -> i64 {
    let Some(game) = obj(horde, "game") else {
        return 0;
    };
    let flat = Vector3::new(facing.x, 0., facing.z).normalized_or_zero();
    let limit = angle.to_radians().cos();
    let mut moved = 0;
    for npc in super::hazards::landing::near(horde, origin, reach + 1.) {
        if !npc::is_alive(&npc) {
            continue;
        }
        let Some(def) = obj(&npc, "def") else {
            continue;
        };
        let mut to = npc::position(&npc) - origin;
        to.y = 0.;
        let length = f64::from(to.length());
        let radius = dict(&def, "meta").get("radius").map_or(0.3, |v| float(&v));
        if length > reach + radius || length > 0.2 && f64::from(flat.dot(to.normalized())) < limit {
            continue;
        }
        if matches!(
            def.get("id").stringify().to_string().as_str(),
            "brute" | "sleeper"
        ) {
            continue;
        }
        push(&npc, if length > 0.1 { to } else { flat }, 0.9, 5.5);
        if damage > 0.
            && let Some(mut combat) = obj(&game, "combat")
        {
            let entity = npc_id(&game, horde, &npc);
            let kind = crate::gs_combat::direct::kind(&mut combat, "strike".into());
            if let Some(mut hit) = crate::gs_combat::direct::make(attacker, entity, damage, kind) {
                hit.set("weapon_id", &StringName::from("shove").to_variant());
                hit.set("tick", &game.get("_tick"));
                crate::gs_combat::direct::apply(&mut combat, hit);
            }
        }
        moved += 1;
    }
    moved
}

pub(crate) fn shove(game: &mut Obj, player: &mut Obj) {
    if GAME.own(game) != 0 {
        game.call("_shove", vslice![player]);
        return;
    }
    let at = now(game);
    let before = num(player, "shove_ready_at");
    if at < before {
        return;
    }
    let Some(config) = obj(game, "config") else {
        return;
    };
    let reach = num(&config, "shove_range");
    if let Some(mut horde) = obj(game, "horde") {
        let origin = feet(player);
        let facing = aim(player).unwrap_or_default();
        let angle = num(&config, "shove_half_angle");
        let attacker = int(player, "entity_id");
        let damage = num(&config, "shove_damage");
        if !HORDE.extends(&horde) || HORDE.own(&horde) != 0 {
            horde.call(
                "shove",
                vslice![origin, facing, reach, angle, attacker, damage],
            );
        } else {
            crowd(&mut horde, origin, facing, reach, angle, attacker, damage);
        }
    }
    release(game, player, reach + 0.5);
    let streak = if at - before < 1. {
        int(player, "shove_streak") + 1
    } else {
        1
    };
    let tired = (streak - 4).max(0) as f64 * num(&config, "shove_fatigue");
    player.set("shove_streak", &streak.to_variant());
    player.set(
        "shove_ready_at",
        &(at + num(&config, "shove_cooldown") + tired).to_variant(),
    );
    game.emit_signal("player_shoved", vslice![player.get("player_id")]);
}

pub(crate) fn held(game: &Obj, player: &mut Obj, shove_pressed: bool, fire_pressed: bool) -> bool {
    if !is_up(player)
        || !matches!(
            player.get("pin_kind").stringify().to_string().as_str(),
            "hold" | "grab"
        )
    {
        return false;
    }
    if shove_pressed {
        return true;
    }
    if !fire_pressed {
        return false;
    }
    let id = if crate::zz_own::says_again(player, &["held_id"]) {
        player.call("held_id", &[]).stringify()
    } else {
        obj(player, "view_rig")
            .or_else(|| obj(player, "weapons"))
            .and_then(|rig| obj(&rig, "arsenal"))
            .and_then(|a| crate::held_slot::current_def(&a).try_to::<Obj>().ok())
            .map_or_else(GString::new, |def| def.get("id").stringify())
    };
    if id == "bow" {
        return false;
    }
    let mut script = game.get_script();
    while let Some(class) = script {
        if let Some(value) = class.get_script_constant_map().get("ZzGrab")
            && let Ok(grab) = value.try_to::<Gd<godot::classes::Script>>()
            && let Some(value) = grab.get_script_constant_map().get("ZzWeaponSounds")
            && let Ok(mut sounds) = value.try_to::<Obj>()
        {
            let table = dict(&sounds, "_classes");
            if let Some(kind) = table.get(StringName::from(&id)) {
                return matches!(kind.stringify().to_string().as_str(), "swing" | "bash")
                    || matches!(
                        id.to_string().as_str(),
                        "zz_axe"
                            | "zz_machete"
                            | "zz_knife"
                            | "longsword"
                            | "dagger"
                            | "battle_axe"
                            | "war_axe"
                            | "double_axe"
                    );
            }
            return sounds
                .call("is_melee", vslice![StringName::from(&id)])
                .booleanize();
        }
        script = class.get_base_script();
    }
    false
}

#[godot_api]
impl GSSimZzTick {
    #[func]
    fn shove(mut game: Obj, mut player: Obj) {
        shove(&mut game, &mut player);
    }

    #[func]
    fn shove_crowd(
        mut horde: Obj,
        origin: Vector3,
        facing: Vector3,
        reach: f64,
        angle: f64,
        attacker: i64,
        damage: f64,
    ) -> i64 {
        crowd(&mut horde, origin, facing, reach, angle, attacker, damage)
    }

    #[func]
    fn pin_shove(mut pins: Obj, victim: StringName) -> bool {
        free(&mut pins, &victim.to_variant())
    }
}
