//! The linked feed run, drawn only while the gun is cycling.
use super::{rig_hooks::GSSimRigHooks, zee};
use crate::stock::Stock;
use godot::classes::{
    ArrayMesh, CylinderMesh, MeshInstance3D, Script, StandardMaterial3D,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;
type Model = Gd<Node3D>;
type Obj = Gd<Object>;
static AW: Stock = Stock::new("aw_view_model.gd", &["_build_belt"]);
static ZEE: Stock = Stock::new("zee_view_model.gd", &["_build_belt"]);
fn lathe(mesh: &mut Gd<ArrayMesh>, profile: &[Vector2], colour: Color, metal: f64, rough: f64) {
    let mut vertices = PackedVector3Array::new();
    let mut normals = PackedVector3Array::new();
    for edge in profile.windows(2) {
        let (a, b) = (edge[0], edge[1]);
        let tangent = b - a;
        if tangent.length() < 0.00001 {
            continue;
        }
        let n = Vector2::new(-tangent.y, tangent.x).normalized();
        for i in 0..16 {
            let angle = |index: i32| std::f32::consts::TAU * index as f32 / 16.0;
            let turn = |p: Vector2, s: f32| Vector3::new(s.cos() * p.y, p.x, s.sin() * p.y);
            let (start, end) = (angle(i), angle(i + 1));
            for (point, angle) in [
                (a, start),
                (b, end),
                (b, start),
                (a, start),
                (a, end),
                (b, end),
            ] {
                vertices.push(turn(point, angle));
                normals.push(turn(n, angle));
            }
        }
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &vertices.to_variant());
    arrays.set(ArrayType::NORMAL.ord() as usize, &normals.to_variant());
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_albedo(colour);
    mat.set("metallic", &metal.to_variant());
    mat.set("roughness", &rough.to_variant());
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    let material_now = mesh.get_surface_count() - 1;
    mesh.surface_set_material(material_now, &mat);
}
fn round() -> Gd<ArrayMesh> {
    let mut mesh = ArrayMesh::new_gd();
    let case = [
        (-0.031, 0.),
        (-0.031, 0.006),
        (-0.0293, 0.006),
        (-0.0293, 0.0051),
        (-0.0275, 0.0051),
        (-0.0275, 0.0059),
        (0.0086, 0.0054),
        (0.0120, 0.0044),
        (0.0202, 0.0043),
        (0.0202, 0.),
    ]
    .map(|(y, r)| Vector2::new(y, r));
    let mut bullet = vec![Vector2::new(0.0202, 0.)];
    for i in 0..7 {
        let u = i as f32 / 6.;
        bullet.push(Vector2::new(
            0.0202 + 0.0198 * u,
            0.0039 * (1. - u * u * 0.94).max(0.).sqrt(),
        ));
    }
    bullet.push(Vector2::new(0.04, 0.));
    let link = [
        (-0.014, 0.0061),
        (-0.014, 0.0073),
        (-0.004, 0.0073),
        (-0.004, 0.0061),
    ]
    .map(|(y, r)| Vector2::new(y, r));
    let primer = [Vector2::new(-0.0312, 0.), Vector2::new(-0.0312, 0.0024)];
    lathe(
        &mut mesh,
        &case,
        Color::from_rgb(0.80, 0.58, 0.22),
        0.45,
        0.34,
    );
    lathe(
        &mut mesh,
        &primer,
        Color::from_rgb(0.55, 0.50, 0.42),
        0.4,
        0.4,
    );
    lathe(
        &mut mesh,
        &bullet,
        Color::from_rgb(0.62, 0.34, 0.2),
        0.45,
        0.36,
    );
    lathe(
        &mut mesh,
        &link,
        Color::from_rgb(0.30, 0.31, 0.33),
        0.5,
        0.5,
    );
    mesh
}
fn simple() -> (Gd<ArrayMesh>, Gd<StandardMaterial3D>) {
    let mut prim = CylinderMesh::new_gd();
    prim.set_top_radius(0.0065);
    prim.set_bottom_radius(0.0065);
    prim.set_height(0.05);
    prim.set_radial_segments(6);
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &prim.get_mesh_arrays());
    let mut mat = StandardMaterial3D::new_gd();
    mat.set_albedo(Color::from_rgb(0.85, 0.65, 0.22));
    mat.set("metallic", &0.8f64.to_variant());
    mat.set("roughness", &0.35f64.to_variant());
    (mesh, mat)
}
fn feed(root: &mut Model, from: Vector3, to: Vector3, zee: bool, layer: i64) {
    root.set("_from", &from.to_variant());
    root.set("_to", &to.to_variant());
    let (mesh, material) = if zee {
        let (mesh, mat) = simple();
        (mesh, Some(mat))
    } else {
        (round(), None)
    };
    let mut rounds = root.get("_rounds").to::<Array<Gd<MeshInstance3D>>>();
    for _ in 0..6 {
        let mut node = MeshInstance3D::new_alloc();
        node.set_mesh(&mesh);
        if let Some(mat) = material.as_ref() {
            node.set_material_override(mat);
        }
        node.set_rotation_degrees(if zee {
            Vector3::new(0., 0., 90.)
        } else {
            Vector3::new(-90., -14., 0.)
        });
        node.set("cast_shadow", &0i64.to_variant());
        if layer > 0 {
            node.set_layer_mask(1 << (layer - 1));
        }
        root.add_child(&node);
        rounds.push(&node);
    }
    #[cfg(feature = "net_history")]
    crate::view_frame::place_belt(&root.clone().upcast());
    #[cfg(not(feature = "net_history"))]
    if !zee {
        root.call("_place", &[]);
    }
    if !zee {
        root.set_visible(false);
    }
}
pub(super) fn build(view: &mut Obj, art: &Obj, zee: bool) {
    let hooks = if zee { &ZEE } else { &AW };
    if hooks.own(view) != 0 {
        view.call("_build_belt", vslice![*art]);
        return;
    }
    stock(view, art, zee)
}
fn stock(view: &mut Obj, art: &Obj, zee: bool) {
    view.set("_belt", &Variant::nil());
    if !art.get("belt_feed").booleanize() {
        return;
    }
    let Ok(mut weapon) = view.get("_weapon").try_to::<Model>() else {
        return;
    };
    let box_ = zee::dress::bounds(&weapon, &weapon);
    if box_.size == Vector3::ZERO {
        return;
    }
    let offset = art.get("belt_offset").to::<Vector3>();
    let pos = box_.position;
    let size = box_.size;
    let tray = Vector3::new(pos.x * 0.8, pos.y + size.y * 0.62, pos.z + size.z * 0.5) + offset;
    let from = if zee {
        tray + Vector3::new(-0.07, -0.1, 0.)
    } else {
        Vector3::new(pos.x * 0.35, pos.y + size.y * 0.2, tray.z - offset.z) + offset
    };
    let path = if zee {
        "res://addons/zee_weapons/view/zee_belt_feed.gd"
    } else {
        "res://addons/fc_weapons/view/aw_belt_feed.gd"
    };
    let Ok(mut script) = godot::tools::try_load::<Script>(path) else {
        return;
    };
    let Ok(mut belt) = script.call("new", &[]).try_to::<Model>() else {
        return;
    };
    belt.set_name("BeltFeed");
    view.set("_belt", &belt.to_variant());
    weapon.add_child(&belt);
    feed(
        &mut belt,
        from,
        tray,
        zee,
        if zee { 0 } else { view.get("view_layer").to() },
    );
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn belt_build(mut view: Obj, art: Obj, zee: bool) {
        stock(&mut view, &art, zee)
    }
    #[func]
    fn belt_feed(mut root: Model, from: Vector3, to: Vector3, zee: bool) {
        feed(&mut root, from, to, zee, 0)
    }
}
