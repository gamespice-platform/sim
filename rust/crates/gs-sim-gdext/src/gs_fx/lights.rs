//! The shared cap on dynamic lights and the pools of reused lights and quads: `GSFxLightBudget`, `GSFxLightPool` and
//! `GSFxMeshPool` (and the Fatal Contact weapons' shared quad pool, the same pool with a trim).

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::light_3d::Param;
use godot::classes::{
    Engine, Material, Mesh, MeshInstance3D, Node, OmniLight3D, Os, SceneTree, Time,
};
use godot::prelude::*;

fn now() -> i64 {
    i64::try_from(Time::singleton().get_ticks_msec()).unwrap_or(i64::MAX)
}

/// The light cap of a `GSFxPoolConfig` after the platform: web and mobile renderers handle dynamic lights worst.
pub(crate) fn cap(config: &Gd<Object>) -> i64 {
    let cap = config.get("max_lights").to::<i64>();
    if cap >= 0 {
        return cap;
    }
    let os = Os::singleton();
    if os.has_feature("web") {
        2
    } else if os.has_feature("android") || os.has_feature("ios") {
        3
    } else {
        8
    }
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

/// Which prewarm frames a pool is still waiting for.
#[derive(Default)]
struct Warming {
    left: i64,
}

/// Counts `frames` of `root`'s tree down through `me.prewarm_frame`; false when there is nothing to wait for.
fn warm(wait: &mut Warming, root: &Gd<Node>, frames: i64, me: &Gd<RefCounted>) -> bool {
    if frames <= 0 || !root.is_inside_tree() {
        return false;
    }
    wait.left = frames;
    let mut tree = root.get_tree();
    let step = me.callable("prewarm_frame");
    if !tree.is_connected("process_frame", &step) {
        tree.connect("process_frame", &step);
    }
    true
}

/// One frame of the wait; true on the last, with the signal let go.
fn warmed(wait: &mut Warming, me: &Gd<RefCounted>) -> bool {
    wait.left -= 1;
    if wait.left > 0 {
        return false;
    }
    let tree = Engine::singleton()
        .get_main_loop()
        .and_then(|l| l.try_cast::<SceneTree>().ok());
    if let Some(mut tree) = tree {
        let step = me.callable("prewarm_frame");
        if tree.is_connected("process_frame", &step) {
            tree.disconnect("process_frame", &step);
        }
    }
    true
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
    /// `GSFxPoolConfig.effective_max_lights`.
    #[func]
    fn cap(config: Gd<Object>) -> i64 {
        cap(&config)
    }

    /// Takes a slot for `seconds`; false when `config`'s cap of lights are lit, told to `log` (`GSLog.debug`) on the first
    /// refusal and every hundredth.
    #[func]
    fn try_take(&mut self, seconds: f64, config: Gd<Object>, log: Callable) -> bool {
        crate::calls::hit("GSSimFxLightBudget.try_take");
        let cap = cap(&config);
        let taken = self.take(seconds, cap);
        if !taken && (self.refused == 1 || self.refused % 100 == 0) && log.is_valid() {
            let mut fields = VarDictionary::new();
            fields.set("cap", cap);
            fields.set("refused", self.refused);
            log.call(&[
                StringName::from("fx.light").to_variant(),
                GString::from("light cap reached").to_variant(),
                fields.to_variant(),
            ]);
        }
        taken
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
    warming: Warming,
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
    /// Builds `count` lights under `root`, faintly lit so the renderer compiles them, and puts them out after
    /// `frames` frames (at once outside the tree).
    #[func]
    fn prewarm(&mut self, mut root: Gd<Node>, count: i64, frames: i64) {
        crate::calls::hit("GSSimFxLightPool.prewarm");
        for _ in 0..count.max(0) {
            let mut light = self.make(&mut root);
            light.set_param(Param::ENERGY, 0.001);
            light.set_visible(true);
            self.free.push(light);
        }
        let me = self.to_gd().upcast::<RefCounted>();
        if !warm(&mut self.warming, &root, frames, &me) {
            self.settle();
        }
    }

    #[func]
    fn prewarm_frame(&mut self) {
        crate::calls::hit("GSSimFxLightPool.prewarm_frame");
        let me = self.to_gd().upcast::<RefCounted>();
        if warmed(&mut self.warming, &me) {
            self.settle();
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
        config: Gd<Object>,
        at: Vector3,
        colour: Color,
        energy: f64,
        range: f64,
        seconds: f64,
    ) -> Option<Gd<OmniLight3D>> {
        crate::calls::hit("GSSimFxLightPool.flash");
        if !budget.bind_mut().take(seconds, cap(&config)) {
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
    warming: Warming,
    free: Vec<Gd<MeshInstance3D>>,
    built: i64,
    /// The most in use at once since the last trim.
    peak: i64,
    #[var]
    floor_count: i64,
    _base: Base<RefCounted>,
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
    /// Builds `count` instances of `mesh` under `root`, drawn so the shader compiles, and hides them after
    /// `frames` frames (at once outside the tree).
    #[func]
    fn prewarm(
        &mut self,
        mut root: Gd<Node>,
        mesh: Option<Gd<Mesh>>,
        material: Option<Gd<Material>>,
        count: i64,
        frames: i64,
    ) {
        crate::calls::hit("GSSimFxMeshPool.prewarm");
        for _ in 0..count.max(0) {
            let mut quad = self.make(&mut root);
            quad.set_mesh(mesh.as_ref());
            quad.set_material_override(material.as_ref());
            quad.set_visible(true);
            self.free.push(quad);
        }
        let me = self.to_gd().upcast::<RefCounted>();
        if !warm(&mut self.warming, &root, frames, &me) {
            self.settle();
        }
    }

    #[func]
    fn prewarm_frame(&mut self) {
        crate::calls::hit("GSSimFxMeshPool.prewarm_frame");
        let me = self.to_gd().upcast::<RefCounted>();
        if warmed(&mut self.warming, &me) {
            self.settle();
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
    pub(crate) fn acquire(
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
    pub(crate) fn release(&mut self, quad: Variant, keep: i64) {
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
    pub(crate) fn built(&self) -> i64 {
        crate::calls::hit("GSSimFxMeshPool.built");
        self.built
    }

    #[func]
    fn idle(&self) -> i64 {
        crate::calls::hit("GSSimFxMeshPool.idle");
        i64::try_from(self.free.len()).unwrap_or(0)
    }
}

pub(crate) fn stock_light(call: &Callable) -> bool {
    stock_light_for(call, 0.06)
}

pub(super) fn stock_light_for(call: &Callable, seconds: f64) -> bool {
    use godot::classes::Script;
    if call.method_name().is_some_and(|name| name == "try_take")
        && let Some(script) = call
            .object()
            .and_then(|owner| owner.try_cast::<Script>().ok())
        && script.get_path() == "res://addons/gs_fx/runtime/gs_fx_light_budget.gd"
    {
        let Ok(mut native) = script.get("native").try_to::<Gd<GSSimFxLightBudget>>() else {
            return false;
        };
        let Ok(config) = script.get("config").try_to::<Gd<Object>>() else {
            return false;
        };
        return native.bind_mut().take(seconds, cap(&config));
    }
    call.call(&[]).booleanize()
}
