//! Shared spawn-protection shader and per-body capsule.
use crate::stock::Stock;
use godot::classes::{CapsuleMesh, MeshInstance3D, Node3D, Shader, ShaderMaterial};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimSpawnBubble3D {}

fn build(node: &mut Gd<Node3D>, mut class: Gd<Object>) {
    node.set_visible(false);
    let mut mesh = MeshInstance3D::new_alloc();
    mesh.set_name("Bubble");
    mesh.set("cast_shadow", &0i64.to_variant());
    let mut capsule = CapsuleMesh::new_gd();
    capsule.set_radial_segments(32);
    capsule.set_rings(8);
    let radius = node.get("radius").to::<f32>();
    capsule.set_radius(radius);
    capsule.set_height(node.get("height").to::<f32>().max(radius * 2.0));
    mesh.set_mesh(&capsule);
    let mut material = ShaderMaterial::new_gd();
    let shader = class
        .get("_shader")
        .try_to::<Gd<Shader>>()
        .unwrap_or_else(|_| {
            let mut shader = Shader::new_gd();
            shader.set_code(&class.get("SHADER_CODE").to::<GString>());
            class.set("_shader", &shader.to_variant());
            shader
        });
    material.set_shader(&shader);
    material.set_shader_parameter("tint", &node.get("tint"));
    material.set_shader_parameter("opacity", &node.get("opacity"));
    mesh.set_material_override(&material);
    node.set("_mesh", &mesh.to_variant());
    node.set("_mat", &material.to_variant());
    node.add_child(&mesh);
}

fn sync_stock(node: &mut Gd<Node3D>, on: bool) {
    if node.is_visible() != on {
        node.set_visible(on);
    }
    if on
        && node.is_inside_tree()
        && let Ok(target) = node.get("target").try_to::<Gd<Node3D>>()
        && target.is_inside_tree()
    {
        node.set_global_position(target.get_global_position());
    }
}

pub(crate) fn sync(bubble: &mut Gd<Object>, on: bool) {
    static BUBBLE: Stock = Stock::new("gs_spawn_bubble_3d.gd", &["sync"]);
    if BUBBLE.own(bubble) != 0 {
        bubble.call("sync", &vslice![on]);
    } else if let Ok(mut node) = bubble.clone().try_cast::<Node3D>() {
        sync_stock(&mut node, on);
    }
}

#[godot_api]
impl GSSimSpawnBubble3D {
    #[func]
    fn build(mut node: Gd<Node3D>, class: Gd<Object>) {
        build(&mut node, class);
    }
    #[func]
    fn sync(mut node: Gd<Node3D>, on: bool) {
        sync_stock(&mut node, on);
    }
}
