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

fn icon(hud: &Obj, id: &StringName) -> Variant {
    let Some(mut icons) = obj(hud, "_icons") else {
        return Variant::nil();
    };
    static SHOP: crate::stock::Stock = crate::stock::Stock::new("zz_shop_icons.gd", &["icon_for"]);
    if SHOP.extends(&icons) && SHOP.own(&icons) == 0 {
        let mut script = icons.get_script();
        while let Some(class) = script {
            if let Some(value) = class.get_script_constant_map().get("ZzWeaponPictures")
                && let Ok(pictures) = value.try_to::<Gd<godot::classes::Script>>()
            {
                return crate::zz_client_fx::menus::pictures::texture(pictures, id).to_variant();
            }
            script = class.get_base_script();
        }
    }
    icons.call("icon_for", vslice![*id])
}

fn kit(hud: &Obj, items: Option<&Obj>, rows: &mut VarArray) {
    let Some(me) = obj(hud, "player") else {
        return;
    };
    let keys = crate::zz_asks::list(hud, "_kit_keys");
    let assigned = items.map(|items| crate::zz_asks::dict(items, "assigned"));
    let mut entries = Vec::new();
    for (i, (id, field, name)) in [("medkit", "medkits", "MEDKIT"), ("pills", "pills", "PILLS")]
        .into_iter()
        .enumerate()
    {
        let count = int(&me, field);
        if count <= 0 {
            continue;
        }
        let id = StringName::from(id);
        let slot = assigned
            .as_ref()
            .and_then(|map| {
                map.iter_shared()
                    .find_map(|(key, value)| (value == id.to_variant()).then(|| key.to::<i64>()))
            })
            .unwrap_or_default();
        let key = if slot != 0 {
            slot.to_string()
        } else {
            keys.at(i).stringify().to_string()
        };
        let mut row = vdict! {
            "key" => key.clone(), "glyph" => &id, "name" => name, "text" => format!("x{count}"),
            "accent" => Color::from_rgb(0.35,0.9,0.5),
            "selected" => items.is_some_and(|items| items.get("held") == id.to_variant())
        };
        if i == 0 {
            row.set("fill", num(hud, "_heal_fraction"));
        }
        entries.push((key, row));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, row) in entries {
        rows.push(&row.to_variant());
    }
}

pub(super) fn loadout(hud: &Obj, a: &Obj) -> VarArray {
    let mut rows = VarArray::new();
    let mut guns = std::collections::BTreeMap::new();
    carry::visit(a, |key, slot| {
        let (_, count) = guns.entry(key).or_insert((slot, 0));
        *count += 1;
    });
    let items = obj(hud, "items");
    let moved = items
        .as_ref()
        .map(|items| crate::zz_asks::dict(items, "moved"));
    let current = held_slot::current_slot(a)
        .try_to_relaxed::<i64>()
        .unwrap_or_default();
    for (key, (slot, count)) in guns {
        let Some(def) = obj(&slot, "def") else {
            continue;
        };
        let id = def.get("id").to::<StringName>();
        let mut title = def.get("display_name").stringify().to_string();
        if title.is_empty() {
            title = id
                .to_variant()
                .stringify()
                .to_variant()
                .call("capitalize", &[])
                .stringify()
                .to_string();
        }
        if count > 1 {
            title.push_str(&format!(" +{}", count - 1));
        }
        let capacity = int(&def, "magazine");
        let magazine = int(&slot, "magazine");
        let line = if key == current || capacity <= 0 {
            String::new()
        } else if flag(&def, "infinite_reserve") {
            format!("{magazine} / ∞")
        } else {
            format!("{magazine} / {}", reserve(a, &def))
        };
        let default = match key {
            4 => 3,
            5 => 4,
            _ => key,
        };
        let number = moved
            .as_ref()
            .and_then(|map| map.get(&id))
            .map_or(default, |v| v.to::<i64>());
        let selected = key == current
            && items
                .as_ref()
                .is_none_or(|items| items.get("held").stringify().is_empty());
        rows.push(&vdict!{
            "key" => number.to_string(), "icon" => &icon(hud, &id), "name" => title, "text" => line,
            "selected" => selected, "low" => capacity > 0 && magazine as f64 <= capacity as f64 * 0.25
        }.to_variant());
    }
    kit(hud, items.as_ref(), &mut rows);
    rows
}

static BAR: crate::stock::Stock = crate::stock::Stock::new(
    "gs_loadout_bar.gd",
    &["set_slots", "set_weight", "clear_weight"],
);

fn redraw(widget: &Obj) {
    if let Ok(mut control) = widget.clone().try_cast::<godot::classes::Control>() {
        control.queue_redraw();
    }
}

fn set_slots(bar: &mut Obj, rows: VarArray) {
    if !BAR.extends(bar) || BAR.own(bar) & 1 != 0 {
        bar.call("set_slots", vslice![rows]);
    } else if bar.get("_slots") != rows.to_variant() {
        bar.get("_lift").to::<Array<f64>>().resize(rows.len(), 0.);
        bar.set("_slots", &rows.to_variant());
        redraw(bar);
    }
}

fn weight(hud: &Obj, bar: &mut Obj, me: &Obj) {
    let state = crate::zz_asks::dict(hud, "_weight_state");
    if !state.get("on").is_some_and(|v| v.booleanize()) || !player::is_alive(me) {
        if flag(bar, "_weight_on") {
            if BAR.extends(bar) && BAR.own(bar) & 4 == 0 {
                bar.set("_weight_on", &false.to_variant());
                redraw(bar);
            } else {
                bar.call("clear_weight", &[]);
            }
        }
        return;
    }
    let get = |key: &str, default: f64| {
        state
            .get(key)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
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
        if BAR.extends(bar) && BAR.own(bar) & 2 == 0 {
            bar.set("_weight_on", &true.to_variant());
            bar.set("_carried", &carried.to_variant());
            bar.set("_limit", &limit.to_variant());
            bar.set("_pack", &pack.to_variant());
            bar.set("_pack_max", &maximum.to_variant());
            redraw(bar);
        } else {
            bar.call("set_weight", vslice![carried, limit, pack, maximum]);
        }
    }
}

fn mode_rows(widget: &mut Obj, offered: Array<StringName>, selected: StringName) {
    static MODES: crate::stock::Stock =
        crate::stock::Stock::new("gs_fire_mode_indicator.gd", &["show_modes", "clear"]);
    if !MODES.extends(widget) || MODES.own(widget) != 0 {
        if offered.is_empty() {
            widget.call("clear", &[]);
        } else {
            widget.call("show_modes", vslice![offered, selected]);
        }
        return;
    }
    let mut available = Array::<StringName>::new();
    for id in [1, 0, 2] {
        let name = mode(id);
        if offered.contains(&name) {
            available.push(&name);
        }
    }
    if widget.get("available") != available.to_variant()
        || widget.get("active") != selected.to_variant()
    {
        widget.set("available", &available.to_variant());
        widget.set("active", &selected.to_variant());
        redraw(widget);
    }
}

fn ammo_row(
    widget: &mut Obj,
    title: GString,
    magazine: i64,
    reserve: i64,
    low: bool,
    infinite: bool,
) {
    static AMMO: crate::stock::Stock =
        crate::stock::Stock::new("gs_ammo_counter.gd", &["show_ammo", "clear"]);
    if !AMMO.extends(widget) || AMMO.own(widget) != 0 {
        if title.is_empty() {
            widget.call("clear", &[]);
        } else {
            widget.call(
                "show_ammo",
                vslice![title, magazine, reserve, low, infinite],
            );
        }
        return;
    }
    widget.set("weapon_name", &title.to_variant());
    widget.set("magazine", &magazine.to_variant());
    widget.set("reserve", &reserve.to_variant());
    widget.set("low", &low.to_variant());
    widget.set("infinite", &infinite.to_variant());
    redraw(widget);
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
            ammo_row(&mut ammo, GString::new(), -1, -1, false, false);
        }
        if !crate::zz_asks::list(&modes, "available").is_empty() {
            mode_rows(&mut modes, Array::new(), StringName::default());
        }
        if int(hud, "_loadout_sig") != 0 {
            set_slots(&mut bar, VarArray::new());
            hud.set("_loadout_sig", &0i64.to_variant());
        }
        return;
    };
    let Some(def) = obj(&slot, "def") else { return };
    let sig = signature(hud, &a, me) as i64;
    if sig != int(hud, "_loadout_sig") {
        hud.set("_loadout_sig", &sig.to_variant());
        let builder = hud.get("_build_loadout_rows").to::<Callable>();
        let rows = if builder.method_name() == Some(StringName::from("_rows_for_loadout")) {
            loadout(hud, &a)
        } else {
            builder.call(vslice![a]).to::<VarArray>()
        };
        set_slots(&mut bar, rows);
    }
    let offered = turn::fire_modes_available(&a)
        .iter_shared()
        .map(mode)
        .collect::<Array<StringName>>();
    let selected = mode(turn::fire_mode(&a));
    if modes.get("active") != selected.to_variant() || hud.get("_offered") != offered.to_variant() {
        hud.set("_offered", &offered.to_variant());
        mode_rows(&mut modes, offered, selected);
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
        ammo_row(&mut ammo, title, magazine, reserve, low, infinite);
    }
}
