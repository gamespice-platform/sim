//! Reload props shared by the hand and a watched weapon.
use super::{materials, rig_hooks::GSSimRigHooks};
use crate::stock::Stock;
use godot::classes::{
    BoxMesh, CylinderMesh, Mesh, MeshInstance3D, Script, SphereMesh, StandardMaterial3D,
};
use godot::prelude::*;
type Obj = Gd<Object>;
type Model = Gd<Node3D>;
type Mat = Gd<StandardMaterial3D>;
const ZEE: &str = "res://addons/zee_weapons/view/zee_reload_parts.gd";
static RIG: Stock = Stock::new("aw_reload_props.gd", &["_build", "_part"]);
static ZEE_RIG: Stock = Stock::new("zee_reload_props.gd", &["_build"]);
mod magazine;
mod rocket;
pub(super) use rocket::loaded;
pub(crate) fn matte_round(part: StringName) -> Option<Model> {
    let model = build(part, false)?;
    rocket::finish(&model, false);
    Some(model)
}
fn mat(r: f32, g: f32, b: f32, metal: f64, rough: f64) -> Mat {
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(Color::from_rgb(r, g, b));
    material.set("metallic", &metal.to_variant());
    material.set("roughness", &rough.to_variant());
    material
}
fn brass() -> Mat {
    mat(0.85, 0.62, 0.22, 0.6, 0.35)
}
fn basis(axis: Vector3, radians: f32) -> Basis {
    Basis::from_axis_angle(axis, radians)
}
fn mesh(root: &mut Model, mesh: Gd<Mesh>, at: Vector3, basis: Basis) {
    let mut node = MeshInstance3D::new_alloc();
    node.set_mesh(&mesh);
    node.set_transform(Transform3D::new(basis, at));
    root.add_child(&node);
}
fn cylinder(root: &mut Model, radius: f32, height: f32, at: Vector3, mat: &Mat, basis: Basis) {
    taper(root, radius, radius, height, at, mat, basis, 12);
}
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn taper(
    root: &mut Model,
    bottom: f32,
    top: f32,
    height: f32,
    at: Vector3,
    mat: &Mat,
    basis: Basis,
    segments: i32,
) {
    let mut part = CylinderMesh::new_gd();
    part.set_top_radius(top);
    part.set_bottom_radius(bottom);
    part.set_height(height);
    part.set_radial_segments(segments);
    part.set_rings(1);
    part.set("material", &mat.to_variant());
    mesh(root, part.upcast(), at, basis);
}
fn sphere(root: &mut Model, radius: f32, height: f32, at: Vector3, mat: &Mat, small: bool) {
    let mut part = SphereMesh::new_gd();
    part.set_radius(radius);
    part.set_height(height);
    if small {
        part.set_radial_segments(16);
        part.set_rings(8);
    }
    part.set("material", &mat.to_variant());
    mesh(root, part.upcast(), at, Basis::IDENTITY);
}
fn block(root: &mut Model, size: Vector3, at: Vector3, mat: &Mat, basis: Basis) {
    let mut part = BoxMesh::new_gd();
    part.set_size(size);
    part.set("material", &mat.to_variant());
    mesh(root, part.upcast(), at, basis);
}
fn named(name: &str) -> Model {
    let mut root = Node3D::new_alloc();
    root.set_name(name);
    root
}
fn cartridge(live: bool) -> Model {
    let mut root = named(if live { "Round" } else { "Casing" });
    let height = if live { 0.030 } else { 0.026 };
    cylinder(
        &mut root,
        0.006,
        height,
        Vector3::new(0., height * 0.5, 0.),
        &brass(),
        Basis::IDENTITY,
    );
    if live {
        cylinder(
            &mut root,
            0.0048,
            0.012,
            Vector3::new(0., 0.036, 0.),
            &mat(0.55, 0.36, 0.24, 0.5, 0.4),
            Basis::IDENTITY,
        );
    }
    root
}
fn shell() -> Model {
    let mut root = named("Shell");
    cylinder(
        &mut root,
        0.011,
        0.016,
        Vector3::new(0., 0.008, 0.),
        &brass(),
        Basis::IDENTITY,
    );
    cylinder(
        &mut root,
        0.0105,
        0.052,
        Vector3::new(0., 0.042, 0.),
        &mat(0.75, 0.12, 0.1, 0., 0.6),
        Basis::IDENTITY,
    );
    root
}
fn grenade(live: bool, zee: bool) -> Model {
    let mut root = named(if live { "Grenade" } else { "GrenadeCase" });
    let case = if live || zee {
        brass()
    } else {
        mat(0.42, 0.33, 0.18, 0.3, 0.6)
    };
    cylinder(
        &mut root,
        0.021,
        0.045,
        Vector3::new(0., 0.0225, 0.),
        &case,
        Basis::IDENTITY,
    );
    if !zee {
        cylinder(
            &mut root,
            0.015,
            0.002,
            Vector3::new(0., -0.001, 0.),
            &mat(0.20, 0.16, 0.10, 0.3, 0.6),
            Basis::IDENTITY,
        );
        cylinder(
            &mut root,
            0.006,
            0.002,
            Vector3::new(0., -0.002, 0.),
            &mat(0.55, 0.56, 0.58, 0.3, 0.6),
            Basis::IDENTITY,
        );
    }
    if live {
        let olive = mat(0.30, 0.34, 0.2, 0.1, 0.7);
        cylinder(
            &mut root,
            0.020,
            0.040,
            Vector3::new(0., 0.065, 0.),
            &olive,
            Basis::IDENTITY,
        );
        cylinder(
            &mut root,
            0.0205,
            0.006,
            Vector3::new(0., 0.050, 0.),
            &mat(0.95, 0.80, 0.15, 0., 0.5),
            Basis::IDENTITY,
        );
        sphere(
            &mut root,
            0.019,
            0.026,
            Vector3::new(0., 0.086, 0.),
            &olive,
            false,
        );
    }
    root
}
fn grenade_shot() -> Model {
    let mut root = named("GrenadeShot");
    sphere(
        &mut root,
        0.03,
        0.068,
        Vector3::new(0., 0.034, 0.),
        &mat(0.36, 0.4, 0.24, 0.1, 0.6),
        true,
    );
    cylinder(
        &mut root,
        0.0302,
        0.008,
        Vector3::new(0., 0.030, 0.),
        &mat(0.95, 0.8, 0.15, 0., 0.5),
        Basis::IDENTITY,
    );
    sphere(
        &mut root,
        0.016,
        0.02,
        Vector3::new(0., 0.064, 0.),
        &mat(0.22, 0.24, 0.16, 0.2, 0.5),
        true,
    );
    root
}
fn speedloader(zee: bool) -> Model {
    let mut root = named("Speedloader");
    let (radius, h, r, length, offset) = if zee {
        (0.0145, 0.01, 0.004, 0.022, 0.0095)
    } else {
        (0.022, 0.014, 0.0055, 0.03, 0.014)
    };
    cylinder(
        &mut root,
        radius,
        h,
        Vector3::new(0., h * 0.5, 0.),
        &mat(0.12, 0.13, 0.16, 0.3, 0.6),
        Basis::IDENTITY,
    );
    for i in 0..6 {
        let angle = std::f32::consts::TAU * i as f32 / 6.;
        cylinder(
            &mut root,
            r,
            length,
            Vector3::new(angle.cos() * offset, h * 2., angle.sin() * offset),
            &brass(),
            Basis::IDENTITY,
        );
    }
    root
}
fn belt() -> Model {
    let mut root = named("Belt");
    let dark = mat(0.12, 0.13, 0.16, 0., 0.7);
    let along = basis(Vector3::RIGHT, std::f32::consts::FRAC_PI_2);
    for i in 0..8 {
        let at = Vector3::new(-0.07 + 0.02 * i as f32, 0., 0.);
        cylinder(&mut root, 0.0065, 0.05, at, &brass(), along);
        block(
            &mut root,
            Vector3::new(0.016, 0.004, 0.012),
            at + Vector3::new(0., -0.007, 0.008),
            &dark,
            Basis::IDENTITY,
        );
    }
    root
}
pub(crate) fn build(part: StringName, zee: bool) -> Option<Model> {
    let registered = if zee {
        godot::tools::try_load::<Script>(ZEE)
            .ok()?
            .get("_registered")
            .call("get", vslice![part])
            .try_to::<Callable>()
            .ok()
    } else {
        None
    };
    let mut model = if let Some(builder) = registered {
        builder.callv(&varray![&part]).try_to::<Model>().ok()?
    } else {
        match part.to_string().as_str() {
            "cell" => magazine::cell(),
            "ammo_box" => magazine::ammo_box(zee),
            "box_magazine" => magazine::box_magazine(zee),
            "drum_magazine" if !zee => magazine::drum(),
            "casing" => cartridge(false),
            "round" => cartridge(true),
            "shell" => shell(),
            "grenade" => grenade(true, zee),
            "grenade_case" => grenade(false, zee),
            "grenade_shot" if !zee => grenade_shot(),
            "rocket" => rocket::rocket(zee, None),
            "open_bore" if !zee => {
                let mut node = Node3D::new_alloc();
                cylinder(
                    &mut node,
                    0.02,
                    0.0005,
                    Vector3::ZERO,
                    &mat(0.015, 0.015, 0.017, 0., 1.),
                    Basis::IDENTITY,
                );
                node
            }
            "speedloader" => speedloader(zee),
            "clip" => magazine::clip(zee),
            "cartridge" if !zee => magazine::lying(),
            "belt" => belt(),
            _ if !zee && rocket::is_model(&part) => {
                rocket::rocket(false, Some(GString::from(&part)))
            }
            _ => return None,
        }
    };
    model.set_meta("part", &part.to_variant());
    Some(model)
}
fn stock(root: &mut Model, index: i64, zee: bool) -> Option<Model> {
    let mut nodes = root.get("_nodes").to::<VarDictionary>();
    if let Some(item) = nodes.get(index) {
        return item.try_to().ok();
    }
    let tracks = if zee {
        root.get("seq").try_to::<Obj>().ok()?.get("props")
    } else {
        root.get("tracks")
    };
    let tracks = crate::any_dict::array(tracks.to());
    let part = tracks
        .get(index as usize)?
        .to::<VarDictionary>()
        .get("part")?
        .to();
    let node = build(part, zee)?;
    root.add_child(&node);
    if let Ok(call) = root.get("on_top").try_to::<Callable>()
        && call.is_valid()
    {
        if call.method_name() == Some("_set_on_top".into())
            && let Some(mut view) = call.object()
        {
            materials::on_top(&mut view, node.clone().upcast(), zee);
        } else {
            call.callv(&varray![&node]);
        }
    }
    nodes.set(index, &node);
    Some(node)
}
pub(crate) fn track(root: &mut Model, index: i64) -> Option<Model> {
    let zee = ZEE_RIG.extends(root);
    let hooks = if zee { &ZEE_RIG } else { &RIG };
    if !hooks.extends(root) || hooks.own(root) != 0 {
        return root.call("_build", vslice![index]).try_to().ok();
    }
    stock(root, index, zee)
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn reload_part(part: StringName, zee: bool) -> Option<Model> {
        build(part, zee)
    }
    #[func]
    fn reload_track(mut root: Model, index: i64, zee: bool) -> Option<Model> {
        stock(&mut root, index, zee)
    }
}
