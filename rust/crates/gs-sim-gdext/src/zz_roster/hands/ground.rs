//! Server-side ground interactions. Each body keeps its own held and released key state.
use super::super::GSSimZzRoster;
use crate::{
    game_frame::obj,
    stock::Stock,
    zz_survivor::{aim, motor_state, stand},
    zz_tick::{Obj, flag, int},
};
use godot::prelude::*;

static LAYER: Stock = Stock::new(
    "zz_weapon_layer.gd",
    &[
        "reset_key",
        "drop_key",
        "take",
        "use_key",
        "hook_shots",
        "_free",
        "gear",
    ],
);

pub(super) fn stock(layer: &Obj, mask: u32) -> bool {
    LAYER.extends(layer) && LAYER.own(layer) & (mask | 32) == 0
}

fn key(map: &mut VarDictionary, entity: i64, class: &'static str) -> Option<Obj> {
    if let Some(found) = map.get(entity) {
        return found.try_to().ok();
    }
    let mut script = crate::fc_tick::global(class)?;
    let key = script.call("new", &[]).try_to::<Obj>().ok()?;
    map.set(entity, &key);
    Some(key)
}

pub(super) fn reset(layer: &Obj, player: &Obj) {
    let Some(game) = obj(layer, "game") else {
        return;
    };
    if !game.has_meta("drop_keys") {
        return;
    }
    let Some(mut key) = game
        .get_meta("drop_keys")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|keys| keys.get(int(player, "entity_id")))
        .and_then(|value| value.try_to::<Obj>().ok())
    else {
        return;
    };
    if crate::zz_own::says_again(&key, &["reset"]) {
        key.call("reset", &[]);
        return;
    }
    if let Some(hold) = obj(&key, "hold") {
        crate::gs_weapon::keys::GSSimWeaponKeys {}.hold(hold, false, 0., false);
    }
    key.set("_was_down", &false.to_variant());
    key.set("_holding", &false.to_variant());
    key.set("_held_id", &StringName::default().to_variant());
}

pub(super) fn drop(layer: &Obj, player: &mut Obj, pressed: bool, delta: f64) -> bool {
    let (Some(mut game), Some(drops), Some(arsenal)) = (
        obj(layer, "game"),
        obj(layer, "drops"),
        obj(player, "weapons").and_then(|w| obj(&w, "arsenal")),
    ) else {
        return false;
    };
    let entity = int(player, "entity_id");
    let mut up = layer.get("_drop_up").to::<VarDictionary>();
    if pressed {
        up.remove(entity);
    } else if up.contains_key(entity) {
        return false;
    } else {
        up.set(entity, true);
    }
    let mut keys = if game.has_meta("drop_keys") {
        game.get_meta("drop_keys").to::<VarDictionary>()
    } else {
        VarDictionary::new()
    };
    game.set_meta("drop_keys", &keys.to_variant());
    let Some(mut key) = key(&mut keys, entity, "GSWeaponDropKey") else {
        return false;
    };
    let eye = stand(player).map_or(Vector3::ZERO, |p| p.1);
    let direction = aim(player).unwrap_or_default();
    let source = obj(player, "class_def");
    let inherit = obj(player, "controller")
        .and_then(|controller| motor_state(&controller))
        .map_or(Vector3::ZERO, |state| state.get("velocity").to());
    let id = if crate::zz_own::says_again(&key, &["step"]) {
        key.call(
            "step",
            vslice![
                drops, arsenal, eye, direction, entity, pressed, delta, source, inherit
            ],
        )
        .to::<i64>()
    } else {
        crate::gs_weapon::keys::GSSimWeaponKeys {}.drop_key(
            key,
            drops,
            Some(arsenal.clone()),
            eye,
            direction,
            entity,
            pressed,
            delta,
            source,
            inherit,
        )
    };
    if id == 0 {
        return false;
    }
    player.set("wanted_slot", &crate::held_slot::current_slot(&arsenal));
    true
}

pub(super) fn take(layer: &Obj, player: &Obj) {
    let (Some(mut drops), Some((feet, _))) = (obj(layer, "drops"), stand(player)) else {
        return;
    };
    let arsenal = obj(player, "weapons").and_then(|w| obj(&w, "arsenal"));
    crate::weapon_ticks::pickup::take_for(
        &mut drops,
        arsenal,
        feet + Vector3::UP * 0.5,
        int(player, "entity_id"),
        &player.get("class_def"),
    );
}

pub(super) fn use_key(layer: &Obj, player: &Obj, held: bool, delta: f64) -> bool {
    let (Some(game), Some(drops)) = (obj(layer, "game"), obj(layer, "drops")) else {
        return false;
    };
    let mut keys = layer.get("_use_keys").to::<VarDictionary>();
    let Some(key) = key(&mut keys, int(player, "entity_id"), "GSWeaponUseKey") else {
        return false;
    };
    if flag(player, "cooking") {
        return false;
    }
    let hands = game.get("hands");
    if let Ok(native) = hands.try_to::<Gd<crate::zz_hands::GSSimZzHands>>() {
        return native
            .bind()
            .use_drop(drops, key, player.clone(), held, delta);
    }
    if let Ok(mut hands) = hands.try_to::<Obj>() {
        return hands
            .call("use_drop", vslice![drops, key, *player, held, delta])
            .booleanize();
    }
    false
}

fn gear(layer: &Obj, player: &mut Obj, id: &StringName, drop: bool) -> bool {
    let (Some(game), Some(mut drops), Some(mut arsenal)) = (
        obj(layer, "game"),
        obj(layer, "drops"),
        obj(player, "weapons").and_then(|rig| obj(&rig, "arsenal")),
    ) else {
        return false;
    };
    let free = if LAYER.own(layer) & 32 != 0 {
        layer.clone().call("_free", vslice![*player]).booleanize()
    } else {
        flag(&drops, "is_authority")
            && crate::zz_survivor::is_alive(player)
            && !crate::zz_survivor::is_down(player)
            && !crate::zz_turn::hands_held(player)
    };
    if !free {
        return false;
    }
    if drop && matches!(id.to_string().as_str(), "medkit" | "pills") {
        let Some(mut loot) = obj(&game, "loot") else {
            return false;
        };
        let field = if *id == "medkit" { "medkits" } else { "pills" };
        let count = int(player, field);
        if count <= 0 || !player.get("using").stringify().is_empty() {
            return false;
        }
        player.set(field, &(count - 1).to_variant());
        let at = player.get("global_position").to::<Vector3>();
        let life = obj(&game, "config").map_or(0., |config| {
            crate::game_frame::num(&config, "drop_despawn_seconds")
        });
        #[cfg(all(feature = "figure", feature = "present"))]
        crate::zz::loot::add(&mut loot, id.clone(), id.clone(), at, life, 0);
        #[cfg(not(all(feature = "figure", feature = "present")))]
        loot.call("add", vslice![id, id, at, life]);
        return true;
    }
    if flag(player, "cooking") {
        return false;
    }
    let mut count = 0;
    let mut slot = 0;
    crate::gs_weapon::carry::visit(&arsenal, |number, weapon| {
        if crate::gs_weapon::inventory::slot_id(&weapon) == *id {
            slot = number;
        }
        count += 1;
    });
    if slot == 0 || (drop && slot == 1) {
        return false;
    }
    crate::gs_weapon::inventory::bring_to_hand(&mut arsenal, slot);
    let mut chosen = false;
    for _ in 0..count {
        let current = crate::held_slot::current(&arsenal).try_to::<Obj>().ok();
        if current.is_some_and(|weapon| crate::gs_weapon::inventory::slot_id(&weapon) == *id) {
            chosen = true;
            break;
        }
        if !crate::gs_weapon::carry::cycle_slot(&mut arsenal, int(&game, "_tick")) {
            return false;
        }
    }
    if !chosen {
        return false;
    }
    player.set("wanted_slot", &slot.to_variant());
    if !drop {
        return true;
    }
    let eye = stand(player).map_or(Vector3::ZERO, |p| p.1);
    let direction = aim(player).unwrap_or_default();
    let inherit = obj(player, "controller")
        .and_then(|c| motor_state(&c))
        .map_or(Vector3::ZERO, |state| state.get("velocity").to());
    crate::weapon_ticks::spawn::throw(
        &mut drops,
        Some(arsenal),
        eye,
        direction,
        int(player, "entity_id"),
        &player.get("class_def"),
        inherit,
    ) != 0
}

pub(crate) fn command(layer: &mut Obj, player: &mut Obj, id: &StringName, drop: bool) -> bool {
    if !LAYER.extends(layer) || LAYER.own(layer) & 64 != 0 {
        layer.call("gear", vslice![*player, *id, drop]).booleanize()
    } else {
        gear(layer, player, id, drop)
    }
}

#[godot_api(secondary)]
impl GSSimZzRoster {
    #[func]
    fn gear(layer: Obj, mut player: Obj, id: StringName, drop: bool) -> bool {
        gear(&layer, &mut player, &id, drop)
    }

    #[func]
    fn drop_key(layer: Obj, mut player: Obj, pressed: bool, delta: f64) -> bool {
        drop(&layer, &mut player, pressed, delta)
    }

    #[func]
    fn reset_key(layer: Obj, player: Obj) {
        reset(&layer, &player);
    }

    #[func]
    fn take_drop(layer: Obj, player: Obj) {
        take(&layer, &player);
    }

    #[func]
    fn use_drop(layer: Obj, player: Obj, held: bool, delta: f64) -> bool {
        use_key(&layer, &player, held, delta)
    }
}
