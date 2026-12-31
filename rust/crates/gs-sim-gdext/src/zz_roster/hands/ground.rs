//! Server-side ground interactions. Each body keeps its own held and released key state.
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
    key.set("_held_id", &StringName::new().to_variant());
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
            .call("use_drop", vslice![drops, key, player, held, delta])
            .booleanize();
    }
    false
}

#[godot_api]
impl super::super::GSSimZzRoster {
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
