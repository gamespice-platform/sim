// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
pub(crate) mod debris;
use super::flight::GSSimPropFlight;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{MeshInstance3D, Node3D, OmniLight3D, SphereMesh, StandardMaterial3D};
use godot::prelude::*;

type Obj = Gd<Object>;
static VIEW: Stock = Stock::new(
    "ph_projectile_view.gd",
    &["present", "_make", "_fuse_light", "_round"],
);
static SHOTS: Stock = Stock::new("ph_projectiles.gd", &["flying"]);

fn fuse() -> Gd<OmniLight3D> {
    let mut light = OmniLight3D::new_alloc();
    light.set_name("Fuse");
    light.set_color(Color::from_rgb(1.0, 0.18, 0.12));
    light.set_param(godot::classes::light_3d::Param::ENERGY, 2.2);
    light.set_param(godot::classes::light_3d::Param::RANGE, 1.6);
    light.set_position(Vector3::new(0.0, 0.15, 0.0));
    light.set_shadow(false);
    light
}

fn sphere(view: &mut Gd<Node3D>) -> Gd<Node3D> {
    let mut mesh = MeshInstance3D::new_alloc();
    if view.get("_round_mesh").is_nil() {
        let mut round = SphereMesh::new_gd();
        round.set_radius(0.11);
        round.set_height(0.22);
        let mut material = StandardMaterial3D::new_gd();
        let color = Color::from_rgb(1.0, 0.62, 0.22);
        material.set_albedo(color);
        material.set("emission_enabled", &true.to_variant());
        material.set("emission", &color.to_variant());
        material.set("emission_energy_multiplier", &3.0f64.to_variant());
        material.set("shading_mode", &0i64.to_variant());
        view.set("_round_mesh", &round.to_variant());
        view.set("_round_material", &material.to_variant());
    }
    mesh.set_mesh(&view.get("_round_mesh").to::<Gd<SphereMesh>>());
    mesh.set_material_override(&view.get("_round_material").to::<Gd<StandardMaterial3D>>());
    mesh.set("cast_shadow", &0i64.to_variant());
    let mut holder = Node3D::new_alloc();
    holder.add_child(&mesh);
    holder
}

fn make(view: &mut Gd<Node3D>, item: &Obj) -> Gd<Node3D> {
    if VIEW.own(view) & 14 != 0 {
        return view.call("_make", &[item.to_variant()]).to();
    }
    let mut root = Node3D::new_alloc();
    root.set_name("Grenade");
    let model = obj(item, "spawn")
        .and_then(|spawn| crate::gs_weapon::projectile_model(&spawn.get("id")))
        .unwrap_or_else(|| sphere(view));
    root.add_child(&model);
    root.add_child(&fuse());
    root
}

fn present(mut view: Gd<Node3D>) {
    let Ok(flight) = view.get("_flight").try_to::<Gd<GSSimPropFlight>>() else {
        return;
    };
    let live = obj(&view.clone().upcast(), "projectiles").map(|mut shots| {
        if SHOTS.own(&shots) != 0 {
            shots.call("flying", &[])
        } else {
            shots.get("_live")
        }
    });
    let live = live
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .unwrap_or_else(crate::any_dict::no_array);
    let drawn = view.get("_drawn").to::<AnyDictionary>();
    if live.is_empty() && drawn.is_empty() {
        return;
    }
    let missing = flight.bind().present(live.clone(), drawn);
    let mut nodes = view.get("_drawn").to::<VarDictionary>();
    for index in missing.as_slice() {
        let item = live.at(*index as usize).to::<Obj>();
        let mut node = make(&mut view, &item);
        view.add_child(&node);
        node.set_global_position(item.get("position").to());
        nodes.set(&item, &node);
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimPropFlightNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimPropFlightNode {
    fn process(&mut self, _delta: f64) {
        let mut view = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if VIEW.own(&view) & 1 != 0 {
            view.call("present", &[]);
        } else {
            present(view);
        }
    }
}

#[godot_api]
impl GSSimPropFlightNode {
    #[func(gd_self)]
    fn present(this: Gd<Self>) {
        present(this.upcast());
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimPropDebrisNode {
    base: Base<Node3D>,
}

#[godot_api]
impl GSSimPropDebrisNode {}

#[godot_api]
impl INode3D for GSSimPropDebrisNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        let age = num(&node.clone().upcast(), "_age") + delta;
        let pop = num(&node.clone().upcast(), "pop_seconds");
        node.set("_age", &age.to_variant());
        if pop > 0.0
            && let Ok(flight) = node.get("_flight").try_to::<Gd<GSSimPropFlight>>()
        {
            flight
                .bind()
                .shrink(node.get("_pieces").to(), 1.0 - age / pop);
        }
        let left = num(&node.clone().upcast(), "_left") - delta;
        node.set("_left", &left.to_variant());
        if left <= 0.0 {
            node.queue_free();
        }
    }
}
