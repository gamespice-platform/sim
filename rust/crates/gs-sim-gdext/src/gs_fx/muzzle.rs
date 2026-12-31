//! `GSSimFxMuzzle`: the pooled art of one `GSMuzzleFlash`, fired per shot and put out by a timer, so a lit flash costs no
//! script a frame. The script keeps loading the scene and dressing each instance, once a pooled node.

pub(crate) mod flash;
use std::cell::Cell;

use godot::classes::{Engine, Node3D};
use godot::prelude::*;

use super::lights::GSSimFxLightBudget;
use crate::names::{names, read};

names!(Keys {
    max_distance,
    lifetime,
    light_distance,
    quality,
    light_scale,
    opacity,
});

thread_local! {
    static KEYS: Keys = Keys::default();
    /// The frame an instance was last built in, by any flash.
    static BUILT: Cell<u64> = const { Cell::new(u64::MAX) };
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxMuzzle {
    pool: Vec<Gd<Node3D>>,
    next: usize,
    /// Counts shots and stops, so an old shot's timer cannot put a newer flash out.
    serial: i64,
    /// Shots skipped for distance.
    #[var(no_set)]
    culled: i64,
    _base: Base<RefCounted>,
}

/// Metres from the viewport camera; 0 when there is none, so nothing is culled.
fn camera_distance(flash: &Gd<Node3D>) -> f64 {
    if !flash.is_inside_tree() {
        return 0.0;
    }
    let camera = flash.get_viewport().and_then(|v| v.get_camera_3d());
    camera.map_or(0.0, |c| {
        f64::from(
            c.get_global_position()
                .distance_to(flash.get_global_position()),
        )
    })
}

impl GSSimFxMuzzle {
    fn hide_all(&mut self) {
        self.serial += 1;
        self.pool.retain(Gd::is_instance_valid);
        for node in &mut self.pool {
            node.set_visible(false);
        }
    }
}

#[godot_api]
impl GSSimFxMuzzle {
    /// Takes one dressed instance into the pool.
    #[func]
    fn add(&mut self, node: Gd<Node3D>) {
        crate::calls::hit("GSSimFxMuzzle.add");
        self.pool.push(node);
    }

    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimFxMuzzle.size");
        i64::try_from(self.pool.len()).unwrap_or(0)
    }

    /// Whether this frame's one instance, across every flash, is still to be built; it is the caller's when true.
    /// `GSMuzzleFlash.size_for`; `name` is the profile's own size name, or empty.
    #[func]
    fn size_for(category: GString, name: GString, suppressed: bool) -> i64 {
        flash::size(&category.to_string(), &name.to_string(), suppressed)
    }

    #[func]
    fn may_build() -> bool {
        crate::calls::hit("GSSimFxMuzzle.may_build");
        let frame = Engine::singleton().get_process_frames();
        BUILT.with(|b| b.replace(frame) != frame)
    }

    /// Plays one flash of `config`; false when it was too far away. `lit` false, distance, tier or a spent budget draw it unlit.
    #[func]
    fn fire(
        &mut self,
        flash: Gd<Node3D>,
        config: Gd<Object>,
        first_person: bool,
        lit: bool,
        budget: Option<Gd<GSSimFxLightBudget>>,
        cap: i64,
    ) -> bool {
        crate::calls::hit("GSSimFxMuzzle.fire");
        KEYS.with(|k| {
            let far = camera_distance(&flash);
            let max: f64 = read(&config, &k.max_distance);
            if !first_person && max > 0.0 && far > max {
                self.culled += 1;
                return false;
            }
            // One flash at a time: a held trigger restarts it rather than stacking a tail of old ones.
            self.hide_all();
            if self.pool.is_empty() {
                return false;
            }
            let seconds: f64 = read(&config, &k.lifetime);
            self.next %= self.pool.len();
            let mut node = self.pool[self.next].clone();
            self.next += 1;
            let reach: f64 = read(&config, &k.light_distance);
            let near = first_person || reach <= 0.0 || far <= reach;
            let wants = lit
                && near
                && read::<i64>(&config, &k.quality) >= 2
                && read::<f64>(&config, &k.light_scale) > 0.0;
            // Over the shared light cap the flash still draws, unlit.
            let light = wants && budget.is_some_and(|mut b| b.bind_mut().take(seconds, cap));
            flash::play(&mut node, light);
            if flash.is_inside_tree() {
                let out = Callable::from_object_method(&self.to_gd(), "expire")
                    .bind(&[self.serial.to_variant()]);
                let timer = flash
                    .get_tree()
                    .create_timer_ex(seconds.max(0.001))
                    .ignore_time_scale(true)
                    .done();
                timer.clone().connect("timeout", &out);
            }
            true
        })
    }

    /// The end of the shot `serial`; nothing when another followed it.
    #[func]
    fn expire(&mut self, serial: i64) {
        crate::calls::hit("GSSimFxMuzzle.expire");
        if serial == self.serial {
            self.hide_all();
        }
    }

    /// Hides every flash at once.
    #[func]
    fn stop(&mut self) {
        crate::calls::hit("GSSimFxMuzzle.stop");
        self.hide_all();
    }

    #[func]
    fn showing(&self) -> bool {
        crate::calls::hit("GSSimFxMuzzle.showing");
        self.pool
            .iter()
            .any(|n| n.is_instance_valid() && n.is_visible())
    }

    /// The opacity of every instance, on an aim change.
    #[func]
    fn set_opacity(&mut self, alpha: f64) {
        crate::calls::hit("GSSimFxMuzzle.set_opacity");
        KEYS.with(|k| {
            for node in self.pool.iter_mut().filter(|n| n.is_instance_valid()) {
                node.set(&k.opacity, &alpha.to_variant());
            }
        });
    }
}
