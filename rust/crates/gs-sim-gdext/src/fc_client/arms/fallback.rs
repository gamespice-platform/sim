//! Keep arms visible on the compatibility renderer and recover a failed rig.
use super::{GSSimFcArms, Script};
use crate::stock::Stock;
use crate::view_follow::GSSimViewArmsGuard;
use godot::classes::{MeshInstance3D, Node, Node3D, RenderingServer, Shader, ShaderMaterial};
use godot::prelude::*;

type Material = Gd<ShaderMaterial>;
const CLASS: &str = "res://game/fc_view_arms_fallback.gd";

fn plain_shader(source: Gd<Shader>) -> Gd<Shader> {
    let mut cache = crate::fc_tick::global(CLASS)
        .and_then(|class| class.get("_plain_shaders").try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    if let Some(value) = cache.get(&source) {
        return value.to();
    }
    let mut shader = Shader::new_gd();
    shader.set_code(
        &source
            .get_code()
            .to_string()
            .replace("instance uniform", "uniform"),
    );
    cache.set(&source, &shader);
    shader
}

fn copy(mat: &Material) -> Option<Material> {
    let shader = mat.get_shader()?;
    let mut copy = ShaderMaterial::new_gd();
    copy.set_shader(&plain_shader(shader.clone()));
    for row in shader.get_shader_uniform_list().iter_shared() {
        let Some(name) = crate::any_dict::element(&row).get("name") else {
            continue;
        };
        let key = StringName::from(&name.stringify());
        if key != "draw_depth" && key != "draw_eye" {
            copy.set_shader_parameter(&key, &mat.get_shader_parameter(&key));
        }
    }
    Some(copy)
}

fn materials(root: &Gd<Node>) -> Array<Material> {
    let mut list = Array::new();
    let mut cache = VarDictionary::new();
    for child in root
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut mesh) = child.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(mat) = mesh
            .get_material_override()
            .and_then(|m| m.try_cast::<ShaderMaterial>().ok())
        else {
            continue;
        };
        if !mat
            .get_shader()
            .is_some_and(|s| s.get_code().to_string().contains("instance uniform"))
        {
            continue;
        }
        let other = if let Some(value) = cache.get(&mat) {
            value.to::<Material>()
        } else {
            let Some(made) = copy(&mat) else { continue };
            cache.set(&mat, &made);
            list.push(&made);
            made
        };
        mesh.set_material_override(&other);
    }
    list
}

fn stock(
    fallback: &mut Script,
    arms: &Script,
    model: &Option<Script>,
    camera: &Option<Script>,
    depth: f64,
) -> bool {
    let state = fallback.get("state").to::<i64>();
    if state == 2 {
        return false;
    }
    let Ok(mut guard) = fallback
        .get("_arms_guard")
        .try_to::<Gd<GSSimViewArmsGuard>>()
    else {
        return true;
    };
    let Ok(node) = arms.clone().try_cast::<Node>() else {
        return true;
    };
    let figure = node.get_node_or_null("Arms").map(|n| n.upcast::<Object>());
    let eye = camera
        .as_ref()
        .and_then(|c| c.clone().try_cast::<Node3D>().ok())
        .map_or(Vector3::ZERO, |node| node.get_global_position());
    let plain = fallback.get("force_plain_material").booleanize()
        || RenderingServer::singleton()
            .call("get_current_rendering_method", &[])
            .stringify()
            == "gl_compatibility";
    let action = guard
        .bind_mut()
        .guard(node.clone(), figure, 20, plain, depth, eye);
    if action == 3 {
        guard.bind_mut().set_plain(materials(&node), depth, eye);
    } else if action == 2 && state == 0 {
        fallback.set("state", &1i64.to_variant());
        if let Some(look) = crate::view_follow::dress::stock(0) {
            if let Ok(prepare) = fallback.get("prepare").try_to::<Callable>()
                && prepare.is_valid()
            {
                prepare.callv(&varray![arms, &look]);
            }
            #[cfg(feature = "arms")]
            if let Ok(mut rig) = arms.clone().try_cast::<Node3D>() {
                crate::arms_tick::build::build(&mut rig, Some(look), 1.8);
            }
            #[cfg(not(feature = "arms"))]
            arms.clone().call("build", vslice![look, 1.8]);
        }
        guard.bind_mut().reset();
    } else if action == 2 {
        fallback.set("state", &2i64.to_variant());
        arms.clone().set("visible", &false.to_variant());
        if let Some(model) = model {
            model.clone().set("show_arms", &true.to_variant());
        }
        return false;
    }
    true
}

pub(super) fn tick(
    fallback: &mut Script,
    arms: &Script,
    model: &Option<Script>,
    camera: &Option<Script>,
    depth: f64,
) -> bool {
    static FALLBACK: Stock = Stock::new("fc_view_arms_fallback.gd", &["tick"]);
    if !FALLBACK.extends(fallback) || FALLBACK.own(fallback) != 0 {
        return fallback
            .call("tick", vslice![*arms, *model, *camera, depth])
            .booleanize();
    }
    stock(fallback, arms, model, camera, depth)
}

#[godot_api(secondary)]
impl GSSimFcArms {
    #[func]
    fn fallback_tick(
        mut fallback: Script,
        arms: Script,
        model: Option<Script>,
        camera: Option<Script>,
        depth: f64,
    ) -> bool {
        stock(&mut fallback, &arms, &model, &camera, depth)
    }
    #[func]
    fn plain_materials(root: Gd<Node>) -> Array<Material> {
        materials(&root)
    }
    #[func]
    fn plain_shader(source: Gd<Shader>) -> Gd<Shader> {
        plain_shader(source)
    }
    #[func]
    fn plain_copy(mat: Material) -> Option<Material> {
        copy(&mat)
    }
}
