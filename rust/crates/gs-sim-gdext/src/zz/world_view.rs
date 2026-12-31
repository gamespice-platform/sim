//! The living, the fallen and the things that fly all use the same camera for one frame.
use super::{scene::GSSimZombieScene, views::GSSimZombieViews};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{Camera3D, Node3D};
use godot::prelude::*;

type Obj = Gd<Object>;
static WORLD: Stock = Stock::new(
    "zz_world_view.gd",
    &["present", "_refresh_fade", "_alpha_of"],
);
static VIEW: Stock = Stock::new("zz_zombie_view_fade.gd", &["set_fade", "_fade_meshes"]);
pub(crate) fn set_fade(view: &mut Obj, amount: f64) {
    use godot::classes::{
        BaseMaterial3D, Material, MeshInstance3D, Node, ShaderMaterial,
        base_material_3d::Transparency,
    };
    let alpha = amount.clamp(0., 1.);
    if (num(view, "_fade") - alpha).abs() < 1e-5 {
        return;
    }
    let Ok(node) = view.clone().try_cast::<Node>() else {
        return;
    };
    view.set("_fade", &alpha.to_variant());
    let meshes = node
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done();
    if VIEW.own(view) & 2 != 0 {
        view.call("_fade_meshes", vslice![meshes]);
        return;
    }
    for child in meshes.iter_shared() {
        let Ok(mut mesh) = child.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let solid = mesh.has_meta("zz_solid");
        if alpha >= 0.999 {
            if solid && let Ok(material) = mesh.get_meta("zz_solid").try_to::<Gd<Material>>() {
                mesh.set_material_override(&material);
                mesh.remove_meta("zz_solid");
            }
            continue;
        }
        let Some(source) = mesh.get_material_override() else {
            continue;
        };
        let material = if mesh.has_meta("zz_faded") {
            mesh.get_meta("zz_faded").try_to::<Gd<Material>>().ok()
        } else {
            None
        };
        let material = if let Some(material) = material {
            material
        } else {
            let Some(copy) = source
                .duplicate()
                .and_then(|v| v.try_cast::<Material>().ok())
            else {
                continue;
            };
            if copy.is_class("ShaderMaterial") {
                let Some(mut script) = view.get_script() else {
                    continue;
                };
                while let Some(base) = script.get_base_script() {
                    if script
                        .get_path()
                        .to_string()
                        .ends_with("zz_zombie_view_fade.gd")
                    {
                        break;
                    }
                    script = base;
                }
                let Some(shader) = script
                    .call("_faded_copy", vslice![source])
                    .try_to::<Gd<Material>>()
                    .ok()
                else {
                    continue;
                };
                mesh.set_meta("zz_faded", &shader.to_variant());
                shader
            } else {
                if let Ok(mut base) = copy.clone().try_cast::<BaseMaterial3D>() {
                    base.set_transparency(Transparency::ALPHA);
                }
                mesh.set_meta("zz_faded", &copy.to_variant());
                copy
            }
        };
        if !solid {
            mesh.set_meta("zz_solid", &source.to_variant());
        }
        mesh.set_material_override(&material);
        if let Ok(mut shader) = material.clone().try_cast::<ShaderMaterial>() {
            shader.set_shader_parameter("fade", &alpha.to_variant());
        } else if let Ok(mut base) = material.try_cast::<BaseMaterial3D>() {
            let mut colour = base.get_albedo();
            colour.a = alpha as f32;
            base.set_albedo(colour);
        }
    }
}

fn fade(world: &mut Obj) {
    let own = WORLD.own(world);
    if own & 2 != 0 {
        world.call("_refresh_fade", &[]);
        return;
    }
    let Some(config) = obj(world, "fade_config") else {
        return;
    };
    let stacks = world.get("hard_stacks").to::<i64>();
    let enabled = config.get("mutant_fade");
    let floor = config.get("mutant_min_alpha");
    let per = config.get("mutant_fade_per_stack");
    let common = config.get("common_fade");
    let now = varray![stacks, enabled, floor, per, common];
    if now == world.get("_fade_seen").to::<VarArray>() {
        return;
    }
    world.set("_fade_seen", &now.to_variant());
    let minimum = num(&config, "mutant_min_alpha").clamp(0.05, 1.);
    let step = num(&config, "mutant_fade_per_stack").max(0.);
    let alpha = (1. - stacks.max(0) as f64 * step).clamp(minimum, 1.);
    let enabled = num(&config, "mutant_fade") as i64 == 1;
    let common = num(&config, "common_fade") as i64 == 1;
    for (_, value) in world.get("_zombies").to::<VarDictionary>().iter_shared() {
        let Ok(entry) = value.try_to::<VarDictionary>() else {
            continue;
        };
        let Some(mut view) = entry.get("view").and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        let kind = entry.get("kind").unwrap_or_default();
        let amount = if own & 4 != 0 {
            world.call("_alpha_of", &[kind]).to::<f64>()
        } else if enabled && (common || kind.to_string() != "common") {
            alpha
        } else {
            1.
        };
        if !VIEW.extends(&view) || VIEW.own(&view) & 1 != 0 {
            view.call("set_fade", vslice![amount]);
        } else {
            set_fade(&mut view, amount);
        }
    }
}

pub(crate) fn present(world: &mut Obj, delta: f64, listener: Vector3) {
    if !WORLD.extends(world) || WORLD.own(world) & 1 != 0 {
        world.call("present", vslice![delta, listener]);
        return;
    }
    draw(world, delta, listener);
}

fn draw(world: &mut Obj, delta: f64, listener: Vector3) {
    fade(world);
    let Ok(node) = world.clone().try_cast::<Node3D>() else {
        return;
    };
    let camera: Option<Gd<Camera3D>> = if node.is_inside_tree() {
        node.get_viewport()
            .and_then(|viewport| viewport.get_camera_3d())
    } else {
        None
    };
    if let Ok(views) = world.get("_views").try_to::<Gd<GSSimZombieViews>>()
        && let Some(lod) = obj(world, "lod")
    {
        let gone = GSSimZombieViews::present(
            views.clone(),
            delta,
            listener,
            camera.clone(),
            lod,
            obj(world, "audio"),
        );
        if !gone.is_empty() {
            let mut zombies = world.get("_zombies").to::<VarDictionary>();
            for &key in gone.as_slice() {
                zombies.remove(key);
            }
        }
        GSSimZombieViews::present_corpses(views, delta);
    }
    if let Ok(scene) = world.get("_scene").try_to::<Gd<GSSimZombieScene>>() {
        GSSimZombieScene::present(scene, delta, camera, node, 18.);
    }
}

#[godot_api(secondary)]
impl GSSimZombieViews {
    #[func]
    fn fade_view(mut view: Obj, amount: f64) {
        set_fade(&mut view, amount)
    }
    #[func]
    fn present_world(mut world: Obj, delta: f64, listener: Vector3) {
        draw(&mut world, delta, listener);
    }
}
