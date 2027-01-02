//! One weather draw for each zone on the shared mountain. Every draw
//! uses the document seed and its own salt, independent of call order.
use super::game::{dict, int};
use super::tick::GSSimDeliveryTick;
use crate::any_dict::AnySet as _;
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::StandardMaterial3D;
use godot::prelude::*;
type Obj = Gd<Object>;
static ROUTE: Stock = Stock::new("dd_route.gd", &["paint_zone"]);

pub(super) fn unit(text: &str) -> f64 {
    let digest = GString::from(text)
        .to_variant()
        .call("md5_text", &[])
        .to_string();
    let word = digest
        .get(..8)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .unwrap_or_default();
    f64::from(word) / 4294967296.
}

fn at(
    seed: i64,
    key: &str,
    zone: &AnyDictionary,
    period: i64,
    frequency: f64,
    storm: f64,
    fog: f64,
) -> VarDictionary {
    if zone.is_empty() {
        return vdict! {"sky"=>0_i64,"wind"=>false,"storm"=>false,"fog"=>false};
    }
    let roll = |salt: i64| unit(&format!("{seed}|{key}|{period}|{salt}"));
    let chance = |name: &str| zone.get(name).map_or(0., |value| float(&value)) * frequency;
    let sky = if roll(1) < chance("snow") {
        2_i64
    } else if roll(2) < chance("rain") {
        1
    } else {
        0
    };
    let windy = roll(3) < chance("wind");
    let storm = sky == 1 && roll(6) < storm * frequency;
    let fog = sky != 2 && roll(7) < fog * frequency;
    vdict! {"sky"=>sky,"wind"=>windy||storm,"storm"=>storm,"fog"=>fog}
}

fn paint(road: &mut Obj, zone: &GString, sky: i64) {
    let snowy = sky == 2;
    let rainy = sky == 1;
    if !ROUTE.extends(road) || ROUTE.own(road) != 0 {
        road.call("paint_zone", vslice![*zone, snowy, rainy]);
        return;
    }
    let Some(mut material) = dict(road, "zone_materials")
        .get(zone)
        .and_then(|v| v.try_to::<Gd<StandardMaterial3D>>().ok())
    else {
        return;
    };
    dict(road, "_painted").set(zone, &varray![snowy, rainy].to_variant());
    let colour = if snowy {
        Color::from_rgb(0.92, 0.94, 0.98)
    } else if rainy {
        Color::from_rgb(0.16, 0.17, 0.2)
    } else {
        Color::from_rgb(0.34, 0.34, 0.36)
    };
    material.set_albedo(colour);
    material.set_roughness(if rainy { 0.35 } else { 0.9 });
    if let Some(mut terrain) = obj(road, "terrain") {
        terrain.call(
            "paint",
            vslice![road.get("_terrain_node"), *zone, snowy, rainy],
        );
    }
}

pub(super) fn refresh(game: &mut Obj, force: bool) {
    let tick = int(game, "tick");
    let rate = int(game, "tick_rate").max(1);
    if !force && tick % rate != 0 {
        return;
    }
    let Some(config) = obj(game, "config") else {
        return;
    };
    let seed = int(game, "seed_value");
    let period = (tick as f64 / (num(&config, "weather_period_sec") * rate as f64)).floor() as i64;
    let frequency = num(&config, "weather_frequency");
    let storm = num(&config, "storm_chance");
    let fog = num(&config, "fog_chance");
    let documents = dict(game, "documents");
    let weather = dict(game, "weather");
    let forced = game.get("forced_weather").to::<VarDictionary>();
    for (id, value) in dict(game, "routes").iter_shared() {
        let Ok(mut road) = value.try_to::<Obj>() else {
            continue;
        };
        let Some(zones) = documents
            .get(&id)
            .and_then(|v| v.try_to::<AnyDictionary>().ok())
            .and_then(|doc| doc.get("zones"))
            .and_then(|v| v.try_to::<AnyDictionary>().ok())
        else {
            continue;
        };
        if force {
            paint(
                &mut road,
                &GString::new(),
                forced.get("sky").map_or(0, |v| v.to()),
            );
        }
        for (zone, row) in zones.iter_shared() {
            let name = zone.stringify();
            let key = format!("{}|{name}", id.stringify());
            let Ok(row) = row.try_to::<AnyDictionary>() else {
                continue;
            };
            let next = if forced.is_empty() {
                at(seed, &key, &row, period, frequency, storm, fog)
            } else {
                forced.duplicate_shallow()
            };
            if weather
                .get(key.as_str())
                .is_some_and(|was| was == next.to_variant())
            {
                continue;
            }
            weather.set(key.as_str(), &next.to_variant());
            paint(&mut road, &name, next.at("sky").to());
            game.emit_signal("weather_changed", vslice![id, name, next]);
        }
    }
}

#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn refresh_weather(mut game: Obj, force: bool) {
        refresh(&mut game, force);
    }

    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn zone_weather(
        seed: i64,
        zone_id: GString,
        zone: AnyDictionary,
        tick: i64,
        rate: i64,
        frequency: f64,
        storm: f64,
        fog: f64,
        period: f64,
    ) -> VarDictionary {
        at(
            seed,
            &zone_id.to_string(),
            &zone,
            (tick as f64 / (period * rate.max(1) as f64)).floor() as i64,
            frequency,
            storm,
            fog,
        )
    }
}
