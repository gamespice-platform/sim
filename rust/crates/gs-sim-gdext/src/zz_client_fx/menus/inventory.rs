//! The inventory timer only redraws when the owner, fit or display order
//! changed. Its live preview and the HUD sample the same carried slots.
use super::GSSimZzInventoryPreviewNode;
mod draw;
pub(crate) mod fits;
mod slots;
use crate::{
    game_frame::{num, obj},
    gs_weapon::{carry, fitting},
    stock::Stock,
    zz_asks::{dict, is_spectating},
    zz_tick::{Obj, as_obj, flag, int, rows},
};
use godot::classes::{Node, Script, Timer};
use godot::prelude::*;

static CLIENT: Stock = Stock::new(
    "zz_client_fitting.gd",
    &["_inventory_state", "_fitting_of", "_saved_fittings"],
);
static MENU: Stock = Stock::new("zz_inventory_menu.gd", &["refresh", "_guns", "_rebuild"]);
static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal_state.gd",
    &["current", "current_slot", "slots", "weapons_in"],
);
static CARRY: Stock = Stock::new("zz_carry.gd", &["state_json", "loaded", "describe_kits"]);
static RULES: Stock = Stock::new(
    "gs_weapon_carry.gd",
    &["weight_of", "speed_scale", "max_backpack_tier"],
);
static FIT: Stock = Stock::new("gs_weapon_fitting.gd", &["key"]);

fn slot(arsenal: &mut Obj) -> Option<Obj> {
    if ARSENAL.own(arsenal) & 1 != 0 {
        return as_obj(&arsenal.call("current", &[]));
    }
    dict(arsenal, "_slots")
        .get(int(arsenal, "_current"))
        .and_then(|v| as_obj(&v))
}

fn weapons(client: &Obj) -> Option<Obj> {
    let mut script = client.get_script();
    while let Some(layer) = script {
        if let Some(class) = layer
            .get_script_constant_map()
            .get("ZzWeapons")
            .and_then(|v| as_obj(&v))
        {
            return Some(class);
        }
        script = layer.get_base_script();
    }
    None
}

fn catalogue(weapons: &Obj) -> Option<Obj> {
    let class = weapons.clone().try_cast::<Script>().ok()?;
    let mut packs = as_obj(&class.get_script_constant_map().get("ZzPackList")?)?;
    obj(&packs, "_attachments").or_else(|| as_obj(&packs.call("attachment_catalogue", &[])))
}

fn fit(client: &mut Obj, id: &StringName, code: i64) -> Option<Obj> {
    if CLIENT.own(client) & 2 != 0 {
        return as_obj(&client.call("_fitting_of", vslice![*id, code]));
    }
    if !flag(client, "_fittings_read") || CLIENT.own(client) & 4 != 0 {
        fits::saved(client);
    }
    if let Some(saved) = dict(client, "_fittings")
        .get(&id.to_variant())
        .and_then(|v| as_obj(&v))
    {
        return Some(saved);
    }
    let weapons = weapons(client)?;
    let def = dict(&weapons, "_by_id")
        .get(&id.to_variant())
        .and_then(|v| as_obj(&v))?;
    fitting::decode(&mut catalogue(&weapons)?, &def, code)
}

fn snap(value: f64, step: f64) -> f64 {
    (value / step).round() * step
}

fn carried(client: &Obj, game: &Obj, player: &Obj, arsenal: &mut Obj) -> VarDictionary {
    let Some(mut layer) = obj(game, "carry") else {
        return VarDictionary::new();
    };
    if CARRY.own(&layer) != 0 || ARSENAL.own(arsenal) & 12 != 0 {
        let json = layer.call("state_json", vslice![*player]).stringify();
        return godot::classes::Json::parse_string(&json)
            .try_to()
            .unwrap_or_default();
    }
    let Some(mut rules) = obj(&layer, "carry") else {
        return VarDictionary::new();
    };
    let enabled = flag(&rules, "enabled");
    let mut inventory = VarArray::new();
    let mut slots = VarDictionary::new();
    let mut catalogue = weapons(client).and_then(|class| catalogue(&class));
    let mut items = Vec::new();
    carry::visit(arsenal, |number, slot| items.push((number, slot)));
    items.sort_by_key(|(number, _)| *number);
    let mut factor = num(&rules, "multiplier");
    for value in dict(&rules, "_mods").values_array().iter_shared() {
        let row = crate::any_dict::element(&value);
        factor *= row.at("weight").to::<f64>();
    }
    for (number, slot) in items {
        let Some(def) = obj(&slot, "def") else {
            continue;
        };
        let id = def.get("id").stringify();
        let key = number.to_string();
        let mut ids = slots
            .get(key.as_str())
            .map(|v| v.to::<VarArray>())
            .unwrap_or_default();
        ids.push(&id.to_variant());
        slots.set(key, &ids);
        let code = match (catalogue.as_mut(), obj(&slot, "fitting")) {
            (Some(catalogue), Some(mut fit)) => fitting::encode(catalogue, &def, &mut fit),
            _ => 0,
        };
        let mut weight = num(&def, "weight");
        if enabled {
            if RULES.own(&rules) & 1 != 0 {
                weight = rules.call("weight_of", vslice![def]).to();
            } else {
                weight *= factor;
            }
        }
        inventory.push(&varray![&id, number, snap(weight, 0.01), code].to_variant());
    }
    let mut kits = VarDictionary::new();
    let mut weight = carry::weight(arsenal);
    if let Some(kit) = obj(&layer, "kits") {
        for (item, count, field) in [
            ("medkit", "medkits", "weight_medkit"),
            ("pills", "pills", "weight_pills"),
        ] {
            let value = num(&kit, field);
            kits.set(item, value);
            weight += int(player, count) as f64 * value.max(0.);
        }
    }
    let mut out = vdict! {"on"=>enabled,"guns"=>&inventory,"iw"=>&kits};
    if !enabled {
        return out;
    }
    let limit = carry::capacity(arsenal);
    let scale = if RULES.own(&rules) & 2 != 0 {
        rules.call("speed_scale", vslice![weight, limit]).to()
    } else if int(&rules, "over_limit") != 0 || weight <= limit || weight <= 0. {
        1.
    } else {
        (1. - (weight - limit) / weight.max(0.001))
            .clamp(num(&rules, "slow_floor").clamp(0.05, 1.), 1.)
    };
    let max = if RULES.own(&rules) & 4 != 0 {
        rules.call("max_backpack_tier", &[]).to()
    } else {
        rules.get("backpack_tiers").to::<PackedFloat32Array>().len() as i64
    };
    out.set("w", snap(weight, 0.1));
    out.set("l", snap(limit, 0.1));
    out.set("tier", int(arsenal, "backpack_tier"));
    out.set("max", max);
    out.set("scale", snap(scale, 0.01));
    out.set(
        "cur",
        if ARSENAL.own(arsenal) & 2 != 0 {
            arsenal.call("current_slot", &[]).to()
        } else {
            int(arsenal, "_current")
        },
    );
    out.set("slots", &slots);
    out
}

fn state(client: &mut Obj) -> VarDictionary {
    if CLIENT.own(client) & 1 != 0 {
        return client.call("_inventory_state", &[]).to();
    }
    let (Some(game), Some(player), Some(mut arsenal), Some(items)) = (
        obj(client, "game"),
        obj(client, "player"),
        obj(client, "weapons").and_then(|rig| obj(&rig, "arsenal")),
        obj(client, "_items"),
    ) else {
        return VarDictionary::new();
    };
    if is_spectating(client) {
        return VarDictionary::new();
    }
    let mut out = if flag(client, "_offline") || obj(client, "bridge").is_none() {
        carried(client, &game, &player, &mut arsenal)
    } else {
        crate::any_dict::read(dict(client, "_carry_state")).duplicate_shallow()
    };
    let held = items.get("held").stringify();
    let id = if !held.is_empty() {
        held
    } else {
        slot(&mut arsenal)
            .and_then(|slot| obj(&slot, "def"))
            .map_or_else(GString::new, |def| def.get("id").stringify())
    };
    out.set("held", &id);
    out.set(
        "counts",
        &vdict! {"medkit"=>int(&player,"medkits"),"pills"=>int(&player,"pills")},
    );
    for field in ["assigned", "moved"] {
        out.set(
            field,
            &crate::any_dict::read(dict(&items, field)).duplicate_shallow(),
        );
    }
    out
}

fn display(menu: &mut Obj, open: bool) {
    static PANEL: Stock = Stock::new("zz_inventory_menu.gd", &["open", "close"]);
    static PREVIEW: Stock = Stock::new("zz_inventory_preview.gd", &["set_live"]);
    if !PANEL.extends(menu) || PANEL.own(menu) & (if open { 1 } else { 2 }) != 0 {
        menu.call(if open { "open" } else { "close" }, &[]);
        return;
    }
    if open {
        GSSimZzInventoryPreviewNode::load_order(menu.clone());
    }
    menu.set("visible", &open.to_variant());
    if open {
        menu.clone()
            .cast::<godot::classes::CanvasItem>()
            .move_to_front();
        menu.set("_signature", &0i64.to_variant());
    } else if let Some(mut popup) = obj(menu, "_popup") {
        popup.set("visible", &false.to_variant());
    }
    let mut timer = menu.get("_timer").to::<Gd<Timer>>();
    if !open {
        timer.stop();
    }
    if let Some(mut preview) = obj(menu, "_preview") {
        if !PREVIEW.extends(&preview) || PREVIEW.own(&preview) != 0 {
            preview.call("set_live", vslice![open]);
        } else {
            preview.set("_live", &open.to_variant());
            for key in ["_avatar_view", "_gun_view"] {
                if let Some(mut view) = obj(&preview, key) {
                    view.set(
                        "render_target_update_mode",
                        &(if open { 4i64 } else { 0 }).to_variant(),
                    );
                    view.set("process_mode", &(if open { 3i64 } else { 4 }).to_variant());
                }
            }
            preview.cast::<godot::classes::Node>().set_process(open);
        }
    }
    if open {
        timer.start();
        refresh(menu);
    }
}

pub(crate) fn refresh(menu: &mut Obj) {
    if MENU.own(menu) & 1 != 0 {
        menu.call("refresh", &[]);
        return;
    }
    if !flag(menu, "visible") {
        return;
    }
    let Ok(source) = menu.get("state_fn").try_to::<Callable>() else {
        return;
    };
    if !source.is_valid() {
        return;
    }
    let dragging = menu
        .clone()
        .try_cast::<Node>()
        .ok()
        .filter(|node| node.is_inside_tree())
        .and_then(|node| node.get_viewport())
        .is_some_and(|viewport| viewport.gui_is_dragging());
    if dragging {
        return;
    }
    let client = source.object().filter(|client| {
        source.get_bound_arguments_count() == 0
            && source
                .method_name()
                .is_some_and(|name| name == "_inventory_state")
            && CLIENT.extends(client)
    });
    let view = if let Some(mut client) = client {
        state(&mut client)
    } else {
        source.call(&[]).try_to().unwrap_or_default()
    };
    menu.set("_state", &view.to_variant());
    if view.is_empty() {
        menu.emit_signal("close_requested", &[]);
        return;
    }
    let guns = if MENU.own(menu) & 2 != 0 {
        rows(&menu.call("_guns", &[]))
    } else {
        rows(&view.get("guns").unwrap_or_default())
    };
    let callback = menu.get("fitting_fn").to::<Callable>();
    let owner = callback.object().filter(|client| {
        callback.get_bound_arguments_count() == 0
            && callback
                .method_name()
                .is_some_and(|name| name == "_fitting_of")
            && CLIENT.extends(client)
    });
    let mut fits = Array::<GString>::new();
    for gun in guns {
        let row = rows(&gun);
        if row.len() < 4 {
            continue;
        }
        let id = StringName::from(&row[0].stringify());
        let code = row[3].to::<i64>();
        let fit = if let Some(mut client) = owner.clone() {
            fit(&mut client, &id, code)
        } else {
            as_obj(&callback.call(vslice![id, code]))
        };
        let key = fit.map_or_else(GString::new, |mut fit| {
            if !FIT.extends(&fit) || FIT.own(&fit) != 0 {
                fit.call("key", &[]).to()
            } else {
                fitting::key(&fit)
            }
        });
        fits.push(&key);
    }
    let signature = godot::global::hash(
        &varray![&view, &fits, &menu.get("_selected"), &menu.get("_order")].to_variant(),
    );
    if int(menu, "_signature") == signature {
        return;
    }
    menu.set("_signature", &signature.to_variant());
    if MENU.own(menu) & 4 != 0 {
        menu.call("_rebuild", &[]);
    } else {
        draw::rebuild(menu, &view);
    }
}

pub(super) fn input(mut menu: Gd<godot::classes::Control>, event: Gd<godot::classes::InputEvent>) {
    if !menu.is_visible_in_tree() || !event.is_pressed() || event.is_echo() {
        return;
    }
    let close =
        event.is_action_pressed("ui_cancel") || event.is_action_pressed("gs_menu_weapon_attach");
    if close {
        menu.emit_signal("close_requested", &[]);
    } else {
        let Ok(key) = event.try_cast::<godot::classes::InputEventKey>() else {
            return;
        };
        let number = key.get_physical_keycode().ord() as i64 - 48;
        let selected = menu.get("_selected").to::<StringName>();
        if !(5..=9).contains(&number)
            || !matches!(selected.to_string().as_str(), "medkit" | "pills")
        {
            return;
        }
        static BIND: Stock = Stock::new("zz_inventory_menu.gd", &["_assign"]);
        if BIND.own(&menu) != 0 {
            menu.call("_assign", vslice![selected, number]);
        } else {
            menu.emit_signal("assign_requested", vslice![selected, number]);
            menu.set("_signature", &0i64.to_variant());
            refresh(&mut menu.clone().upcast());
        }
    }
    if let Some(mut viewport) = menu.get_viewport() {
        viewport.set_input_as_handled();
    }
}

#[godot_api(secondary)]
impl GSSimZzInventoryPreviewNode {
    #[func(gd_self)]
    fn bind_refresh(mut this: Gd<Self>, mut timer: Gd<Timer>, menu: Obj) {
        this.bind_mut().menu = menu.clone().try_cast().ok();
        timer.connect(
            "timeout",
            &this.callable("refresh_menu").bindv(&varray![&menu]),
        );
    }
    #[func(gd_self)]
    fn refresh_menu(_this: Gd<Self>, mut menu: Obj) {
        let _entered = crate::stock::entered(&menu, "refresh");
        refresh(&mut menu)
    }
    #[func]
    fn inventory_state(mut client: Obj) -> VarDictionary {
        let _entered = crate::stock::entered(&client, "_inventory_state");
        state(&mut client)
    }
    #[func]
    fn inventory_fit(mut client: Obj, id: StringName, code: i64) -> Option<Obj> {
        let _entered = crate::stock::entered(&client, "_fitting_of");
        fit(&mut client, &id, code)
    }
}
