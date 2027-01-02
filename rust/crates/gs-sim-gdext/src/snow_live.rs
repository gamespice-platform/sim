//! `GSSimSnowCover` and `GSSimWindSound`: a frame of GameSpice Weather's `GSSnowCover._process` (the depth, the walk
//! over a map, the read of its meshes and the height build) and `GSWindSound._process`. The state stays in the nodes'
//! own variables; their scripts are the specification.

use godot::classes::audio_stream_wav::{Format as WavFormat, LoopMode};
use godot::classes::base_material_3d::{ShadingMode, Transparency};
use godot::classes::geometry_instance_3d::{GiMode, ShadowCastingSetting};
use godot::classes::image::Format;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::{
    AnimatableBody3D, ArrayMesh, AudioStreamPlayer, AudioStreamWav, BaseMaterial3D,
    CharacterBody3D, GeometryInstance3D, Image, ImageTexture, Mesh, MeshInstance3D,
    MultiMeshInstance3D, RigidBody3D, Shader, ShaderMaterial, Skeleton3D, Time,
};
use godot::global::linear_to_db;
use godot::obj::NewAlloc;
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;
use crate::weather::{GSSimSnowBake, GSSimWindLoop};

static SNOW: Stock = Stock::new("gs_snow_cover.gd", &["_process"]);
static WIND: Stock = Stock::new(
    "gs_wind_sound.gd",
    &["_process", "set_speed", "_wake", "_route"],
);

/// A native node at the weather node's place in the scene tree. Only the
/// active cover or wind loop needs a draw callback.
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimWeatherTicker {
    target: Option<Gd<Node>>,
    snow: bool,
}

#[godot_api]
impl INode for GSSimWeatherTicker {
    fn process(&mut self, delta: f64) {
        let Some(node) = self.target.as_ref().filter(|node| node.is_instance_valid()) else {
            return;
        };
        if self.snow {
            let Ok(mut native) = node.get("_native").try_to::<Gd<GSSimSnowCover>>() else {
                return;
            };
            let Ok(shader) = node.get("cover_shader").try_to::<Gd<Shader>>() else {
                return;
            };
            native
                .bind_mut()
                .step(node.clone().cast::<Node3D>(), delta, shader);
        } else if let Ok(native) = node.get("_native").try_to::<Gd<GSSimWindSound>>() {
            native.bind().step(node.clone(), delta);
        }
    }
}

fn attach(mut node: Gd<Node>, snow: bool) -> Gd<Node> {
    let mut ticker = GSSimWeatherTicker::new_alloc();
    ticker.bind_mut().target = Some(node.clone());
    ticker.bind_mut().snow = snow;
    node.add_child(&ticker);
    ticker.set_process(false);
    ticker.upcast()
}

fn wake(node: &mut Gd<Node>, on: bool) {
    if let Ok(mut ticker) = node.get("_ticker").try_to::<Gd<Node>>() {
        ticker.set_process(on);
    } else {
        node.set_process(on);
    }
}

pub(crate) fn set_speed(node: &mut Gd<Node>, speed: f64) {
    if !WIND.extends(node) || WIND.own(node) & 6 != 0 {
        node.call("set_speed", vslice![speed]);
        return;
    }
    GSSimWindSound::set_speed(node.clone(), speed);
}

const CLEARANCE: f64 = 0.4;
const UP_MIN: f64 = 0.5;
const CHUNK: f64 = 32.0;
const FINEST_CELL: f64 = 0.25;
const SMALLEST: f32 = 0.35;
const SNOW_SLICE: i64 = 60000;
const NOISE_SIZE: i32 = 64;

const IDLE: i64 = 0;
const WALK: i64 = 1;
const READ: i64 = 2;
const CHOOSE: i64 = 3;
const GRAIN: i64 = 4;
const HEIGHTS: i64 = 5;
const MATERIAL: i64 = 6;
const BUILD: i64 = 7;

names!(Snow {
    depth,
    fill_seconds,
    bake_ms,
    resolution,
    height_texture,
    height_area,
    height_cell,
    _rate,
    _root,
    _phase,
    _stack,
    _nodes,
    _box,
    _node_at,
    _surface_at,
    _chunk_at,
    _bake,
    _holder,
    _material,
    _drawn_depth,
    _ready_to_draw,
    _stepping,
    snow_shaders,
    _drop,
    baked,
    size,
    pop_back,
    append,
    append_array,
    clear,
    get,
    skip = "gs_snow_skip",
    mover,
    vis_clusters,
    vis_cast,
    shadow_cell,
    heights,
    grain,
    corner,
    cell,
    clearance,
    up_min,
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSnowCover {
    k: Snow,
    grain: Option<Gd<ImageTexture>>,
}

#[godot_api]
impl GSSimSnowCover {
    #[constant]
    const API: i64 = 1;

    #[func]
    fn attach_ticker(&self, node: Gd<Node3D>) -> Option<Gd<Node>> {
        crate::calls::hit("GSSimSnowCover.attach_ticker");
        if SNOW.own(&node) != 0 {
            return None;
        }
        Some(attach(node.upcast(), true))
    }

    /// `GSSnowCover._process` for `node`, whose snow is drawn with `shader`.
    #[func]
    fn step(&mut self, node: Gd<Node3D>, delta: f64, shader: Gd<Shader>) {
        crate::calls::hit("GSSimSnowCover.step");
        let mut node = node;
        if self.changing(&node) {
            let fill: f64 = read(&node, &self.k.fill_seconds);
            let next = read::<f64>(&node, &self.k.depth)
                + read::<f64>(&node, &self.k._rate) * delta / fill.max(0.001);
            // The setter clamps; the showing and the waking it would do follow here.
            write(&mut node, &self.k._stepping, true);
            write(&mut node, &self.k.depth, next);
            write(&mut node, &self.k._stepping, false);
            self.show_depth(&mut node);
        }
        if read::<i64>(&node, &self.k._phase) == IDLE {
            self.wake(&mut node);
            return;
        }
        match held::<Node3D>(&node, &self.k._root) {
            None => {
                node.call(&self.k._drop, &[]);
            }
            Some(root) if root.is_inside_tree() => {
                let ms: f64 = read(&node, &self.k.bake_ms);
                let until = Time::singleton().get_ticks_usec() + (ms * 1000.0).max(0.0) as u64;
                self.slice(&mut node, shader, until);
            }
            Some(_) => {}
        }
        self.wake(&mut node);
    }
}

impl GSSimSnowCover {
    fn changing(&self, node: &Gd<Node3D>) -> bool {
        let rate: f64 = read(node, &self.k._rate);
        let depth: f64 = read(node, &self.k.depth);
        (rate > 0.0 && depth < 1.0) || (rate < 0.0 && depth > 0.0)
    }

    fn wake(&self, node: &mut Gd<Node3D>) {
        let on = node.is_inside_tree()
            && (read::<i64>(node, &self.k._phase) != IDLE || self.changing(node));
        wake(&mut node.clone().upcast(), on);
    }

    fn phase(&self, node: &mut Gd<Node3D>, to: i64) {
        write(node, &self.k._phase, to);
    }

    fn slice(&mut self, node: &mut Gd<Node3D>, shader: Gd<Shader>, until: u64) {
        match read::<i64>(node, &self.k._phase) {
            WALK => self.walk(node, until),
            READ => {
                if self.work(node, until) {
                    self.read_next(node);
                }
            }
            CHOOSE => {
                if self.work(node, until) {
                    self.phase(node, GRAIN);
                }
            }
            GRAIN => {
                self.make_grain();
                self.phase(node, HEIGHTS);
            }
            HEIGHTS => {
                self.build_heights(node);
                self.phase(node, MATERIAL);
            }
            MATERIAL => {
                self.build_material(node, shader);
                self.phase(node, BUILD);
            }
            BUILD => self.build_next(node),
            _ => {}
        }
    }

    fn baker(&self, node: &Gd<Node3D>) -> Option<Gd<GSSimSnowBake>> {
        held(node, &self.k._bake)
    }

    /// Runs the bake until the time is up; true when it has nothing left to do.
    fn work(&self, node: &Gd<Node3D>, until: u64) -> bool {
        let Some(mut bake) = self.baker(node) else {
            return false;
        };
        while !bake.bind_mut().step(SNOW_SLICE) {
            if Time::singleton().get_ticks_usec() >= until {
                return false;
            }
        }
        true
    }

    fn walk(&self, node: &mut Gd<Node3D>, until: u64) {
        let k = &self.k;
        // Arrays are shared, so what is done to these lands in the node's own. A node freed while it waited on the
        // stack converts to nothing.
        let mut stack = node.get(&k._stack);
        let mut nodes = node.get(&k._nodes);
        let mut bounds: Aabb = read(node, &k._box);
        let me = node.instance_id();
        let clock = Time::singleton();
        let size = |v: &mut Variant| v.call(&k.size, &[]).try_to_relaxed::<i64>().unwrap_or(0);
        while size(&mut stack) > 0 {
            let next = stack.call(&k.pop_back, &[]).try_to::<Gd<Node>>().ok();
            if let Some(next) = next.filter(|n| n.instance_id() != me && !self.passed_over(n)) {
                let children = next.get_children();
                if let Ok(shape) = next.try_cast::<GeometryInstance3D>()
                    && let Some(aabb) = self.take(&shape)
                {
                    bounds = if size(&mut nodes) == 0 {
                        aabb
                    } else {
                        bounds.merge(aabb)
                    };
                    nodes.call(&k.append, &[shape.to_variant()]);
                }
                stack.call(&k.append_array, &[children.to_variant()]);
            }
            if clock.get_ticks_usec() >= until {
                write(node, &k._box, bounds);
                return;
            }
        }
        write(node, &k._box, bounds);
        if size(&mut nodes) == 0 {
            self.phase(node, IDLE);
            self.finish(node);
            return;
        }
        self.start_bake(node, bounds);
    }

    /// True for a branch that takes no snow: it moves, is hidden for good, is a sky, or says so itself.
    fn passed_over(&self, node: &Gd<Node>) -> bool {
        let k = &self.k;
        if node.is_in_group(&k.skip) || node.has_meta(&k.skip) || node.has_meta(&k.mover) {
            return true;
        }
        let any = node.clone();
        if any.clone().try_cast::<RigidBody3D>().is_ok()
            || any.clone().try_cast::<CharacterBody3D>().is_ok()
            || any.clone().try_cast::<AnimatableBody3D>().is_ok()
            || any.clone().try_cast::<Skeleton3D>().is_ok()
        {
            return true;
        }
        let Ok(solid) = any.try_cast::<Node3D>() else {
            return false;
        };
        solid
            .get_name()
            .to_string()
            .to_lowercase()
            .starts_with("sky")
            || !(solid.is_visible() || self.culled(&solid))
    }

    /// Hidden only because the camera cannot see it now.
    fn culled(&self, node: &Gd<Node3D>) -> bool {
        let k = &self.k;
        node.has_meta(&k.vis_clusters)
            || node.has_meta(&k.vis_cast)
            || node.has_meta(&k.shadow_cell)
            || node
                .get_parent()
                .is_some_and(|p| p.has_meta(&k.vis_clusters))
    }

    /// The world box of a shape that takes snow.
    fn take(&self, shape: &Gd<GeometryInstance3D>) -> Option<Aabb> {
        let mesh = mesh_of(shape)?;
        if mesh.get_surface_count() == 0 {
            return None;
        }
        let cast = shape
            .get_meta_ex(&self.k.vis_cast)
            .default(&shape.get_cast_shadows_setting().to_variant())
            .done()
            .try_to_relaxed::<i64>()
            .unwrap_or(0);
        let skinned = shape
            .clone()
            .try_cast::<MeshInstance3D>()
            .is_ok_and(|m| m.get_skin().is_some());
        if cast == i64::from(ShadowCastingSetting::SHADOWS_ONLY.ord()) || skinned {
            return None;
        }
        let aabb = shape.get_global_transform() * shape.get_aabb();
        (aabb.size.x.max(aabb.size.z) >= SMALLEST && aabb.is_finite()).then_some(aabb)
    }

    fn start_bake(&self, node: &mut Gd<Node3D>, bounds: Aabb) {
        let k = &self.k;
        let long = f64::from(bounds.size.x.max(bounds.size.z));
        let resolution: i64 = read(node, &k.resolution);
        let cell = (long / resolution.max(16) as f64).max(FINEST_CELL);
        let nx = (f64::from(bounds.size.x) / cell).ceil() as i64 + 1;
        let nz = (f64::from(bounds.size.z) / cell).ceil() as i64 + 1;
        write(node, &k.height_cell, cell);
        let area = Rect2::new(
            Vector2::new(bounds.position.x, bounds.position.z),
            Vector2::new((nx as f64 * cell) as f32, (nz as f64 * cell) as f32),
        );
        write(node, &k.height_area, area);
        let mut bake = GSSimSnowBake::new_gd();
        bake.bind_mut().begin(
            f64::from(bounds.position.x),
            f64::from(bounds.position.z),
            nx,
            nz,
            cell,
            UP_MIN,
            CLEARANCE,
            CHUNK,
        );
        write(node, &k._bake, bake);
        self.phase(node, READ);
    }

    /// Hands the bake the next surface that can hold snow, or moves on when there is none.
    fn read_next(&self, node: &mut Gd<Node3D>) {
        let taken = node
            .get(&self.k.snow_shaders)
            .try_to::<Array<Gd<Shader>>>()
            .unwrap_or_default();
        let k = &self.k;
        let Some(mut bake) = self.baker(node) else {
            return;
        };
        let nodes = node.get(&k._nodes);
        let count = nodes
            .call(&k.size, &[])
            .try_to_relaxed::<i64>()
            .unwrap_or(0);
        let mut at: i64 = read(node, &k._node_at);
        let mut surface: i64 = read(node, &k._surface_at);
        while at < count {
            let shape = nodes
                .call(&k.get, &[at.to_variant()])
                .try_to::<Gd<GeometryInstance3D>>()
                .ok()
                .filter(|s| s.is_inside_tree());
            let mesh = shape.as_ref().and_then(mesh_of);
            let (Some(shape), Some(mesh)) = (shape, mesh) else {
                (at, surface) = (at + 1, 0);
                continue;
            };
            if surface >= i64::from(mesh.get_surface_count()) {
                (at, surface) = (at + 1, 0);
                continue;
            }
            let this = surface as i32;
            surface += 1;
            if holds_snow(&shape, &mesh, this, &taken) {
                write(node, &k._node_at, at);
                write(node, &k._surface_at, surface);
                push(&mut bake, shape, &mesh, this);
                return;
            }
        }
        write(node, &k._node_at, at);
        write(node, &k._surface_at, surface);
        nodes.call(&k.clear, &[]);
        bake.bind_mut().finish();
        self.phase(node, CHOOSE);
    }

    fn make_grain(&mut self) -> Option<Gd<ImageTexture>> {
        if self.grain.is_none() {
            let mut state: u32 = 0x2f6e2b1;
            let bytes: Vec<u8> = (0..NOISE_SIZE * NOISE_SIZE)
                .map(|_| {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    (state >> 24) as u8
                })
                .collect();
            let mut image = Image::create_from_data(
                NOISE_SIZE,
                NOISE_SIZE,
                false,
                Format::L8,
                &PackedByteArray::from(bytes),
            )?;
            image.generate_mipmaps();
            self.grain = ImageTexture::create_from_image(&image);
        }
        self.grain.clone()
    }

    fn build_heights(&self, node: &mut Gd<Node3D>) {
        let k = &self.k;
        let Some(bake) = self.baker(node) else {
            return;
        };
        let heights = bake.bind().heights();
        let area: Rect2 = read(node, &k.height_area);
        let cell: f64 = read(node, &k.height_cell);
        let nx = (f64::from(area.size.x) / cell).round() as i32;
        if nx <= 0 {
            return;
        }
        let nz = heights.len() as i32 / nx;
        let texture = Image::create_from_data(nx, nz, false, Format::RF, &heights.to_byte_array())
            .and_then(|image| ImageTexture::create_from_image(&image));
        write(node, &k.height_texture, texture);
    }

    fn build_material(&mut self, node: &mut Gd<Node3D>, shader: Gd<Shader>) {
        let grain = self.make_grain();
        let k = &self.k;
        let mut material = ShaderMaterial::new_gd();
        material.set_shader(&shader);
        material.set_render_priority(-20);
        let area: Rect2 = read(node, &k.height_area);
        material.set_shader_parameter(&k.heights, &node.get(&k.height_texture));
        material.set_shader_parameter(&k.grain, &grain.to_variant());
        material.set_shader_parameter(&k.corner, &area.position.to_variant());
        material.set_shader_parameter(&k.cell, &node.get(&k.height_cell));
        material.set_shader_parameter(&k.clearance, &CLEARANCE.to_variant());
        material.set_shader_parameter(&k.up_min, &UP_MIN.to_variant());
        write(node, &k._material, material);
        let mut holder = Node3D::new_alloc();
        holder.set_name("Snow");
        holder.set_as_top_level(true);
        holder.set_visible(false);
        node.add_child(&holder);
        holder.set_global_transform(Transform3D::IDENTITY);
        write(node, &k._holder, holder);
    }

    /// One piece of snow a frame, past the empty ones.
    fn build_next(&self, node: &mut Gd<Node3D>) {
        let k = &self.k;
        let Some(bake) = self.baker(node) else {
            return;
        };
        let count = bake.bind().chunk_count();
        let mut at: i64 = read(node, &k._chunk_at);
        while at < count {
            let index = at;
            at += 1;
            let vertices = bake.bind().chunk_vertices(index);
            if !vertices.is_empty() {
                write(node, &k._chunk_at, at);
                let normals = bake.bind().chunk_normals(index);
                self.build_piece(node, vertices, normals);
                return;
            }
        }
        write(node, &k._chunk_at, at);
        write(node, &k._bake, Variant::nil());
        self.phase(node, IDLE);
        self.finish(node);
    }

    fn build_piece(
        &self,
        node: &Gd<Node3D>,
        vertices: PackedVector3Array,
        normals: PackedVector3Array,
    ) {
        let (Some(mut holder), Some(material)) = (
            held::<Node3D>(node, &self.k._holder),
            held::<ShaderMaterial>(node, &self.k._material),
        ) else {
            return;
        };
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(ArrayType::VERTEX.ord() as usize, &vertices.to_variant());
        arrays.set(ArrayType::NORMAL.ord() as usize, &normals.to_variant());
        let mut mesh = ArrayMesh::new_gd();
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
        mesh.surface_set_material(0, &material);
        let mut piece = MeshInstance3D::new_alloc();
        piece.set_mesh(&mesh);
        piece.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        piece.set_gi_mode(GiMode::DISABLED);
        holder.add_child(&piece);
    }

    fn finish(&self, node: &mut Gd<Node3D>) {
        write(node, &self.k._ready_to_draw, true);
        write(node, &self.k._drawn_depth, -1.0);
        self.show_depth(node);
        node.emit_signal(&self.k.baked, &[]);
    }

    /// Tells the graphics card the depth when it has changed enough to see.
    fn show_depth(&self, node: &mut Gd<Node3D>) {
        let k = &self.k;
        if !read::<bool>(node, &k._ready_to_draw) {
            return;
        }
        let Some(mut holder) = held::<Node3D>(node, &k._holder) else {
            return;
        };
        let depth: f64 = read(node, &k.depth);
        let drawn: f64 = read(node, &k._drawn_depth);
        if ((depth - drawn).abs() < 0.004 && depth > 0.0 && depth < 1.0) || depth == drawn {
            return;
        }
        write(node, &k._drawn_depth, depth);
        holder.set_visible(depth > 0.0);
        if let Some(mut material) = held::<ShaderMaterial>(node, &k._material) {
            material.set_shader_parameter(&k.depth, &depth.to_variant());
        }
    }
}

fn mesh_of(shape: &Gd<GeometryInstance3D>) -> Option<Gd<Mesh>> {
    match shape.clone().try_cast::<MeshInstance3D>() {
        Ok(single) => single.get_mesh(),
        Err(shape) => shape
            .try_cast::<MultiMeshInstance3D>()
            .ok()?
            .get_multimesh()?
            .get_mesh(),
    }
}

/// `taken` are the owner's `snow_shaders`: a mesh instance's surface drawn with one of them, with no material
/// override, takes snow whatever its code says (a map whose light is baked is unshaded).
fn holds_snow(
    shape: &Gd<GeometryInstance3D>,
    mesh: &Gd<Mesh>,
    surface: i32,
    taken: &Array<Gd<Shader>>,
) -> bool {
    if let Ok(array) = mesh.clone().try_cast::<ArrayMesh>()
        && array.surface_get_primitive_type(surface) != PrimitiveType::TRIANGLES
    {
        return false;
    }
    let material = shape
        .get_material_override()
        .or_else(|| {
            shape
                .clone()
                .try_cast::<MeshInstance3D>()
                .ok()?
                .get_surface_override_material(surface)
        })
        .or_else(|| mesh.surface_get_material(surface));
    let Some(material) = material else {
        return true;
    };
    let material = match material.try_cast::<BaseMaterial3D>() {
        Ok(base) => {
            return base.get_transparency() == Transparency::DISABLED
                && base.get_shading_mode() != ShadingMode::UNSHADED;
        }
        Err(material) => material,
    };
    let shader = material
        .try_cast::<ShaderMaterial>()
        .ok()
        .and_then(|m| m.get_shader());
    let Some(shader) = shader else {
        return true;
    };
    if taken.contains(&shader)
        && shape.get_material_override().is_none()
        && shape.clone().try_cast::<MeshInstance3D>().is_ok()
    {
        return true;
    }
    let code = shader.get_code().to_string();
    ![
        "ALPHA",
        "hint_screen_texture",
        "unshaded",
        "shader_type sky",
    ]
    .iter()
    .any(|word| code.contains(word))
}

fn push(
    bake: &mut Gd<GSSimSnowBake>,
    shape: Gd<GeometryInstance3D>,
    mesh: &Gd<Mesh>,
    surface: i32,
) {
    let arrays = mesh.surface_get_arrays(surface);
    if arrays.len() <= ArrayType::INDEX.ord() as usize {
        return;
    }
    let part = |at: ArrayType| arrays.get(at.ord() as usize).unwrap_or_default();
    let Ok(vertices) = part(ArrayType::VERTEX).try_to::<PackedVector3Array>() else {
        return;
    };
    let indices = part(ArrayType::INDEX)
        .try_to::<PackedInt32Array>()
        .unwrap_or_default();
    let many = match shape.try_cast::<MultiMeshInstance3D>() {
        Ok(many) => many,
        Err(single) => {
            let xform = single.get_global_transform();
            bake.bind_mut().push(vertices, indices, xform);
            return;
        }
    };
    let Some(multimesh) = many.get_multimesh() else {
        return;
    };
    let form = many.get_global_transform();
    let shown = multimesh.get_visible_instance_count();
    let count = if shown < 0 {
        multimesh.get_instance_count()
    } else {
        shown
    };
    for i in 0..count {
        let xform = form * multimesh.get_instance_transform(i);
        bake.bind_mut()
            .push(vertices.clone(), indices.clone(), xform);
    }
}

const CALM: f64 = 3.0;
const FULL: f64 = 22.0;
const PEAK: f64 = 0.42;
const RATE: i64 = 22050;
const SECONDS: i64 = 8;
const WIND_SLICE: i64 = 24000;
const SILENT: f64 = 0.0005;

names!(Sound {
    volume,
    follow,
    _speed,
    _heard,
    _bake,
    _low,
    _high,
    _route,
});

/// How far between a calm and a full wind a speed is.
fn strength(speed: f64) -> f64 {
    ((speed - CALM) / (FULL - CALM)).clamp(0.0, 1.0)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWindSound {
    k: Sound,
}

#[godot_api]
impl GSSimWindSound {
    #[constant]
    const API: i64 = 1;

    #[func]
    fn attach_ticker(&self, node: Gd<Node>) -> Option<Gd<Node>> {
        crate::calls::hit("GSSimWindSound.attach_ticker");
        if WIND.own(&node) & 1 != 0 {
            return None;
        }
        Some(attach(node, false))
    }

    #[func]
    fn set_speed(mut node: Gd<Node>, speed: f64) {
        crate::calls::hit("GSSimWindSound.set_speed");
        let next = if speed.is_finite() { speed.max(0.) } else { 0. };
        if node.get("_speed").try_to::<f64>().ok() == Some(next) {
            return;
        }
        node.set("_speed", &next.to_variant());
        let running = node
            .get("_ticker")
            .try_to::<Gd<Node>>()
            .map_or_else(|_| node.is_processing(), |ticker| ticker.is_processing());
        if !running {
            let heard = node
                .get("_heard")
                .try_to_relaxed::<f64>()
                .unwrap_or_default();
            let on = node.is_inside_tree()
                && (next > CALM || heard > 0.)
                && godot::classes::DisplayServer::singleton().get_name() != "headless";
            wake(&mut node, on);
        }
    }

    /// `GSWindSound._process` for `node`.
    #[func]
    fn step(&self, node: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimWindSound.step");
        let k = &self.k;
        let mut node = node;
        let speed: f64 = read(&node, &k._speed);
        let mut heard: f64 = read(&node, &k._heard);
        heard += (speed - heard) * (1.0 - (-delta / read::<f64>(&node, &k.follow).max(0.01)).exp());
        if (heard - speed).abs() < 0.01 {
            heard = speed;
        }
        write(&mut node, &k._heard, heard);
        let level = PEAK * strength(heard).powf(1.4);
        let gain = level * read::<f64>(&node, &k.volume);
        let low = held::<AudioStreamPlayer>(&node, &k._low);
        let high = held::<AudioStreamPlayer>(&node, &k._high);
        let (Some(mut low), Some(mut high)) = (low, high) else {
            if held::<GSSimWindLoop>(&node, &k._bake).is_none() && gain <= SILENT {
                rest(&mut node, heard, speed);
            } else {
                self.make(&mut node);
            }
            return;
        };
        if gain <= SILENT {
            if low.is_playing() {
                low.stop();
                high.stop();
            }
            rest(&mut node, heard, speed);
            return;
        }
        let tone = 0.78 + (1.18 - 0.78) * strength(heard);
        low.set_volume_db(linear_to_db(gain) as f32);
        low.set_pitch_scale((tone * 0.74) as f32);
        // The thinner copy only joins in a real wind.
        high.set_volume_db(linear_to_db((gain * (level / PEAK) * 0.7).max(0.00001)) as f32);
        high.set_pitch_scale((tone * 1.13) as f32);
        if !low.is_playing() {
            low.play();
            high.play_ex()
                .from_position((SECONDS as f64 * 0.41) as f32)
                .done();
        }
        rest(&mut node, heard, speed);
    }
}

/// Settled: nothing changes until the next `set_speed`.
fn rest(node: &mut Gd<Node>, heard: f64, speed: f64) {
    if heard == speed {
        wake(node, false);
    }
}

impl GSSimWindSound {
    /// A slice of the loop, and the players once it is whole.
    fn make(&self, node: &mut Gd<Node>) {
        let k = &self.k;
        let mut bake = held::<GSSimWindLoop>(node, &k._bake).unwrap_or_else(|| {
            let mut bake = GSSimWindLoop::new_gd();
            bake.bind_mut()
                .begin(RATE as f64, RATE * SECONDS, RATE, 0x51ed_270b);
            write(node, &k._bake, bake.clone());
            bake
        });
        if !bake.bind_mut().step(WIND_SLICE) {
            return;
        }
        let mut stream = AudioStreamWav::new_gd();
        stream.set_format(WavFormat::FORMAT_16_BITS);
        stream.set_mix_rate(RATE as i32);
        stream.set_data(&bake.bind().pcm());
        stream.set_loop_mode(LoopMode::FORWARD);
        stream.set_loop_begin(0);
        stream.set_loop_end((RATE * SECONDS) as i32);
        write(node, &k._bake, Variant::nil());
        for name in [&k._low, &k._high] {
            let mut player = AudioStreamPlayer::new_alloc();
            player.set_stream(&stream);
            node.add_child(&player);
            write(node, name, player);
        }
        if WIND.own(node) & 8 != 0 {
            node.call(&k._route, &[]);
            return;
        }
        let mut bus = node.get("bus").to::<StringName>();
        if godot::classes::AudioServer::singleton().get_bus_index(&bus) < 0 {
            bus = StringName::from("Master");
        }
        for name in [&k._low, &k._high] {
            if let Some(mut player) = held::<AudioStreamPlayer>(node, name) {
                player.set_bus(&bus);
            }
        }
    }
}
