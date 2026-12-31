//! Fatal Contact's native weapon definitions and rig clocks.
use super::{Obj, int, object, yes};
use crate::gs_weapon::{ads, aw_view, seat};
use crate::stock::Stock;
use godot::builtin::{AnyDictionary, EulerOrder};
use godot::classes::CollisionObject3D;
use godot::prelude::*;
static GUNS: Stock = Stock::new(
    "fc_rust_weapons.gd",
    &["_seat", "_rig_out", "_extend", "stand_down"],
);
static RIG: Stock = Stock::new("aw_weapon_rig.gd", &["wall_barrel"]);
static WALLS: Stock = Stock::new("fc_rust_walls.gd", &["send", "row"]);
static BALLISTICS: Stock = Stock::new("gs_weapon_ballistics.gd", &[]);

fn stock(call: &Callable, name: &str, mask: u32) -> Option<Obj> {
    if call.method_name()? != StringName::from(name) {
        return None;
    }
    let guns = call.object()?;
    (GUNS.extends(&guns) && GUNS.own(&guns) & mask == 0).then_some(guns)
}

fn warn(guns: &mut Obj, text: &str) {
    guns.call("_say_once", &vslice![text]);
}

/// A player table changed. Rebuild the exporter with the existing callbacks,
/// then seat it against this table and discard the old standing rows.
pub(super) fn bind(guns: &mut Obj, state: &Obj) -> bool {
    static GUNS: Stock = Stock::new("fc_rust_weapons.gd", &["_bind", "_new_guns"]);
    if !GUNS.extends(guns) || GUNS.own(guns) != 0 {
        return guns.call("_bind", &vslice![state]).booleanize();
    }
    let Some(world) = object(guns, "_world") else {
        return false;
    };
    let Ok(mut script) = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/gs_weapon/runtime/gs_weapon_native_world.gd",
    ) else {
        return false;
    };
    let Ok(mut host) = script.call("new", &[]).try_to::<Obj>() else {
        return false;
    };
    guns.set("_guns", &host.to_variant());
    guns.set("_seated", &host.get("_arsenals"));
    if !world.has_method("raise_events") || host.get("_seat").is_nil() {
        guns.set(
            "_broken",
            &"the gs-weapon exporter refused this gs-sim".to_variant(),
        );
        return false;
    }
    host.set("world", &world.to_variant());
    host.set("rig_out", &guns.callable("_rig_out").to_variant());
    if let Some(turned) = object(guns, "_turned") {
        let callback = turned
            .callable("rig_in")
            .bindv(&varray![&guns.get("_players")]);
        host.set("rig_in", &callback.to_variant());
    }
    if let Some(mut defs) = object(&host, "defs") {
        defs.set("extend", &guns.callable("_extend").to_variant());
    }
    guns.set("_bash_row", &PackedFloat64Array::new().to_variant());
    guns.set("_rules_owed", &true.to_variant());
    guns.set("_strike", &(-1i64).to_variant());
    let bound = if let Ok(mut world) = world.clone().try_cast::<crate::world::GSSimWorld>()
        && let Ok(state) = state
            .clone()
            .try_cast::<crate::player_state::GSSimPlayerState>()
    {
        world.bind_mut().bind_players(state)
    } else {
        world
            .clone()
            .call("bind_players", &vslice![state])
            .booleanize()
    };
    if !bound {
        warn(
            guns,
            "GSSimWorld refused the player state: weapon turns stay in script",
        );
        return false;
    }
    guns.set("_state", &state.to_variant());
    guns.set("_ads", &Variant::nil());
    if let Some(shots) = object(guns, "shots") {
        crate::fatal_contact::shots::dispatch::link(&shots, &mut host);
    }
    true
}

pub(super) fn seat_player(guns: &mut Obj, id: i64, player: &Variant) {
    if !GUNS.extends(guns) || GUNS.own(guns) & 1 != 0 {
        guns.call("_seat", &vslice![id, player]);
        return;
    }
    let Ok(player) = player.try_to::<Obj>() else {
        return;
    };
    let (Some(rig), Some(arsenal)) = (object(&player, "weapons"), object(&player, "arsenal"))
    else {
        return;
    };
    if !yes(&arsenal.get("_ready_for_use")) {
        return;
    }
    guns.get("_tried").call("set", &vslice![id, arsenal]);
    let players = guns.get("_players");
    let Some(mut exporter) = object(guns, "_guns") else {
        return;
    };
    if players.call("has", &vslice![id]).booleanize() {
        players.call("erase", &vslice![id]);
        seat::unseat(&mut exporter, id);
    }
    if !yes(&player.get("rust_lamp")) {
        return;
    }
    if int(&rig.get("role")) != 2 {
        warn(
            guns,
            "a player with a view (a listen host) keeps the script weapon turn",
        );
        return;
    }
    if object(&rig, "_bash").is_none() || !yes(&rig.get("allow_bash")) {
        warn(guns, "a rig without a bash keeps the script weapon turn");
        return;
    }
    let ads = player.get("ads_rules");
    let rate = player.get("_tick_rate");
    if players.call("is_empty", &[]).booleanize() {
        guns.set("_ads", &ads);
        guns.set("_rate", &rate);
    } else if ads != guns.get("_ads") || rate != guns.get("_rate") {
        warn(
            guns,
            "a player with its own sights rules keeps the script weapon turn",
        );
        return;
    }
    players.call("set", &vslice![id, player]);
    if !seat::seat(&mut exporter, id, &arsenal) {
        players.call("erase", &vslice![id]);
    }
}

fn wall_row(walls: &Obj, rules: &Obj, id: &StringName) -> PackedFloat64Array {
    if walls.get("_world").is_nil() {
        return PackedFloat64Array::new();
    }
    if WALLS.own(walls) & 2 != 0 {
        return walls.clone().call("row", &vslice![rules, id]).to();
    }
    let wall = ads::wall(rules, id).to::<VarDictionary>();
    let value = |key: &str| wall.at(key).to::<f64>();
    PackedFloat64Array::from([
        ads::rule(rules, id, "view_scale").to::<f64>(),
        value("reach"),
        value("margin"),
        value("max"),
        value("floor_look"),
        value("cast"),
        value("spread"),
        value("impulse"),
        value("lean"),
    ])
}

pub(crate) fn extend(call: &Callable, def: &Obj, row: &mut VarDictionary) -> bool {
    let Some(mut guns) = stock(call, "_extend", 4) else {
        return false;
    };
    let id = def.get("id").to::<StringName>();
    let numbers = guns.get("_numbers");
    let number = if numbers.call("has", &vslice![id]).booleanize() {
        numbers.call("get", &vslice![id]).to::<i64>()
    } else {
        let number = numbers.call("size", &[]).to::<i64>() + 1;
        numbers.call("set", &vslice![id, number]);
        number
    };
    row.set("id", number);
    let art = super::global("AwWeaponArtTable").and_then(|mut table| {
        let mut rows = table.get("_table").try_to::<VarDictionary>().ok()?;
        if rows.is_empty() || table.get("_built_pending").booleanize() {
            rows = table.call("table", &[]).to()
        }
        rows.get(&id)?.try_to::<Obj>().ok()
    });
    let rules = object(&guns, "_ads");
    let params = def.get("params").to::<VarDictionary>();
    if let Some(rules) = &rules
        && let Some(tuning) = object(def, "tuning")
        && BALLISTICS.extends(&tuning)
    {
        ads::set_row(rules, &id, &params.get("ads").unwrap_or_default());
        if ads::rule(rules, &id, "enabled").booleanize()
            && art.as_ref().is_none_or(|art| yes(&art.get("aim_enabled")))
        {
            let number = |key: &str| ads::rule(rules, &id, key).to::<f64>();
            let time = number("aim_time");
            let time = if time > 0.0 {
                time
            } else {
                art.as_ref().map_or(0.16, |art| art.get("aim_time").to())
            };
            let scoped = art.as_ref().is_some_and(|art| yes(&art.get("aim_scoped")));
            row.set(
                "ads",
                &PackedFloat64Array::from([
                    time,
                    number("move_speed_multiplier"),
                    number("spread_multiplier"),
                    number("recoil_multiplier"),
                    number("quickscope_fire_min"),
                    f64::from(scoped),
                ]),
            );
        }
    }
    if let Some(art) = art {
        let mut rotation = art.get("sprint_rotation").to::<Vector3>();
        if !rotation.is_finite() {
            rotation = crate::gs_weapon::sprint_carry(&art.get("pose").stringify().to_string()).1
        }
        let radians = Vector3::new(
            rotation.x.to_radians(),
            rotation.y.to_radians(),
            rotation.z.to_radians(),
        );
        row.set(
            "sprint_barrel",
            Basis::from_euler(EulerOrder::YXZ, radians) * Vector3::FORWARD,
        );
        let wall = rules
            .as_ref()
            .is_some_and(|rules| ads::rule(rules, &id, "wall_shot").booleanize());
        row.set("wall_barrel", wall);
        if wall && let (Some(rules), Some(walls)) = (rules, object(&guns, "_walls")) {
            let values = wall_row(&walls, &rules, &id);
            if !values.is_empty() {
                row.set("wall_row", &values)
            }
        }
    }
    let number = |key: &str, fallback: f64| {
        params
            .get(key)
            .map_or(fallback, |value| match value.get_type() {
                VariantType::INT | VariantType::FLOAT => crate::game_frame::float(&value),
                _ => fallback,
            })
    };
    if number("bash_damage", 0.0) > 0.0 {
        let bash = PackedFloat64Array::from([
            number("bash_damage", 40.0),
            number("bash_reach", 1.9),
            (number("bash_cooldown_ticks", 51.0) as i64).max(1) as f64,
        ]);
        if guns.get("_bash_row").to::<PackedFloat64Array>().is_empty() {
            guns.set("_bash_row", &bash.to_variant());
            guns.set("_rules_owed", &true.to_variant());
        }
        let same = guns.get("_bash_row") == bash.to_variant();
        row.set("can_bash", same);
        if !same {
            warn(
                &mut guns,
                &format!("{id} cannot bash natively: GSSimWorld takes one strike for every weapon"),
            )
        }
    }
    true
}

fn send_walls(guns: &Obj, id: i64, player: &Obj) {
    let (Some(mut walls), Some(rig), Some(arsenal)) = (
        object(guns, "_walls"),
        object(player, "weapons"),
        object(player, "arsenal"),
    ) else {
        return;
    };
    let Some(world) = object(&walls, "_world") else {
        return;
    };
    let Some(defs) = super::path(guns, &["_guns", "defs"]) else {
        return;
    };
    let indices = defs.get("index_by_def");
    #[cfg(all(feature = "arms", feature = "world_hold"))]
    if WALLS.own(&walls) & 1 == 0
        && let Ok(mut world) = world.clone().try_cast::<crate::world::GSSimWorld>()
    {
        let body = rig.get("_player").try_to::<Gd<Node3D>>().ok();
        let rid = body
            .as_ref()
            .and_then(|body| body.clone().try_cast::<CollisionObject3D>().ok())
            .map_or(Rid::Invalid, |body| body.get_rid());
        let mask = int(&rig.get("wall_shot_mask")) | int(&rig.get("wall_extra_mask"));
        let mut muzzles = Vec::new();
        if body.is_some()
            && rig.get("_fx").is_nil()
            && RIG.extends(&rig)
            && RIG.own(&rig) == 0
            && let Some(arts) = aw_view::art_table(&rig)
        {
            let slots = arsenal.get("_slots").to::<VarDictionary>();
            let indices = indices.to::<AnyDictionary>();
            for (_, slot) in slots.iter_shared() {
                let slot = slot.to::<Obj>();
                let Some(def) = object(&slot, "def") else {
                    continue;
                };
                let Some(art) = arts
                    .get(&def.get("id"))
                    .and_then(|value| value.try_to::<Obj>().ok())
                else {
                    continue;
                };
                let Some(number) = indices.get(&def.to_variant()) else {
                    continue;
                };
                let Some(at) = aw_view::hip(&art, object(&slot, "fitting")) else {
                    continue;
                };
                muzzles.extend([
                    number.to::<i64>() as f64,
                    f64::from(at.x),
                    f64::from(at.y),
                    f64::from(at.z),
                ]);
            }
        }
        world.bind_mut().set_wall_hands(
            id,
            rid,
            mask,
            PackedFloat64Array::from(muzzles.as_slice()),
        );
        return;
    }
    walls.call("send", &vslice![id, rig, arsenal, indices]);
}

pub(crate) fn rig_out(
    call: &Callable,
    id: i64,
    clocks: PackedFloat64Array,
) -> Option<PackedFloat64Array> {
    let guns = stock(call, "_rig_out", 2)?;
    let players = guns.get("_players").try_to::<AnyDictionary>().ok()?;
    let player = players.get(id)?.try_to::<Obj>().ok()?;
    send_walls(&guns, id, &player);
    let orders = object(&guns, "orders")?
        .try_cast::<crate::fatal_contact::gun_orders::GSSimFcGunOrders>()
        .ok()?;
    Some(orders.bind().rig_out(id, clocks, players))
}
