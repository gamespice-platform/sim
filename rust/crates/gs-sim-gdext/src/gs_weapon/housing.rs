//! Optical glass, housing and mount geometry.
use super::{hand_model, rig_hooks::GSSimRigHooks, zee};
use godot::classes::{
    ArrayMesh, BoxMesh, Camera3D, CylinderMesh, DisplayServer, Image, ImageTexture, Mesh,
    MeshInstance3D, Script, Shader, ShaderMaterial, StandardMaterial3D, SubViewport,
    image::Format,
    mesh::{ArrayType, PrimitiveType},
};
use godot::prelude::*;
type Model = Gd<Node3D>;
type Mat = Gd<StandardMaterial3D>;
const HOUSING: &str = "res://addons/fc_weapons/view/aw_scope_housing.gd";
const GLASS: &str = "res://addons/fc_weapons/view/aw_scope_glass.gd";
const OPTICS: &str = "res://addons/fc_weapons/view/aw_optic_materials.gd";
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}
fn array(v: Variant) -> VarArray {
    v.try_to::<AnyArray>()
        .map(crate::any_dict::array)
        .unwrap_or_default()
}
fn value(row: &VarArray, i: usize) -> f32 {
    crate::game_frame::float(&row.at(i)) as f32
}
fn ocular(style: &VarDictionary) -> Option<(Vector3, f32)> {
    let row = array(style.get("ocular")?);
    if row.len() < 4 || value(&row, 3) <= 0.0 {
        return None;
    }
    Some((
        Vector3::new(value(&row, 0), value(&row, 1), value(&row, 2)),
        value(&row, 3),
    ))
}
fn rings() -> Option<Gd<ImageTexture>> {
    let mut image = Image::create_empty(512, 64, false, Format::RGB8)?;
    for x in 0..512 {
        let ring = 0.5 + 0.5 * (x as f64 * std::f64::consts::TAU * 120. / 512.).sin();
        for y in 0..64 {
            let hash = ((x as f64 * 12.9898 + y as f64 * 78.233).sin() * 43758.5453).rem_euclid(1.);
            let shade = (1. + 0.1 * (ring - 0.5) + 0.06 * (hash - 0.5)) as f32;
            image.set_pixel(
                x,
                y,
                Color::from_rgb(0.05 * shade, 0.052 * shade, 0.058 * shade),
            );
        }
    }
    image.generate_mipmaps();
    ImageTexture::create_from_image(&image)
}
fn material(lip: bool, matte: bool) -> Option<Mat> {
    let mut cache = script(HOUSING)?.get("_materials").to::<VarDictionary>();
    let key = match (lip, matte) {
        (true, true) => "matte_trim",
        (false, true) => "matte",
        (true, false) => "lip",
        (false, false) => "body",
    };
    if let Some(mat) = cache.get(key) {
        return mat.try_to().ok();
    }
    let mut mat = StandardMaterial3D::new_gd();
    let (colour, metal, rough) = match (lip, matte) {
        (true, true) => (Color::from_rgb(0.17, 0.17, 0.165), 0.0f64, 0.9f64),
        (false, true) => (Color::from_rgb(0.085, 0.085, 0.08), 0., 0.9),
        (true, false) => (Color::from_rgb(0.32, 0.33, 0.35), 0.85, 0.3),
        (false, false) => (Color::WHITE, 0.55, 0.48),
    };
    mat.set_albedo(colour);
    mat.set("metallic", &metal.to_variant());
    mat.set("roughness", &rough.to_variant());
    mat.set("cull_mode", &2i64.to_variant());
    if matte {
        mat.set("metallic_specular", &0.2f64.to_variant());
    } else {
        mat.set("disable_receive_shadows", &true.to_variant());
        if !lip {
            mat.set("albedo_texture", &rings().to_variant());
            mat.set("texture_filter", &5i64.to_variant());
        }
    }
    cache.set(key, &mat);
    Some(mat)
}
fn clear() -> Option<Mat> {
    let mut cache = script(HOUSING)?.get("_materials").to::<VarDictionary>();
    if let Some(mat) = cache.get("clear") {
        return mat.try_to().ok();
    }
    let mut mat = StandardMaterial3D::new_gd();
    mat.set("transparency", &1i64.to_variant());
    mat.set("shading_mode", &0i64.to_variant());
    mat.set_albedo(Color::from_rgba(0., 0., 0., 0.));
    mat.set("depth_draw_mode", &2i64.to_variant());
    cache.set(StringName::from("clear"), &mat);
    Some(mat)
}
#[derive(Default)]
struct Surface {
    verts: PackedVector3Array,
    normals: PackedVector3Array,
    uv: PackedVector2Array,
    indices: PackedInt32Array,
}
impl Surface {
    fn write(self, mesh: &mut Gd<ArrayMesh>) {
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(ArrayType::VERTEX.ord() as usize, &self.verts.to_variant());
        arrays.set(ArrayType::NORMAL.ord() as usize, &self.normals.to_variant());
        arrays.set(ArrayType::TEX_UV.ord() as usize, &self.uv.to_variant());
        arrays.set(ArrayType::INDEX.ord() as usize, &self.indices.to_variant());
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    }
    fn band(&mut self, a: Vector2, b: Vector2, start: f32, end: f32, sides: i32) {
        if a.is_equal_approx(b) {
            return;
        }
        let d = (b - a).normalized();
        let base = self.verts.len() as i32;
        for s in 0..=sides {
            let phase = s as f32 / sides as f32;
            let angle = std::f32::consts::TAU * phase;
            let (x, y) = (angle.cos(), angle.sin());
            let normal = Vector3::new(-x * d.x, -y * d.x, d.y).normalized_or_zero();
            for (p, u) in [(a, start), (b, end)] {
                self.verts.push(Vector3::new(x * p.y, y * p.y, p.x));
                self.normals.push(normal);
                self.uv.push(Vector2::new(u, phase * 8.));
            }
        }
        for s in 0..sides {
            let i = base + s * 2;
            for n in [i, i + 2, i + 1, i + 2, i + 3, i + 1] {
                self.indices.push(n);
            }
        }
    }
}
fn turn(profile: &[(Vector2, bool)], radius: f32, sides: i32) -> Gd<ArrayMesh> {
    let mut mesh = ArrayMesh::new_gd();
    let mut surfaces = [Surface::default(), Surface::default()];
    let total = profile
        .windows(2)
        .map(|row| row[0].0.distance_to(row[1].0))
        .sum::<f32>()
        .max(0.0001);
    let mut run = 0.;
    for row in profile.windows(2) {
        let (a, b) = (row[0].0, row[1].0);
        let step = a.distance_to(b);
        surfaces[usize::from(row[1].1)].band(
            a * radius,
            b * radius,
            run / total,
            (run + step) / total,
            sides,
        );
        run += step;
    }
    for (i, surface) in surfaces.into_iter().enumerate() {
        if surface.verts.is_empty() {
            continue;
        }
        surface.write(&mut mesh);
        let index = mesh.get_surface_count() - 1;
        if let Some(mat) = material(i == 1, false) {
            mesh.surface_set_material(index, &mat);
        }
    }
    mesh
}
fn profile(rows: VarArray) -> Vec<(Vector2, bool)> {
    rows.iter_shared()
        .filter_map(|row| {
            let row = array(row);
            if row.len() < 2 {
                return None;
            }
            Some((
                Vector2::new(value(&row, 0), value(&row, 1)),
                row.len() > 2 && row.at(2).booleanize(),
            ))
        })
        .collect()
}
fn part(root: &mut Model, name: &str, mesh: Gd<Mesh>, trim: &Mat, at: Transform3D) {
    let mut node = MeshInstance3D::new_alloc();
    node.set_name(name);
    node.set_mesh(&mesh);
    node.set_material_override(trim);
    node.set_transform(at);
    root.add_child_ex(&node).force_readable_name(true).done();
}
fn fittings(root: &mut Model, style: &VarDictionary, radius: f32, sides: i32, matte: bool) {
    let Some(trim) = material(true, matte) else {
        return;
    };
    if let Some(rows) = style.get("mounts") {
        for row in array(rows).iter_shared() {
            let row = array(row);
            if row.len() < 2 {
                continue;
            }
            let (along, drop) = (value(&row, 0), value(&row, 1));
            let profile = [
                (along - 0.3, 1.1),
                (along - 0.3, 1.36),
                (along + 0.3, 1.36),
                (along + 0.3, 1.1),
            ]
            .map(|(a, b)| (Vector2::new(a, b), false));
            let ring = turn(&profile, radius, sides);
            part(root, "Ring", ring.upcast(), &trim, Transform3D::IDENTITY);
            let mut foot = BoxMesh::new_gd();
            foot.set_size(Vector3::new(1.1, drop - 0.9, 0.7) * radius);
            let at = Vector3::new(0., -(drop + 0.9) * 0.5, along) * radius;
            part(
                root,
                "Foot",
                foot.upcast(),
                &trim,
                Transform3D::new(Basis::IDENTITY, at),
            );
        }
    }
    let Some(turrets) = style.get("turrets") else {
        return;
    };
    let at = crate::game_frame::float(&turrets) as f32;
    let mut knob = CylinderMesh::new_gd();
    knob.set_top_radius(0.5 * radius);
    knob.set_bottom_radius(0.5 * radius);
    knob.set_height(0.8 * radius);
    knob.set_radial_segments(24);
    knob.set_rings(1);
    for spoke in [Vector3::UP, Vector3::RIGHT, Vector3::LEFT] {
        let basis = if spoke == Vector3::UP {
            Basis::IDENTITY
        } else {
            Basis::from_axis_angle(Vector3::BACK, std::f32::consts::FRAC_PI_2)
        };
        part(
            root,
            "Turret",
            knob.clone().upcast(),
            &trim,
            Transform3D::new(basis, (spoke * 1.45 + Vector3::new(0., 0., at)) * radius),
        );
    }
}
pub(super) fn build(style: &VarDictionary) -> Option<Model> {
    let wanted = style.get("housing")?;
    let (at, radius) = ocular(style)?;
    let rows = if let Ok(rows) = wanted.try_to::<AnyArray>() {
        crate::any_dict::array(rows)
    } else if wanted.try_to::<bool>().unwrap_or_default() {
        hand_model::constant(HOUSING, "PROFILE").to()
    } else {
        return None;
    };
    let profile = profile(rows);
    let sides = style
        .get("housing_sides")
        .map_or(64, |v| v.to::<i64>() as i32);
    if profile.len() < 2 || sides < 3 {
        return None;
    }
    let mut root = Node3D::new_alloc();
    root.set_name("ScopeHousing");
    root.set_meta("aw_scope_housing", &true.to_variant());
    root.set_position(at);
    let mut body = MeshInstance3D::new_alloc();
    body.set_name("Body");
    let mesh = turn(&profile, radius, sides);
    body.set_mesh(&mesh);
    let matte = style.get("housing_matte").is_some_and(|v| v.booleanize());
    if matte {
        let lip = material(true, false);
        for i in 0..mesh.get_surface_count() {
            let is_lip = mesh.surface_get_material(i).as_ref().is_some_and(|mat| {
                lip.as_ref()
                    .is_some_and(|lip| mat.instance_id() == lip.instance_id())
            });
            if let Some(mat) = material(is_lip, true) {
                body.set_surface_override_material(i, &mat);
            }
        }
    }
    root.add_child(&body);
    fittings(&mut root, style, radius, sides, matte);
    Some(root)
}
pub(super) fn hide_body(holder: &Model, style: &VarDictionary) {
    if let Some(mut node) = zee::dress::child(holder, "scope") {
        node.set_visible(false);
    }
    let names = style
        .get("baked_glass")
        .map_or_else(|| varray!["Glass"], array);
    if names.is_empty() {
        return;
    }
    for node in holder
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut mesh) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        for index in 0..resource.get_surface_count() {
            if resource
                .surface_get_material(index)
                .is_some_and(|mat| names.contains(&mat.get("resource_name")))
                && let Some(clear) = clear()
            {
                mesh.set_surface_override_material(index, &clear);
            }
        }
    }
}
fn disc(radius: f32) -> Gd<ArrayMesh> {
    let mut surface = Surface::default();
    surface.verts.push(Vector3::ZERO);
    surface.normals.push(Vector3::BACK);
    surface.uv.push(Vector2::splat(0.5));
    for i in 0..48 {
        let angle = std::f32::consts::TAU * i as f32 / 48.;
        let (x, y) = (angle.cos(), angle.sin());
        surface.verts.push(Vector3::new(x * radius, y * radius, 0.));
        surface.uv.push(Vector2::new(0.5 + x * 0.5, 0.5 - y * 0.5));
        surface.normals.push(Vector3::BACK);
        for n in [0, 1 + i, 1 + (i + 1) % 48] {
            surface.indices.push(n);
        }
    }
    let mut mesh = ArrayMesh::new_gd();
    surface.write(&mut mesh);
    mesh
}
fn shader() -> Option<Gd<Shader>> {
    let mut script = script(GLASS)?;
    if let Ok(shader) = script.get("_shader").try_to() {
        return Some(shader);
    }
    let mut shader = Shader::new_gd();
    shader.set_code(&hand_model::constant(GLASS, "SHADER").to::<GString>());
    script.set("_shader", &shader.to_variant());
    Some(shader)
}
pub(super) fn glass(style: &VarDictionary, layer: i64) -> Option<Model> {
    if let Some(mut optics) = script(OPTICS)
        && !optics.get("_rain_ready").booleanize()
    {
        optics.call("ensure_rain", &[]);
    }
    if DisplayServer::singleton().get_name() == "headless" {
        return None;
    }
    let (at, radius) = ocular(style)?;
    let shader = shader()?;
    let mut root = Node3D::new_alloc();
    root.set_name("ScopeGlass");
    root.set_position(at);
    let mut port = SubViewport::new_alloc();
    port.set_name("Port");
    port.set_size(Vector2i::new(384, 384));
    port.set("render_target_update_mode", &0i64.to_variant());
    port.set("transparent_bg", &false.to_variant());
    port.set("msaa_3d", &1i64.to_variant());
    port.set("positional_shadow_atlas_size", &0i64.to_variant());
    root.add_child(&port);
    root.set_meta("radius", &radius.to_variant());
    let mut camera = Camera3D::new_alloc();
    camera.set_name("Lens");
    camera.set_near(0.05);
    camera.set_far(2000.);
    camera.set("keep_aspect", &1i64.to_variant());
    if layer > 0 {
        camera.set_cull_mask(0xfffff & !(1 << (layer - 1)));
    }
    port.add_child(&camera);
    let mut node = MeshInstance3D::new_alloc();
    node.set_name("Disc");
    node.set_mesh(&disc(radius));
    node.set_position(Vector3::new(0., 0., 0.0012));
    node.set("cast_shadow", &0i64.to_variant());
    let mut mat = ShaderMaterial::new_gd();
    mat.set_shader(&shader);
    mat.set_shader_parameter("picture", &port.get_texture().to_variant());
    mat.set_shader_parameter("radius", &radius.to_variant());
    node.set_material_override(&mat);
    if layer > 0 {
        node.set_layer_mask(1 << (layer - 1));
    }
    node.set("sorting_offset", &100f64.to_variant());
    root.add_child(&node);
    Some(root)
}
pub(super) fn hide_baked(holder: &Model, glass: Option<&mut Model>) {
    let mut found = Array::<Model>::new();
    for name in [
        "scope_lens",
        "scope_reticle",
        "scope_eyecup",
        "scope_eyecup_lip",
    ] {
        if let Some(mut node) = zee::dress::child(holder, name) {
            node.set_visible(false);
            found.push(&node);
        }
    }
    if let Some(glass) = glass {
        glass.set_meta("baked", &found.to_variant());
    }
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn scope_housing(style: VarDictionary) -> Option<Model> {
        build(&style)
    }
    #[func]
    fn scope_hide_body(holder: Model, style: VarDictionary) {
        hide_body(&holder, &style)
    }
    #[func]
    fn scope_turn(rows: VarArray, radius: f64, sides: i32) -> Gd<ArrayMesh> {
        turn(&profile(rows), radius as f32, sides)
    }
    #[func]
    fn scope_glass(style: VarDictionary, layer: i64) -> Option<Model> {
        glass(&style, layer)
    }
    #[func]
    fn scope_hide_baked(holder: Model, mut glass: Option<Model>) {
        hide_baked(&holder, glass.as_mut())
    }
    #[func]
    fn scope_disc(radius: f64) -> Gd<ArrayMesh> {
        disc(radius as f32)
    }
}
