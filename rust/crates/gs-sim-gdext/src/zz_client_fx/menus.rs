//! One model thumbnail at a time, and the inventory's live avatar.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
#[cfg(all(feature = "weapon", feature = "zombie"))]
pub(crate) mod inventory;
pub(crate) mod pictures;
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
impl GSSimZzPicturesNode {}

#[godot_api]
impl INode for GSSimZzPicturesNode {
    fn process(&mut self, _delta: f64) {
        let mut worker = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if !worker.get("_view").is_nil() {
            let wait = worker.get("_wait").to::<i64>() - 1;
            worker.set("_wait", &wait.to_variant());
            if wait <= 0 {
                pictures::take(&mut worker);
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
            pictures::request(&mut worker);
        }
        let path = worker.get("_loading").stringify();
        if !path.is_empty() {
            let mut loader = ResourceLoader::singleton();
            let status = crate::threaded_load::status(&mut loader, &path);
            if status == ThreadLoadStatus::IN_PROGRESS {
                return;
            }
            if status == ThreadLoadStatus::LOADED {
                worker.set(
                    "_held",
                    &crate::threaded_load::get(&mut loader, &path).to_variant(),
                );
            }
            worker.set("_loading", &GString::new().to_variant());
        }
        pictures::build(&mut worker);
    }
}

#[derive(GodotClass)]
#[class(base=HBoxContainer,init)]
pub struct GSSimZzInventoryPreviewNode {
    base: Base<HBoxContainer>,
    menu: Option<Gd<godot::classes::Control>>,
    presenter: Option<Gd<crate::zz_present::GSSimZzPresent>>,
}

#[cfg(all(feature = "world_hold", feature = "weapon", feature = "zombie"))]
fn show(
    owner: &mut Gd<Object>,
    id: StringName,
    fit: Option<Gd<Object>>,
    atlas: GString,
    colour: Color,
    seed: i64,
) {
    let key = fit
        .as_ref()
        .map_or_else(GString::new, crate::gs_weapon::fitting::key);
    let key = GString::from(&format!("{id}|{key}|{atlas}|{}|{seed}", colour.to_html()));
    if owner.get("_key").stringify() == key {
        return;
    }
    owner.set("_key", &key.to_variant());
    owner.set("_id", &id.to_variant());
    owner.set("_fitting", &fit.to_variant());
    owner.set("_atlas", &atlas.to_variant());
    owner.set("_colour", &colour.to_variant());
    owner.set("_seed", &seed.to_variant());
    owner.set("_loading", &GString::new().to_variant());
    if let Some(art) = crate::gs_weapon::zee::table()
        .and_then(|table| table.get(&id))
        .and_then(|v| v.try_to::<Gd<Object>>().ok())
    {
        let model = art.get("model_path").stringify();
        if !model.is_empty()
            && let Some(cache) = crate::gs_weapon::model_cache::class(true)
        {
            let path = GString::from(&crate::gs_weapon::model_cache::locate(
                &cache,
                &model.to_string(),
                true,
            ));
            let mut loader = ResourceLoader::singleton();
            if loader.exists(&path)
                && crate::threaded_load::request(&mut loader, &path, "") == godot::global::Error::OK
            {
                owner.set("_loading", &path.to_variant());
                return;
            }
        }
    }
    dress(owner);
}

#[cfg(feature = "world_hold")]
fn dress(owner: &mut Gd<Object>) {
    use crate::game_frame::obj;
    use godot::classes::{Camera3D, Node3D};
    static MENU: crate::stock::Stock =
        crate::stock::Stock::new("zz_inventory_preview.gd", &["_dress"]);
    if MENU.own(owner) != 0 {
        owner.call("_dress", &[]);
        return;
    }
    let id = owner.get("_id").to::<StringName>();
    let fitting = obj(owner, "_fitting");
    let atlas = owner.get("_atlas").stringify();
    if !atlas.is_empty() {
        let colour = owner.get("_colour").to::<Color>();
        let mut figure = obj(owner, "_figure");
        let changed = figure.as_ref().is_none_or(|f| {
            f.get("atlas").stringify() != atlas || f.get("team_colour").to::<Color>() != colour
        });
        if changed {
            if figure.is_none()
                && let Some(mut script) = crate::stock::constant(owner, "ZzFigure")
                    .and_then(|v| v.try_to::<Gd<Object>>().ok())
            {
                figure = script.call("new", &[]).try_to().ok();
                if let Some(ref made) = figure
                    && let Some(mut view) =
                        obj(owner, "_avatar_view").and_then(|v| v.try_cast::<Node>().ok())
                    && let Ok(node) = made.clone().try_cast::<Node>()
                {
                    view.add_child(&node);
                    owner.set("_figure", &made.to_variant());
                }
            }
            if let Some(ref mut figure) = figure {
                figure.set("look_seed", &owner.get("_seed"));
                figure.call("build", vslice![1.8f64, atlas, colour]);
            }
        }
        if let Some(mut figure) = figure {
            figure.call("hold", vslice![id, false]);
            if let (Some(mut held), Some(fit)) = (obj(&figure, "held"), fitting.clone()) {
                crate::gs_weapon::zee::preview_fit(&mut held, fit);
            }
        }
    }
    if let Some(mut gun) = obj(owner, "_gun").and_then(|v| v.try_cast::<Node3D>().ok()) {
        gun.queue_free();
        owner.set("_gun", &Variant::nil());
    }
    let Some((model, bounds)) = crate::gs_weapon::zee::inventory_preview(&id, fitting) else {
        return;
    };
    let Some(mut view) = obj(owner, "_gun_view").and_then(|v| v.try_cast::<Node>().ok()) else {
        return;
    };
    let mut gun = Node3D::new_alloc();
    gun.add_child(&model);
    view.add_child(&gun);
    owner.set("_gun", &gun.to_variant());
    if let Some(mut camera) = obj(owner, "_camera").and_then(|v| v.try_cast::<Camera3D>().ok()) {
        let size = (bounds.size.y * 1.6).max(bounds.size.z * (250. / 300.)) * 1.3;
        camera.set_size(size.max(0.05));
        camera.set_far((bounds.size.length() * 4.).max(10.));
        camera.set_position(Vector3::new((bounds.size.length() * 2.).max(2.), 0., 0.));
        camera.set_rotation(Vector3::new(0., std::f32::consts::FRAC_PI_2, 0.));
    }
}

#[cfg(feature = "world_hold")]
#[godot_api]
impl GSSimZzInventoryPreviewNode {
    #[cfg(all(feature = "weapon", feature = "zombie"))]
    #[func(gd_self)]
    fn show_preview(
        this: Gd<Self>,
        id: StringName,
        fit: Option<Gd<Object>>,
        atlas: GString,
        colour: Color,
        seed: i64,
    ) {
        show(&mut this.upcast::<Object>(), id, fit, atlas, colour, seed);
    }
    #[func(gd_self)]
    fn turn_preview(this: Gd<Self>, event: Gd<godot::classes::InputEvent>) {
        let Ok(motion) = event.try_cast::<godot::classes::InputEventMouseMotion>() else {
            return;
        };
        if motion.get_button_mask().ord() & 1 == 0 {
            return;
        }
        let mut owner = this.upcast::<Object>();
        let turn = owner.get("_turn").to::<f64>() + f64::from(motion.get_relative().x) * 0.012;
        owner.set("_turn", &turn.to_variant());
    }
    #[func(gd_self)]
    fn dress_preview(this: Gd<Self>) {
        dress(&mut this.upcast::<Object>());
    }
}

#[godot_api]
impl IHBoxContainer for GSSimZzInventoryPreviewNode {
    #[cfg(all(feature = "weapon", feature = "zombie"))]
    fn input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let Some(menu) = self.menu.clone().filter(|menu| menu.is_instance_valid()) else {
            return;
        };
        let _free = self.base_mut();
        inventory::input(menu, event);
    }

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
            if crate::threaded_load::status(&mut loader, &path) != ThreadLoadStatus::IN_PROGRESS {
                crate::threaded_load::get(&mut loader, &path);
                owner.set("_loading", &GString::new().to_variant());
                #[cfg(feature = "world_hold")]
                dress(&mut owner);
                #[cfg(not(feature = "world_hold"))]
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
