//! Engine callbacks for the stock runtime nodes. Each node retains its own process settings.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::{Control, Engine, IControl, IMeshInstance3D, MeshInstance3D};
use godot::prelude::*;

#[cfg(feature = "weapon")]
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimWeaponDropsNode {
    base: Base<Node3D>,
}

#[cfg(feature = "weapon")]
#[godot_api]
impl GSSimWeaponDropsNode {}

#[cfg(feature = "weapon")]
#[godot_api]
impl INode3D for GSSimWeaponDropsNode {
    fn physics_process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if let Ok(ticks) = node
            .get("_ticks")
            .try_to::<Gd<crate::weapon_ticks::GSSimWeaponTicks>>()
        {
            crate::weapon_ticks::GSSimWeaponTicks::drops(ticks, node.upcast(), delta);
        }
    }
}

#[cfg(feature = "present")]
#[derive(GodotClass)]
#[class(base = MeshInstance3D, init)]
pub struct GSSimWeaponTracersNode {
    base: Base<MeshInstance3D>,
}

#[cfg(feature = "present")]
#[godot_api]
impl IMeshInstance3D for GSSimWeaponTracersNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<MeshInstance3D>();
        let _free = self.base_mut();
        if !node.get("_flying").booleanize() {
            return;
        }
        let Ok(mut ribbons) = node
            .get("_native")
            .try_to::<Gd<crate::ribbons::GSSimTracers>>()
        else {
            return;
        };
        let eye = node
            .get_viewport()
            .and_then(|v| v.get_camera_3d())
            .map_or(Vector3::ZERO, |camera| camera.get_global_position());
        let left = ribbons.bind_mut().step(delta, eye);
        let mut node = node;
        node.set("_flying", &(left > 0).to_variant());
    }
}

#[cfg(all(feature = "weapon", feature = "present"))]
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimWeaponKnivesNode {
    base: Base<Node3D>,
}

#[cfg(all(feature = "weapon", feature = "present"))]
#[godot_api]
impl GSSimWeaponKnivesNode {}

#[cfg(all(feature = "weapon", feature = "present"))]
#[godot_api]
impl INode3D for GSSimWeaponKnivesNode {
    fn physics_process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if !node.get("is_authority").booleanize()
            && !node.get("_knives").to::<VarDictionary>().is_empty()
            && let Ok(knives) = node
                .get("_native")
                .try_to::<Gd<crate::knives::GSSimKnives>>()
        {
            crate::knives::GSSimKnives::mirror_tick(knives, node.upcast(), delta);
        }
    }

    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if node.get("draws").booleanize()
            && !node.get("_knives").to::<VarDictionary>().is_empty()
            && let Ok(knives) = node
                .get("_native")
                .try_to::<Gd<crate::knives::GSSimKnives>>()
        {
            crate::knives::GSSimKnives::draw(knives, node.upcast(), delta);
        }
    }
}

#[derive(GodotClass)]
#[class(base = Control, init)]
pub struct GSSimWeaponScopeNode {
    #[export(range=(0.0,1.0,0.01))]
    #[var(set=set_fraction)]
    #[init(val = 0.0)]
    fraction: f64,
    #[export(range=(0.05,1.0,0.01))]
    #[var(set=set_lens_scale)]
    #[init(val = 1.0)]
    lens_scale: f64,
    #[export(range=(1.0,2.0,1.0))]
    #[var(set=set_mode)]
    #[init(val = 1)]
    mode: i64,
    #[export(range=(0.0,1.0,0.01))]
    #[var(set=set_clear)]
    #[init(val = 0.0)]
    clear: f64,

    base: Base<Control>,
}

#[godot_api]
impl GSSimWeaponScopeNode {
    #[func]
    fn set_fraction(&mut self, value: f64) {
        crate::calls::hit("GSSimWeaponScopeNode.set_fraction");
        let value = value.clamp(0.0, 1.0);
        if self.fraction != value {
            self.fraction = value;
            self.base_mut().queue_redraw();
        }
    }
    #[func]
    fn set_lens_scale(&mut self, value: f64) {
        crate::calls::hit("GSSimWeaponScopeNode.set_lens_scale");
        let value = value.clamp(0.05, 1.0);
        if self.lens_scale != value {
            self.lens_scale = value;
            self.base_mut().queue_redraw();
        }
    }
    #[func]
    fn set_mode(&mut self, value: i64) {
        crate::calls::hit("GSSimWeaponScopeNode.set_mode");
        let value = value.clamp(1, 2);
        if self.mode != value {
            self.mode = value;
            self.base_mut().queue_redraw();
        }
    }
    #[func]
    fn set_clear(&mut self, value: f64) {
        crate::calls::hit("GSSimWeaponScopeNode.set_clear");
        let value = value.clamp(0.0, 1.0);
        if self.clear != value {
            self.clear = value;
            self.base_mut().queue_redraw();
        }
    }
}
#[godot_api]
impl IControl for GSSimWeaponScopeNode {
    fn draw(&mut self) {
        let mut overlay = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        crate::gs_weapon::scope_draw::draw(&mut overlay);
    }
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Control>();
        let _free = self.base_mut();
        let _ = delta;
        if let Ok(lens) = node
            .get("_lens")
            .try_to::<Gd<crate::gs_weapon::scope_lens::GSSimScopeLens>>()
        {
            lens.bind().frame(node);
        }
    }
}

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimCameraBoomNode {
    /// How far behind the pivot the camera wants to be.
    #[export]
    #[var(set = set_spring_length)]
    #[init(val = 3.0)]
    spring_length: f64,

    base: Base<Node3D>,
}

#[godot_api]
impl GSSimCameraBoomNode {
    #[func]
    fn set_spring_length(&mut self, value: f64) {
        crate::calls::hit("GSSimCameraBoomNode.set_spring_length");
        self.spring_length = value.max(0.0);
    }
}

#[godot_api]
impl INode3D for GSSimCameraBoomNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        let Ok(probe) = node.get("probe").try_to::<Gd<RefCounted>>() else {
            return;
        };
        if !probe.get("is_free").booleanize()
            && let Ok(native) = probe
                .get("_native")
                .try_to::<Gd<crate::camera_probe::GSSimCameraProbe>>()
        {
            crate::camera_probe::GSSimCameraProbe::boom(native, node, probe, delta, true);
        }
    }
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimCameraFadeNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimCameraFadeNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if let Ok(native) = node
            .get("_native")
            .try_to::<Gd<crate::camera_fade::GSSimCameraFade>>()
        {
            let hooked = node.get("_hooked").booleanize();
            crate::camera_fade::GSSimCameraFade::frame(native, node, delta, hooked);
        }
    }
}

#[cfg(feature = "figure")]
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimHumanoidWornNode {
    base: Base<Node3D>,
}

#[cfg(feature = "figure")]
#[godot_api]
impl INode3D for GSSimHumanoidWornNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        let _ = delta;
        if !node.get("live").booleanize() {
            let mut node = node;
            node.set_process(false);
            return;
        }
        if let Ok(mut pose) = node
            .get("_native")
            .try_to::<Gd<crate::worn_pose::GSSimWornPose>>()
        {
            pose.bind_mut()
                .follow(node.get_parent().and_then(|p| p.try_cast().ok()));
        }
    }
}

#[cfg(feature = "figure")]
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimHumanoidFigureNode {
    base: Base<Node3D>,
}

#[cfg(feature = "figure")]
#[godot_api]
impl INode3D for GSSimHumanoidFigureNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        use crate::figure_ticks::GSSimFigureTicks;
        let mut node = node;
        let engine = Engine::singleton();
        node.set(
            "_ticked_frame",
            &(engine.get_process_frames() as i64).to_variant(),
        );
        let Ok(config) = node.get("_ticker_type").try_to::<Gd<Object>>() else {
            return;
        };
        if let Ok(batch) = config.get("batch").try_to::<Gd<Object>>() {
            GSSimFigureTicks::step(node.clone(), delta, config.get("lift_range").to(), batch);
        }
        if !engine.is_editor_hint()
            && !node.get("_own_tick").booleanize()
            && node.get("central_tick").booleanize()
        {
            join_figure(node, config);
        }
    }
}

#[cfg(feature = "figure")]
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimHumanoidFigureTicksNode {
    base: Base<Node>,
}

#[cfg(feature = "figure")]
#[godot_api]
impl INode for GSSimHumanoidFigureTicksNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        use crate::figure_ticks::GSSimFigureTicks;
        let Ok(ticks) = node.get("_native").try_to::<Gd<GSSimFigureTicks>>() else {
            return;
        };
        let Ok(config) = node.get("_ticker_type").try_to::<Gd<Object>>() else {
            return;
        };
        if let Ok(batch) = config.get("batch").try_to::<Gd<Object>>() {
            GSSimFigureTicks::run(
                ticks,
                Engine::singleton().get_process_frames() as i64,
                delta,
                config.get("lift_range").to(),
                node.get("ask_all").booleanize(),
                batch,
            );
        }
    }
}

#[cfg(feature = "figure")]
fn join_figure(mut figure: Gd<Node3D>, mut config: Gd<Object>) {
    use crate::figure_ticks::GSSimFigureTicks;
    use godot::classes::node::ProcessMode;
    let Some(mut tree) = figure.get_tree_or_null() else {
        return;
    };
    let key = "gs_player_char_figure_ticks";
    let ticker = tree
        .has_meta(key)
        .then(|| tree.get_meta(key).try_to::<Gd<Node>>().ok())
        .flatten();
    let ticker = match ticker {
        Some(ticker) => ticker,
        None => {
            let Ok(mut ticker) = config.call("new", &[]).try_to::<Gd<Node>>() else {
                return;
            };
            ticker.set_name("GSHumanoidFigureTicks");
            ticker.set_process_mode(ProcessMode::ALWAYS);
            let Some(mut root) = crate::tree_root::of(&tree) else {
                return;
            };
            root.call_deferred("add_child", &[ticker.to_variant()]);
            tree.set_meta(key, &ticker.to_variant());
            ticker
        }
    };
    let Ok(mut ticks) = ticker.get("_native").try_to::<Gd<GSSimFigureTicks>>() else {
        return;
    };
    figure.set("_tick_wanted", &true.to_variant());
    figure.set_process(false);
    if figure.get("_central").booleanize() {
        return;
    }
    figure.set("_central", &true.to_variant());
    let slot = ticks
        .bind_mut()
        .join(figure.clone(), figure.get("auto_animate").booleanize());
    figure.set("_tick_slot", &slot.to_variant());
    figure.set("_tick_native", &ticks.to_variant());
    ticks
        .bind_mut()
        .settle_row(slot, figure.get("_lift_at").to());
    let step = figure.get("_step_slot").to::<i32>();
    if step >= 0
        && let Ok(steps) = figure.get("_step_native").try_to()
    {
        ticks.bind_mut().follow(slot, steps, step);
    }
}

#[cfg(feature = "ragdoll")]
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimPlayerRagdollNode {
    base: Base<Node3D>,
}

#[cfg(feature = "ragdoll")]
#[godot_api]
impl INode3D for GSSimPlayerRagdollNode {
    fn physics_process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        let cost = node.get("_frame_cost").try_to::<Gd<Object>>().ok();
        let started = cost
            .as_ref()
            .filter(|cost| cost.get("enabled").booleanize())
            .map(|_| godot::classes::Time::singleton().get_ticks_usec() as i64);
        crate::ragdoll::solo::tick(node.upcast(), delta);
        if let (Some(mut cost), Some(start)) = (cost, started) {
            crate::fc_process::charge(&mut cost, "ragdoll", start);
        }
    }

    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        let _ = delta;
        let mut fraction = Engine::singleton().get_physics_interpolation_fraction();
        if node.get("seeded").booleanize() {
            let steps = node.get("_steps_noted").to::<i64>() as f64;
            fraction += (1.0 - (steps - 1.0 + fraction) / 8.0).max(0.0);
        }
        draw_ragdoll(node, fraction);
    }
}

#[cfg(feature = "ragdoll")]
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimPlayerBodyBreakNode {
    base: Base<Node3D>,
}

#[cfg(feature = "ragdoll")]
#[godot_api]
impl INode3D for GSSimPlayerBodyBreakNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        advance_pieces(node, delta);
    }
}

#[cfg(feature = "ragdoll")]
#[godot_api]
impl GSSimPlayerRagdollNode {
    #[func(gd_self)]
    fn advance(this: Gd<Self>, delta: f64) {
        crate::ragdoll::solo::tick(this.upcast(), delta);
    }

    #[func(gd_self)]
    fn draw_between(this: Gd<Self>, fraction: f64) {
        draw_ragdoll(this.upcast(), fraction);
    }
}

#[cfg(feature = "ragdoll")]
fn draw_ragdoll(node: Gd<Node3D>, fraction: f64) {
    if !node.get("smooth").booleanize() || node.get("settled").booleanize() {
        return;
    }
    let Ok(mut pose) = node
        .get("_keeper")
        .try_to::<Gd<crate::ragdoll::GSSimRagdollPose>>()
    else {
        return;
    };
    let mut pose = pose.bind_mut();
    let base = node.get("_skel_base").to::<Transform3D>().affine_inverse();
    pose.pose_between(node.get("_skel").to(), base, fraction);
    if !node.get("expiring").booleanize() {
        pose.copies_between(fraction);
    }
}

#[cfg(feature = "ragdoll")]
#[godot_api]
impl GSSimPlayerBodyBreakNode {
    #[func(gd_self)]
    fn advance(this: Gd<Self>, delta: f64) {
        advance_pieces(this.upcast(), delta);
    }
}

#[cfg(feature = "ragdoll")]
fn advance_pieces(mut node: Gd<Node3D>, delta: f64) {
    use crate::ragdoll::pass::GSSimRagdollFade;
    let age = node.get("_age").to::<f64>() + delta;
    node.set("_age", &age.to_variant());
    let Ok(rules) = node.get("rules").try_to::<Gd<Object>>() else {
        return;
    };
    let lifetime = rules.get("lifetime").to::<f64>();
    if age < lifetime {
        return;
    }
    let left = 1.0 - ((age - lifetime) / rules.get("fade").to::<f64>().max(0.01)).clamp(0.0, 1.0);
    if left <= 0.0 {
        node.queue_free();
        return;
    }
    let mut fade = node
        .get("_fade")
        .try_to::<Gd<GSSimRagdollFade>>()
        .unwrap_or_else(|_| {
            let mut fade = GSSimRagdollFade::new_gd();
            let mut pieces = Array::<Gd<Node3D>>::new();
            for piece in node
                .get("_pieces")
                .to::<godot::builtin::AnyArray>()
                .iter_shared()
            {
                pieces.push(&piece.to::<Gd<Node3D>>());
            }
            let sizes = node
                .get("_sizes")
                .to::<Array<Vector3>>()
                .iter_shared()
                .collect::<Vec<_>>();
            fade.bind_mut()
                .pieces(pieces, PackedVector3Array::from(sizes));
            node.set("_fade", &fade.to_variant());
            fade
        });
    fade.bind_mut().shrink(left);
}
