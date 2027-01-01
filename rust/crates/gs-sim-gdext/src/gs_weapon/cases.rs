//! Spent brass, hulls and their shared mesh pool.
use super::{rig_hooks::GSSimRigHooks, sounds};
use crate::gs_fx::lights::GSSimFxMeshPool;
use crate::shot_frame::GSSimShotFrame;
use crate::stock::Stock;
use godot::classes::{CylinderMesh, Material, Mesh, MeshInstance3D, Script, StandardMaterial3D};
use godot::prelude::*;
type Fx = Gd<Node3D>;
type Obj = Gd<Object>;
type NodeMesh = Gd<MeshInstance3D>;
static HOOKS: Stock = Stock::new(
    "aw_shot_fx.gd",
    &[
        "_mesh",
        "_shell_mesh_unit",
        "_brass_mat",
        "_brass_view_mat",
        "_hull_mat",
        "_play_casing",
    ],
);
static POOL: Stock = Stock::new("aw_shared_mesh_pool.gd", &["release"]);
static ACQUIRE: Stock = Stock::new("gs_fx_mesh_pool.gd", &["acquire"]);
const MATERIALS: &str = "res://addons/fc_weapons/view/aw_shot_fx_materials.gd";
fn script() -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(MATERIALS).ok()
}

fn cylinder() -> Option<Gd<Mesh>> {
    let mut script = script()?;
    if let Ok(mesh) = script.get("_shell_mesh").try_to() {
        return Some(mesh);
    }
    let mut mesh = CylinderMesh::new_gd();
    mesh.set_top_radius(0.5);
    mesh.set_bottom_radius(0.5);
    mesh.set_height(1.0);
    mesh.set_radial_segments(10);
    mesh.set_rings(0);
    script.set("_shell_mesh", &mesh.to_variant());
    Some(mesh.upcast())
}

fn material(hull: bool, view: bool) -> Option<Gd<Material>> {
    let mut script = script()?;
    let cache = if hull {
        "_hull_material"
    } else if view {
        "_brass_view_material"
    } else {
        "_brass_material"
    };
    if let Ok(mat) = script.get(cache).try_to() {
        return Some(mat);
    }
    let mut mat = StandardMaterial3D::new_gd();
    if hull {
        mat.set(
            "albedo_color",
            &Color::from_rgb(0.75, 0.12, 0.1).to_variant(),
        );
        mat.set("roughness", &0.6f64.to_variant());
        mat.set("emission_enabled", &true.to_variant());
        mat.set("emission", &Color::from_rgb(0.5, 0.06, 0.05).to_variant());
        mat.set("emission_energy_multiplier", &0.5f64.to_variant());
    } else {
        mat.set(
            "albedo_color",
            &Color::from_rgb(0.72, 0.52, 0.2).to_variant(),
        );
        mat.set("metallic", &0.75f64.to_variant());
        mat.set("roughness", &0.32f64.to_variant());
        mat.set("rim_enabled", &true.to_variant());
        mat.set("rim", &0.35f64.to_variant());
        mat.set("rim_tint", &0.8f64.to_variant());
        if view {
            mat.set("emission_enabled", &true.to_variant());
            mat.set(
                "emission",
                &(Color::from_rgb(0.72, 0.52, 0.2) * 0.3).to_variant(),
            );
            mat.set("emission_energy_multiplier", &1.0f64.to_variant());
        }
    }
    script.set(cache, &mat.to_variant());
    Some(mat.upcast())
}

pub(crate) fn look(fx: &mut Fx, hull: bool, view: bool) -> Option<Gd<Material>> {
    let (flag, method) = if hull {
        (16, "_hull_mat")
    } else if view {
        (8, "_brass_view_mat")
    } else {
        (4, "_brass_mat")
    };
    if !HOOKS.extends(fx) || HOOKS.own(fx) & flag != 0 {
        return fx.call(method, &[]).try_to().ok();
    }
    material(hull, view)
}

pub(crate) fn build(fx: &mut Fx) -> Option<NodeMesh> {
    let mesh = if !HOOKS.extends(fx) || HOOKS.own(fx) & 2 != 0 {
        fx.call("_shell_mesh_unit", &[]).try_to().ok()
    } else {
        cylinder()
    };
    let brass = look(fx, false, false);
    if !HOOKS.extends(fx) || HOOKS.own(fx) & 1 != 0 {
        return fx.call("_mesh", vslice![mesh, brass]).try_to().ok();
    }
    make(fx, mesh, brass)
}

fn make(fx: &mut Fx, mesh: Option<Gd<Mesh>>, mat: Option<Gd<Material>>) -> Option<NodeMesh> {
    if let Ok(mut pool) = fx.get("_meshes").try_to::<Gd<Node>>() {
        let mut node = if ACQUIRE.extends(&pool) && ACQUIRE.own(&pool) == 0 {
            let mut native = pool.get("_n").try_to::<Gd<GSSimFxMeshPool>>().ok()?;
            let node = native
                .bind_mut()
                .acquire(pool, mesh, Transform3D::IDENTITY, mat);
            node
        } else {
            pool.call("acquire", vslice![mesh, Transform3D::IDENTITY, mat])
                .try_to()
                .ok()?
        };
        node.set_as_top_level(true);
        node.set("transparency", &0.0f64.to_variant());
        node.set_layer_mask(1);
        return Some(node);
    }
    let mut node = MeshInstance3D::new_alloc();
    node.set_mesh(mesh.as_ref());
    node.set_material_override(mat.as_ref());
    node.set("cast_shadow", &0i64.to_variant());
    node.set_as_top_level(true);
    fx.add_child(&node);
    Some(node)
}

pub(crate) fn release(pool: &mut Obj, node: NodeMesh) {
    if POOL.extends(pool)
        && POOL.own(pool) == 0
        && let Ok(mut native) = pool.get("_n").try_to::<Gd<GSSimFxMeshPool>>()
    {
        let limit = pool.get("idle_limit").to::<i64>();
        native
            .bind_mut()
            .release(node.to_variant(), if limit > 0 { limit } else { -1 });
    } else {
        pool.call("release", &[node.to_variant()]);
    }
}

fn sound(fx: &mut Fx, at: Vector3) {
    if !fx.is_inside_tree() {
        return;
    }
    if !HOOKS.extends(fx) || HOOKS.own(fx) & 32 != 0 {
        fx.call("_play_casing", vslice![at]);
        return;
    }
    let Ok(mut sound) = godot::tools::try_load::<Script>(super::aw_sound::SOUND) else {
        return;
    };
    let stream = sounds::stream(&mut sound, &"casing".into());
    let Ok(frame) = fx.get("_frame").try_to::<Gd<GSSimShotFrame>>() else {
        return;
    };
    GSSimShotFrame::voice(
        frame,
        fx.clone(),
        stream,
        at - Vector3::new(0.0, 1.2, 0.0),
        -2.0,
        "handling".into(),
    );
}

pub(crate) fn schedule(fx: &Fx, delay: f64, at: Vector3) {
    let id = fx.instance_id();
    let land = Callable::from_fn("spent_case", move |_| {
        if let Ok(mut fx) = Gd::<Node3D>::try_from_instance_id(id) {
            sound(&mut fx, at);
        }
    });
    fx.get_tree().create_timer(delay).connect("timeout", &land);
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_shell_mesh() -> Option<Gd<Mesh>> {
        cylinder()
    }
    #[func]
    fn aw_shell_mat(hull: bool, view: bool) -> Option<Gd<Material>> {
        material(hull, view)
    }
    #[func]
    fn aw_mesh(mut fx: Fx, mesh: Option<Gd<Mesh>>, mat: Option<Gd<Material>>) -> Option<NodeMesh> {
        make(&mut fx, mesh, mat)
    }
    #[func]
    fn aw_casing(mut fx: Fx, at: Vector3) {
        let _entered = crate::stock::entered(&fx, "_play_casing");
        sound(&mut fx, at)
    }
}
