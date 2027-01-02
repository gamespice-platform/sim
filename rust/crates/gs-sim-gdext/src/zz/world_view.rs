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
static VIEW: Stock = Stock::new("zz_zombie_view_fade.gd", &["set_fade"]);
use godot::classes::{
    BaseMaterial3D, Material, MeshInstance3D, Node, Shader, ShaderMaterial,
    base_material_3d::Transparency,
};

fn copy(view: &Obj, source: &Gd<Material>) -> Option<Gd<Material>> {
    let material = source
        .duplicate_resource_ex()
        .done_or_null()?
        .try_cast::<Material>()
        .ok()?;
    if let Ok(mut shader) = material.clone().try_cast::<ShaderMaterial>() {
        let mut script = view.get_script()?;
        while !script
            .get_path()
            .to_string()
            .ends_with("/zz_zombie_view_base.gd")
        {
            script = script.get_base_script()?;
        }
        let fade = if let Ok(cached) = script.get("_fade_shader").try_to::<Gd<Shader>>() {
            cached
        } else {
            let code = script
                .get_script_constant_map()
                .get("ZzZombieShader")?
                .try_to::<Gd<godot::classes::Script>>()
                .ok()?
                .get_script_constant_map()
                .get("SHADER")?
                .stringify()
                .to_string();
            let code = code
                .replace(
                    "specular_disabled;",
                    "specular_disabled, depth_draw_always;",
                )
                .replace(
                    "uniform float lift = 0.0;",
                    "uniform float lift = 0.0;\nuniform float fade = 1.0;",
                )
                .replace("EMISSION = ", "ALPHA = fade;\n\tEMISSION = ");
            let mut made = Shader::new_gd();
            made.set_code(&GString::from(&code));
            script.set("_fade_shader", &made.to_variant());
            made
        };
        shader.set_shader(&fade);
    } else if let Ok(mut base) = material.clone().try_cast::<BaseMaterial3D>() {
        base.set_transparency(Transparency::ALPHA);
    }
    Some(material)
}

fn set_alpha(material: Gd<Material>, alpha: f64) {
    if let Ok(mut shader) = material.clone().try_cast::<ShaderMaterial>() {
        shader.set_shader_parameter("fade", &alpha.to_variant());
    } else if let Ok(mut base) = material.try_cast::<BaseMaterial3D>() {
        let mut colour = base.get_albedo();
        colour.a = alpha as f32;
        base.set_albedo(colour);
    }
}

pub(crate) fn set_fade(view: &mut Obj, amount: f64) {
    let alpha = amount.clamp(0., 1.);
    if (num(view, "_fade") - alpha).abs() < 1e-5 {
        return;
    }
    view.set("_fade", &alpha.to_variant());
    fade_meshes(view, alpha);
}

fn fade_meshes(view: &mut Obj, alpha: f64) {
    let Ok(node) = view.clone().try_cast::<Node>() else {
        return;
    };
    let meshes = node
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done();
    if view.has_method("_fade_meshes") {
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
            let Some(material) = copy(view, &source) else {
                continue;
            };
            mesh.set_meta("zz_faded", &material.to_variant());
            material
        };
        if !solid {
            mesh.set_meta("zz_solid", &source.to_variant());
        }
        mesh.set_material_override(&material);
        set_alpha(material, alpha);
    }
}

pub(super) fn fade_parts(view: &mut Gd<Node3D>, limb: &StringName, joint: Vector3) {
    let alpha = num(&view.clone().upcast(), "_fade");
    if alpha >= 0.999 || view.get("_model").is_nil() {
        return;
    }
    fade_meshes(&mut view.clone().upcast(), alpha);
    if !joint.is_finite() || view.get("_material").is_nil() {
        return;
    }
    let Some(tree) = view.get_tree_or_null() else {
        return;
    };
    let wanted = StringName::from(format!("Gib_{limb}").as_str());
    let nearest = tree
        .get_nodes_in_group("gs_npc_gibs")
        .iter_shared()
        .filter_map(|node| node.try_cast::<Node3D>().ok())
        .filter(|node| node.get_name() == wanted && !node.is_queued_for_deletion())
        .min_by(|a, b| {
            a.get_global_position()
                .distance_squared_to(joint)
                .total_cmp(&b.get_global_position().distance_squared_to(joint))
        });
    let Some(gib) = nearest else { return };
    let source = view
        .get("_mesh")
        .try_to::<Gd<MeshInstance3D>>()
        .ok()
        .and_then(|mesh| {
            if mesh.has_meta("zz_solid") {
                mesh.get_meta("zz_solid").try_to().ok()
            } else {
                mesh.get_material_override()
            }
        });
    for node in gib
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        if let Some(source) = mesh.get_material_override().or_else(|| source.clone())
            && let Some(material) = copy(&view.clone().upcast(), &source)
        {
            mesh.set_material_override(&material);
            set_alpha(material, alpha);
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
    let now = varray![stacks, &enabled, &floor, &per, &common];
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
    /// A limb just cut off flies at the faded view's alpha.
    #[func]
    fn fade_new_parts(mut view: Gd<Node3D>, limb: StringName, joint: Vector3) {
        fade_parts(&mut view, &limb, joint)
    }
    #[func]
    fn present_world(mut world: Obj, delta: f64, listener: Vector3) {
        draw(&mut world, delta, listener);
    }
}
