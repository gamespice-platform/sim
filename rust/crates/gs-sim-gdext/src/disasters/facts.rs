//! What an event's record says at a moment: its envelope, the funnel's place, the gusts, and each kind's wind and shake.

use super::GSSimDisasters;
use crate::names::{names, read};
use crate::ribbons::v;
use crate::stock::Stock;
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;
use gs_sim_disasters::{Funnel, Quake, Wind, push_accel};
use gs_sim_math::Vec3;
use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::TAU;

/// `GSDisasterEvent.RAMP_IN` and `RAMP_OUT`.
const RAMP_IN: f64 = 6.0;
const RAMP_OUT: f64 = 8.0;
/// `GSDisasterTornado.SPEED_CAP`.
const SPEED_CAP: f64 = 38.0;

names!(Record {
    seed,
    origin,
    radius,
    intensity,
    duration,
    elapsed,
    heading,
});

thread_local! {
    static RECORD: Record = Record::default();
    static DICE: RefCell<HashMap<i64, Dice>> = RefCell::default();
}

/// The angles an event's seed draws once: the funnel's sway and the two gust waves.
#[derive(Clone, Copy)]
struct Dice {
    sway: f64,
    slow: f64,
    slower: f64,
}

/// `GSDisasterEvent.rng(salt)`.
pub(super) fn stream(seed: i64, salt: i64) -> Gd<RandomNumberGenerator> {
    let mut rng = RandomNumberGenerator::new_gd();
    let hash = varray![&seed.to_variant(), &salt.to_variant()]
        .to_variant()
        .hash_u32();
    rng.set_seed(u64::from(hash));
    rng
}

impl Dice {
    fn of(seed: i64) -> Self {
        DICE.with_borrow_mut(|known| {
            if let Some(dice) = known.get(&seed) {
                return *dice;
            }
            if known.len() >= 64 {
                known.clear();
            }
            let angle = |rng: &mut Gd<RandomNumberGenerator>| f64::from(rng.randf()) * TAU;
            let sway = angle(&mut stream(seed, 7));
            let mut gusts = stream(seed, 3);
            let slow = angle(&mut gusts);
            let slower = angle(&mut gusts);
            let dice = Self { sway, slow, slower };
            known.insert(seed, dice);
            dice
        })
    }
}

pub(super) fn unit(x: f64) -> f64 {
    x.clamp(0.0, 1.0)
}

pub(super) fn out(p: Vec3) -> Vector3 {
    Vector3::new(p.x, p.y, p.z)
}

/// The distance over the ground.
pub(super) fn flat(a: Vector3, b: Vector3) -> f64 {
    f64::from(Vector2::new(a.x - b.x, a.z - b.z).length())
}

/// An event's record as it stands.
pub(super) struct Event {
    pub node: Gd<Object>,
    pub seed: i64,
    pub origin: Vector3,
    pub radius: f64,
    pub intensity: f64,
    pub duration: f64,
    pub elapsed: f64,
    heading: f64,
}

impl Event {
    pub fn read(node: &Gd<Object>) -> Self {
        RECORD.with(|k| Self {
            node: node.clone(),
            seed: read(node, &k.seed),
            origin: read(node, &k.origin),
            radius: read(node, &k.radius),
            intensity: read(node, &k.intensity),
            duration: read(node, &k.duration),
            elapsed: read(node, &k.elapsed),
            heading: read(node, &k.heading),
        })
    }

    /// 0..1: how far the event has come up, or gone down again.
    pub fn envelope(&self) -> f64 {
        let third = self.duration / 3.0;
        let up = unit(self.elapsed / RAMP_IN.min(third).max(0.001));
        let left = (self.duration - self.elapsed).max(0.0);
        let down = unit(left / RAMP_OUT.min(third).max(0.001));
        let x = up.min(down);
        x * x * (3.0 - 2.0 * x)
    }

    pub fn heading(&self) -> Vector3 {
        Vector3::new(self.heading.sin() as f32, 0.0, self.heading.cos() as f32)
    }

    /// The gust factor at `t`, 0.3 to 1.
    pub fn gust(&self, t: f64) -> f64 {
        let dice = Dice::of(self.seed);
        0.65 + 0.35 * (t * 0.8 + dice.slow).sin() * (t * 0.27 + dice.slower).sin()
    }

    pub fn full_wind(&self) -> Vector3 {
        self.heading()
            * 10.0
            * self.intensity as f32
            * self.gust(self.elapsed) as f32
            * self.envelope() as f32
    }

    /// The funnel's axis at `t`, on the ground plane of the origin.
    pub fn centre(&self, t: f64) -> Vector3 {
        let speed = 3.0 + 2.0 * self.intensity;
        let fwd = self.heading();
        let side = Vector3::new(fwd.z, 0.0, -fwd.x);
        let sway = (t * 0.22 + Dice::of(self.seed).sway).sin() * self.radius * 0.35;
        self.origin + fwd * (speed * (t - self.duration * 0.5)) as f32 + side * sway as f32
    }

    /// Where the funnel hurts rather than only moves.
    pub fn core(&self) -> f64 {
        3.0 + 2.0 * self.intensity
    }

    pub fn wind(&self, gain: f64, cap: f64) -> Wind {
        Wind {
            origin: v(self.origin),
            radius: self.radius,
            full: v(self.full_wind()),
            gain,
            cap,
        }
    }

    /// `strength` and `lift` are what a person gets of the flow.
    pub fn funnel(&self, strength: f64, lift: f64) -> Funnel {
        Funnel {
            centre: v(self.centre(self.elapsed)),
            radius: self.radius,
            intensity: self.intensity,
            envelope: self.envelope(),
            speed_cap: SPEED_CAP,
            strength,
            lift,
        }
    }

    pub fn quake(&self) -> Quake {
        Quake {
            origin: v(self.origin),
            radius: self.radius,
            intensity: self.intensity,
            envelope: self.envelope(),
        }
    }

    fn quake_shake(&self, at: Vector3) -> f64 {
        let near = unit(1.0 - flat(at, self.origin) / (self.radius * 1.3));
        let jolt = 0.85 + 0.15 * (self.elapsed * 9.0).sin();
        unit((0.25 + 0.4 * self.intensity) * near * self.envelope() * jolt)
    }

    fn funnel_shake(&self, at: Vector3) -> f64 {
        let d = flat(at, self.centre(self.elapsed));
        unit(1.0 - d / (self.radius * 0.8))
            * self.envelope()
            * (0.3 * self.intensity).clamp(0.0, 0.5)
    }
}

/// The addon's own kinds; anything else is asked through its script.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Which {
    Wind,
    Tornado,
    Earthquake,
    Thunderstorm,
    Other,
}

/// The steps of a kind a game's class may override, as bits of [`kind_of`]'s answer.
const HOOKS: &[&str] = &["server_tick", "shake_at", "wind_at", "_falloff"];
pub(super) const TICK: u32 = 1;
const SHAKE: u32 = 2;
pub(super) const WIND: u32 = 4;
pub(super) const FALLOFF: u32 = 8;

static WIND_KIND: Stock = Stock::new("gs_disaster_wind.gd", HOOKS);
static TORNADO: Stock = Stock::new("gs_disaster_tornado.gd", HOOKS);
static EARTHQUAKE: Stock = Stock::new("gs_disaster_earthquake.gd", HOOKS);
static THUNDERSTORM: Stock = Stock::new("gs_disaster_thunderstorm.gd", HOOKS);

/// Which of the addon's kinds `kind` is or extends, and the steps its class overrides.
pub(super) fn kind_of(kind: &Gd<Object>) -> (Which, u32) {
    [
        (Which::Wind, &WIND_KIND),
        (Which::Tornado, &TORNADO),
        (Which::Earthquake, &EARTHQUAKE),
        (Which::Thunderstorm, &THUNDERSTORM),
    ]
    .into_iter()
    .find(|(_, stock)| stock.extends(kind))
    .map_or((Which::Other, u32::MAX), |(which, stock)| {
        (which, stock.own(kind))
    })
}

fn stock_shake(which: Which, ev: &Event, at: Vector3) -> f64 {
    match which {
        Which::Earthquake => ev.quake_shake(at),
        Which::Tornado => ev.funnel_shake(at),
        _ => 0.0,
    }
}

fn stock_wind(which: Which, ev: &Event, at: Vector3) -> Vector3 {
    match which {
        Which::Wind => out(ev.wind(0.0, 0.0).at(v(at))),
        Which::Tornado => {
            let flow = ev.funnel(1.0, 1.0).flow(v(at));
            Vector3::new(flow.x, 0.0, flow.z)
        }
        _ => Vector3::ZERO,
    }
}

/// The camera shake of one event at a point.
pub(super) fn shake(kind: &mut Gd<Object>, ev: &Event, at: Vector3) -> f64 {
    let (which, own) = kind_of(kind);
    if own & SHAKE == 0 {
        return stock_shake(which, ev, at);
    }
    kind.call("shake_at", &[ev.node.to_variant(), at.to_variant()])
        .try_to_relaxed()
        .unwrap_or_default()
}

/// The wind of one event at a point.
pub(super) fn wind(kind: &mut Gd<Object>, ev: &Event, at: Vector3) -> Vector3 {
    let (which, own) = kind_of(kind);
    if own & WIND == 0 {
        return stock_wind(which, ev, at);
    }
    kind.call("wind_at", &[ev.node.to_variant(), at.to_variant()])
        .try_to()
        .unwrap_or_default()
}

/// What the addon's scripts ask about one record.
#[godot_api(secondary)]
impl GSSimDisasters {
    /// `GSDisasterEvent.envelope`.
    #[func]
    fn envelope(&self, ev: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimDisasters.envelope");
        Event::read(&ev).envelope()
    }

    /// `GSDisasterWind.gust`.
    #[func]
    fn gust(&self, ev: Gd<Object>, t: f64) -> f64 {
        crate::calls::hit("GSSimDisasters.gust");
        Event::read(&ev).gust(t)
    }

    /// `GSDisasterWind.full_wind`.
    #[func]
    fn full_wind(&self, ev: Gd<Object>) -> Vector3 {
        crate::calls::hit("GSSimDisasters.full_wind");
        Event::read(&ev).full_wind()
    }

    /// `GSDisasterWind.push_accel`.
    #[func]
    fn push_accel(&self, wind: Vector3, velocity: Vector3, gain: f64, cap: f64) -> Vector3 {
        crate::calls::hit("GSSimDisasters.push_accel");
        out(push_accel(v(wind), v(velocity), gain, cap))
    }

    /// `GSDisasterTornado.centre`.
    #[func]
    fn centre(&self, ev: Gd<Object>, t: f64) -> Vector3 {
        crate::calls::hit("GSSimDisasters.centre");
        Event::read(&ev).centre(t)
    }

    /// `GSDisasterTornado.flow_at`.
    #[func]
    fn flow_at(&self, ev: Gd<Object>, at: Vector3) -> Vector3 {
        crate::calls::hit("GSSimDisasters.flow_at");
        out(Event::read(&ev).funnel(1.0, 1.0).flow(v(at)))
    }

    /// `GSDisasterEarthquake._falloff`.
    #[func]
    fn falloff(&self, ev: Gd<Object>, at: Vector3) -> f64 {
        crate::calls::hit("GSSimDisasters.falloff");
        Event::read(&ev).quake().falloff(v(at))
    }

    /// The `shake_at` of one of the addon's own kinds, whatever its class overrides.
    #[func]
    fn kind_shake(&self, kind: Gd<Object>, ev: Gd<Object>, at: Vector3) -> f64 {
        crate::calls::hit("GSSimDisasters.kind_shake");
        stock_shake(kind_of(&kind).0, &Event::read(&ev), at)
    }

    /// The `wind_at` of one of the addon's own kinds, whatever its class overrides.
    #[func]
    fn kind_wind(&self, kind: Gd<Object>, ev: Gd<Object>, at: Vector3) -> Vector3 {
        crate::calls::hit("GSSimDisasters.kind_wind");
        stock_wind(kind_of(&kind).0, &Event::read(&ev), at)
    }
}
