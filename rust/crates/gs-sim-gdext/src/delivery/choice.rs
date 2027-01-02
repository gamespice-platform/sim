//! The prompt, client use key and server use action share the same proximity rules.
use super::nodes::GSSimDeliveryClientNode;
use super::nodes::GSSimDeliveryNode;
use super::{
    game::{dict, int},
    input, stand_in,
};
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{builtin::AnyArray, prelude::*};
type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "dd_game.gd",
    &[
        "use_choice",
        "_beside",
        "gate_at",
        "route_pay",
        "mountain_name",
        "map_doc",
    ],
);
static LOT: Stock = Stock::new("dd_lot.gd", &["seller_near", "contains"]);
static GATE: Stock = Stock::new("dd_gate.gd", &["at_gate"]);
static CLIENT: Stock = Stock::new(
    "dd_client.gd",
    &["use_choice", "_where_on_foot", "use_prompt", "use_action"],
);
static BANK: Stock = Stock::new("dd_bank.gd", &["money", "owns", "account"]);
static TRUCKS: Stock = Stock::new("dd_trucks.gd", &["get_truck"]);
static CARGO: Stock = Stock::new("dd_cargo.gd", &["get_load"]);

pub(super) fn position(node: &Obj) -> Vector3 {
    node.clone().cast::<Node3D>().get_global_position()
}
fn local(node: &Obj, p: Vector3) -> Vector3 {
    node.clone().cast::<Node3D>().to_local(p)
}
fn number(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = if value < 0 {
        "-".to_owned()
    } else {
        String::new()
    };
    for (i, c) in digits.char_indices() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
/// A count from a catalogue, an account or the wire: JSON hands whole numbers over as floats.
fn whole(value: &Variant) -> i64 {
    crate::game_frame::float(value) as i64
}
fn record(table: &Obj, key: &str, id: &Variant) -> VarDictionary {
    dict(table, key)
        .get(id)
        .and_then(|d| d.try_to().ok())
        .unwrap_or_default()
}
fn name(doc: &VarDictionary, fallback: &str) -> String {
    doc.get("name")
        .map_or_else(|| fallback.to_owned(), |v| v.stringify().to_string())
}
fn offer(action: &str, text: &str) -> VarDictionary {
    vdict! {"action":action,"text":text}
}
fn seller(lot: &mut Obj, point: Vector3) -> StringName {
    if !LOT.extends(lot) || LOT.own(lot) & 1 != 0 {
        return lot.call("seller_near", vslice![point]).to();
    }
    let displays = dict(lot, "displays");
    let mut best = StringName::default();
    let mut nearest = f32::INFINITY;
    for (id, spot) in dict(lot, "sellers").iter_shared() {
        let Some(display) = displays.get(&id) else {
            continue;
        };
        let distance = spot
            .to::<Vector3>()
            .distance_to(point)
            .min(display.to::<Transform3D>().origin.distance_to(point) - 2.5);
        if distance <= 6.0 && distance < nearest {
            nearest = distance;
            best = id.to();
        }
    }
    best
}
pub(super) fn gate(game: &mut Obj, point: Vector3) -> Option<Obj> {
    if GAME.own(game) & 4 != 0 {
        return game.call("gate_at", vslice![point]).try_to().ok();
    }
    for (_, v) in dict(game, "gates").iter_shared() {
        let Ok(mut gate) = v.try_to::<Obj>() else {
            continue;
        };
        let near = if !GATE.extends(&gate) || GATE.own(&gate) != 0 {
            gate.call("at_gate", vslice![point]).booleanize()
        } else {
            let p = local(&gate, point);
            (-1.0..=18.0).contains(&p.z) && p.x.abs() <= 8.0
        };
        if near {
            return Some(gate);
        }
    }
    None
}
fn at_gate(game: &mut Obj, key: &Variant, gate: &Obj) -> VarDictionary {
    let route = gate.get("route_id").to::<StringName>();
    let doc = record(game, "documents", &route.to_variant());
    let title = name(&doc, &route.to_string());
    let level = doc.get("level").map_or(1, |v| whole(&v));
    if !stand_in::unlocked(game, key, &route) {
        return offer(
            "",
            &format!(
                "{title} is closed to you: deliver a level {} route first",
                level - 1
            ),
        );
    }
    let id = doc.get("cargo").map_or_else(
        || StringName::from("crates"),
        |v| StringName::from(&v.stringify()),
    );
    let mut load = VarDictionary::new();
    if let Some(mut cargo) = obj(game, "cargo") {
        load = if !CARGO.extends(&cargo) || CARGO.own(&cargo) != 0 {
            cargo.call("get_load", vslice![id]).to()
        } else {
            dict(&cargo, "loads")
                .get(&id)
                .or_else(|| dict(&cargo, "loads").get(&StringName::from("crates")))
                .map_or_else(VarDictionary::new, |v| v.to())
        };
    }
    let pay = if GAME.own(game) & 8 != 0 {
        game.call("route_pay", vslice![route]).to()
    } else {
        let step = obj(game, "config").map_or(0., |config| num(&config, "level_pay_step"));
        let base = doc.get("pay").map_or(0., |v| crate::game_frame::float(&v));
        let scale = load.get("pay").map_or(1., |v| crate::game_frame::float(&v));
        (base * scale * (1. + step * (level - 1) as f64)).round() as i64
    };
    let mut result = offer(
        "accept",
        &format!(
            "E  Accept the delivery: {title}, {}, from ${}",
            name(&load, "").to_lowercase(),
            number(pay)
        ),
    );
    result.set("route", route.to_string());
    result
}

fn choose(
    game: &mut Obj,
    key: &Variant,
    at: Vector3,
    money: i64,
    owns: impl FnOnce(&StringName) -> bool,
) -> VarDictionary {
    let none = offer("", "");
    let Some(driver) = dict(game, "drivers")
        .get(key)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return none;
    };
    if driver.get("is_bot").booleanize() || obj(&driver, "trip").is_some() {
        return none;
    }
    let truck = obj(&driver, "truck");
    if !driver.get("on_foot").booleanize() {
        let Some(truck) = truck else {
            return none;
        };
        if let Some(gate) = gate(game, position(&truck)) {
            return at_gate(game, key, &gate);
        }
        let limit = obj(game, "config").map_or(0., |c| num(&c, "get_out_speed"));
        if input::forward_speed(&truck).abs() < limit {
            return offer("get_out", "E  Get out");
        }
        return none;
    }
    let here = if at.is_finite() {
        at
    } else {
        driver.get("walk_at").to()
    };
    let parked = truck.filter(|truck| {
        if GAME.own(game) & 2 != 0 {
            return game.call("_beside", vslice![*truck, here]).booleanize();
        }
        let p = local(truck, here);
        p.z.abs() as f64 <= num(truck, "half_length") + 1. && p.x.abs() <= 4.5 && p.y.abs() < 4.
    });
    let id = if let Some(truck) = &parked {
        truck.get("truck_id").to::<StringName>()
    } else {
        obj(game, "lot").map_or_else(StringName::default, |mut lot| seller(&mut lot, here))
    };
    if id.len() == 0 {
        for (_, value) in dict(game, "gates").iter_shared() {
            if let Ok(gate) = value.try_to::<Obj>()
                && position(&gate).distance_to(here) < 30.
            {
                return offer(
                    "",
                    "On foot this is as far as you go: bring a truck to the gate",
                );
            }
        }
        return none;
    }
    let Some(mut trucks) = obj(game, "trucks") else {
        return none;
    };
    let doc = if !TRUCKS.extends(&trucks) || TRUCKS.own(&trucks) != 0 {
        trucks.call("get_truck", vslice![id]).to()
    } else {
        record(&trucks, "trucks", &id.to_variant())
    };
    let label = if parked.is_some() {
        name(&doc, "truck")
    } else {
        name(&doc, &id.to_string())
    };
    let price = doc.get("price").map_or(0, |v| whole(&v));
    let mut choice = if parked.is_some() {
        offer("get_in", &format!("E  Get in your {label}"))
    } else if owns(&id) {
        offer("drive", &format!("E  Drive your {label}"))
    } else if money < price {
        return offer(
            "",
            &format!(
                "The {label} is ${}; you have ${}",
                number(price),
                number(money)
            ),
        );
    } else {
        offer(
            "buy_truck",
            &format!("E  Buy the {label} for ${}", number(price)),
        )
    };
    choice.set("truck", id.to_string());
    choice
}
pub(super) fn account(game: &mut Obj, key: &Variant, at: Vector3) -> VarDictionary {
    let Some(mut bank) = obj(game, "bank") else {
        return offer("", "");
    };
    let data = record(&bank, "accounts", key);
    if data.is_empty() || !BANK.extends(&bank) || BANK.own(&bank) != 0 || GAME.own(game) & 1 != 0 {
        let money = bank.call("money", std::slice::from_ref(key));
        let key_copy = key.clone();
        let owner = Callable::from_fn("delivery_owns", move |args| {
            bank.call("owns", &[key_copy.clone(), (*args[0]).clone()])
        });
        return game
            .call("use_choice", vslice![*key, owner, money, at])
            .to();
    }
    let trucks = data.at("trucks").to::<AnyArray>();
    choose(game, key, at, whole(&data.at("money")), |id| {
        trucks.contains(&id.to_string().to_variant())
    })
}
pub(super) fn client(host: &mut Obj) -> VarDictionary {
    if CLIENT.own(host) & 1 != 0 {
        return host.call("use_choice", &[]).to();
    }
    let Some(mut game) = obj(host, "game") else {
        return offer("", "");
    };
    let me = input::driver(host);
    if super::nodes::on_road(host, &me) {
        return offer("", "");
    }
    let key = host.get("local_key");
    let at = obj(host, "walker")
        .filter(|walker| walker.get("visible").booleanize())
        .map_or(Vector3::INF, |w| position(&w));
    if host.get("_offline").booleanize() {
        return account(&mut game, &key, at);
    }
    let view = obj(host, "bridge")
        .and_then(|b| b.get("garage_view").try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let money = view.get("money").map_or(0, |v| whole(&v));
    let trucks = view
        .get("trucks")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .unwrap_or_else(crate::any_dict::no_array);
    choose(&mut game, &key, at, money, |id| {
        trucks.iter_shared().any(|v| {
            let row = v.to::<VarDictionary>();
            row.get("owned").is_some_and(|o| o.booleanize())
                && row.at("id").stringify().to_string() == id.to_string()
        })
    })
}
pub(super) fn prompt(host: &mut Obj) -> GString {
    if CLIENT.own(host) & 4 != 0 {
        return host.call("use_prompt", &[]).stringify();
    }
    client(host).at("text").stringify()
}
fn on_lot(lot: &mut Obj, point: Vector3) -> bool {
    if !LOT.extends(lot) || LOT.own(lot) & 2 != 0 {
        return lot.call("contains", vslice![point, 2.]).booleanize();
    }
    let p = local(lot, point);
    p.x.abs() <= 112. && p.z.abs() <= 77.
}
pub(super) fn in_lot(game: &mut Obj, key: &StringName) -> bool {
    static LOT_RULE: Stock = Stock::new("dd_game.gd", &["in_lot"]);
    if LOT_RULE.own(game) != 0 {
        return game.call("in_lot", vslice![*key]).booleanize();
    }
    let (Some(driver), Some(mut lot)) = (
        super::game::driver(game, &key.to_variant()),
        obj(game, "lot"),
    ) else {
        return false;
    };
    if driver.get("on_foot").booleanize() {
        return on_lot(&mut lot, driver.get("walk_at").to());
    }
    obj(&driver, "trip").is_none()
        && obj(&driver, "truck").is_some_and(|t| on_lot(&mut lot, position(&t)))
}
pub(super) fn location(host: &mut Obj) -> String {
    if CLIENT.own(host) & 2 != 0 {
        return host.call("_where_on_foot", &[]).stringify().to_string();
    }
    let Some(mut game) = obj(host, "game") else {
        return String::new();
    };
    let point = input::driver(host).map_or(Vector3::INF, |me| {
        let truck = obj(&me, "truck").filter(|_| !me.get("on_foot").booleanize());
        truck
            .or_else(|| obj(host, "walker"))
            .map_or_else(|| me.get("walk_at").to(), |node| position(&node))
    });
    let lot = point.is_finite() && obj(&game, "lot").is_some_and(|mut lot| on_lot(&mut lot, point));
    let id = game.get("mountain_id").stringify();
    let mut title = id.to_string();
    let maps = game.get("maps").to::<AnyArray>();
    if GAME.own(&game) & 48 != 0 || maps.is_empty() {
        title = game.call("mountain_name", &[]).stringify().to_string();
    } else {
        for row in maps.iter_shared() {
            let doc = row.to::<VarDictionary>();
            if doc.at("id").stringify() == id {
                title = name(&doc, &title);
                break;
            }
        }
    }
    if lot {
        format!("THE LOT — {}", title.to_uppercase())
    } else {
        title.to_uppercase()
    }
}
#[godot_api(secondary)]
impl GSSimDeliveryNode {
    #[func(gd_self)]
    fn choice_for(
        this: Gd<Self>,
        key: StringName,
        owns: Callable,
        money: i64,
        at: Vector3,
    ) -> VarDictionary {
        choose(&mut this.upcast(), &key.to_variant(), at, money, |id| {
            owns.callv(&varray![&id.to_variant()]).booleanize()
        })
    }
    #[func(gd_self)]
    fn _account_choice(this: Gd<Self>, key: StringName) -> VarDictionary {
        account(&mut this.upcast(), &key.to_variant(), Vector3::INF)
    }
}
#[godot_api(secondary)]
impl GSSimDeliveryClientNode {
    #[func(gd_self)]
    fn use_choice(this: Gd<Self>) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "use_choice");
        client(&mut this.upcast())
    }
    #[func(gd_self)]
    fn use_prompt(this: Gd<Self>) -> GString {
        client(&mut this.upcast()).at("text").stringify()
    }
    #[func(gd_self)]
    fn use_action(this: Gd<Self>) -> GString {
        client(&mut this.upcast()).at("action").stringify()
    }
}
