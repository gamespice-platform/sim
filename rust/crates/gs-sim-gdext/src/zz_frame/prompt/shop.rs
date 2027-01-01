//! The trader's item states and redraw signature. A stable signature keeps
//! the same card alive from mouse press through release.
use super::{GSSimZzFrame, Obj, flag, int, num, obj};
use crate::stock::Stock;
use godot::prelude::*;

static CLIENT: Stock = Stock::new("zz_client.gd", &["_shop_item_state"]);
mod cards;
static MENU: Stock = Stock::new("zz_shop_menu.gd", &["refresh", "open"]);
static FITTING: Stock = Stock::new(
    "zz_client_fitting.gd",
    &[
        "close_shop",
        "_near_trader",
        "_chat_shown",
        "_suspend_input",
    ],
);
static ACTION: Stock = Stock::new("zz_client.gd", &["open_shop"]);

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
        return use_items.call(method, vslice![*player]).booleanize();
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
    callback.call(vslice![*item]).stringify()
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
            let text = state(menu, &item);
            states.push(&text);
        }
    }
    varray![
        items.to_variant().hash_u32() as i64,
        int(menu, "money"),
        &category,
        &states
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
        if signature(menu) != int(menu, "_signature") {
            cards::rebuild(menu);
        }
    }
}

fn near(client: &mut Obj) -> bool {
    if FITTING.own(client) & 2 != 0 {
        return client.call("_near_trader", &[]).booleanize();
    }
    client
        .get("_frame")
        .try_to::<Gd<GSSimZzFrame>>()
        .ok()
        .is_some_and(|frame| frame.bind().near_trader(client.clone().cast(), true))
}

fn receive(client: &mut Obj, json: &GString) {
    let state: VarDictionary = godot::classes::Json::parse_string(json)
        .try_to()
        .unwrap_or_default();
    client.set("shop_state", &state.to_variant());
    if let Some(menu) = obj(client, "_shop_menu") {
        cards::warm(&menu, &items(&state));
    }
    follow(client);
}

fn items(state: &VarDictionary) -> Variant {
    state
        .get("items")
        .unwrap_or_else(|| VarArray::new().to_variant())
}

pub(super) fn follow(client: &mut Obj) {
    let Some(mut menu) = obj(client, "_shop_menu").filter(|menu| flag(menu, "visible")) else {
        return;
    };
    let state: VarDictionary = client.get("shop_state").try_to().unwrap_or_default();
    if !near(client) {
        if !state.get("open").is_some_and(|v| v.booleanize())
            && let Some(message) = state
                .get("closed_message")
                .filter(|v| !v.stringify().is_empty())
            && let Some(mut game) = obj(client, "game")
        {
            game.emit_signal("notice", vslice![message]);
        }
        close(client);
    } else if let Some(player) = obj(client, "player") {
        refresh(&mut menu, items(&state), int(&player, "points"));
    }
}

pub(crate) fn suspend(client: &mut Obj, held: bool) {
    if FITTING.own(client) & 8 != 0 {
        client.call("_suspend_input", vslice![held]);
    } else {
        if held {
            client.set("_aiming", &false.to_variant());
        }
        for mut sampler in [
            obj(client, "_sampler"),
            obj(client, "player").and_then(|p| obj(&p, "sampler")),
        ]
        .into_iter()
        .flatten()
        {
            sampler.set("suspended", &held.to_variant());
        }
    }
}

pub(crate) fn chat(client: &mut Obj, visible: bool) {
    if FITTING.own(client) & 4 != 0 {
        client.call("_chat_shown", vslice![visible]);
    } else if let Some(mut window) = obj(client, "chat").and_then(|chat| obj(&chat, "window")) {
        window.set("visible", &visible.to_variant());
    }
}

pub(crate) fn bestiary(client: &mut Obj, open: bool) {
    static CLIENT: Stock = Stock::new(
        "zz_client_fitting.gd",
        &[
            "open_bestiary",
            "close_bestiary",
            "is_bestiary_open",
            "is_shop_open",
        ],
    );
    static MENU: Stock = Stock::new("zz_bestiary_menu.gd", &["open", "close", "is_open"]);
    let Some(mut menu) = obj(client, "_bestiary_menu") else {
        return;
    };
    let visible = if CLIENT.own(client) & 4 != 0 {
        client.call("is_bestiary_open", &[]).booleanize()
    } else if MENU.own(&menu) & 4 != 0 {
        menu.call("is_open", &[]).booleanize()
    } else {
        flag(&menu, "visible")
    };
    if open == visible {
        return;
    }
    if !CLIENT.extends(client) || CLIENT.own(client) & (if open { 1 } else { 2 }) != 0 {
        client.call(
            if open {
                "open_bestiary"
            } else {
                "close_bestiary"
            },
            &[],
        );
        return;
    }
    if open {
        let shop = if CLIENT.own(client) & 8 != 0 {
            client.call("is_shop_open", &[]).booleanize()
        } else {
            obj(client, "_shop_menu").is_some_and(|shop| flag(&shop, "visible"))
        };
        if shop {
            return;
        }
        for name in ["_using", "_firing", "_aiming"] {
            client.set(name, &false.to_variant());
        }
        suspend(client, true);
        if let Some(mut platform) = obj(client, "platform") {
            crate::game_frame::pointer::hold(&mut platform, "bestiary", true);
        }
        chat(client, false);
        menu.call("open", &[]);
    } else {
        if MENU.own(&menu) & 2 != 0 {
            menu.call("close", &[]);
        } else {
            menu.set("visible", &false.to_variant());
        }
        chat(client, true);
        suspend(client, false);
        if let Some(mut platform) = obj(client, "platform") {
            crate::game_frame::pointer::hold(&mut platform, "bestiary", false);
        }
    }
}

pub(crate) fn open(client: &mut Obj) {
    if !ACTION.extends(client) || ACTION.own(client) != 0 {
        client.call("open_shop", &[]);
    } else {
        show(client);
    }
}

fn show(client: &mut Obj) {
    let Some(mut menu) = obj(client, "_shop_menu") else {
        return;
    };
    if !near(client) {
        return;
    }
    let Some(player) = obj(client, "player") else {
        return;
    };
    for key in ["_using", "_firing", "_aiming"] {
        client.set(key, &false.to_variant());
    }
    suspend(client, true);
    if let Some(mut platform) = obj(client, "platform") {
        crate::game_frame::pointer::hold(&mut platform, "shop", true);
    }
    chat(client, false);
    let state: VarDictionary = client.get("shop_state").try_to().unwrap_or_default();
    let callback = client.callable("_shop_item_state");
    if !MENU.extends(&menu) || MENU.own(&menu) & 2 != 0 {
        menu.call(
            "open",
            vslice![items(&state), int(&player, "points"), callback],
        );
    } else {
        GSSimZzFrame::open_trader(menu, items(&state), int(&player, "points"), callback);
    }
}

pub(crate) fn close(client: &mut Obj) {
    if !FITTING.extends(client) || FITTING.own(client) & 1 != 0 {
        client.call("close_shop", &[]);
    } else {
        hide(client);
    }
}

fn hide(client: &mut Obj) {
    let Some(mut menu) = obj(client, "_shop_menu").filter(|menu| flag(menu, "visible")) else {
        return;
    };
    menu.set("visible", &false.to_variant());
    chat(client, true);
    suspend(client, false);
    if let Some(mut platform) = obj(client, "platform") {
        crate::game_frame::pointer::hold(&mut platform, "shop", false);
    }
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn show_bestiary(mut client: Obj, open: bool) {
        let hook = if open {
            "open_bestiary"
        } else {
            "close_bestiary"
        };
        let _entered = crate::stock::entered(&client, hook);
        bestiary(&mut client, open);
    }
    #[func]
    fn suspend_input(held: bool, mut client: Obj) {
        suspend(&mut client, held);
    }

    #[func]
    fn shop_item(client: Obj, item: VarDictionary) -> GString {
        GString::from(status(&client, &item))
    }

    #[func]
    fn open_trader(mut menu: Obj, items: Variant, money: i64, state_fn: Callable) {
        menu.set("items", &items);
        menu.set("money", &money.to_variant());
        menu.set("state_fn", &state_fn.to_variant());
        menu.set("visible", &true.to_variant());
        menu.clone()
            .cast::<godot::classes::CanvasItem>()
            .move_to_front();
        cards::rebuild(&mut menu);
        cards::focus(&menu);
    }

    #[func]
    fn refresh_trader(mut menu: Obj, items: Variant, money: i64) {
        menu.set("items", &items);
        menu.set("money", &money.to_variant());
        if flag(&menu, "visible") && signature(&mut menu) != int(&menu, "_signature") {
            cards::rebuild(&mut menu);
        }
    }

    #[func]
    fn buy_selected(mut menu: Obj) {
        let id = menu.get("selected").stringify();
        if !id.is_empty() {
            menu.emit_signal("buy_requested", vslice![id]);
        }
    }

    #[func]
    fn shop_received(json: GString, mut client: Obj) {
        receive(&mut client, &json);
    }

    #[func]
    fn shop_changed(mut client: Obj) {
        let Some(mut shop) = obj(&client, "game").and_then(|g| obj(&g, "shop")) else {
            return;
        };
        #[cfg(feature = "figure")]
        let json = crate::zz::loot::shop::state(&mut shop);
        #[cfg(not(feature = "figure"))]
        let json = shop.call("state_json", &[]).stringify();
        receive(&mut client, &json);
    }

    #[func]
    fn buy_item(id: GString, mut client: Obj) {
        if let Some(bridge) = obj(&client, "bridge").filter(|_| !flag(&client, "_offline")) {
            crate::zz_ticks::net::ask_item(bridge, &id, None, false);
        } else if let (Some(mut shop), Some(mut player)) = (
            obj(&client, "game").and_then(|g| obj(&g, "shop")),
            obj(&client, "player"),
        ) {
            #[cfg(feature = "figure")]
            crate::zz::loot::shop::buy(&mut shop, &mut player, &id);
            #[cfg(not(feature = "figure"))]
            shop.call("buy", vslice![player, id]);
            follow(&mut client);
        }
    }

    #[func]
    fn show_trader(mut client: Obj) {
        show(&mut client);
    }

    #[func]
    fn hide_trader(mut client: Obj) {
        hide(&mut client);
    }
}
