//! The frame of the addon's four views, and of its camera shake.

use super::GSSimDisasters;
use super::facts::{Event, flat, unit};
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::classes::cpu_particles_3d::Parameter;
use godot::classes::{AudioStreamPlayer, Camera3D, ColorRect, CpuParticles3D};
use godot::global::linear_to_db;
use godot::prelude::*;

/// `GSDisasterStormView.RAIN_HEIGHT`.
const RAIN_HEIGHT: f32 = 22.0;
/// `GSDisasterShake.MAX_OFFSET`.
const MAX_OFFSET: f64 = 0.35;

names!(Keys {
    event,
    viewer_position,
    presence,
    snow,
    camera,
    manager,
    strength,
    current,
    shake_at,
    _t,
    _age,
    _dust,
    _rumble,
    _rain,
    _dim,
    _flash,
    _flash_level,
    _bolts,
    _thunder,
    _bed,
    _funnel,
    _ring_nodes,
    _debris,
    _roar,
    _flakes,
    _veil,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const HOOKS: &[&str] = &["refresh", "update_view", "viewer_position", "presence"];
/// `refresh` or `update_view`.
const FRAME: u32 = 1 | 2;
const VIEWER: u32 = 4;
const PRESENCE: u32 = 8;

static QUAKE: Stock = Stock::new("gs_disaster_quake_view.gd", HOOKS);
static STORM: Stock = Stock::new("gs_disaster_storm_view.gd", HOOKS);
static TORNADO: Stock = Stock::new("gs_disaster_tornado_view.gd", HOOKS);
static WIND: Stock = Stock::new("gs_disaster_wind_view.gd", HOOKS);

type Draw = fn(&mut Look, &Keys);

fn stock(view: &Gd<Object>) -> Option<(u32, Draw)> {
    let all: [(&Stock, Draw); 4] = [
        (&QUAKE, |l, k| l.quake(k)),
        (&STORM, |l, k| l.storm(k)),
        (&TORNADO, |l, k| l.tornado(k)),
        (&WIND, |l, k| l.wind(k)),
    ];
    all.into_iter()
        .find(|(stock, _)| stock.extends(view))
        .map(|(stock, draw)| (stock.own(view), draw))
}

/// Whether a view's frame is drawn here: one of the addon's, its frame not overridden.
pub(super) fn draws(view: &Gd<Object>) -> bool {
    stock(view).is_some_and(|(own, _)| own & FRAME == 0)
}

/// `update_view` of one of the addon's views.
pub(super) fn draw(view: &mut Gd<Object>, ev: &Event, delta: f64) {
    let Some((own, draw)) = stock(view) else {
        return;
    };
    let mut look = Look {
        view: view.clone(),
        ev,
        own,
        delta,
    };
    KEYS.with(|k| draw(&mut look, k));
}

/// `GSDisasterView.db`.
fn db(loudness: f64, full: f64) -> f32 {
    if loudness <= 0.001 {
        return -80.0;
    }
    (linear_to_db(loudness) + full).min(6.0) as f32
}

struct Look<'a> {
    view: Gd<Object>,
    ev: &'a Event,
    own: u32,
    delta: f64,
}

impl Look<'_> {
    fn particles(&self, name: &StringName) -> Option<Gd<CpuParticles3D>> {
        held(&self.view, name)
    }

    fn volume(&self, name: &StringName, loudness: f64, full: f64) {
        if let Some(mut player) = held::<AudioStreamPlayer>(&self.view, name) {
            player.set_volume_db(db(loudness, full));
        }
    }

    fn fade(&self, name: &StringName, alpha: f64) {
        if let Some(mut rect) = held::<ColorRect>(&self.view, name) {
            let mut color = rect.get_color();
            color.a = alpha as f32;
            rect.set_color(color);
        }
    }

    /// Where the viewer looks from.
    fn viewer(&mut self, k: &Keys) -> Vector3 {
        if self.own & VIEWER != 0 {
            return self
                .view
                .call(&k.viewer_position, &[])
                .try_to()
                .unwrap_or(self.ev.origin);
        }
        let node = self.view.clone().try_cast::<Node>().ok();
        node.filter(|n| n.is_inside_tree())
            .and_then(|n| n.get_viewport())
            .and_then(|v| v.get_camera_3d())
            .map_or(self.ev.origin, |camera| camera.get_global_position())
    }

    /// 0..1: full well inside the radius, nothing at its edge.
    fn presence(&mut self, at: Vector3, k: &Keys) -> f64 {
        if self.own & PRESENCE != 0 {
            return self
                .view
                .call(&k.presence, &[at.to_variant()])
                .try_to_relaxed()
                .unwrap_or_default();
        }
        presence(self.ev, at)
    }

    fn quake(&mut self, k: &Keys) {
        let ev = self.ev;
        let at = self.viewer(k);
        let here = unit(1.0 - flat(at, ev.origin) / (ev.radius * 1.3)) * ev.envelope();
        if let Some(mut dust) = self.particles(&k._dust) {
            dust.set_global_position(Vector3::new(at.x, ev.origin.y, at.z));
            dust.set_emitting(here > 0.05);
            let mut color = dust.get_color();
            color.a = (0.4 * here) as f32;
            dust.set_color(color);
        }
        let loud = here * (0.5 * ev.intensity + 0.3).clamp(0.3, 1.0);
        self.volume(&k._rumble, loud, -2.0);
    }

    fn storm(&mut self, k: &Keys) {
        let ev = self.ev;
        let at = self.viewer(k);
        let here = self.presence(at, k) * ev.envelope();
        if let Some(mut rain) = self.particles(&k._rain) {
            rain.set_global_position(at + Vector3::new(0.0, RAIN_HEIGHT, 0.0));
            rain.set_emitting(here > 0.02);
            rain.set_color(Color::from_rgba(0.8, 0.86, 1.0, (0.8 * here) as f32));
        }
        self.fade(&k._dim, 0.32 * here * ev.intensity.clamp(0.3, 1.5));
        let level = (read::<f64>(&self.view, &k._flash_level) - self.delta * 3.5).max(0.0);
        write(&mut self.view, &k._flash_level, level);
        self.fade(&k._flash, level);
        self.volume(&k._bed, here * ev.intensity.clamp(0.3, 1.2), -8.0);
        self.bolts(k);
        self.thunder(k);
    }

    /// Flickers each bolt until its time is up. A row is the bolt and the seconds it has left.
    fn bolts(&mut self, k: &Keys) {
        let mut bolts: VarArray = read(&self.view, &k._bolts);
        for i in (0..bolts.len()).rev() {
            let mut row: VarArray = bolts.at(i).try_to().unwrap_or_default();
            if row.len() < 2 {
                bolts.remove(i);
                continue;
            }
            let left = row.at(1).try_to_relaxed::<f64>().unwrap_or_default() - self.delta;
            row.set(1, &left.to_variant());
            match row.at(0).try_to::<Gd<Node3D>>() {
                Ok(mut bolt) if left > 0.0 => bolt.set_visible(left % 0.1 > 0.03),
                Ok(mut bolt) => {
                    bolt.queue_free();
                    bolts.remove(i);
                }
                Err(_) => {
                    bolts.remove(i);
                }
            }
        }
    }

    /// Plays each clap once its sound has arrived. A row is the seconds left and the player.
    fn thunder(&mut self, k: &Keys) {
        let mut claps: VarArray = read(&self.view, &k._thunder);
        for i in (0..claps.len()).rev() {
            let mut row: VarArray = claps.at(i).try_to().unwrap_or_default();
            if row.len() < 2 {
                claps.remove(i);
                continue;
            }
            let left = row.at(0).try_to_relaxed::<f64>().unwrap_or_default() - self.delta;
            row.set(0, &left.to_variant());
            if left <= 0.0 {
                if let Ok(mut player) = row.at(1).try_to::<Gd<AudioStreamPlayer>>() {
                    player.play();
                }
                claps.remove(i);
            }
        }
    }

    fn tornado(&mut self, k: &Keys) {
        let ev = self.ev;
        let centre = ev.centre(ev.elapsed);
        let env = ev.envelope();
        if let Some(mut funnel) = held::<Node3D>(&self.view, &k._funnel) {
            funnel.set_global_position(Vector3::new(centre.x, ev.origin.y, centre.z));
            funnel.set_scale(Vector3::ONE * (0.15 + 0.85 * env) as f32);
            funnel.set_visible(env > 0.01);
        }
        let age: f64 = read(&self.view, &k._age);
        let turn = self.delta * ev.intensity.clamp(0.5, 2.0);
        let rings = self.view.get(&k._ring_nodes);
        if let Ok(rings) = rings.try_to::<godot::builtin::AnyArray>() {
            for (i, ring) in rings.iter_shared().enumerate() {
                let Ok(mut ring) = ring.try_to::<Gd<Node3D>>() else {
                    continue;
                };
                let i = i as f64;
                ring.rotate_y((turn * (1.6 + 0.35 * i)) as f32);
                let mut at = ring.get_position();
                at.x = ((age * 0.9 + i * 0.55).sin() * 0.35 * i) as f32;
                at.z = ((age * 0.7 + i * 0.5).cos() * 0.35 * i) as f32;
                ring.set_position(at);
            }
        }
        for name in [&k._debris, &k._dust] {
            if let Some(mut dust) = self.particles(name) {
                dust.set_emitting(env > 0.05);
            }
        }
        let near = unit(1.0 - flat(self.viewer(k), centre) / (ev.radius * 2.5));
        self.volume(&k._roar, near * env, -3.0);
    }

    fn wind(&mut self, k: &Keys) {
        let ev = self.ev;
        let at = self.viewer(k);
        let gust = ev.gust(ev.elapsed);
        let here = self.presence(at, k) * ev.envelope();
        let dir = ev.heading();
        let speed = 10.0 * ev.intensity * gust;
        if let Some(mut flakes) = self.particles(&k._flakes) {
            flakes.set_global_position(at - dir * 18.0 + Vector3::new(0.0, 4.0, 0.0));
            flakes.set_direction(dir + Vector3::new(0.0, -0.05, 0.0));
            flakes.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, (speed * 1.6) as f32);
            flakes.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, (speed * 2.6) as f32);
            flakes.set_emitting(here > 0.02);
        }
        let white = if read(&self.view, &k.snow) {
            0.45
        } else {
            0.18
        };
        self.fade(&k._veil, white * here * gust * ev.intensity.clamp(0.3, 1.5));
        self.volume(&k._bed, here * gust * ev.intensity.clamp(0.3, 1.3), -5.0);
    }
}

fn presence(ev: &Event, at: Vector3) -> f64 {
    let past = flat(at, ev.origin) - ev.radius * 0.6;
    unit(1.0 - past / (ev.radius * 0.4).max(0.001))
}

#[godot_api(secondary)]
impl GSSimDisasters {
    /// `update_view` of one of the addon's views, for a class that overrides its frame and calls the stock one.
    #[func(gd_self)]
    fn draw(_this: Gd<Self>, mut view: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimDisasters.draw");
        let event = KEYS.with(|k| held::<Object>(&view, &k.event));
        if let Some(event) = event {
            draw(&mut view, &Event::read(&event), delta);
        }
    }

    /// `GSDisasterView.presence`.
    #[func]
    fn presence(&self, ev: Gd<Object>, at: Vector3) -> f64 {
        crate::calls::hit("GSSimDisasters.presence");
        presence(&Event::read(&ev), at)
    }

    /// `GSDisasterShake.step`: offsets the camera by its manager's shake where it stands.
    #[func(gd_self)]
    pub(crate) fn shake(_this: Gd<Self>, mut node: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimDisasters.shake");
        KEYS.with(|k| {
            let Some(mut camera) = held::<Camera3D>(&node, &k.camera) else {
                return;
            };
            let t = read::<f64>(&node, &k._t) + delta;
            write(&mut node, &k._t, t);
            let strength: f64 = read(&node, &k.strength);
            let amount = held::<Object>(&node, &k.manager).map_or(0.0, |mut manager| {
                let at = camera.get_global_position();
                static MANAGER: crate::stock::Stock =
                    crate::stock::Stock::new("gs_disaster_manager.gd", &["shake_at"]);
                if MANAGER.extends(&manager) && MANAGER.own(&manager) == 0 {
                    return held::<GSSimDisasters>(&manager, &StringName::from("_native"))
                        .map_or(0., |native| {
                            GSSimDisasters::shake_at(native, manager, at) * strength
                        });
                }
                let shake = manager.call(&k.shake_at, &[at.to_variant()]);
                shake.try_to_relaxed::<f64>().unwrap_or_default() * strength
            });
            write(&mut node, &k.current, amount);
            // Two incommensurate sines per axis read as noise without a noise resource.
            let reach = amount * amount * MAX_OFFSET;
            let side = (t * 43.0).sin() * 0.6 + (t * 71.3).sin() * 0.4;
            let rise = (t * 37.7 + 1.3).sin() * 0.6 + (t * 59.1).sin() * 0.4;
            camera.set_h_offset((reach * side) as f32);
            camera.set_v_offset((reach * rise) as f32);
        });
    }
}
