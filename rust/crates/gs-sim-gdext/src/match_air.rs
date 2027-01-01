//! `GSSimMatchAir`: the weather clock of a game whose rolls stay in its script. The script hands over each rolled sky
//! once; the age, the wind with its gusts, the wind on the flying bullets, the snow depth, the timed reroll and the
//! disaster nodes' step are worked out here once a tick. `GSSimMatchAirView` is a client's picture of it, once a frame.

use godot::builtin::AnyArray;
use godot::classes::INode;
use godot::prelude::*;
use gs_sim_weather::wind_at;

use crate::names::{held, names, read, write};
use crate::weather_live::GSSimWeather;

/// Ticks between two readings of the wind.
const WIND_TICKS: f64 = 8.0;
/// Seconds of full snowfall that fill the cover.
const SNOW_FILL_SEC: f64 = 180.0;
/// Metres the camera moves at full disaster shake (GameSpice Natural Disasters' `GSDisasterShake.MAX_OFFSET`).
const SHAKE_METRES: f64 = 0.35;

/// How many disasters [param manager] runs (`GSDisasterManager.active_count`); a class with its own count is asked.
fn running(manager: &Gd<Object>, count: &StringName) -> i64 {
    static MANAGER: crate::stock::Stock =
        crate::stock::Stock::new("gs_disaster_manager.gd", &["active_count"]);
    if MANAGER.extends(manager) && MANAGER.own(manager) == 0 {
        return manager
            .get("_events")
            .try_to::<AnyArray>()
            .map_or(0, |events| events.len() as i64);
    }
    let asked = manager.clone().call(count, &[]);
    asked.try_to_relaxed().unwrap_or_default()
}

/// One step of a disaster node, in gs-sim unless its class has a `step` of its own.
#[cfg(feature = "disasters")]
fn stepped(node: Gd<Object>, _step: &StringName, delta: f64) {
    crate::disasters::turn(node, delta);
}

#[cfg(not(feature = "disasters"))]
fn stepped(mut node: Gd<Object>, step: &StringName, delta: f64) {
    node.call(step, &[delta.to_variant()]);
}

names!(SkyKeys {
    stream,
    _stream,
    _key,
    has_wind,
    wind_vector,
    gust_strength,
    gust_period,
});

/// A sky document's wind, read out once.
pub(crate) struct SkyWind {
    key: i64,
    wind: [f32; 3],
    strength: f64,
    period: f64,
}

impl SkyWind {
    /// `None` for a sky without wind.
    pub(crate) fn read(sky: &Gd<Object>, k: &SkyKeys) -> Option<Self> {
        if !read::<bool>(sky, &k.has_wind) {
            return None;
        }
        // The script makes the document's random stream on first use.
        let stream = held::<Object>(sky, &k._stream)
            .or_else(|| sky.clone().call(&k.stream, &[]).try_to().ok());
        let wind: Vector3 = read(sky, &k.wind_vector);
        Some(Self {
            key: stream.map_or(0, |s| read(&s, &k._key)),
            wind: [wind.x, wind.y, wind.z],
            strength: read(sky, &k.gust_strength),
            period: read(sky, &k.gust_period),
        })
    }

    /// The wind at `at` seconds of the sky, gusts included.
    pub(crate) fn at(&self, at: f64) -> Vector3 {
        let [x, y, z] = wind_at(self.key, self.wind, self.strength, self.period, at);
        Vector3::new(x, y, z)
    }
}

names!(StepKeys {
    wind,
    step,
    active_count,
});

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimMatchAir {
    k: StepKeys,
    sky_keys: SkyKeys,
    /// The authority rerolls; anyone else is told.
    #[var]
    authority: bool,
    /// Snow cover (0 to 1) when this sky began.
    #[var]
    depth_at_start: f64,
    hz: f64,
    now: f64,
    start: f64,
    /// Seconds of age a client was told, until its next tick dates the start; negative once dated.
    told_age: f64,
    slot: i64,
    change_ticks: f64,
    snow_rate: f64,
    sky: Option<SkyWind>,
    wind: Vector3,
    wind_given: Vector3,
    wind_to: Option<InstanceId>,
    manager: Option<Gd<Object>>,
    director: Option<Gd<Object>>,
    base: Base<RefCounted>,
}

#[godot_api]
impl IRefCounted for GSSimMatchAir {
    fn init(base: Base<RefCounted>) -> Self {
        Self {
            k: StepKeys::default(),
            sky_keys: SkyKeys::default(),
            authority: false,
            depth_at_start: 0.0,
            hz: 64.0,
            now: 0.0,
            start: 0.0,
            told_age: -1.0,
            slot: -1,
            change_ticks: 0.0,
            snow_rate: -0.5,
            sky: None,
            wind: Vector3::ZERO,
            wind_given: Vector3::ZERO,
            wind_to: None,
            manager: None,
            director: None,
            base,
        }
    }
}

#[godot_api]
impl GSSimMatchAir {
    #[constant]
    const API: i64 = 1;

    /// This sky has lasted `sv_weather_change_sec`: the authority's script rolls the next one, from the snow that lies.
    #[signal]
    fn reroll_due();

    /// A new sky, `since` seconds old: its parsed document (null when the air is still), how fast its snow lies, the
    /// seconds until the next roll (0: never) and the tick rate.
    #[func]
    fn take(
        &mut self,
        sky: Option<Gd<Object>>,
        snow_rate: f64,
        since: f64,
        change_sec: f64,
        hz: f64,
    ) {
        crate::calls::hit("GSSimMatchAir.take");
        self.hz = hz.max(1.0);
        self.change_ticks = change_sec * self.hz;
        self.start = self.now - since * self.hz;
        self.told_age = since;
        self.slot = -1;
        self.snow_rate = snow_rate;
        self.sky = sky.and_then(|s| SkyWind::read(&s, &self.sky_keys));
        self.blow();
    }

    /// The disaster nodes to step with the air; null for the ones that rest.
    #[func]
    fn watch(&mut self, manager: Option<Gd<Object>>, director: Option<Gd<Object>>) {
        crate::calls::hit("GSSimMatchAir.watch");
        self.manager = manager;
        self.director = director;
    }

    /// One tick: the clock, the wind (written to `bullets.wind` when it changed), a due reroll, the disasters.
    /// Nothing is borrowed while a script runs: rolling and disaster damage both call back into this object.
    #[func(gd_self)]
    pub(crate) fn step(mut this: Gd<Self>, now_tick: f64, bullets: Option<Gd<Object>>) {
        crate::calls::hit("GSSimMatchAir.step");
        if this.bind_mut().advance(now_tick) {
            this.emit_signal("reroll_due", &[]);
        }
        let (gust, manager, director, delta) = {
            let mut me = this.bind_mut();
            let gust = bullets.and_then(|b| me.gust_for(b));
            (gust, me.manager.clone(), me.director.clone(), 1.0 / me.hz)
        };
        let k = StepRef::of(&this);
        if let Some((mut bullets, wind)) = gust {
            write(&mut bullets, &k.wind, wind);
        }
        if let Some(director) = director.filter(Gd::is_instance_valid) {
            stepped(director, &k.step, delta);
        }
        if let Some(manager) = manager.filter(Gd::is_instance_valid)
            && running(&manager, &k.active_count) > 0
        {
            stepped(manager, &k.step, delta);
        }
    }

    /// Seconds of the current sky, the clock its gusts and thunder run on.
    #[func]
    pub(crate) fn age(&self) -> f64 {
        crate::calls::hit("GSSimMatchAir.age");
        self.seconds()
    }

    /// Snow cover now, 0 to 1.
    #[func]
    pub(crate) fn snow_depth(&self) -> f64 {
        crate::calls::hit("GSSimMatchAir.snow_depth");
        self.depth()
    }

    #[func]
    fn wind(&self) -> Vector3 {
        crate::calls::hit("GSSimMatchAir.wind");
        self.wind
    }
}

/// The names a step uses after the borrow ended.
struct StepRef {
    wind: StringName,
    step: StringName,
    active_count: StringName,
}

impl StepRef {
    fn of(air: &Gd<GSSimMatchAir>) -> Self {
        let me = air.bind();
        Self {
            wind: me.k.wind.clone(),
            step: me.k.step.clone(),
            active_count: me.k.active_count.clone(),
        }
    }
}

impl GSSimMatchAir {
    /// Moves the clock; true when the authority should roll the next sky.
    fn advance(&mut self, now_tick: f64) -> bool {
        self.now = now_tick;
        if self.told_age >= 0.0 {
            if !self.authority {
                self.start = now_tick - self.told_age * self.hz;
            }
            self.told_age = -1.0;
        }
        let slot = ((now_tick - self.start) / WIND_TICKS) as i64;
        if slot == self.slot {
            return false;
        }
        self.slot = slot;
        self.blow();
        let due =
            self.authority && self.change_ticks > 0.0 && now_tick - self.start >= self.change_ticks;
        if due {
            self.depth_at_start = self.depth();
        }
        due
    }

    fn blow(&mut self) {
        let at = self.slot.max(0) as f64 * WIND_TICKS / self.hz;
        self.wind = self.sky.as_ref().map_or(Vector3::ZERO, |s| s.at(at));
    }

    /// The bullets and their new wind, when these bullets have not had it.
    fn gust_for(&mut self, bullets: Gd<Object>) -> Option<(Gd<Object>, Vector3)> {
        let to = Some(bullets.instance_id());
        if self.wind == self.wind_given && self.wind_to == to {
            return None;
        }
        self.wind_given = self.wind;
        self.wind_to = to;
        Some((bullets, self.wind))
    }

    fn seconds(&self) -> f64 {
        (self.now - self.start).max(0.0) / self.hz
    }

    fn depth(&self) -> f64 {
        (self.depth_at_start + self.snow_rate * self.seconds() / SNOW_FILL_SEC).clamp(0.0, 1.0)
    }
}

names!(ViewKeys {
    set_speed,
    shake_at,
    active_count,
});

/// The client's weather node, wind sound and disaster shake, driven once a frame from a `GSSimMatchAir`.
#[derive(GodotClass)]
#[class(base = Node)]
pub struct GSSimMatchAirView {
    k: ViewKeys,
    frame: Gd<GSSimWeather>,
    air: Option<Gd<GSSimMatchAir>>,
    weather: Option<Gd<Node3D>>,
    sound: Option<Gd<Node>>,
    shaken: Option<Gd<Object>>,
    shake_to: StringName,
    shake: Vector3,
    heard: Option<Vector3>,
    seconds: f64,
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimMatchAirView {
    fn init(base: Base<Node>) -> Self {
        Self {
            k: ViewKeys::default(),
            frame: GSSimWeather::new_gd(),
            air: None,
            weather: None,
            sound: None,
            shaken: None,
            shake_to: StringName::default(),
            shake: Vector3::ZERO,
            heard: None,
            seconds: 0.0,
            base,
        }
    }

    fn process(&mut self, delta: f64) {
        let Some(air) = self.air.clone() else {
            return;
        };
        let Some(camera) = self.base().get_viewport().and_then(|v| v.get_camera_3d()) else {
            return;
        };
        let eye = camera.get_global_position();
        let (age, wind, manager) = {
            let air = air.bind();
            (air.seconds(), air.wind, air.manager.clone())
        };
        if let Some(weather) = self.weather.clone().filter(Gd::is_instance_valid) {
            self.frame.bind().advance(weather, delta, eye, age);
        }
        if self.heard != Some(wind) {
            self.heard = Some(wind);
            if let Some(mut sound) = self.sound.clone().filter(Gd::is_instance_valid) {
                crate::snow_live::set_speed(&mut sound, f64::from(wind.length()));
            }
        }
        self.shake(delta, eye, manager);
    }
}

#[godot_api]
impl GSSimMatchAirView {
    #[constant]
    const API: i64 = 1;

    /// What to drive: the weather node, the wind sound, and the object whose `shake_to` property (a Vector3 in camera
    /// space, in metres) takes the disasters' shake.
    #[func]
    fn show(
        &mut self,
        air: Option<Gd<GSSimMatchAir>>,
        weather: Option<Gd<Node3D>>,
        sound: Option<Gd<Node>>,
        shaken: Option<Gd<Object>>,
        shake_to: StringName,
    ) {
        crate::calls::hit("GSSimMatchAirView.show");
        self.air = air;
        self.weather = weather;
        self.sound = sound;
        self.shaken = shaken;
        self.shake_to = shake_to;
        self.heard = None;
    }
}

impl GSSimMatchAirView {
    fn shake(&mut self, delta: f64, eye: Vector3, manager: Option<Gd<Object>>) {
        let amount = manager
            .filter(Gd::is_instance_valid)
            .filter(|m| running(m, &self.k.active_count) > 0)
            .and_then(|mut m| {
                m.call(&self.k.shake_at, &[eye.to_variant()])
                    .try_to_relaxed::<f64>()
                    .ok()
            })
            .unwrap_or(0.0);
        self.seconds += delta;
        let next = offset(amount, self.seconds);
        if next == self.shake {
            return;
        }
        self.shake = next;
        if let Some(mut shaken) = self.shaken.clone().filter(Gd::is_instance_valid) {
            write(&mut shaken, &self.shake_to, next);
        }
    }
}

/// The camera's offset at a shake of `amount` (0 to 1), as `GSDisasterShake` moves it.
fn offset(amount: f64, t: f64) -> Vector3 {
    if amount <= 0.0 {
        return Vector3::ZERO;
    }
    let k = amount * amount * SHAKE_METRES;
    Vector3::new(
        (k * ((t * 43.0).sin() * 0.6 + (t * 71.3).sin() * 0.4)) as f32,
        (k * ((t * 37.7 + 1.3).sin() * 0.6 + (t * 59.1).sin() * 0.4)) as f32,
        0.0,
    )
}
