//! `GSSimWeather`: a frame of GameSpice Weather's `GSWeather.advance`: the clock and wind, the precipitation handover,
//! the lightning and thunder of the frame, the flash and its bolt, and the fog of a new document (`fog`). The state stays
//! in the node's own variables.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::builtin::VarDictionary;
use godot::classes::{Camera3D, Environment, MeshInstance3D};
use godot::prelude::*;
use gs_sim_weather::{Storm, Strike, wind_at};

use crate::names::{held, names, read, write};

mod bolt;
mod fog;

/// A time step larger than this skips events rather than replaying them (`GSWeather.MAX_STEP`).
const MAX_STEP: f64 = 5.0;

names!(Keys {
    doc,
    config,
    fade_in,
    _time,
    _clock,
    _wind,
    _ramp,
    _fog_dirty,
    _fog_saved,
    _env_warned,
    _ref_warned,
    _sky,
    environment_ref,
    fog_colour,
    fog_start,
    fog_end,
    fog_max_density,
    _fog_from,
    _fog_full,
    _fx,
    _fx_has_gust,
    _fx_quality,
    _fx_density,
    _env,
    _flashing,
    _flash_base_bg,
    _flash_base_amb,
    _flash_level,
    _bolt,
    _bolt_slot,
    _last_t,
    _have_t,
    _stream,
    _key,
    stream,
    has_fog,
    has_wind,
    wind_vector,
    gust_strength,
    gust_period,
    has_thunder,
    thunder_interval,
    thunder_chance,
    thunder_centre,
    thunder_min_distance,
    thunder_max_distance,
    thunder_height,
    flash_sky,
    flash_ambient,
    flash_duration,
    bolt,
    speed_of_sound,
    ambience_thunder,
    quality,
    density_scale,
    allow_flashes,
    flash_scale,
    set_gust,
    advance,
    lightning,
    thunder,
});

/// `is_equal_approx` of two script floats.
fn close(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < (0.00001 * a.abs()).max(0.00001)
}

fn point(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn vector(p: [f32; 3]) -> Vector3 {
    Vector3::new(p[0], p[1], p[2])
}

/// One frame's view of the node.
struct Frame {
    node: Gd<Node3D>,
    doc: Gd<Object>,
    config: Option<Gd<Object>>,
    time: f64,
    camera: Vector3,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeather {
    k: Keys,
}

#[godot_api]
impl GSSimWeather {
    #[constant]
    const API: i64 = 1;

    /// `GSWeather.advance` for `node`.
    #[func]
    pub(crate) fn advance(&self, node: Gd<Node3D>, delta: f64, camera: Vector3, match_time: f64) {
        crate::calls::hit("GSSimWeather.advance");
        let k = &self.k;
        let mut node = node;
        let Some(doc) = held::<Object>(&node, &k.doc) else {
            return;
        };
        let time = if match_time >= 0.0 {
            match_time
        } else {
            let clock = read::<f64>(&node, &k._clock) + delta;
            write(&mut node, &k._clock, clock);
            clock
        };
        write(&mut node, &k._time, time);
        let wind = if read(&doc, &k.has_wind) {
            vector(wind_at(
                self.key(&doc),
                point(read(&doc, &k.wind_vector)),
                read(&doc, &k.gust_strength),
                read(&doc, &k.gust_period),
                time,
            ))
        } else {
            Vector3::ZERO
        };
        write(&mut node, &k._wind, wind);
        let mut ramp: f64 = read(&node, &k._ramp);
        if ramp < 1.0 {
            let fade: f64 = read(&node, &k.fade_in);
            ramp = if fade > 0.0 {
                (ramp + delta / fade).min(1.0)
            } else {
                1.0
            };
            write(&mut node, &k._ramp, ramp);
            if read(&doc, &k.has_fog) {
                Self::fade_fog(k, &mut node, ramp);
            }
        }
        let mut frame = Frame {
            config: held(&node, &k.config),
            node,
            doc,
            time,
            camera,
        };
        self.precipitation(&mut frame, ramp, wind, delta);
        if read(&frame.node, &k._fog_dirty) {
            self.apply_fog(&mut frame, ramp);
        }
        let storm = self.storm(&frame.doc);
        self.events(&mut frame, &storm);
        // A listener may have cleared the weather.
        if held::<Object>(&frame.node, &k.doc).is_some_and(|now| now == frame.doc) {
            self.flash(&mut frame, &storm);
        }
    }

    /// The world's light as it was before the flash, and no bolt: for a weather that is taken down.
    #[func]
    fn end_flash(&self, node: Gd<Node3D>) {
        crate::calls::hit("GSSimWeather.end_flash");
        let mut node = node;
        self.stop_flash(&mut node);
    }

    /// The trunk and two branches of strike `slot` of `doc`, from `top` down to `bottom`.
    #[func]
    fn bolt_points(
        &self,
        doc: Gd<Object>,
        slot: i64,
        top: Vector3,
        bottom: Vector3,
    ) -> Array<PackedVector3Array> {
        crate::calls::hit("GSSimWeather.bolt_points");
        self.lines(&doc, slot, top, bottom)
            .iter()
            .map(|line| line.iter().map(|&p| vector(p)).collect())
            .collect()
    }

    /// The mesh of that bolt as `viewer` sees it, `width` metres wide.
    #[func]
    fn bolt_mesh(
        &self,
        lines: Array<PackedVector3Array>,
        viewer: Vector3,
        width: f64,
    ) -> Gd<godot::classes::ArrayMesh> {
        crate::calls::hit("GSSimWeather.bolt_mesh");
        let lines: Vec<Vec<[f32; 3]>> = lines
            .iter_shared()
            .map(|line| line.as_slice().iter().map(|&p| point(p)).collect())
            .collect();
        bolt::mesh(&lines, viewer, width)
    }
}

impl GSSimWeather {
    /// The fog of a fading document, once it is written. A script from before `_fog_full` has it written anew.
    fn fade_fog(k: &Keys, node: &mut Gd<Node3D>, ramp: f64) {
        let Ok(full) = node.get(&k._fog_full).try_to::<f64>() else {
            return write(node, &k._fog_dirty, true);
        };
        if read::<bool>(node, &k._fog_dirty) {
            return;
        }
        if let Some(mut env) = held::<Environment>(node, &k._env) {
            let from: f64 = read(node, &k._fog_from);
            env.set_fog_density((from + (full - from) * ramp) as f32);
        }
    }

    /// The key of the document's random stream, which the script makes on first use.
    fn key(&self, doc: &Gd<Object>) -> i64 {
        let stream = held::<Object>(doc, &self.k._stream).or_else(|| {
            doc.clone()
                .call(&self.k.stream, &[])
                .try_to::<Gd<Object>>()
                .ok()
        });
        stream.map_or(0, |s| read(&s, &self.k._key))
    }

    fn storm(&self, doc: &Gd<Object>) -> Storm {
        let k = &self.k;
        if !read::<bool>(doc, &k.has_thunder) {
            return Storm::default();
        }
        Storm {
            key: self.key(doc),
            has_thunder: true,
            interval: read(doc, &k.thunder_interval),
            chance: read(doc, &k.thunder_chance),
            centre: point(read(doc, &k.thunder_centre)),
            min_distance: read(doc, &k.thunder_min_distance),
            max_distance: read(doc, &k.thunder_max_distance),
            height: read(doc, &k.thunder_height),
            flash_duration: read(doc, &k.flash_duration),
            speed_of_sound: read(doc, &k.speed_of_sound),
            sounds: read::<Array<StringName>>(doc, &k.ambience_thunder).len() as i64,
        }
    }

    /// `GSWeather._sync_fx`: GameSpice FX marks itself dirty on every set, so only changes are written.
    fn precipitation(&self, frame: &mut Frame, ramp: f64, wind: Vector3, delta: f64) {
        let k = &self.k;
        let (Some(mut fx), Some(config)) = (held::<Object>(&frame.node, &k._fx), &frame.config)
        else {
            return;
        };
        let quality: i64 = read(config, &k.quality);
        if quality != read::<i64>(&frame.node, &k._fx_quality) {
            write(&mut frame.node, &k._fx_quality, quality);
            write(&mut fx, &k.quality, quality);
        }
        let density = read::<f64>(config, &k.density_scale) * (ramp * 10.0).ceil() / 10.0;
        if !close(density, read(&frame.node, &k._fx_density)) {
            write(&mut frame.node, &k._fx_density, density);
            write(&mut fx, &k.density_scale, density);
        }
        static FX: crate::stock::Stock =
            crate::stock::Stock::new("gs_fx_weather.gd", &["set_gust", "advance"]);
        let stock = FX.extends(&fx);
        let hooks = FX.own(&fx);
        if read(&frame.node, &k._fx_has_gust) {
            let steady: Vector3 = if read(&frame.doc, &k.has_wind) {
                read(&frame.doc, &k.wind_vector)
            } else {
                Vector3::ZERO
            };
            let gust = wind - steady;
            let gust = Vector3::new(gust.x, 0., gust.z);
            if stock && hooks & 1 == 0 {
                write(&mut fx, &StringName::from("_gust"), gust);
                if let Ok(mut material) = fx
                    .get("_material")
                    .try_to::<Gd<godot::classes::ShaderMaterial>>()
                {
                    material.set_shader_parameter("gust", &gust.to_variant());
                }
            } else {
                fx.call(&k.set_gust, vslice![gust]);
            }
        }
        if stock && hooks & 2 == 0 {
            if let Ok(mut native) = fx
                .get("_native")
                .try_to::<Gd<crate::fx_weather::GSSimFxWeather>>()
                && let Ok(node) = fx.try_cast::<Node3D>()
            {
                native.bind_mut().advance(node, delta, frame.camera);
            }
        } else {
            fx.call(&k.advance, vslice![delta, frame.camera]);
        }
    }

    /// `GSWeather._events`: what struck, and what was heard, since the last frame.
    fn events(&self, frame: &mut Frame, storm: &Storm) {
        let k = &self.k;
        let t = frame.time;
        let last: f64 = read(&frame.node, &k._last_t);
        if read(&frame.node, &k._have_t) && t > last && t - last <= MAX_STEP && storm.has_thunder {
            self.emit(frame, storm, last);
        }
        write(&mut frame.node, &k._last_t, t);
        write(&mut frame.node, &k._have_t, true);
    }

    fn emit(&self, frame: &mut Frame, storm: &Storm, from: f64) {
        let k = &self.k;
        let strikes: Vec<Strike> = storm.strikes_between(from, frame.time).collect();
        let thunders: Vec<(Strike, f64, f64)> = storm
            .thunders_between(point(frame.camera), from, frame.time)
            .collect();
        if strikes.is_empty() && thunders.is_empty() {
            return;
        }
        let sounds: Array<StringName> = read(&frame.doc, &k.ambience_thunder);
        for strike in strikes {
            let level = storm.envelope(frame.time - strike.time, strike.power);
            let entry = entry(&strike, &sounds);
            frame
                .node
                .emit_signal(&k.lightning, &[entry.to_variant(), level.to_variant()]);
        }
        for (strike, delay, metres) in thunders {
            let mut entry = entry(&strike, &sounds);
            entry.set("delay", delay);
            entry.set("listener_distance", metres);
            let sound = sound_of(&strike, &sounds);
            frame.node.emit_signal(
                &k.thunder,
                &[
                    sound.to_variant(),
                    entry.to_variant(),
                    metres.to_variant(),
                    storm.distance_dim(metres).to_variant(),
                ],
            );
        }
    }

    /// `GSWeather._update_flash`.
    fn flash(&self, frame: &mut Frame, storm: &Storm) {
        let k = &self.k;
        if !storm.has_thunder {
            return self.stop_flash(&mut frame.node);
        }
        let env = held::<Environment>(&frame.node, &k._env)
            .or_else(|| self.find_environment(&mut frame.node));
        let (Some(mut env), Some(config)) = (env, &frame.config) else {
            return self.stop_flash(&mut frame.node);
        };
        let quality: i64 = read(config, &k.quality);
        let scale: f64 = read(config, &k.flash_scale);
        if !(quality > 0 && read(config, &k.allow_flashes) && scale > 0.0) {
            return self.stop_flash(&mut frame.node);
        }
        write(&mut frame.node, &k._env, env.clone());
        let best = storm.brightest(frame.time, point(frame.camera));
        let level = best.map_or(0.0, |(_, level)| level * scale);
        write(&mut frame.node, &k._flash_level, level);
        let Some((slot, _)) = best.filter(|_| level > 0.0) else {
            return self.stop_flash(&mut frame.node);
        };
        if !read::<bool>(&frame.node, &k._flashing) {
            write(&mut frame.node, &k._flashing, true);
            let background = f64::from(env.get_bg_energy_multiplier());
            write(&mut frame.node, &k._flash_base_bg, background);
            let ambient = f64::from(env.get_ambient_light_energy());
            write(&mut frame.node, &k._flash_base_amb, ambient);
        }
        let sky: f64 = read(&frame.doc, &k.flash_sky);
        let ambient: f64 = read(&frame.doc, &k.flash_ambient);
        let base: f64 = read(&frame.node, &k._flash_base_bg);
        env.set_bg_energy_multiplier((base + level * sky) as f32);
        let base: f64 = read(&frame.node, &k._flash_base_amb);
        env.set_ambient_light_energy((base + level * ambient) as f32);
        self.bolt(frame, storm, slot, level);
    }

    /// Puts the world's light back and hides the bolt.
    fn stop_flash(&self, node: &mut Gd<Node3D>) {
        let k = &self.k;
        write(node, &k._flash_level, 0.0);
        if read(node, &k._flashing)
            && let Some(mut env) = held::<Environment>(node, &k._env)
        {
            env.set_bg_energy_multiplier(read::<f64>(node, &k._flash_base_bg) as f32);
            env.set_ambient_light_energy(read::<f64>(node, &k._flash_base_amb) as f32);
        }
        write(node, &k._flashing, false);
        if let Some(mut bolt) = held::<MeshInstance3D>(node, &k._bolt) {
            bolt.set_visible(false);
        }
        write(node, &k._bolt_slot, -1_i64);
    }
}

fn sound_of(strike: &Strike, sounds: &Array<StringName>) -> StringName {
    strike.sound.and_then(|i| sounds.get(i)).unwrap_or_default()
}

/// A strike as `GSWeatherSchedule.strike` returns it.
fn entry(strike: &Strike, sounds: &Array<StringName>) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("slot", strike.slot);
    d.set("time", strike.time);
    d.set("position", vector(strike.position));
    d.set("distance", strike.distance);
    d.set("power", strike.power);
    d.set("sound", &sound_of(strike, sounds));
    d
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimMapWeatherNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimMapWeatherNode {
    fn process(&mut self, delta: f64) {
        static WEATHER: crate::stock::Stock =
            crate::stock::Stock::new("gs_weather.gd", &["advance_with_camera", "advance"]);
        let Some(mut weather) = self
            .base()
            .get_parent()
            .and_then(|n| n.try_cast::<Node3D>().ok())
        else {
            return;
        };
        let _free = self.base_mut();
        if !WEATHER.extends(&weather) || WEATHER.own(&weather) != 0 {
            weather.call("advance_with_camera", &[delta.to_variant()]);
            return;
        }
        let camera = match held::<Object>(&weather, &StringName::from("camera_ref")) {
            Some(mut reference) => {
                let from = weather.clone().upcast::<Node>();
                crate::node_ref::resolve_or_null(&mut reference, &from, "weather")
                    .and_then(|found| found.try_cast::<Camera3D>().ok())
            }
            None => weather.get_viewport().and_then(|view| view.get_camera_3d()),
        };
        let Some(camera) = camera else {
            return;
        };
        if let Ok(sim) = weather.get("_native").try_to::<Gd<GSSimWeather>>() {
            sim.bind()
                .advance(weather, delta, camera.get_global_position(), -1.0);
        }
    }
}
