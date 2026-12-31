//! Engine callbacks for the stock runtime nodes. Each node retains its own process settings.
use godot::classes::{Control, IControl, IMeshInstance3D, MeshInstance3D};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimWeaponDropsNode {
    base: Base<Node3D>,
}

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
impl INode3D for GSSimWeaponKnivesNode {
    fn physics_process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if !node.get("is_authority").booleanize()
            && !node.get("_knives").to::<VarDictionary>().is_empty()
        {
            if let Ok(knives) = node
                .get("_native")
                .try_to::<Gd<crate::knives::GSSimKnives>>()
            {
                crate::knives::GSSimKnives::mirror_tick(knives, node.upcast(), delta);
            }
        }
    }

    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if node.get("draws").booleanize() && !node.get("_knives").to::<VarDictionary>().is_empty() {
            if let Ok(knives) = node
                .get("_native")
                .try_to::<Gd<crate::knives::GSSimKnives>>()
            {
                crate::knives::GSSimKnives::draw(knives, node.upcast(), delta);
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base = Control, init)]
pub struct GSSimWeaponScopeNode {
    base: Base<Control>,
}

#[godot_api]
impl IControl for GSSimWeaponScopeNode {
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
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimCameraBoomNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        let Ok(probe) = node.get("probe").try_to::<Gd<RefCounted>>() else {
            return;
        };
        if !probe.get("is_free").booleanize() {
            if let Ok(native) = probe
                .get("_native")
                .try_to::<Gd<crate::camera_probe::GSSimCameraProbe>>()
            {
                crate::camera_probe::GSSimCameraProbe::boom(native, node, probe, delta, true);
            }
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
