//! `GSSimZoneWeather`: the sky over one point of a world whose weather is drawn per zone along routes, and the
//! client's weather node kept to it. The game owns the draws (`weather`, `forced_weather`); once a frame one `follow`
//! finds the zone under the view and hands the weather node a new document only when the sky there changes.

use std::collections::HashMap;

use godot::prelude::*;

use crate::names::{held, names, read};

/// Exponential densities of the distance fog per falling sky.
const HAZE_RAIN: f64 = 0.0030;
const HAZE_SNOW: f64 = 0.0028;
const HAZE_STORM: f64 = 0.0034;
pub(crate) const RAIN: i64 = 1;
pub(crate) const SNOW: i64 = 2;

names!(Keys {
    routes,
    route_order,
    weather,
    forced_weather,
    config,
    fog_density,
    distances,
    segment_of,
    doc,
    apply,
    clear,
    ok,
    error,
    message,
});

/// One route's zones: where each point is, and which of `keys` it lies in.
struct Road {
    id: InstanceId,
    distances: Vec<f32>,
    zone_of: Vec<u16>,
    /// `"route|zone"`, the game's `weather` keys.
    keys: Vec<Variant>,
}

impl Road {
    /// The game's `zone_at`: the first point at or past `distance`.
    fn key_at(&self, distance: f64) -> Option<&Variant> {
        let last = self.distances.len().checked_sub(1)?;
        let d = (distance as f32).clamp(0.0, self.distances[last]);
        let at = self.distances.partition_point(|x| *x < d).min(last);
        self.keys.get(usize::from(*self.zone_of.get(at)?))
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Sky {
    pub(crate) sky: i64,
    pub(crate) wind: bool,
    pub(crate) storm: bool,
    pub(crate) fog: bool,
}

pub(crate) struct Field {
    sky: Variant,
    wind: Variant,
    storm: Variant,
    fog: Variant,
}

impl Default for Field {
    fn default() -> Self {
        Self {
            sky: "sky".to_variant(),
            wind: "wind".to_variant(),
            storm: "storm".to_variant(),
            fog: "fog".to_variant(),
        }
    }
}

impl Field {
    pub(crate) fn of(&self, weather: &VarDictionary) -> Sky {
        let flag = |key: &Variant| weather.get(key).is_some_and(|v| v.booleanize());
        Sky {
            sky: weather
                .get(&self.sky)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or(0),
            wind: flag(&self.wind),
            storm: flag(&self.storm),
            fog: flag(&self.fog),
        }
    }
}

/// Which zone each of a route's points lies in (`u16::MAX` is none), and the zones' names, from its document.
pub(crate) fn zones(segment_of: &[i32], doc: &VarDictionary) -> (Vec<u16>, Vec<String>) {
    let segments: VarArray = doc
        .get("segments")
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    let segment_zone: Vec<u16> = segments
        .iter_shared()
        .map(|segment| {
            let zone = segment
                .try_to::<VarDictionary>()
                .ok()
                .and_then(|s| s.get("zone"))
                .map_or_else(String::new, |z| z.to_string());
            let at = names.iter().position(|n| *n == zone).unwrap_or_else(|| {
                names.push(zone);
                names.len() - 1
            });
            at as u16
        })
        .collect();
    let zone_of = segment_of
        .iter()
        .map(|s| segment_zone.get(*s as usize).copied().unwrap_or(u16::MAX))
        .collect();
    (zone_of, names)
}

/// The `GSWeatherDoc` dictionary that draws `sky`; empty for a clear one.
fn document(sky: Sky, fog_density: f64) -> VarDictionary {
    let mut out = VarDictionary::new();
    if sky.sky == 0 && !sky.fog {
        return out;
    }
    let mut haze = match sky.sky {
        0 => 0.0,
        SNOW => HAZE_SNOW,
        _ if sky.storm => HAZE_STORM,
        _ => HAZE_RAIN,
    };
    if sky.fog {
        haze = haze.max(fog_density);
    }
    let mut fog = VarDictionary::new();
    fog.set(
        "colour",
        if sky.sky == RAIN {
            "#8d959e"
        } else {
            "#b4bcc4"
        },
    );
    fog.set("start", 0.0);
    // The linear fog that hides as much as the exponential one at half its reach.
    fog.set("end", 2.2 / haze);
    fog.set("max_density", 0.95);
    out.set("fog", &fog);
    if sky.sky != 0 {
        let mut falling = VarDictionary::new();
        falling.set("kind", if sky.sky == SNOW { "snow" } else { "rain" });
        falling.set("density", if sky.storm { 2.0 } else { 1.0 });
        falling.set(
            "colour",
            if sky.sky == SNOW {
                "#ffffffff"
            } else {
                "#c7d6f299"
            },
        );
        out.set("precipitation", &falling);
    }
    if sky.wind {
        let mut wind = VarDictionary::new();
        wind.set("vector", &varray![3.0, 0.0, 0.0]);
        wind.set("gust", 0.8);
        wind.set("gust_period", 7.0);
        out.set("wind", &wind);
    }
    out
}

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimZoneWeather {
    k: Keys,
    field: Field,
    game: Option<Gd<Object>>,
    weather: Option<Gd<Node3D>>,
    roads: HashMap<StringName, Road>,
    clear: VarDictionary,
    shown: Option<Sky>,
    base: Base<RefCounted>,
}

#[godot_api]
impl IRefCounted for GSSimZoneWeather {
    fn init(base: Base<RefCounted>) -> Self {
        let mut clear = VarDictionary::new();
        clear.set("sky", 0);
        clear.set("wind", false);
        clear.set("storm", false);
        clear.set("fog", false);
        Self {
            k: Keys::default(),
            field: Field::default(),
            game: None,
            weather: None,
            roads: HashMap::new(),
            clear,
            shown: None,
            base,
        }
    }
}

#[godot_api]
impl GSSimZoneWeather {
    /// `game` has `routes` (id to a road with `distances`, `segment_of` and `doc`), `route_order`, `weather`
    /// (`"route|zone"` to a sky), `forced_weather` and `config.fog_density`; `weather` is a `GSWeather`.
    #[func]
    fn configure(&mut self, game: Gd<Object>, weather: Gd<Node3D>) {
        crate::calls::hit("GSSimZoneWeather.configure");
        self.game = Some(game);
        self.weather = Some(weather);
        self.roads.clear();
        self.shown = None;
    }

    /// The sky `distance` metres along `route`, shown on the weather node. An empty route (nobody on a trip)
    /// is the match's own sky: the forced one, else the one where the first route starts.
    #[func]
    pub(crate) fn follow(&mut self, route: StringName, distance: f64) -> VarDictionary {
        crate::calls::hit("GSSimZoneWeather.follow");
        let sky = self.sky_at(route, distance);
        self.show(&sky);
        sky
    }

    /// The `GSWeatherDoc` dictionary for a sky (`sky`, `wind`, `storm`, `fog`).
    #[func]
    fn document(&self, sky: VarDictionary, fog_density: f64) -> VarDictionary {
        crate::calls::hit("GSSimZoneWeather.document");
        document(self.field.of(&sky), fog_density)
    }
}

impl GSSimZoneWeather {
    fn sky_at(&mut self, mut route: StringName, mut distance: f64) -> VarDictionary {
        let Some(game) = self.game.clone() else {
            return self.clear.clone();
        };
        let forced: VarDictionary = read(&game, &self.k.forced_weather);
        if !forced.is_empty() {
            return forced;
        }
        if route.is_empty() {
            let order: Array<StringName> = read(&game, &self.k.route_order);
            let Some(first) = order.get(0) else {
                return self.clear.clone();
            };
            route = first;
            distance = 0.0;
        }
        let routes: VarDictionary = read(&game, &self.k.routes);
        let Some(road) = routes
            .get(&route.to_variant())
            .and_then(|v| v.try_to::<Gd<Object>>().ok())
        else {
            return self.clear.clone();
        };
        if self
            .roads
            .get(&route)
            .is_none_or(|r| r.id != road.instance_id())
        {
            let read_road = self.read_road(&route, &road);
            self.roads.insert(route.clone(), read_road);
        }
        let weather: VarDictionary = read(&game, &self.k.weather);
        self.roads
            .get(&route)
            .and_then(|r| r.key_at(distance))
            .and_then(|key| weather.get(key))
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .unwrap_or_else(|| self.clear.clone())
    }

    fn read_road(&self, route: &StringName, road: &Gd<Object>) -> Road {
        let distances: PackedFloat32Array = read(road, &self.k.distances);
        let segment_of: PackedInt32Array = read(road, &self.k.segment_of);
        let doc: VarDictionary = read(road, &self.k.doc);
        let (zone_of, zones) = zones(segment_of.as_slice(), &doc);
        Road {
            id: road.instance_id(),
            distances: distances.to_vec(),
            zone_of,
            keys: zones
                .iter()
                .map(|zone| format!("{route}|{zone}").to_variant())
                .collect(),
        }
    }

    /// Hands the weather node a change of sky.
    fn show(&mut self, weather: &VarDictionary) {
        let sky = self.field.of(weather);
        if self.shown == Some(sky) {
            return;
        }
        let Some(mut node) = self.weather.clone().filter(|n| n.is_instance_valid()) else {
            return;
        };
        self.shown = Some(sky);
        let fog_density = self
            .game
            .as_ref()
            .and_then(|g| held::<Object>(g, &self.k.config))
            .map_or(0.0, |c| read::<f64>(&c, &self.k.fog_density));
        let drawn = document(sky, fog_density);
        if drawn.is_empty() {
            node.call(&self.k.clear, &[]);
            return;
        }
        let applied = node.call(&self.k.apply, &[drawn.to_variant()]);
        let Ok(result) = applied.try_to::<Gd<Object>>() else {
            return;
        };
        if !read::<bool>(&result, &self.k.ok) {
            let why = held::<Object>(&result, &self.k.error)
                .map_or_else(GString::new, |e| read::<GString>(&e, &self.k.message));
            godot_warn!("GSSimZoneWeather: the weather was refused: {why}");
        }
    }
}
