//! The trader's item states and redraw signature. A stable signature keeps
//! the same card alive from mouse press through release.
use super::{GSSimZzFrame, Obj, flag, int, num, obj};
use crate::stock::Stock;
use godot::prelude::*;

static CLIENT: Stock = Stock::new("zz_client.gd", &["_shop_item_state"]);
static MENU: Stock = Stock::new(
    "zz_shop_menu.gd",
    &["refresh", "_current_signature", "_state_of"],
);

fn definition(client: &Obj, id: &StringName) -> Option<Obj> {
    let mut script = client.get_script()?;
    loop {
        if let Some(value) = script.get_script_constant_map().get("ZzWeapons") {
            let mut weapons = value.try_to::<Obj>().ok()?;
            if crate::zz_asks::dict(&weapons, "_by_id").is_empty() {
                weapons.call("all_defs", &[]);
            }
            return crate::zz_asks::dict(&weapons, "_by_id")
                .get(id)?
                .try_to()
                .ok();
        }
        script = script.get_base_script()?;
    }
}

fn full(game: &Obj, player: &Obj, kit: bool) -> bool {
    let Some(mut use_items) = obj(game, "consumables") else {
        return false;
    };
    let (method, field, limit) = if kit {
        ("medkits_full", "medkits", "medkit_max")
    } else {
        ("pills_full", "pills", "pills_max")
    };
    if crate::zz_own::says_again(&use_items, &["medkits_full", "pills_full"]) {
        return use_items.call(method, vslice![player]).booleanize();
    }
    let cap = int(&use_items, limit);
    cap > 0 && int(player, field) >= cap
}

fn status(client: &Obj, item: &VarDictionary) -> &'static str {
    let (Some(game), Some(player)) = (obj(client, "game"), obj(client, "player")) else {
        return "";
    };
    let text = |field| item.get(field).map_or_else(GString::new, |v| v.stringify());
    let id = text("id").to_string();
    match id.as_str() {
        "medkit" | "pills" => {
            return if full(&game, &player, id == "medkit") {
                "Carrying"
            } else {
                ""
            };
        }
        "heal" | "armour" => {
            let Some(health) = obj(&player, "health") else {
                return "";
            };
            let (value, cap) = if id == "heal" {
                ("health", "max_health")
            } else {
                ("armour", "max_armour")
            };
            return if num(&health, value) >= num(&health, cap) {
                "Full"
            } else {
                ""
            };
        }
        _ if id.starts_with("box:") => {
            return if obj(&game, "config").is_some_and(|config| {
                crate::zz_asks::list(&player, "carried").len() as i64 >= int(&config, "box_carry")
            }) {
                "Hands full"
            } else {
                ""
            };
        }
        _ => {}
    }
    let weapon = StringName::from(&text("w"));
    if weapon.is_empty() {
        return "";
    }
    let Some(mut def) = definition(client, &weapon) else {
        return "";
    };
    let Some(mut arsenal) = obj(&player, "view_rig")
        .or_else(|| obj(&player, "weapons"))
        .and_then(|rig| obj(&rig, "arsenal"))
    else {
        return "";
    };
    let owned = crate::gs_weapon::inventory::carries(&mut arsenal, &weapon);
    if id.starts_with("mag:") || id.starts_with("refill:") {
        if !owned {
            return "Not carried";
        }
        let reserve =
            crate::held_slot::reserve(&arsenal, &def.get("ammo_type")).unwrap_or_default();
        let cap = if crate::zz_own::says_again(&def, &["reserve_cap"]) {
            def.call("reserve_cap", &[]).to::<i64>()
        } else if int(&def, "reserve_max") > 0 {
            int(&def, "reserve_max")
        } else {
            int(&def, "reserve")
        };
        return if reserve >= cap { "Full" } else { "" };
    }
    if owned && text("cat") != "grenades" {
        "Owned"
    } else {
        ""
    }
}

fn state(menu: &Obj, item: &VarDictionary) -> GString {
    let callback = menu.get("state_fn").to::<Callable>();
    if !callback.is_valid() || item.is_empty() {
        return GString::new();
    }
    if callback.method_name() == Some(StringName::from("_shop_item_state"))
        && let Some(client) = callback.object()
        && CLIENT.extends(&client)
        && CLIENT.own(&client) == 0
    {
        return GString::from(status(&client, item));
    }
    callback.call(vslice![item]).stringify()
}

fn signature(menu: &mut Obj) -> i64 {
    let items = crate::zz_asks::list(menu, "items");
    let category = menu.get("category").stringify();
    let mut states = Array::<GString>::new();
    for value in items.iter_shared() {
        let Ok(item) = value.try_to::<VarDictionary>() else {
            continue;
        };
        if item.get("cat").map_or_else(GString::new, |v| v.stringify()) == category {
            let text = if MENU.own(menu) & 4 != 0 {
                menu.call("_state_of", vslice![item]).stringify()
            } else {
                state(menu, &item)
            };
            states.push(&text);
        }
    }
    varray![
        items.to_variant().hash_u32() as i64,
        int(menu, "money"),
        category,
        states
    ]
    .to_variant()
    .hash_u32() as i64
}

pub(super) fn refresh(menu: &mut Obj, items: Variant, money: i64) {
    if !MENU.extends(menu) || MENU.own(menu) & 1 != 0 {
        menu.call("refresh", vslice![items, money]);
        return;
    }
    menu.set("items", &items);
    menu.set("money", &money.to_variant());
    if flag(menu, "visible") {
        let sig = if MENU.own(menu) & 2 != 0 {
            menu.call("_current_signature", &[]).to::<i64>()
        } else {
            signature(menu)
        };
        if sig != int(menu, "_signature") {
            menu.call("_rebuild", &[]);
        }
    }
}

#[godot_api]
impl GSSimZzFrame {
    #[func]
    fn shop_item(client: Obj, item: VarDictionary) -> GString {
        GString::from(status(&client, &item))
    }

    #[func]
    fn shop_state(menu: Obj, item: VarDictionary) -> GString {
        state(&menu, &item)
    }

    #[func]
    fn shop_signature(mut menu: Obj) -> i64 {
        signature(&mut menu)
    }
}
