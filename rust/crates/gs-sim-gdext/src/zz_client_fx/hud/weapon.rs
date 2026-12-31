//! The drawn gun, its ammo and the contents of each loadout slot.
use super::{Obj, flag, int, num, obj, player};
use crate::{
    gs_weapon::{carry, turn},
    held_slot,
};
use godot::prelude::*;

fn mode(id: i64) -> StringName {
    StringName::from(match id {
        0 => "semi",
        1 => "auto",
        2 => "burst",
        _ => "",
    })
}

fn reserve(a: &Obj, def: &Obj) -> i64 {
    let pool = def.get("ammo_type");
    if pool.stringify().is_empty() {
        0
    } else {
        held_slot::reserve(a, &pool).unwrap_or_default()
    }
}

fn signature(hud: &Obj, a: &Obj, me: &Obj) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    if let Some(items) = obj(hud, "items") {
        for name in ["held", "assigned", "moved"] {
            items.get(name).hash_u32().hash(&mut hash)
        }
    }
    held_slot::current_slot(a).hash_u32().hash(&mut hash);
    me.get("medkits").hash_u32().hash(&mut hash);
    me.get("pills").hash_u32().hash(&mut hash);
    (num(hud, "_heal_fraction") * 1000.0)
        .trunc()
        .to_bits()
        .hash(&mut hash);
    hud.get("_kit_keys").hash_u32().hash(&mut hash);
    carry::visit(a, |key, slot| {
        key.hash(&mut hash);
        if let Some(def) = obj(&slot, "def") {
            def.get("id").hash_u32().hash(&mut hash);
            int(&slot, "magazine").hash(&mut hash);
            reserve(a, &def).hash(&mut hash);
        }
    });
    hash.finish()
}

fn weight(hud: &Obj, bar: &mut Obj, me: &Obj) {
    let state = crate::zz_asks::dict(hud, "_weight_state");
    if !state.get("on").is_some_and(|v| v.booleanize()) || !player::is_alive(me) {
        if flag(bar, "_weight_on") {
            bar.call("clear_weight", &[]);
        }
        return;
    }
    let get = |key: &str, default: f64| {
        state
            .get(key)
            .and_then(|v| v.try_to::<f64>().ok())
            .unwrap_or(default)
    };
    let carried = get("w", 0.0);
    let limit = get("l", 1.0).max(0.1);
    let pack = get("tier", 0.0) as i64;
    let maximum = get("max", 0.0) as i64;
    if !flag(bar, "_weight_on")
        || num(bar, "_carried") != carried
        || num(bar, "_limit") != limit
        || int(bar, "_pack") != pack
        || int(bar, "_pack_max") != maximum
    {
        bar.call("set_weight", &vslice![carried, limit, pack, maximum]);
    }
}

pub(super) fn draw(hud: &mut Obj, me: &Obj) {
    let (Some(mut bar), Some(mut ammo), Some(mut modes)) =
        (obj(hud, "loadout"), obj(hud, "ammo"), obj(hud, "fire_mode"))
    else {
        return;
    };
    weight(hud, &mut bar, me);
    let rig = obj(me, "view_rig").or_else(|| {
        if obj(hud, "_rig_player").as_ref() != Some(me) || obj(hud, "_rig_node").is_none() {
            let node = me
                .clone()
                .cast::<godot::classes::Node>()
                .get_node_or_null("Weapons");
            hud.set("_rig_player", &me.to_variant());
            hud.set("_rig_node", &node.to_variant());
        }
        obj(hud, "_rig_node")
    });
    let arsenal = rig.and_then(|r| obj(&r, "arsenal"));
    let current = arsenal
        .as_ref()
        .and_then(|a| held_slot::current(a).try_to::<Obj>().ok());
    let (Some(a), Some(slot)) = (arsenal, current) else {
        if !ammo.get("weapon_name").stringify().is_empty() {
            ammo.call("clear", &[]);
        }
        if !crate::zz_asks::list(&modes, "available").is_empty() {
            modes.call("clear", &[]);
        }
        if int(hud, "_loadout_sig") != 0 {
            bar.call("set_slots", &vslice![VarArray::new()]);
            hud.set("_loadout_sig", &0i64.to_variant());
        }
        return;
    };
    let Some(def) = obj(&slot, "def") else { return };
    let sig = signature(hud, &a, me) as i64;
    if sig != int(hud, "_loadout_sig") {
        hud.set("_loadout_sig", &sig.to_variant());
        let rows = hud
            .get("_build_loadout_rows")
            .to::<Callable>()
            .call(&vslice![a]);
        bar.call("set_slots", &[rows]);
    }
    let offered = turn::fire_modes_available(&a)
        .iter_shared()
        .map(mode)
        .collect::<Array<StringName>>();
    let selected = mode(turn::fire_mode(&a));
    if modes.get("active") != selected.to_variant() || hud.get("_offered") != offered.to_variant() {
        hud.set("_offered", &offered.to_variant());
        modes.call("show_modes", &vslice![offered, selected]);
    }
    let mut title = def.get("display_name").stringify();
    if title.is_empty() {
        title = def
            .get("id")
            .stringify()
            .to_variant()
            .call("capitalize", &[])
            .stringify()
    }
    let full = int(&def, "magazine");
    let magazine = if full > 0 { int(&slot, "magazine") } else { -1 };
    let reserve = if full > 0 { reserve(&a, &def) } else { -1 };
    let low = full > 0 && magazine as f64 <= full as f64 * 0.25;
    let infinite = full > 0 && flag(&def, "infinite_reserve");
    if ammo.get("weapon_name").stringify() != title
        || int(&ammo, "magazine") != magazine
        || int(&ammo, "reserve") != reserve
        || flag(&ammo, "low") != low
        || flag(&ammo, "infinite") != infinite
    {
        ammo.call(
            "show_ammo",
            &vslice![title, magazine, reserve, low, infinite],
        );
    }
}
