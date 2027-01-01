//! Share palette swaps and shader programs across all bodies using a look.
use super::{GSSimZombieView, Obj, constant, float, table};
use godot::builtin::AnyArray;
use godot::classes::{ResourceLoader, Script, Shader, ShaderMaterial, Texture2D};
use godot::prelude::*;

fn rgba(c: Color) -> Vector4 {
    Vector4::new(c.r, c.g, c.b, 1.)
}

fn colour(look: &VarDictionary, key: &str) -> Color {
    look.get(key)
        .and_then(|v| Color::from_html(&v.stringify()))
        .unwrap_or(Color::BLACK)
}

fn shader(view: &mut Gd<Script>, normal: bool) -> Option<Gd<Shader>> {
    let key = if normal { "_shader_normal" } else { "_shader" };
    if let Ok(shader) = view.get(key).try_to() {
        return Some(shader);
    }
    let source = constant(view, "ZzZombieShader")
        .try_to::<Gd<Script>>()
        .ok()?;
    let mut code = constant(&source, "SHADER").stringify().to_string();
    if normal {
        code=code.replace("uniform float lift = 0.0;","uniform float lift = 0.0;\nuniform sampler2D normal_tex : hint_normal, filter_linear_mipmap, repeat_disable;")
            .replace("\tALBEDO = c;","\tALBEDO = c;\n\tNORMAL_MAP = texture(normal_tex, UV).rgb;");
    }
    let mut shader = Shader::new_gd();
    shader.set_code(&GString::from(&code));
    view.set(key, &shader.to_variant());
    Some(shader)
}

fn load(path: &GString) -> Option<Gd<Texture2D>> {
    if ResourceLoader::singleton().exists(path)
        && let Ok(texture) = godot::tools::try_load::<Texture2D>(path)
    {
        return Some(texture);
    }
    crate::zz_tick::global("GSHumanoidFigure")?
        .call("load_texture", vslice![*path])
        .try_to()
        .ok()
}

fn atlas(view: &Gd<Script>, look: &VarDictionary, body: &StringName) -> Variant {
    let mut name = table(view, "ATLAS_OF")
        .get(body)
        .and_then(|v| v.try_to_relaxed::<StringName>().ok())
        .unwrap_or_else(|| StringName::from("basic"));
    let mut path = table(view, "ATLASES")
        .get(&name)
        .map_or_else(GString::new, |v| v.stringify());
    if *body == "city" {
        let id = look.get("tex").map_or(0, |v| v.to::<i64>());
        name = StringName::from(format!("city_{id}").as_str());
        path = GString::from(
            path.to_string()
                .replace("city_albedo_0", &format!("city_albedo_{id}"))
                .as_str(),
        );
    }
    let mut images = table(view, "_atlases");
    if let Some(image) = images.get(&name) {
        return image;
    }
    let image = load(&path).to_variant();
    images.set(&name, &image);
    image
}

fn normal(view: &Gd<Script>, body: &StringName, path: &GString) -> Variant {
    let name = StringName::from(format!("{body}_normal").as_str());
    let mut images = table(view, "_atlases");
    if let Some(image) = images.get(&name) {
        return image;
    }
    let path = constant(view, "ZzPaths").try_to::<Obj>().ok().map_or_else(
        || path.clone(),
        |mut paths| paths.call("rebase", vslice![*path]).stringify(),
    );
    let image = load(&path).to_variant();
    images.set(&name, &image);
    image
}

pub(super) fn make(view: &mut Gd<Script>, look: &VarDictionary) -> Option<Gd<ShaderMaterial>> {
    let body = look.get("body")?.to::<StringName>();
    let colours = table(view, "WEARS")
        .get(&body)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let mut from = PackedVector4Array::new();
    let mut to = PackedVector4Array::new();
    let mut linear = PackedVector4Array::new();
    let mut tinted = PackedVector4Array::new();
    for role in ["skin", "top", "bottom", "belt", "hair", "hat"] {
        if !look.contains_key(role) {
            continue;
        }
        let Some(entries) = colours.get(role).and_then(|v| v.try_to::<AnyArray>().ok()) else {
            continue;
        };
        let dest = colour(look, role);
        for sample in entries.iter_shared() {
            if from.len() >= 6 {
                break;
            }
            let source = Color::from_html(&sample.stringify()).unwrap_or(Color::BLACK);
            from.push(rgba(source));
            to.push(rgba(dest));
            linear.push(rgba(source.srgb_to_linear()));
            tinted.push(rgba(dest.srgb_to_linear()));
        }
    }
    let detail = view.get("detail").booleanize();
    let glow = colour(look, "glow");
    let mark = if detail {
        colour(look, "mark").srgb_to_linear()
    } else {
        Color::BLACK
    };
    let vein = if detail {
        colour(look, "vein").srgb_to_linear()
    } else {
        Color::BLACK
    };
    let grain = if detail && !colours.is_empty() {
        0.8
    } else {
        0.
    };
    let blood = look.get("blood").map_or(0.6, |v| float(&v));
    let dirt = look.get("dirt").map_or(0.5, |v| float(&v));
    let tex = look.get("tex").map_or_else(String::new, |v| v.to_string());
    let key = GString::from(
        format!(
            "{grain:.2}|{body}{tex}|{}|{}|{blood:.2}|{dirt:.2}|{}|{}|{}",
            from.to_variant().stringify(),
            to.to_variant().stringify(),
            glow.to_html(),
            mark.to_html(),
            vein.to_html()
        )
        .as_str(),
    );
    let mut cache = table(view, "_materials");
    if let Some(hit) = cache.get(&key) {
        return hit.try_to().ok();
    }
    let path = table(view, "NORMALS").get(&body).map(|v| v.stringify());
    let program = shader(view, path.is_some())?;
    let mut material = ShaderMaterial::new_gd();
    material.set_shader(&program);
    material.set_shader_parameter("atlas", &atlas(view, look, &body));
    if let Some(path) = path {
        material.set_shader_parameter("normal_tex", &normal(view, &body, &path))
    }
    while from.len() < 6 {
        let empty = Vector4::new(-9., -9., -9., 0.);
        from.push(empty);
        linear.push(empty);
        to.push(Vector4::ZERO);
        tinted.push(Vector4::ZERO);
    }
    for (name, value) in [
        ("from_colour", from),
        ("to_colour", to),
        ("from_linear", linear),
        ("to_linear", tinted),
    ] {
        material.set_shader_parameter(name, &value.to_variant());
    }
    material.set_shader_parameter("swaps", &6i64.to_variant());
    material.set_shader_parameter("blood_cut", &blood.to_variant());
    material.set_shader_parameter("dirt", &dirt.to_variant());
    material.set_shader_parameter("grain", &grain.to_variant());
    let g = glow.srgb_to_linear();
    material.set_shader_parameter("glow", &(Vector3::new(g.r, g.g, g.b) * 0.25).to_variant());
    material.set_shader_parameter("lift", &0.22f64.to_variant());
    material.set_shader_parameter("mark_colour", &mark.to_variant());
    material.set_shader_parameter(
        "mark_amount",
        &(if mark == Color::BLACK { 0. } else { 0.95 }).to_variant(),
    );
    material.set_shader_parameter("vein_colour", &vein.to_variant());
    material.set_shader_parameter(
        "vein_amount",
        &(if vein == Color::BLACK { 0. } else { 0.6 }).to_variant(),
    );
    cache.set(&key, &material);
    Some(material)
}

#[godot_api(secondary)]
impl GSSimZombieView {
    #[func]
    fn make_material(mut view: Gd<Script>, look: VarDictionary) -> Option<Gd<ShaderMaterial>> {
        make(&mut view, &look)
    }
}
