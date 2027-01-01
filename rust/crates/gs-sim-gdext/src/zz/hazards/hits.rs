//! Damage and knockback from a zombie's strike or a projectile. The modifier
//! list stays in motor registration order and refreshes without a second impulse.
use super::*;
use crate::game_frame::{float, num, obj};
use crate::zz_survivor;
use crate::zz_tick::{flag, int};

static HITS: Stock = Stock::new(
    "zz_game.gd",
    &[
        "zombie_hit",
        "knock_survivor",
        "goo_hit",
        "rock_hit",
        "can_be_harmed",
        "player_by_id",
        "pin_damage",
    ],
);
static CONTROLLER: Stock = Stock::new("gs_fps_controller.gd", &["add_modifier"]);
static MOTOR: Stock = Stock::new("gs_fps_motor_base.gd", &["add_modifier", "modifier_index"]);
static HORDE: Stock = Stock::new("zz_horde.gd", &["npc_for_entity"]);
static CONFIG: Stock = Stock::new("zz_config.gd", &["damage_scale"]);
static PINS: Stock = Stock::new("zz_pins.gd", &["pin"]);

fn player(game: &mut Obj, victim: &Variant) -> Option<Obj> {
    let mut player = if HITS.own(game) & 32 != 0 {
        object(game.call("player_by_id", std::slice::from_ref(victim)))
    } else {
        crate::zz_asks::player(game, victim)
    }?;
    let alive = if PLAYER.own(&player) & 16 != 0 {
        player.call("is_alive", &[]).booleanize()
    } else {
        is_alive(&player)
    };
    alive.then_some(player)
}

fn npc(game: &Obj, entity: i64) -> Option<Obj> {
    let mut horde = obj(game, "horde")?;
    if !HORDE.extends(&horde) || HORDE.own(&horde) != 0 {
        return object(horde.call("npc_for_entity", vslice![entity]));
    }
    table(&horde, "_by_entity").get(entity).and_then(object)
}

pub(crate) fn modify(player: &Obj, id: StringName) {
    let Some(mut controller) = obj(player, "controller") else {
        return;
    };
    let Some(mut motor) = obj(&controller, "motor") else {
        return;
    };
    if !CONTROLLER.extends(&controller)
        || CONTROLLER.own(&controller) != 0
        || !MOTOR.extends(&motor)
        || MOTOR.own(&motor) & 1 != 0
    {
        controller.call("add_modifier", vslice![id]);
        return;
    }
    let Some(mut state) = obj(&controller, "state") else {
        return;
    };
    let index = if MOTOR.own(&motor) & 2 != 0 {
        motor
            .call("modifier_index", vslice![id])
            .try_to_relaxed::<i32>()
            .unwrap_or(-1)
    } else {
        let order = motor.get("_modifier_order").to::<Array<StringName>>();
        let Some(index) = order.iter_shared().position(|name| name == id) else {
            return;
        };
        index as i32
    };
    let Some(def) = table(&motor, "modifier_defs").get(&id).and_then(object) else {
        return;
    };
    if index < 0 {
        return;
    }
    let duration = num(&def, "duration_sec");
    let expiry = if duration > 0.0 {
        (int(&state, "tick") + (duration * num(&motor, "_tick_rate_hint")).ceil() as i64) as i32
    } else {
        -1
    };
    let mut mods = state.get("modifiers").to::<Array<Vector2i>>();
    let slot = mods
        .iter_shared()
        .position(|entry| entry.x >= index)
        .unwrap_or(mods.len());
    let entry = Vector2i::new(index, expiry);
    if slot < mods.len() && mods.at(slot).x == index {
        if flag(&def, "refreshable") {
            mods.set(slot, entry);
        }
        return;
    }
    mods.insert(slot, entry);
    let impulse = read::<Vector3>(&def, "impulse");
    if flag(&def, "impulse_clears_velocity") {
        state.set("velocity", &Vector3::ZERO.to_variant());
    }
    if impulse != Vector3::ZERO {
        let velocity = crate::fps_state::value::<Vector3>(&state, "velocity") + impulse;
        state.set("velocity", &velocity.to_variant());
        if impulse.y > 0.0 {
            state.set("mode", &1_i64.to_variant());
            state.set("time_since_grounded", &1000.0.to_variant());
        }
    }
}

fn up(player: &mut Obj) -> bool {
    if PLAYER.own(player) & 1 != 0 {
        player.call("is_up", &[]).booleanize()
    } else {
        zz_survivor::is_up(player)
    }
}

fn pinned(player: &mut Obj) -> bool {
    if PLAYER.own(player) & 2 != 0 {
        player.call("is_pinned", &[]).booleanize()
    } else {
        zz_survivor::is_pinned(player)
    }
}

fn feet(player: &mut Obj) -> Vector3 {
    if PLAYER.own(player) & 4 != 0 {
        player.call("feet", &[]).to()
    } else {
        zz_survivor::feet(player)
    }
}

pub(super) fn push(player: &mut Obj, from: Vector3) {
    if up(player) && !pinned(player) {
        let away = feet(player) - from;
        let sector = (away.x.atan2(-away.z) / std::f32::consts::FRAC_PI_4).round() as i64;
        let index = if Vector2::new(away.x, away.z).length() < 0.001 {
            0
        } else {
            sector.rem_euclid(8)
        };
        modify(player, StringName::from(&format!("zz_knock_{index}")));
    }
}

fn grab(game: &mut Obj, player: &mut Obj, npc: &Obj, entity: i64) {
    if !up(player) {
        return;
    }
    modify(player, "zz_tagged".into());
    let Some(mut pins) = obj(game, "pins") else {
        return;
    };
    let now = crate::zz_asks::now(game);
    if player.has_meta("zz_grab_free_at")
        && now < number(&player.get_meta("zz_grab_free_at")).unwrap_or_default()
    {
        return;
    }
    let Some(config) = obj(game, "config") else {
        return;
    };
    let roll = Vector2i::new(int(game, "_tick") as i32, entity as i32)
        .to_variant()
        .hash_u32()
        % 1000;
    if f64::from(roll) >= num(&config, "grab_chance") * 1000.0 {
        return;
    }
    let victim = player.get("player_id");
    if !PINS.extends(&pins) || PINS.own(&pins) != 0 {
        if pins
            .call(
                "pin",
                vslice![entity, *npc, victim, StringName::from("hold")],
            )
            .booleanize()
        {
            player.set_meta("zz_grab_free_at", &(now + 6.).to_variant());
        }
        return;
    }
    if !is_alive(player) || pinned(player) || flag(player, "watching") {
        return;
    }
    if HITS.own(game) & 16 != 0 {
        if !game
            .call("can_be_harmed", std::slice::from_ref(&victim))
            .booleanize()
        {
            return;
        }
    } else {
        let gate = game.get("harm_gate").to::<Callable>();
        if now < num(player, "shield_until")
            || (gate.is_valid() && !gate.call(std::slice::from_ref(&victim)).booleanize())
        {
            return;
        }
    }
    let mut held = table(&pins, "pins");
    if held.iter_shared().any(|(_, v)| {
        v.try_to::<VarDictionary>()
            .is_ok_and(|pin| whole(&pin, "entity") == entity)
    }) {
        return;
    }
    let kind = StringName::from("hold");
    held.set(
        &victim,
        &vdict! {"npc"=>npc,"entity"=>entity,"kind"=>&kind,"since"=>now,"dealt"=>0.0},
    );
    player.set("pinned_by", &entity.to_variant());
    player.set("pin_kind", &kind.to_variant());
    modify(player, "zz_pinned".into());
    player.set("using", &StringName::default().to_variant());
    game.call("cancel_use", vslice![*player]);
    pins.emit_signal("pinned", vslice![victim, kind, entity]);
    player.set_meta("zz_grab_free_at", &(now + 6.).to_variant());
}

pub(crate) fn strike(
    game: &mut Obj,
    npc: Option<Obj>,
    entity: i64,
    victim: &Variant,
    amount: f64,
    pin: bool,
) {
    let (Some(mut player), Some(mut combat), Some(mut config)) = (
        player(game, victim),
        obj(game, "combat"),
        obj(game, "config"),
    ) else {
        return;
    };
    let weapon = npc.as_ref().and_then(|npc| obj(npc, "def")).map_or_else(
        || StringName::from(if pin { "special" } else { "zombie" }),
        |def| read(&def, "id"),
    );
    let special = pin || (npc.is_some() && weapon != "common" && weapon != StringName::default());
    let scale = if !CONFIG.extends(&config) || CONFIG.own(&config) != 0 {
        float(&config.call("damage_scale", &[]))
    } else {
        [0.35, 1., 2.5, 5.][int(&config, "difficulty").clamp(0, 3) as usize]
    };
    let scaled = amount
        * if special {
            1. + (scale - 1.) * 0.35
        } else {
            scale
        };
    let kind = crate::gs_combat::direct::kind(&mut combat, "bite".into());
    let Some(mut hit) =
        crate::gs_combat::direct::make(entity, int(&player, "entity_id"), scaled, kind)
    else {
        return;
    };
    if !pin {
        let at = feet(&mut player);
        let from = npc.as_ref().map_or(at, crate::gs_npc_ai::npc::position);
        hit.set("point", &(at + Vector3::UP).to_variant());
        hit.set("direction", &(at - from).normalized_or_zero().to_variant());
    }
    hit.set("tick", &game.get("_tick"));
    hit.set("weapon_id", &weapon.to_variant());
    let why = StringName::from(if special { "special" } else { "zombie" });
    hit.set("context", &vdict! {"why"=>&why}.to_variant());
    crate::gs_combat::direct::apply(&mut combat, hit);
    let from = npc
        .as_ref()
        .map_or_else(|| feet(&mut player), crate::gs_npc_ai::npc::position);
    game.emit_signal(
        "player_hurt",
        vslice![*victim, if pin { amount } else { scaled }, from],
    );
    if !pin
        && weapon == "common"
        && let Some(npc) = npc
    {
        grab(game, &mut player, &npc, entity);
    }
}

pub(crate) fn knock(game: &mut Obj, victim: &Variant, from: Vector3, amount: f64, owner: i64) {
    if !HITS.extends(game) || HITS.own(game) & 2 != 0 {
        game.call("knock_survivor", vslice![*victim, from, amount, owner]);
        return;
    }
    let Some(mut player) = player(game, victim) else {
        return;
    };
    if amount > 0.0 {
        let source = npc(game, owner);
        if HITS.own(game) & 1 != 0 {
            game.call("zombie_hit", vslice![source, owner, *victim, amount]);
        } else {
            strike(game, source, owner, victim, amount, false);
        }
    }
    push(&mut player, from);
}

pub(super) fn rock(game: &mut Obj, victim: &Variant, at: Vector3, amount: f64, owner: i64) {
    if !HITS.extends(game) || HITS.own(game) & 8 != 0 {
        game.call("rock_hit", vslice![*victim, at, amount, owner]);
    } else {
        knock(game, victim, at, amount, owner);
    }
}

pub(super) fn goo(game: &mut Obj, victim: &Variant, amount: f64, owner: i64) {
    if !HITS.extends(game) || HITS.own(game) & 4 != 0 {
        game.call("goo_hit", vslice![*victim, amount, owner]);
        return;
    }
    let Some(mut player) = player(game, victim) else {
        return;
    };
    let meta = npc(game, owner)
        .and_then(|npc| obj(&npc, "def"))
        .map_or_else(VarDictionary::new, |def| table(&def, "meta"));
    hazard_damage(
        game,
        &player,
        amount,
        owner,
        &StringName::from("goo").to_variant(),
    );
    let stacks = (int(&player, "goo_stacks") + 1).min(real(&meta, "blind_max_stacks", 3.) as i64);
    let until = crate::zz_asks::now(game) + real(&meta, "blind_seconds", 4.);
    player.set("goo_stacks", &stacks.to_variant());
    player.set("goo_until", &until.to_variant());
}

#[godot_api(secondary)]
impl GSSimZombieHazards {
    #[func]
    fn zombie_hit(
        mut game: Obj,
        npc: Option<Obj>,
        entity: i64,
        victim: StringName,
        amount: f64,
        pin: bool,
    ) {
        strike(&mut game, npc, entity, &victim.to_variant(), amount, pin);
    }

    #[func]
    fn hurt_game(mut game: Obj, player: Obj, amount: f64, owner: i64, kind: StringName) {
        let _entered = crate::stock::entered(&game, "hazard_damage");
        hazard_damage(&mut game, &player, amount, owner, &kind.to_variant());
    }

    #[func]
    fn burn_game(mut game: Obj, npc: Obj, amount: f64) {
        let _entered = crate::stock::entered(&game, "burn_zombie");
        burn_zombie(&mut game, &npc, amount);
    }

    #[func]
    fn knock_game(mut game: Obj, victim: StringName, from: Vector3, amount: f64, owner: i64) {
        let _entered = crate::stock::entered(&game, "knock_survivor");
        knock(&mut game, &victim.to_variant(), from, amount, owner);
    }

    #[func]
    fn goo_game(mut game: Obj, victim: StringName, amount: f64, owner: i64) {
        let _entered = crate::stock::entered(&game, "goo_hit");
        goo(&mut game, &victim.to_variant(), amount, owner);
    }
}
