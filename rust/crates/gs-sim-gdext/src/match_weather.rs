//! `GSSimMatchWeather`: a match's weather as one node. The authority rolls a seed, both ends derive the same sky from
//! ten numbers (three of them the hour, the day's length and the light level), the wind moves the flying bullets and a client's view (precipitation, fog, snow cover, wind sound) is
//! driven each frame. The game hands over its settings and GameSpice Weather's scripts once, then only reports events.

use std::collections::HashMap;

use godot::classes::{INode, Script, Time};
use godot::global::randi_range;
use godot::prelude::*;

use crate::match_air::{SkyKeys, SkyWind};
use crate::names::{held, names, read, write};
use crate::weather_live::GSSimWeather;

/// Seconds between wind updates to the bullets and the wind sound.
const WIND_STEP: f64 = 0.1;
/// The kinds as they go over the wire, by index.
const KINDS: [&str; 8] = [
    "off", "random", "clear", "rain", "storm", "snow", "blizzard", "fog",
];
const OFF: usize = 0;
const CLEAR: usize = 2;
/// Where each number sits in the message a client hears.
const SEED: usize = 0;
const KIND: usize = 1;
const INTENSITY: usize = 2;
const SPEED: usize = 3;
const DIR: usize = 4;
const GUST: usize = 5;
const CLOCK: usize = 6;
/// The hour (below zero the map's own light), seconds a day takes (0 stands still) and the level's brightness.
const HOUR: usize = 7;
const CYCLE: usize = 8;
const LEVEL: usize = 9;
const FIELDS: usize = 10;
/// The settings that move the light and never the weather.
const LIGHT: [&str; 3] = ["sv_time_of_day", "sv_time_cycle_sec", "sv_light_level"];
/// The hours `sv_time_of_day` has names for.
const HOURS: [(&str, f64); 5] = [
    ("map", -1.0),
    ("dawn", 6.5),
    ("day", 13.0),
    ("dusk", 17.5),
    ("night", 0.0),
];
/// Where a running day starts when the hour is the map's own.
const MAP_HOUR: f64 = 12.0;

names!(Keys {
    authoritative,
    ballistics,
    bridge,
    bullets,
    mirrors,
    wind,
    _wind,
    wind_vector,
    gust_strength,
    has_precipitation,
    fog_colour,
    fade_in,
    volume,
    ok,
    value,
    new,
    roll,
    with_wind,
    snow_rate,
    direction_of,
    parse,
    to_dict,
    setup,
    clear,
    attach,
    set_rate,
    set_speed,
    changed,
    resolve,
    set_time_of_day,
    rebind_sky,
});

/// GameSpice Weather's scripts and the client's nodes.
struct View {
    snow_script: Gd<Script>,
    weather: Gd<Node3D>,
    frame: Gd<GSSimWeather>,
    sound: Gd<Node>,
    snow: Option<Gd<Node>>,
}

#[derive(GodotClass)]
#[class(base = Node)]
pub struct GSSimMatchWeather {
    k: Keys,
    sky_keys: SkyKeys,
    game: Option<Gd<Object>>,
    random: Option<Gd<Script>>,
    docs: Option<Gd<Script>>,
    /// What `sv_weather map` picks its weather for.
    climate: StringName,
    defaults: HashMap<String, String>,
    settings: HashMap<String, String>,
    /// Empty until the first roll.
    state: Option<[f64; FIELDS]>,
    sky: Option<Gd<Object>>,
    snow_rate: f64,
    /// The authority's seconds of this weather.
    clock: f64,
    /// The authority's seconds since the hour was last set.
    day_clock: f64,
    /// A client's `Time` of the weather's start.
    from_msec: i64,
    /// The first rolled wind (speed, direction, gust), kept while sv_wind_random is 0.
    held_wind: Option<[f64; 3]>,
    reroll_left: f64,
    blow_left: f64,
    view: Option<View>,
    map: Option<Gd<Node3D>>,
    fog_scale: f32,
    particles: bool,
    snow_cover: bool,
    volume: f64,
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimMatchWeather {
    fn init(base: Base<Node>) -> Self {
        Self {
            k: Keys::default(),
            sky_keys: SkyKeys::default(),
            game: None,
            random: None,
            docs: None,
            climate: StringName::from("temperate"),
            defaults: HashMap::new(),
            settings: HashMap::new(),
            state: None,
            sky: None,
            snow_rate: -0.5,
            clock: 0.0,
            day_clock: 0.0,
            from_msec: 0,
            held_wind: None,
            reroll_left: 0.0,
            blow_left: 0.0,
            view: None,
            map: None,
            fog_scale: 1.0,
            particles: true,
            snow_cover: true,
            volume: 1.0,
            base,
        }
    }

    fn physics_process(&mut self, delta: f64) {
        if self.authoritative() {
            self.clock += delta;
            self.day_clock += delta;
            if self.reroll_left > 0.0 {
                self.reroll_left -= delta;
                if self.reroll_left <= 0.0 {
                    self.roll(true);
                }
            }
        }
        self.blow_left -= delta;
        if self.blow_left <= 0.0 {
            self.blow_left = WIND_STEP;
            self.blow();
        }
    }

    fn process(&mut self, delta: f64) {
        if self.view.is_none() {
            return;
        }
        let time = self.time();
        let camera = self.base().get_viewport().and_then(|v| v.get_camera_3d());
        let (Some(camera), Some(view)) = (camera, self.view.as_ref()) else {
            return;
        };
        view.frame.bind().advance(
            view.weather.clone(),
            delta,
            camera.get_global_position(),
            time,
        );
    }
}

#[godot_api]
impl GSSimMatchWeather {
    #[constant]
    const API: i64 = 2;

    /// The weather changed; the argument is `snapshot`, for the authority to send on.
    #[signal]
    fn changed(snapshot: PackedByteArray);

    /// `game` (its `authoritative` and `ballistics` are read) and GameSpice Weather's `GSWeatherRandom` and
    /// `GSWeatherDoc` scripts.
    #[func]
    fn configure(&mut self, game: Gd<Object>, random: Gd<Script>, docs: Gd<Script>) {
        crate::calls::hit("GSSimMatchWeather.configure");
        self.game = Some(game);
        self.random = Some(random);
        self.docs = Some(docs);
    }

    /// One setting the game has, with its default and what it is now.
    #[func]
    fn declare(&mut self, name: GString, fallback: GString, value: GString) {
        crate::calls::hit("GSSimMatchWeather.declare");
        self.defaults.insert(name.to_string(), fallback.to_string());
        self.store(name, value);
    }

    /// The client's side: GameSpice Weather's `GSWeather`, `GSSnowCover` and `GSWindSound` scripts.
    #[func]
    fn add_view(&mut self, weather: Gd<Script>, snow: Gd<Script>, sound: Gd<Script>) {
        crate::calls::hit("GSSimMatchWeather.add_view");
        let made = |script: &Gd<Script>, new: &StringName| script.clone().call(new, &[]);
        let (Ok(mut weather), Ok(sound)) = (
            made(&weather, &self.k.new).try_to::<Gd<Node3D>>(),
            made(&sound, &self.k.new).try_to::<Gd<Node>>(),
        ) else {
            godot_error!("GSSimMatchWeather: GameSpice Weather's nodes could not be made");
            return;
        };
        write(&mut weather, &self.k.fade_in, 3.0);
        self.base_mut().add_child(&weather);
        self.base_mut().add_child(&sound);
        self.view = Some(View {
            snow_script: snow,
            weather,
            frame: GSSimWeather::new_gd(),
            sound,
            snow: None,
        });
        self.dress();
    }

    /// What the player turned off, and how loud the wind is.
    #[func]
    fn look(&mut self, particles: bool, snow_cover: bool, volume: f64) {
        crate::calls::hit("GSSimMatchWeather.look");
        self.particles = particles;
        self.snow_cover = snow_cover;
        self.volume = volume.max(0.0);
        self.dress();
    }

    /// The map was (re)built. `fog_scale` darkens the fog colour, for night maps.
    #[func]
    fn set_world(&mut self, map: Option<Gd<Node3D>>, fog_scale: f64) {
        crate::calls::hit("GSSimMatchWeather.set_world");
        self.drop_snow();
        self.map = map;
        self.fog_scale = fog_scale as f32;
        self.dress();
        let rebind = self.k.rebind_sky.clone();
        self.view_call(&rebind, &[]);
    }

    /// The map's climate (a `GSWeatherClimate` name), which `sv_weather map` picks by at every roll.
    #[func]
    fn set_climate(&mut self, climate: StringName) {
        crate::calls::hit("GSSimMatchWeather.set_climate");
        self.climate = climate;
    }

    #[func]
    fn setting(&self, name: GString) -> GString {
        crate::calls::hit("GSSimMatchWeather.setting");
        self.text(&name.to_string()).into()
    }

    /// Sets one setting without rolling; `roll` applies it.
    #[func]
    fn store(&mut self, name: GString, value: GString) {
        crate::calls::hit("GSSimMatchWeather.store");
        self.settings.insert(name.to_string(), value.to_string());
    }

    /// One setting changed: the same sky under it.
    #[func]
    fn put(&mut self, name: GString, value: GString) {
        crate::calls::hit("GSSimMatchWeather.put");
        let key = name.to_string();
        if LIGHT.contains(&key.as_str()) {
            let hour = self.hour();
            self.store(name, value);
            self.relight(&key, hour);
            return;
        }
        if key.starts_with("sv_wind") {
            self.held_wind = None;
        }
        self.store(name, value);
        self.roll(false);
    }

    /// Seconds of the current weather, the clock its gusts and thunder run on.
    #[func]
    pub(crate) fn time(&self) -> f64 {
        crate::calls::hit("GSSimMatchWeather.time");
        if self.authoritative() {
            self.clock
        } else {
            (now() - self.from_msec) as f64 * 0.001
        }
    }

    /// The wind at `at` seconds of this weather, gusts included.
    #[func]
    pub(crate) fn wind_at(&self, at: f64) -> Vector3 {
        crate::calls::hit("GSSimMatchWeather.wind_at");
        self.sky
            .as_ref()
            .and_then(|sky| SkyWind::read(sky, &self.sky_keys))
            .map_or(Vector3::ZERO, |sky| sky.at(at))
    }

    /// The authority's roll: a new seed (`fresh`) or the same sky under changed settings.
    #[func]
    fn roll(&mut self, fresh: bool) {
        crate::calls::hit("GSSimMatchWeather.roll");
        if !self.authoritative() {
            return;
        }
        let mut weather_seed = self.text("sv_weather_seed").parse::<i64>().unwrap_or(0);
        if weather_seed == 0 {
            weather_seed = match self.state {
                Some(state) if !fresh => state[SEED] as i64,
                _ => randi_range(1, 0x7fff_ffff),
            };
        }
        let wanted = self.text("sv_weather").to_lowercase();
        let wanted = if wanted == "map" {
            self.suited(weather_seed)
        } else {
            wanted
        };
        let kind = KINDS.iter().position(|k| *k == wanted).unwrap_or(CLEAR);
        let intensity = self.number("sv_weather_intensity");
        let mut wind = [
            self.number("sv_wind_speed"),
            self.number("sv_wind_dir"),
            self.number("sv_wind_gust"),
        ];
        if self.number("sv_wind_random") == 0.0 && kind != OFF {
            if self.held_wind.is_none() {
                self.held_wind = self.first_wind(weather_seed, kind, intensity);
            }
            if let Some(kept) = self.held_wind {
                for (set, kept) in wind.iter_mut().zip(kept) {
                    if *set < 0.0 {
                        *set = kept;
                    }
                }
            }
        }
        let every = self.number("sv_weather_change_sec");
        if every <= 0.0 {
            self.reroll_left = 0.0;
        } else if fresh || self.reroll_left <= 0.0 {
            self.reroll_left = every.max(1.0);
        }
        if fresh {
            self.clock = 0.0;
        }
        self.state = Some([
            weather_seed as f64,
            kind as f64,
            intensity,
            wind[0],
            wind[1],
            wind[2],
            0.0,
            self.hour(),
            self.cycle(),
            self.number("sv_light_level"),
        ]);
        self.take();
    }

    /// What a client needs to have the same sky; empty before the first roll.
    #[func]
    pub(crate) fn snapshot(&self) -> PackedByteArray {
        crate::calls::hit("GSSimMatchWeather.snapshot");
        let Some(mut state) = self.state else {
            return PackedByteArray::new();
        };
        state[CLOCK] = self.time();
        if self.authoritative() {
            state[HOUR] = self.hour();
        }
        PackedFloat64Array::from(&state[..]).to_byte_array()
    }

    /// A client hears the authority's `snapshot`.
    #[func]
    pub(crate) fn hear(&mut self, raw: PackedByteArray) {
        crate::calls::hit("GSSimMatchWeather.hear");
        if self.authoritative() || raw.len() != FIELDS * 8 {
            return;
        }
        let Ok(heard) = <[f64; FIELDS]>::try_from(raw.to_float64_array().as_slice()) else {
            return;
        };
        let kind = heard[KIND] as i64;
        if kind < 0 || kind >= KINDS.len() as i64 || heard.iter().any(|v| !v.is_finite()) {
            return;
        }
        let same = self.state.is_some_and(|old| old[..CLOCK] == heard[..CLOCK]);
        self.state = Some(heard);
        self.from_msec = now() - (heard[CLOCK] * 1000.0) as i64;
        if same {
            self.light();
            self.tell();
        } else {
            self.take();
        }
    }
}

fn now() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}

impl GSSimMatchWeather {
    fn authoritative(&self) -> bool {
        self.game
            .as_ref()
            .is_some_and(|g| read(g, &self.k.authoritative))
    }

    fn text(&self, name: &str) -> &str {
        self.settings
            .get(name)
            .or_else(|| self.defaults.get(name))
            .map_or("", String::as_str)
    }

    /// The setting as a number; its default when it is not one.
    fn number(&self, name: &str) -> f64 {
        let finite = |t: &str| t.parse::<f64>().ok().filter(|v| v.is_finite());
        finite(self.text(name))
            .or_else(|| self.defaults.get(name).and_then(|t| finite(t)))
            .unwrap_or(0.0)
    }

    /// The hour the settings ask for, before any time ran.
    fn set_hour(&self) -> f64 {
        let asked = self.text("sv_time_of_day").trim().to_lowercase();
        if let Some((_, hour)) = HOURS.iter().find(|(name, _)| *name == asked) {
            return *hour;
        }
        asked
            .parse::<f64>()
            .ok()
            .filter(|h| h.is_finite() && *h >= 0.0)
            .map_or(-1.0, |h| h.rem_euclid(24.0))
    }

    fn cycle(&self) -> f64 {
        self.number("sv_time_cycle_sec").max(0.0)
    }

    /// The authority's hour now; below zero the map's own light.
    fn hour(&self) -> f64 {
        let (from, cycle) = (self.set_hour(), self.cycle());
        if cycle <= 0.0 {
            return from;
        }
        let from = if from < 0.0 { MAP_HOUR } else { from };
        (from + self.day_clock * 24.0 / cycle).rem_euclid(24.0)
    }

    /// The time or light setting `key` changed at `hour`: the weather stays as it is.
    fn relight(&mut self, key: &str, hour: f64) {
        if key == "sv_time_of_day" {
            self.day_clock = 0.0;
        } else if key == "sv_time_cycle_sec" {
            // A new day length goes on from the hour it is.
            let cycle = self.cycle();
            let from = self.set_hour();
            let from = if from < 0.0 { MAP_HOUR } else { from };
            let ran = if hour < 0.0 {
                0.0
            } else {
                (hour - from).rem_euclid(24.0)
            };
            self.day_clock = ran * cycle / 24.0;
        }
        if !self.authoritative() || self.state.is_none() {
            return;
        }
        let now = [self.hour(), self.cycle(), self.number("sv_light_level")];
        if let Some(state) = &mut self.state {
            state[HOUR..].copy_from_slice(&now);
        }
        self.light();
        self.tell();
    }

    /// The kind `sv_weather map` means for this seed.
    fn suited(&self, weather_seed: i64) -> String {
        self.random(
            &self.k.resolve,
            &[
                weather_seed.to_variant(),
                StringName::from("map").to_variant(),
                self.climate.to_variant(),
            ],
        )
        .try_to_relaxed::<StringName>()
        .map_or_else(|_| String::new(), |kind| kind.to_string())
    }

    /// One call to the view's `GSWeather`, when there is one new enough to have `method`.
    fn view_call(&self, method: &StringName, args: &[Variant]) {
        let Some(mut weather) = self.view.as_ref().map(|v| v.weather.clone()) else {
            return;
        };
        if weather.has_method(method) {
            weather.call(method, args);
        }
    }

    /// Hands the view the hour, the day's length and the light level; its sky runs on from there.
    fn light(&self) {
        let Some(state) = self.state else {
            return;
        };
        let hour = if self.authoritative() {
            self.hour()
        } else if state[CYCLE] > 0.0 && state[HOUR] >= 0.0 {
            let ran = (self.time() - state[CLOCK]).max(0.0);
            (state[HOUR] + ran * 24.0 / state[CYCLE]).rem_euclid(24.0)
        } else {
            state[HOUR]
        };
        self.view_call(
            &self.k.set_time_of_day,
            &[
                hour.to_variant(),
                state[CYCLE].to_variant(),
                state[LEVEL].to_variant(),
            ],
        );
    }

    fn tell(&mut self) {
        let snapshot = self.snapshot().to_variant();
        let changed = self.k.changed.clone();
        self.base_mut().emit_signal(&changed, &[snapshot]);
    }

    /// `GSWeatherRandom.<method>`, a static function of the script.
    fn random(&self, method: &StringName, args: &[Variant]) -> Variant {
        self.random
            .clone()
            .map_or_else(Variant::nil, |mut s| s.call(method, args))
    }

    fn rolled(&self, weather_seed: i64, kind: usize, intensity: f64) -> Variant {
        let kind = StringName::from(KINDS[kind]);
        self.random(
            &self.k.roll,
            &[
                weather_seed.to_variant(),
                kind.to_variant(),
                intensity.to_variant(),
            ],
        )
    }

    /// `GSWeatherDoc.parse`, `None` when it rejects the data.
    fn parsed(&self, data: &Variant) -> Option<Gd<Object>> {
        let result = self
            .docs
            .clone()?
            .call(&self.k.parse, std::slice::from_ref(data))
            .try_to::<Gd<Object>>()
            .ok()?;
        if !read::<bool>(&result, &self.k.ok) {
            return None;
        }
        held(&result, &self.k.value)
    }

    fn first_wind(&self, weather_seed: i64, kind: usize, intensity: f64) -> Option<[f64; 3]> {
        let doc = self.parsed(&self.rolled(weather_seed, kind, intensity))?;
        let wind: Vector3 = read(&doc, &self.k.wind_vector);
        let direction = self
            .random(&self.k.direction_of, &[wind.to_variant()])
            .try_to_relaxed()
            .unwrap_or(0.0);
        Some([
            f64::from(wind.x.hypot(wind.z)),
            direction,
            read(&doc, &self.k.gust_strength),
        ])
    }

    /// Derives the sky from the state, shows it and tells the listeners.
    fn take(&mut self) {
        let Some(state) = self.state else {
            return;
        };
        self.sky = None;
        self.snow_rate = -0.5;
        let kind = state[KIND] as usize;
        if kind != OFF {
            let rolled = self.rolled(state[SEED] as i64, kind, state[INTENSITY]);
            let blown = self.random(
                &self.k.with_wind,
                &[
                    rolled,
                    state[SPEED].to_variant(),
                    state[DIR].to_variant(),
                    state[GUST].to_variant(),
                ],
            );
            self.snow_rate = self
                .random(&self.k.snow_rate, std::slice::from_ref(&blown))
                .try_to_relaxed()
                .unwrap_or(-0.5);
            self.sky = self.parsed(&blown);
        }
        self.dress();
        self.blow();
        self.tell();
    }

    /// The wind moves the flying bullets (gs-weapon scales it), and the wind sound follows it.
    fn blow(&mut self) {
        if self.state.is_none() {
            return;
        }
        let air = self.wind_at(self.time());
        let k = &self.k;
        if let Some(view) = &mut self.view {
            let seen: Vector3 = read(&view.weather, &k._wind);
            crate::snow_live::set_speed(&mut view.sound, f64::from(seen.length()));
        }
        let Some(flight) = self
            .game
            .as_ref()
            .and_then(|g| held::<Object>(g, &k.ballistics))
        else {
            return;
        };
        let bullets = match held::<Object>(&flight, &k.bridge) {
            Some(bridge) => held::<Object>(&bridge, &k.bullets),
            None => held::<Object>(&flight, &k.mirrors),
        };
        if let Some(mut bullets) = bullets {
            write(&mut bullets, &k.wind, air);
        }
    }

    fn drop_snow(&mut self) {
        if let Some(mut snow) = self.view.as_mut().and_then(|v| v.snow.take()) {
            snow.queue_free();
        }
    }

    /// The weather, the map or a setting changed: the player's own copy of the sky, without what is turned off.
    fn dress(&mut self) {
        let Some(weather) = self.view.as_ref().map(|v| v.weather.clone()) else {
            return;
        };
        let mut weather = weather;
        weather.call(&self.k.clear, &[]);
        if let Some(sky) = self.sky.clone() {
            let data = sky.clone().call(&self.k.to_dict, &[]);
            let seen = match self.parsed(&data) {
                Some(mut seen) => {
                    let falls: bool = read(&seen, &self.k.has_precipitation);
                    write(
                        &mut seen,
                        &self.k.has_precipitation,
                        falls && self.particles,
                    );
                    let c: Color = read(&seen, &self.k.fog_colour);
                    let s = self.fog_scale;
                    write(
                        &mut seen,
                        &self.k.fog_colour,
                        Color::from_rgba(c.r * s, c.g * s, c.b * s, c.a),
                    );
                    seen
                }
                None => sky,
            };
            weather.call(&self.k.setup, &[seen.to_variant()]);
        }
        self.light();
        let volume = self.volume;
        if let Some(view) = &mut self.view {
            write(&mut view.sound, &self.k.volume, volume);
        }
        if !self.snow_cover {
            self.drop_snow();
            return;
        }
        let Some(map) = self.map.clone().filter(|m| m.is_instance_valid()) else {
            return;
        };
        let Some(view) = self.view.as_ref() else {
            return;
        };
        let snow = match view.snow.clone() {
            Some(snow) => snow,
            None => {
                let made = view.snow_script.clone().call(&self.k.new, &[]);
                let Ok(mut snow) = made.try_to::<Gd<Node>>() else {
                    return;
                };
                self.base_mut().add_child(&snow);
                snow.call(&self.k.attach, &[map.to_variant()]);
                if let Some(view) = &mut self.view {
                    view.snow = Some(snow.clone());
                }
                snow
            }
        };
        let rate = self.snow_rate.to_variant();
        snow.clone().call(&self.k.set_rate, &[rate]);
    }
}
