//! `ZzLampBudget`: which of a map's lamps are lit at once. A frame lights only the `limit` nearest the camera, each
//! eased in and out so none pops.

use godot::classes::{Light3D, OmniLight3D, SpotLight3D};
use godot::prelude::*;

/// Seconds between two choices of the lamps to light.
const INTERVAL: f64 = 0.2;
/// The energy the document gave a lamp; the bake scene reads it back.
const META: &str = "zz_base_energy";

struct Lamp {
    node: Gd<Light3D>,
    at: Vector3,
    range: f32,
    energy: f32,
    level: f32,
    lit: bool,
}

impl Lamp {
    fn show(&mut self) {
        if self.node.is_instance_valid() {
            self.node.set_visible(self.level > 0.0);
            self.node.set_param(
                godot::classes::light_3d::Param::ENERGY,
                self.energy * self.level,
            );
        }
    }
}

fn range(node: &Gd<Light3D>) -> f32 {
    if let Ok(omni) = node.clone().try_cast::<OmniLight3D>() {
        return omni.get_param(godot::classes::light_3d::Param::RANGE);
    }
    match node.clone().try_cast::<SpotLight3D>() {
        Ok(spot) => spot.get_param(godot::classes::light_3d::Param::RANGE),
        Err(_) => 0.0,
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzLampBudget {
    lamps: Vec<Lamp>,
    limit: usize,
    /// Levels a second.
    fade: f32,
    /// Metres a lit lamp is favoured by.
    keep: f32,
    clock: f64,
    snap: bool,
    scored: Vec<(f32, usize)>,
}

#[godot_api]
impl GSSimZzLampBudget {
    /// Takes `lamps` over: the brightest `limit` lit, the rest dark.
    #[func]
    fn setup(&mut self, lamps: Array<Gd<Light3D>>, limit: i64, fade: f64, keep: f64) {
        crate::calls::hit("GSSimZzLampBudget.setup");
        self.limit = limit.max(0) as usize;
        self.fade = fade as f32;
        self.keep = keep as f32;
        self.clock = 0.0;
        self.snap = true;
        self.lamps.clear();
        for mut node in lamps.iter_shared() {
            let energy = node.get_param(godot::classes::light_3d::Param::ENERGY);
            node.set_meta(META, &energy.to_variant());
            let (at, range) = (node.get_position(), range(&node));
            self.lamps.push(Lamp {
                node,
                at,
                range,
                energy,
                level: 0.0,
                lit: false,
            });
        }
        let mut order: Vec<usize> = (0..self.lamps.len()).collect();
        let strength = |i: usize| self.lamps[i].energy * self.lamps[i].range;
        order.sort_by(|&a, &b| strength(b).total_cmp(&strength(a)));
        for (rank, i) in order.into_iter().enumerate() {
            let lamp = &mut self.lamps[i];
            lamp.lit = rank < self.limit;
            lamp.level = if lamp.lit { 1.0 } else { 0.0 };
            lamp.show();
        }
    }

    /// Lets every lamp go as it is drawn now.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimZzLampBudget.clear");
        self.lamps.clear();
    }

    /// One frame: toward the `limit` lamps nearest `focus`, which is in the lamps' parent's space.
    #[func]
    pub(super) fn update(&mut self, focus: Vector3, delta: f64) {
        crate::calls::hit("GSSimZzLampBudget.update");
        self.clock -= delta;
        if self.clock <= 0.0 {
            self.clock = INTERVAL;
            self.choose(focus);
        }
        let step = if self.snap {
            1.0
        } else {
            self.fade * delta as f32
        };
        self.snap = false;
        for lamp in &mut self.lamps {
            let want: f32 = if lamp.lit { 1.0 } else { 0.0 };
            if lamp.level != want {
                lamp.level = if lamp.lit {
                    (lamp.level + step).min(want)
                } else {
                    (lamp.level - step).max(want)
                };
                lamp.show();
            }
        }
    }

    #[func]
    fn lit_count(&self) -> i64 {
        crate::calls::hit("GSSimZzLampBudget.lit_count");
        self.lamps.iter().filter(|lamp| lamp.lit).count() as i64
    }
}

impl GSSimZzLampBudget {
    fn choose(&mut self, focus: Vector3) {
        if self.lamps.len() <= self.limit {
            self.lamps.iter_mut().for_each(|lamp| lamp.lit = true);
            return;
        }
        let (keep, snap) = (self.keep, self.snap);
        self.scored.clear();
        self.scored
            .extend(self.lamps.iter_mut().enumerate().map(|(i, lamp)| {
                let bonus = if lamp.lit && !snap { keep } else { 0.0 };
                lamp.lit = false;
                (focus.distance_to(lamp.at) - lamp.range * 0.5 - bonus, i)
            }));
        self.scored
            .sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for &(_, i) in self.scored.iter().take(self.limit) {
            self.lamps[i].lit = true;
        }
    }
}
