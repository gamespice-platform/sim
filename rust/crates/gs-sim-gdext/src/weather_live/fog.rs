//! A document's fog on the world's own environment, and the environment itself.

use godot::builtin::VarDictionary;
use godot::classes::Environment;
use godot::classes::environment::FogMode;
use godot::prelude::*;

use super::{Frame, GSSimWeather};
use crate::names::{held, read, read_dict, write};

/// What a document's fog changes, and `clear()` puts back.
const SAVED: [&str; 8] = [
    "fog_enabled",
    "fog_mode",
    "fog_light_color",
    "fog_depth_begin",
    "fog_depth_end",
    "fog_density",
    "fog_depth_curve",
    "fog_sky_affect",
];

fn warn(message: &str, fields: &VarDictionary) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        log.call("warn", vslice!["weather", message, *fields]);
    }
}

impl GSSimWeather {
    /// The environment of `environment_ref`, else the viewport's; `None` while there is neither.
    pub(super) fn find_environment(&self, node: &mut Gd<Node3D>) -> Option<Gd<Environment>> {
        let k = &self.k;
        if !node.is_inside_tree() {
            return None;
        }
        if let Some(mut reference) = held::<Object>(node, &k.environment_ref) {
            let found = reference
                .call("resolve", vslice![*node])
                .try_to::<Gd<Object>>()
                .ok()
                .filter(|answer| answer.get("ok").booleanize())
                .and_then(|answer| {
                    answer
                        .get("value")
                        .try_to::<Gd<godot::classes::WorldEnvironment>>()
                        .ok()
                })
                .and_then(|world| world.get_environment());
            if found.is_some() {
                return found;
            }
            if !read::<bool>(node, &k._ref_warned) {
                write(node, &k._ref_warned, true);
                let mut fields = VarDictionary::new();
                fields.set("ref", &reference.call("describe", &[]));
                warn(
                    "environment_ref found no WorldEnvironment with an Environment; using the viewport's",
                    &fields,
                );
            }
        }
        node.get_viewport()?.find_world_3d()?.get_environment()
    }

    /// Writes the document's fog, the way GameSpice Lighting writes a map's own (a test pins the two together). It
    /// waits for an environment: weather never makes a second one.
    pub(super) fn apply_fog(&self, frame: &mut Frame, ramp: f64) {
        let k = &self.k;
        let Some(mut env) = self.find_environment(&mut frame.node) else {
            if !read::<bool>(&frame.node, &k._env_warned) {
                write(&mut frame.node, &k._env_warned, true);
                warn(
                    "no world environment to write fog onto; the fog waits for one (weather never makes a second)",
                    &VarDictionary::new(),
                );
            }
            return;
        };
        let mut sky = held::<Object>(&frame.node, &k._sky);
        // Saved once per environment: a fade goes from the map's own fog, not from weather's last frame.
        let known = held::<Environment>(&frame.node, &k._env).is_some_and(|e| e == env);
        if !known || read_dict(&frame.node, &k._fog_saved).is_empty() {
            if let Some(sky) = &mut sky {
                sky.call("restore", &[]);
            }
            let mut saved = VarDictionary::new();
            for name in SAVED {
                saved.set(name, &env.get(name));
            }
            write(&mut frame.node, &k._fog_saved, saved);
            let from = if env.is_fog_enabled() {
                f64::from(env.get_fog_density())
            } else {
                0.0
            };
            write(&mut frame.node, &k._fog_from, from);
        }
        write(&mut frame.node, &k._env, env.clone());

        let doc = &frame.doc;
        let start = read::<f64>(doc, &k.fog_start).max(0.0);
        env.set_fog_enabled(true);
        env.set_fog_mode(FogMode::DEPTH);
        env.set_fog_light_color(read(doc, &k.fog_colour));
        env.set_fog_depth_begin(start as f32);
        env.set_fog_depth_end(read::<f64>(doc, &k.fog_end).max(start + 1.0) as f32);
        env.set_fog_density(read::<f64>(doc, &k.fog_max_density).clamp(0.0, 1.0) as f32);
        env.set_fog_depth_curve(1.0);
        env.set_fog_sky_affect(0.0);

        let full = f64::from(env.get_fog_density());
        write(&mut frame.node, &k._fog_full, full);
        if ramp < 1.0 {
            let from: f64 = read(&frame.node, &k._fog_from);
            env.set_fog_density((from + (full - from) * ramp) as f32);
        }
        write(&mut frame.node, &k._fog_dirty, false);
        if let Some(sky) = &mut sky {
            sky.call("refresh", &[]);
        }
    }
}
