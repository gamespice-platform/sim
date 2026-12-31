//! One model thumbnail at a time, and the inventory's live avatar.
use godot::classes::{
    HBoxContainer, IHBoxContainer, INode, Node, ResourceLoader, resource_loader::ThreadLoadStatus,
};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimZzPicturesNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimZzPicturesNode {
    fn process(&mut self, _delta: f64) {
        let mut worker = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if !worker.get("_view").is_nil() {
            let wait = worker.get("_wait").to::<i64>() - 1;
            worker.set("_wait", &wait.to_variant());
            if wait <= 0 {
                worker.call("_take", &[]);
            }
            return;
        }
        if worker.get("_id").stringify().is_empty() {
            let mut queue = worker.get("_pending").to::<Array<StringName>>();
            let Some(id) = queue.pop_front() else {
                worker.set_process(false);
                return;
            };
            worker.set("_id", &id.to_variant());
            worker.call("_request", &[]);
        }
        let path = worker.get("_loading").stringify();
        if !path.is_empty() {
            let mut loader = ResourceLoader::singleton();
            let status = loader.load_threaded_get_status(&path);
            if status == ThreadLoadStatus::IN_PROGRESS {
                return;
            }
            if status == ThreadLoadStatus::LOADED {
                worker.set("_held", &loader.load_threaded_get(&path).to_variant());
            }
            worker.set("_loading", &GString::new().to_variant());
        }
        worker.call("_build_view", &[]);
    }
}

#[derive(GodotClass)]
#[class(base=HBoxContainer,init)]
pub struct GSSimZzInventoryPreviewNode {
    base: Base<HBoxContainer>,
    presenter: Option<Gd<crate::zz_present::GSSimZzPresent>>,
}

#[godot_api]
impl IHBoxContainer for GSSimZzInventoryPreviewNode {
    fn process(&mut self, _delta: f64) {
        let mut owner = self.to_gd().upcast::<Object>();
        let presenter = self
            .presenter
            .get_or_insert_with(crate::zz_present::GSSimZzPresent::new_gd)
            .clone();
        let _free = self.base_mut();
        let path = owner.get("_loading").stringify();
        if !path.is_empty() {
            let mut loader = ResourceLoader::singleton();
            if loader.load_threaded_get_status(&path) != ThreadLoadStatus::IN_PROGRESS {
                loader.load_threaded_get(&path);
                owner.set("_loading", &GString::new().to_variant());
                owner.call("_dress", &[]);
            }
        }
        if let Ok(mut figure) = owner.get("_figure").try_to::<Gd<Object>>() {
            presenter.bind().pose(
                &mut figure,
                Vector3::ZERO,
                owner.get("_turn").to(),
                0.0,
                &Variant::nil(),
                None,
            );
        }
    }
}
