//! `GSSimFxWeather`: a frame of GameSpice FX's `GSFxWeather.advance`. The weather's state stays in the node's own
//! variables; its roof mask is `GSSimRoofMask`.

use godot::classes::{ClassDb, MultiMeshInstance3D, ShaderMaterial};
use godot::prelude::*;

use crate::fx_sweep::GSSimFxSweep;
use crate::names::{held, names, read, write};

const MAX_ACTIVE: i64 = 32;
const MAX_FLAKES: i64 = 8000;
const QUALITY_OFF: i64 = 0;
const QUALITY_LOW: i64 = 1;

names!(Keys {
    definition,
    inside,
    volumes,
    sound,
    kind,
    density,
    quality,
    density_scale,
    roof_mask,
    _render,
    _dirty,
    _mmi,
    _material,
    _flakes,
    _clock,
    _gust,
    _drift,
    _box,
    _last_viewer,
    _active,
    audible_changed,
    _roofs,
    _start_roofs,
    stale,
    rain,
    drift,
    vol_count,
    cam,
    clock,
});

/// `GSFxWeather.flakes_for`.
fn flakes_for(rain: bool, density: f64, quality: i64) -> i64 {
    if quality == QUALITY_OFF || density <= 0.0 {
        return 0;
    }
    // Snow flakes are small (gs-fx), so there are more of them.
    let base = if rain { 3000.0 } else { 5000.0 };
    let tier = if quality == QUALITY_LOW { 0.3 } else { 1.0 };
    ((base * density * tier) as i64).min(MAX_FLAKES)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxWeather {
    k: Keys,
    #[init(val = GSSimFxSweep::new_gd())]
    sweep: Gd<GSSimFxSweep>,
}

#[godot_api]
impl GSSimFxWeather {
    #[constant]
    const API: i64 = 1;

    /// `GSFxWeather.advance` for `node`.
    #[func]
    pub(crate) fn advance(&mut self, node: Gd<Node3D>, delta: f64, viewer: Vector3) {
        crate::calls::hit("GSSimFxWeather.advance");
        let mut node = node;
        let Some(def) = held::<Object>(&node, &self.k.definition) else {
            return;
        };
        let volumes: Array<Aabb> = read(&def, &self.k.volumes);
        self.update_inside(&mut node, &def, &volumes, viewer);
        if !read::<bool>(&node, &self.k._render) {
            return;
        }
        let (Some(mut mmi), Some(mut material)) = (
            held::<MultiMeshInstance3D>(&node, &self.k._mmi),
            held::<ShaderMaterial>(&node, &self.k._material),
        ) else {
            return;
        };
        if read(&node, &self.k._dirty) {
            self.apply_quality(&mut node, &def, &mut mmi);
        }
        let k = &self.k;
        if read::<i64>(&node, &k._flakes) == 0 {
            mmi.set_visible(false);
            return;
        }
        let clock = (read::<f64>(&node, &k._clock) + delta) % 600.0;
        write(&mut node, &k._clock, clock);
        if read(&node, &k.roof_mask) {
            #[cfg(feature = "weather")]
            {
                static WEATHER: crate::stock::Stock =
                    crate::stock::Stock::new("gs_fx_weather.gd", &["_start_roofs"]);
                use crate::weather_roof::GSSimRoofMask;
                let mut roofs = held::<GSSimRoofMask>(&node, &k._roofs);
                if roofs.as_ref().is_none_or(|mask| mask.bind().stale(viewer)) {
                    if WEATHER.own(&node) != 0 {
                        node.call(&k._start_roofs, vslice![viewer]);
                    } else {
                        let mut mask = roofs.take().unwrap_or_else(|| {
                            let mut mask = GSSimRoofMask::new_gd();
                            mask.bind_mut()
                                .setup(node.get("roof_cell").to(), node.get("roof_layers").to());
                            node.set(&k._roofs, &mask.to_variant());
                            mask
                        });
                        mask.bind_mut().start(viewer);
                        node.set_physics_process(true);
                    }
                }
            }
            #[cfg(not(feature = "weather"))]
            if ClassDb::singleton().class_exists("GSSimRoofMask") {
                node.call(&k._start_roofs, vslice![viewer]);
            }
        }
        let size: Vector3 = read(&node, &k._box);
        let gust: Vector3 = read(&node, &k._gust);
        let old: Vector3 = read(&node, &k._drift);
        if gust != Vector3::ZERO || old != Vector3::ZERO {
            // Integrated, not multiplied by the clock: a changing gust must not teleport every flake.
            let wrap = |at: f32, by: f32, size: f32| {
                (f64::from(at) + f64::from(by) * delta).rem_euclid(f64::from(size)) as f32
            };
            let drift = Vector3::new(
                wrap(old.x, gust.x, size.x),
                0.0,
                wrap(old.z, gust.z, size.z),
            );
            write(&mut node, &k._drift, drift);
            material.set_shader_parameter(&k.drift, &drift.to_variant());
        }
        if viewer != read::<Vector3>(&node, &k._last_viewer) {
            write(&mut node, &k._last_viewer, viewer);
            let active = if volumes.is_empty() {
                material.set_shader_parameter(&k.vol_count, &0_i64.to_variant());
                -1
            } else {
                let region = Aabb::new(viewer - size * 0.5, size);
                self.sweep
                    .bind_mut()
                    .select(volumes, region, viewer, MAX_ACTIVE, material.clone())
            };
            write(&mut node, &k._active, active);
            mmi.set_global_position(viewer);
            material.set_shader_parameter(&k.cam, &viewer.to_variant());
        }
        // Hidden when the camera's surroundings overlap no volume: nothing is submitted at all.
        mmi.set_visible(read::<i64>(&node, &k._active) != 0);
        material.set_shader_parameter(&k.clock, &clock.to_variant());
    }
}

impl GSSimFxWeather {
    fn update_inside(
        &self,
        node: &mut Gd<Node3D>,
        def: &Gd<Object>,
        volumes: &Array<Aabb>,
        viewer: Vector3,
    ) {
        let k = &self.k;
        let now = volumes.is_empty() || self.sweep.bind().inside(volumes.clone(), viewer);
        if now != read::<bool>(node, &k.inside) {
            write(node, &k.inside, now);
            let sound = def.get(&k.sound);
            node.emit_signal(&k.audible_changed, &[sound, now.to_variant()]);
        }
    }

    fn apply_quality(
        &self,
        node: &mut Gd<Node3D>,
        def: &Gd<Object>,
        mmi: &mut Gd<MultiMeshInstance3D>,
    ) {
        let k = &self.k;
        write(node, &k._dirty, false);
        let flakes = flakes_for(
            read::<StringName>(def, &k.kind) == k.rain,
            read::<f64>(def, &k.density) * read::<f64>(node, &k.density_scale),
            read(node, &k.quality),
        );
        write(node, &k._flakes, flakes);
        if let Some(mut multimesh) = mmi.get_multimesh() {
            multimesh.set_instance_count(flakes as i32);
        }
        mmi.set_visible(flakes > 0);
        let nowhere = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        write(node, &k._last_viewer, nowhere);
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimFxWeatherNode {
    base: Base<Node3D>,
}
#[godot_api]
impl INode3D for GSSimFxWeatherNode {
    fn physics_process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        #[cfg(feature = "weather")]
        if node.is_inside_tree()
            && let Ok(mut mask) = node
                .get("_roofs")
                .try_to::<Gd<crate::weather_roof::GSSimRoofMask>>()
            && let Some(space) = node
                .get_world_3d()
                .and_then(|world| world.get_direct_space_state())
            && !mask.bind_mut().step(
                space,
                node.get("roof_budget_usec").to(),
                node.get("_material").try_to().ok(),
            )
        {
            return;
        }
        node.set_physics_process(false);
    }
}
