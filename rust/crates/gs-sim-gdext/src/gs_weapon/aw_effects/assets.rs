//! Shared stock flash and tracer meshes, textures and materials.
use super::GSSimRigHooks;
use godot::classes::{
    ArrayMesh, FastNoiseLite, Gradient, GradientTexture2D, Image, ImageTexture, QuadMesh, Script,
    Shader, ShaderMaterial, StandardMaterial3D,
    image::Format,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;
type Mat = Gd<StandardMaterial3D>;
const MATERIALS: &str = "res://addons/fc_weapons/view/aw_shot_fx_materials.gd";
fn script() -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(MATERIALS).ok()
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn texture(
    width: i32,
    height: i32,
    mut pixel: impl FnMut(i32, i32) -> Color,
) -> Option<Gd<ImageTexture>> {
    let mut image = Image::create_empty(width, height, true, Format::RGBA8)?;
    for y in 0..height {
        for x in 0..width {
            image.set_pixel(x, y, pixel(x, y));
        }
    }
    image.generate_mipmaps();
    ImageTexture::create_from_image(&image)
}
fn spark() -> Option<Gd<ImageTexture>> {
    let rays = [
        (0.2, 0.95),
        (0.9, 0.55),
        (1.7, 0.8),
        (2.3, 0.45),
        (3.0, 0.9),
        (3.9, 0.6),
        (4.6, 0.98),
        (5.5, 0.7),
    ]
    .map(|(angle, length)| (Vector2::from_angle(angle), length));
    texture(64, 64, |x, y| {
        let from = (Vector2::new(x as f32, y as f32) - Vector2::splat(31.5)) / 32.;
        let out = from.length();
        let mut alpha = (1. - out / 0.16).clamp(0., 1.);
        for (ray, length) in rays {
            let along = from.dot(ray);
            if along <= 0. || along >= length {
                continue;
            }
            let left = 1. - along / length;
            let off = (out * out - along * along).max(0.).sqrt();
            alpha = alpha.max(left * (1. - off / (0.02 + 0.05 * left)).clamp(0., 1.));
        }
        Color::from_rgba(1., 1., 1., alpha)
    })
}
fn flame() -> Option<Gd<ImageTexture>> {
    let mut noise = FastNoiseLite::new_gd();
    noise.set_seed(5);
    noise.set_frequency(0.09);
    texture(32, 64, |x, y| {
        let out = 1. - (y as f32 + 0.5) / 64.;
        let wide = (0.35 + 0.45 * smooth(0., 0.3, out)) * (1. - smooth(0.3, 1., out));
        let n = noise.get_noise_2d(x as f32, y as f32);
        let off = ((x as f32 + 0.5) / 16. - 1. + n * 0.5 * out).abs();
        let solid = (1. - off / wide.max(0.001)).clamp(0., 1.);
        let alpha = smooth(0., 0.6, solid)
            * smooth(0., 0.06, out)
            * (1.15 - out + n * 0.5 * out).clamp(0., 1.);
        Color::from_rgba(1., 1. - 0.25 * out, 1. - 0.5 * out, alpha)
    })
}
fn puff(index: usize) -> Option<Gd<ImageTexture>> {
    let mut shapes = script()?
        .get("_ragged_textures")
        .to::<Array<Gd<ImageTexture>>>();
    if shapes.is_empty() {
        let mut noise = FastNoiseLite::new_gd();
        noise.set("noise_type", &1i64.to_variant());
        noise.set_frequency(0.045);
        noise.set_fractal_octaves(4);
        for i in 0..3 {
            noise.set_seed(11 + i * 37);
            let shape = texture(64, 64, |x, y| {
                let rim = Vector2::new(x as f32 - 31.5, y as f32 - 31.5).length() / 32.;
                let n = noise.get_noise_2d(x as f32, y as f32);
                let solid = smooth(0., 0.7, 1. - rim + n * 0.7) * smooth(1., 0.8, rim);
                let shade = (0.86 + n * 0.35).clamp(0., 1.);
                Color::from_rgba(shade, shade, shade, solid)
            })?;
            shapes.push(&shape);
        }
    }
    shapes.get(index % 3)
}
fn soft() -> Gd<GradientTexture2D> {
    let mut gradient = Gradient::new_gd();
    gradient.set_color(0, Color::WHITE);
    gradient.set_color(1, Color::from_rgba(1., 1., 1., 0.));
    gradient.add_point(0.35, Color::from_rgba(1., 1., 1., 0.75));
    let mut mat = GradientTexture2D::new_gd();
    mat.set("gradient", &gradient.to_variant());
    mat.set("fill", &1i64.to_variant());
    mat.set("fill_from", &Vector2::splat(0.5).to_variant());
    mat.set("fill_to", &Vector2::new(1., 0.5).to_variant());
    mat.set("width", &64i64.to_variant());
    mat.set("height", &64i64.to_variant());
    mat
}
fn streak() -> Gd<ArrayMesh> {
    let mut points = PackedVector3Array::new();
    let mut shades = PackedColorArray::new();
    let mut order = PackedInt32Array::new();
    for (ring, (z, width, alpha)) in [
        (-0.5, 0.1, 0.),
        (-0.1, 0.3, 0.22),
        (0.28, 0.5, 0.8),
        (0.44, 0.5, 1.),
        (0.5, 0.12, 0.7),
    ]
    .into_iter()
    .enumerate()
    {
        for side in 0..4 {
            let angle = std::f32::consts::TAU * (side as f32 + 0.5) / 4.;
            let radius = width * std::f32::consts::SQRT_2;
            points.push(Vector3::new(angle.cos() * radius, angle.sin() * radius, z));
            shades.push(Color::from_rgba(1., 1., 1., alpha));
            if ring > 0 {
                let here = ring as i32 * 4 + side;
                let next = ring as i32 * 4 + (side + 1) % 4;
                for i in [here - 4, here, next, here - 4, next, next - 4] {
                    order.push(i);
                }
            }
        }
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &points.to_variant());
    arrays.set(ArrayType::COLOR.ord() as usize, &shades.to_variant());
    arrays.set(ArrayType::INDEX.ord() as usize, &order.to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}
fn glow(colour: Color, billboard: bool, additive: bool) -> Mat {
    let mut mat = StandardMaterial3D::new_gd();
    mat.set("shading_mode", &0i64.to_variant());
    mat.set("transparency", &1i64.to_variant());
    mat.set("blend_mode", &i64::from(additive).to_variant());
    mat.set_albedo(colour);
    mat.set("cull_mode", &2i64.to_variant());
    if billboard {
        mat.set("albedo_texture", &get("_soft"));
        mat.set("billboard_mode", &1i64.to_variant());
        mat.set("billboard_keep_scale", &true.to_variant());
    }
    mat
}
fn backblast(index: usize) -> Option<Mat> {
    let mut all = script()?.get("_backblast_materials").to::<Array<Mat>>();
    if all.is_empty() {
        for i in 0..3 {
            let mut mat = glow(Color::from_rgba(0.5, 0.48, 0.45, 0.6), true, false);
            mat.set("albedo_texture", &puff(i).to_variant());
            all.push(&mat);
        }
    }
    all.get(index % 3)
}
fn rail(beam: bool) -> Option<Gd<ShaderMaterial>> {
    let mut mat = ShaderMaterial::new_gd();
    if beam {
        let rail = get("_rail_material").try_to::<Gd<ShaderMaterial>>().ok()?;
        mat.set_shader(&rail.get_shader()?);
        mat.set_shader_parameter("glow_colour", &Color::from_rgb(0.16, 0.55, 1.).to_variant());
        mat.set_shader_parameter("min_px", &7f64.to_variant());
        mat.set_shader_parameter("max_px", &26f64.to_variant());
    } else {
        let code = script()?
            .get_script_constant_map()
            .get("RAIL_SHADER")?
            .to::<GString>();
        let mut shader = Shader::new_gd();
        shader.set_code(&code);
        mat.set_shader(&shader);
    }
    Some(mat)
}
fn material(field: &str) -> Option<Mat> {
    let (colour, billboard, additive, texture) = match field {
        "_tracer_material" => (
            Color::from_rgba(1., 0.86, 0.52, 0.95),
            false,
            true,
            Variant::nil(),
        ),
        "_beam_glow_material" | "_beam_hit_material" => {
            (Color::from_rgb(0.42, 0.78, 1.), true, true, Variant::nil())
        }
        "_flash_world_material" | "_flash_material" => (
            Color::from_rgb(1., 0.74, 0.32),
            true,
            true,
            puff(1).to_variant(),
        ),
        "_spark_material" => (
            Color::from_rgb(1., 0.9, 0.6),
            true,
            true,
            get("_spark_burst_tex"),
        ),
        "_puff_material" => (
            Color::from_rgba(0.36, 0.32, 0.27, 0.8),
            true,
            false,
            puff(2).to_variant(),
        ),
        "_petal_world_material" | "_petal_material" => (
            Color::from_rgba(1., 0.62, 0.22, 0.95),
            false,
            true,
            get("_flame_tex"),
        ),
        "_hit_material" => (
            Color::from_rgba(0.85, 0.05, 0.04, 0.95),
            true,
            false,
            puff(1).to_variant(),
        ),
        "_mist_material" => (
            Color::from_rgba(0.45, 0.02, 0.03, 0.6),
            true,
            false,
            puff(0).to_variant(),
        ),
        "_smoke_material" => (
            Color::from_rgba(0.82, 0.81, 0.78, 0.7),
            false,
            false,
            puff(0).to_variant(),
        ),
        "_mark_material" => (
            Color::from_rgba(0.05, 0.045, 0.04, 0.85),
            false,
            false,
            get("_soft"),
        ),
        _ => return None,
    };
    let mut mat = glow(colour, billboard, additive);
    if !texture.is_nil() {
        mat.set("albedo_texture", &texture);
    }
    match field {
        "_tracer_material" | "_smoke_material" => {
            mat.set("vertex_color_use_as_albedo", &true.to_variant())
        }
        "_beam_hit_material" => {
            mat.set("use_z_clip_scale", &true.to_variant());
            mat.set("z_clip_scale", &0.92f64.to_variant());
        }
        "_petal_material" | "_flash_material" => {
            mat.set("no_depth_test", &true.to_variant());
            mat.set_render_priority(1);
        }
        "_mark_material" => mat.set_render_priority(-1),
        _ => (),
    }
    Some(mat)
}
pub(super) fn get(field: &str) -> Variant {
    let Some(mut script) = script() else {
        return Variant::nil();
    };
    let cached = script.get(field);
    if !cached.is_nil() {
        return cached;
    }
    let value = match field {
        "_streak" => streak().to_variant(),
        "_quad" => {
            let mut quad = QuadMesh::new_gd();
            quad.set_size(Vector2::ONE);
            quad.to_variant()
        }
        "_soft" => soft().to_variant(),
        "_spark_burst_tex" => spark().to_variant(),
        "_flame_tex" => flame().to_variant(),
        "_beam_material" | "_rail_material" => rail(field == "_beam_material").to_variant(),
        _ => material(field).to_variant(),
    };
    script.set(field, &value);
    value
}
pub(super) fn looks() -> VarArray {
    let mut out = VarArray::new();
    for name in [
        "_flash_world_material",
        "_petal_world_material",
        "_tracer_material",
        "_spark_material",
        "_puff_material",
        "_hit_material",
        "_mist_material",
        "_mark_material",
        "_flash_material",
        "_petal_material",
    ] {
        out.push(&get(name));
    }
    for i in 0..3 {
        out.push(&backblast(i).to_variant());
    }
    for name in [
        "_beam_material",
        "_beam_glow_material",
        "_beam_hit_material",
        "_rail_material",
    ] {
        out.push(&get(name));
    }
    out
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_shot_asset(field: GString) -> Variant {
        get(&field.to_string())
    }
    #[func]
    fn aw_shot_glow(colour: Color, billboard: bool, additive: bool) -> Mat {
        glow(colour, billboard, additive)
    }
    #[func]
    fn aw_backblast(index: i64) -> Option<Mat> {
        backblast(index.rem_euclid(3) as usize)
    }
    #[func]
    fn aw_puff(index: i64) -> Option<Gd<ImageTexture>> {
        puff(index.rem_euclid(3) as usize)
    }
}
