//! The shared cap on dynamic lights and the pools of reused lights and quads: `GSFxLightBudget`, `GSFxLightPool` and
//! `GSFxMeshPool` (and the Fatal Contact weapons' shared quad pool, the same pool with a trim).

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::light_3d::Param;
use godot::classes::{Material, Mesh, MeshInstance3D, Node, OmniLight3D, Time};
use godot::prelude::*;

fn now() -> i64 {
    i64::try_from(Time::singleton().get_ticks_msec()).unwrap_or(i64::MAX)
}

/// The slots taken by lit lights, each until its own time.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxLightBudget {
    until: Vec<i64>,
    /// Lights refused since the last reset.
    #[var(no_set)]
    refused: i64,
}

impl GSSimFxLightBudget {
    pub(super) fn take(&mut self, seconds: f64, cap: i64) -> bool {
        let now = now();
        self.until.retain(|t| *t > now);
        if i64::try_from(self.until.len()).unwrap_or(i64::MAX) >= cap {
            self.refused += 1;
            return false;
        }
        #[allow(clippy::cast_possible_truncation)] // milliseconds
        let ms = (seconds * 1000.0).round() as i64;
        self.until.push(now + ms.max(1));
        true
    }
}

#[godot_api]
impl GSSimFxLightBudget {
    /// Takes a slot for `seconds`; false when `cap` lights are lit.
    #[func]
    fn try_take(&mut self, seconds: f64, cap: i64) -> bool {
        crate::calls::hit("GSSimFxLightBudget.try_take");
        self.take(seconds, cap)
    }

    /// Lights holding a slot now.
    #[func]
    fn live(&self) -> i64 {
        crate::calls::hit("GSSimFxLightBudget.live");
        let now = now();
        i64::try_from(self.until.iter().filter(|t| **t > now).count()).unwrap_or(0)
    }

    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimFxLightBudget.reset");
        self.until.clear();
        self.refused = 0;
    }
}

/// Reused lights under one node.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxLightPool {
    free: Vec<Gd<OmniLight3D>>,
    built: i64,
    _base: Base<RefCounted>,
}

impl GSSimFxLightPool {
    fn make(&mut self, root: &mut Gd<Node>) -> Gd<OmniLight3D> {
        let mut light = OmniLight3D::new_alloc();
        light.set_shadow(false);
        light.set_visible(false);
        root.add_child(&light);
        self.built += 1;
        light
    }
}

#[godot_api]
impl GSSimFxLightPool {
    /// Builds `count` lights under `root`, faintly lit so the renderer compiles them, until `settle`.
    #[func]
    fn prewarm(&mut self, mut root: Gd<Node>, count: i64) {
        crate::calls::hit("GSSimFxLightPool.prewarm");
        for _ in 0..count.max(0) {
            let mut light = self.make(&mut root);
            light.set_param(Param::ENERGY, 0.001);
            light.set_visible(true);
            self.free.push(light);
        }
    }

    /// Puts every idle light out.
    #[func]
    fn settle(&mut self) {
        crate::calls::hit("GSSimFxLightPool.settle");
        self.free.retain(Gd::is_instance_valid);
        for light in &mut self.free {
            light.set_visible(false);
            light.set_param(Param::ENERGY, 0.0);
        }
    }

    /// Lights one for `seconds`; null when the budget is spent.
    #[func]
    #[allow(clippy::too_many_arguments, clippy::cast_possible_truncation)] // what a light is
    fn flash(
        &mut self,
        mut root: Gd<Node>,
        mut budget: Gd<GSSimFxLightBudget>,
        cap: i64,
        at: Vector3,
        colour: Color,
        energy: f64,
        range: f64,
        seconds: f64,
    ) -> Option<Gd<OmniLight3D>> {
        crate::calls::hit("GSSimFxLightPool.flash");
        if !budget.bind_mut().take(seconds, cap) {
            return None;
        }
        self.free.retain(Gd::is_instance_valid);
        let mut light = match self.free.pop() {
            Some(light) => light,
            None => self.make(&mut root),
        };
        light.set_position(at);
        light.set_color(colour);
        light.set_param(Param::ENERGY, energy as f32);
        light.set_param(Param::RANGE, range as f32);
        light.set_visible(true);
        if root.is_inside_tree() {
            let back =
                Callable::from_object_method(&self.to_gd(), "release").bind(&[light.to_variant()]);
            root.get_tree()
                .create_timer(seconds)
                .connect("timeout", &back);
        }
        Some(light)
    }

    /// Takes a light back; one freed since, or already back, is left alone.
    #[func]
    fn release(&mut self, light: Variant) {
        crate::calls::hit("GSSimFxLightPool.release");
        let Ok(mut light) = light.try_to::<Gd<OmniLight3D>>() else {
            return;
        };
        if self.free.contains(&light) {
            return;
        }
        light.set_visible(false);
        light.set_param(Param::ENERGY, 0.0);
        self.free.push(light);
    }

    #[func]
    fn built(&self) -> i64 {
        crate::calls::hit("GSSimFxLightPool.built");
        self.built
    }

    #[func]
    fn idle(&self) -> i64 {
        crate::calls::hit("GSSimFxLightPool.idle");
        i64::try_from(self.free.len()).unwrap_or(0)
    }
}

/// Reused mesh instances under one node.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxMeshPool {
    free: Vec<Gd<MeshInstance3D>>,
    built: i64,
    /// The most in use at once since the last trim.
    peak: i64,
    #[var]
    floor_count: i64,
}

impl GSSimFxMeshPool {
    fn make(&mut self, root: &mut Gd<Node>) -> Gd<MeshInstance3D> {
        let mut quad = MeshInstance3D::new_alloc();
        quad.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        quad.set_visible(false);
        root.add_child(&quad);
        self.built += 1;
        quad
    }

    fn used(&self) -> i64 {
        self.built - i64::try_from(self.free.len()).unwrap_or(0)
    }

    /// Forgets idle instances something else freed.
    fn tidy(&mut self) {
        let before = self.free.len();
        self.free.retain(Gd::is_instance_valid);
        self.built -= i64::try_from(before - self.free.len()).unwrap_or(0);
    }
}

#[godot_api]
impl GSSimFxMeshPool {
    /// Builds `count` instances of `mesh` under `root`, drawn so the shader compiles, until `settle`.
    #[func]
    fn prewarm(
        &mut self,
        mut root: Gd<Node>,
        mesh: Option<Gd<Mesh>>,
        material: Option<Gd<Material>>,
        count: i64,
    ) {
        crate::calls::hit("GSSimFxMeshPool.prewarm");
        for _ in 0..count.max(0) {
            let mut quad = self.make(&mut root);
            quad.set_mesh(mesh.as_ref());
            quad.set_material_override(material.as_ref());
            quad.set_visible(true);
            self.free.push(quad);
        }
    }

    /// Hides every idle instance.
    #[func]
    fn settle(&mut self) {
        crate::calls::hit("GSSimFxMeshPool.settle");
        self.tidy();
        for quad in &mut self.free {
            quad.set_visible(false);
        }
    }

    #[func]
    fn acquire(
        &mut self,
        mut root: Gd<Node>,
        mesh: Option<Gd<Mesh>>,
        xform: Transform3D,
        material: Option<Gd<Material>>,
    ) -> Gd<MeshInstance3D> {
        crate::calls::hit("GSSimFxMeshPool.acquire");
        self.tidy();
        let mut quad = match self.free.pop() {
            Some(quad) => quad,
            None => self.make(&mut root),
        };
        quad.set_mesh(mesh.as_ref());
        quad.set_material_override(material.as_ref());
        quad.set_transform(xform);
        quad.set_visible(true);
        self.peak = self.peak.max(self.used());
        quad
    }

    /// Takes an instance back, hidden; past `keep` idle ones (below 0: any number) it is freed.
    #[func]
    fn release(&mut self, quad: Variant, keep: i64) {
        crate::calls::hit("GSSimFxMeshPool.release");
        let Ok(mut quad) = quad.try_to::<Gd<MeshInstance3D>>() else {
            return;
        };
        if self.free.contains(&quad) {
            return;
        }
        quad.set_visible(false);
        if keep >= 0 && i64::try_from(self.free.len()).unwrap_or(0) >= keep {
            self.built -= 1;
            quad.queue_free();
            return;
        }
        self.free.push(quad);
    }

    /// Frees idle instances past the most in use since the last trim, and past `floor_count`. How many.
    #[func]
    fn trim(&mut self) -> i64 {
        crate::calls::hit("GSSimFxMeshPool.trim");
        self.tidy();
        let keep = self.peak.max(self.floor_count);
        let mut freed = 0;
        while self.built > keep {
            let Some(mut quad) = self.free.pop() else {
                break;
            };
            quad.queue_free();
            self.built -= 1;
            freed += 1;
        }
        self.peak = self.used();
        freed
    }

    #[func]
    fn built(&self) -> i64 {
        crate::calls::hit("GSSimFxMeshPool.built");
        self.built
    }

    #[func]
    fn idle(&self) -> i64 {
        crate::calls::hit("GSSimFxMeshPool.idle");
        i64::try_from(self.free.len()).unwrap_or(0)
    }
}
