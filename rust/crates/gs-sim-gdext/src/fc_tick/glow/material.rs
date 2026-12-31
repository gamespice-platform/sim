//! One cached stencil overlay per team tint and depth rule.
use super::GSSimFcGlow;
use godot::classes::{Engine, MeshInstance3D, Node, SceneTree, Script, Shader, ShaderMaterial};
use godot::prelude::*;
type Overlay = Gd<ShaderMaterial>;
const MARK: &str = "gs_team_glow";
const CACHE: &str = "gs_team_glow_materials";
const SCRIPT: &str = "res://addons/gs_ui/hud/gs_team_glow.gd";

fn shell(
    shader: &Gd<Shader>,
    colour: Color,
    width: f32,
    cap: f32,
    strength: f32,
    priority: i32,
) -> Overlay {
    let mut shell = ShaderMaterial::new_gd();
    shell.set_shader(shader);
    shell.set_render_priority(priority);
    shell.set_shader_parameter("colour", &colour.to_variant());
    shell.set_shader_parameter("width_px", &width.to_variant());
    shell.set_shader_parameter("width_max", &cap.to_variant());
    shell.set_shader_parameter("strength", &strength.to_variant());
    shell
}

fn material(colour: Color, through: bool) -> Option<Overlay> {
    let tree = Engine::singleton()
        .get_main_loop()?
        .try_cast::<SceneTree>()
        .ok()?;
    let mut root = crate::tree_root::of(&tree)?;
    if !root.has_meta(CACHE) {
        root.set_meta(CACHE, &VarDictionary::new().to_variant());
    }
    let mut cache = root.get_meta(CACHE).to::<VarDictionary>();
    let key = GString::from(format!("{} {}", colour.to_html(), through).as_str());
    if let Some(item) = cache.get(&key) {
        return item.try_to().ok();
    }
    let constants = try_load::<Script>(SCRIPT).ok()?.get_script_constant_map();
    let depth = if through { ", depth_test_disabled" } else { "" };
    let shader = |name: &str| -> Option<Gd<Shader>> {
        let code = constants
            .get(name)?
            .to::<GString>()
            .to_string()
            .replace("%s", depth);
        let mut shader = Shader::new_gd();
        shader.set_code(&code);
        Some(shader)
    };
    let glow = shader("GLOW_CODE")?;
    let mut rim = shell(&glow, colour, 3.5, 0.05, 0.9, 0);
    rim.set_next_pass(&shell(&glow, colour, 10.0, 0.14, 0.28, 1));
    let mut mask = ShaderMaterial::new_gd();
    mask.set_shader(&shader("MASK_CODE")?);
    mask.set_render_priority(-1);
    mask.set_next_pass(&rim);
    mask.set_meta(MARK, &true.to_variant());
    cache.set(&key, &mask);
    Some(mask)
}

fn walk(root: Gd<Node>, overlay: Option<Overlay>, through: bool, skip: &Array<Gd<Node>>) {
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if skip.contains(&node) {
            continue;
        }
        pending.extend(node.get_children().iter_shared());
        let Ok(mut mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let current = mesh.get_material_overlay();
        if let Some(overlay) = &overlay {
            if mesh.get("cast_shadow").to::<i64>() == 3
                || current.is_some_and(|m| !m.has_meta(MARK))
            {
                continue;
            }
            mesh.set_material_overlay(overlay);
            mesh.set("ignore_occlusion_culling", &through.to_variant());
        } else if current.is_some_and(|m| m.has_meta(MARK)) {
            mesh.set("material_overlay", &Variant::nil());
            mesh.set("ignore_occlusion_culling", &false.to_variant());
        }
    }
}

pub(super) fn dress(body: &mut Gd<Object>, wears: bool) {
    if !wears && !body.get("glow_on").booleanize() {
        return;
    }
    if !wears {
        body.set("glow_on", &false.to_variant());
    }
    let Ok(root) = body.get("body_mesh").try_to::<Gd<Node>>() else {
        return;
    };
    let mut skip = Array::new();
    if wears {
        if let Ok(gun) = body.get("held").try_to::<Gd<Node>>() {
            skip.push(&gun);
        }
        let through = body.get("see_through").booleanize();
        let Some(overlay) = material(Color::from_rgb(0.2, 0.66, 1.0), through) else {
            return;
        };
        walk(root, Some(overlay), through, &skip);
        body.set("glow_on", &true.to_variant());
    } else {
        walk(root, None, false, &skip);
    }
}

#[godot_api(secondary)]
impl GSSimFcGlow {
    #[func]
    fn dress_body(mut body: Gd<Object>, wears: bool) {
        dress(&mut body, wears);
    }
    #[func]
    fn glow_material(colour: Color, through: bool) -> Option<Overlay> {
        material(colour, through)
    }
    #[func]
    fn apply_overlay(root: Option<Gd<Node>>, colour: Color, through: bool, skip: Array<Gd<Node>>) {
        if let Some(root) = root
            && let Some(overlay) = material(colour, through)
        {
            walk(root, Some(overlay), through, &skip);
        }
    }
    #[func]
    fn clear_overlay(root: Option<Gd<Node>>) {
        if let Some(root) = root {
            walk(root, None, false, &Array::new());
        }
    }
}
