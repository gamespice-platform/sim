//! `GSSimLaserSight`: a laser sight's beam and dot, aimed and placed once per frame. The script makes the two meshes and
//! holds the settings; `hit` and `hit_point` are written back to it.

use godot::classes::{Camera3D, MeshInstance3D, Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

use crate::names::{names, read, write};
use crate::stock::Stock;
use godot::classes::{
    ArrayMesh, Gradient, GradientTexture2D, Mesh, QuadMesh, Script, StandardMaterial3D,
    mesh::{ArrayType, PrimitiveType},
};
const LASER: &str = "res://addons/fc_weapons/view/aw_laser_sight.gd";
static FIRST: Stock = Stock::new("aw_view_model.gd", &[]);
static HOOKS: Stock = Stock::new("aw_laser_sight.gd", &["build", "_part_layers"]);
fn glow(dot: bool) -> Gd<StandardMaterial3D> {
    let mut material = StandardMaterial3D::new_gd();
    material.set("shading_mode", &0i64.to_variant());
    material.set("transparency", &1i64.to_variant());
    material.set("blend_mode", &1i64.to_variant());
    material.set("cull_mode", &2i64.to_variant());
    material.set("disable_receive_shadows", &true.to_variant());
    if dot {
        let mut ramp = Gradient::new_gd();
        ramp.set_color(0, Color::WHITE);
        ramp.set_color(1, Color::from_rgba(1., 0., 0., 0.));
        ramp.add_point(0.25, Color::from_rgba(1., 0.6, 0.5, 0.95));
        ramp.add_point(0.6, Color::from_rgba(1., 0.2, 0.1, 0.35));
        let mut texture = GradientTexture2D::new_gd();
        texture.set("gradient", &ramp.to_variant());
        texture.set("fill", &1i64.to_variant());
        texture.set("fill_from", &Vector2::new(0.5, 0.5).to_variant());
        texture.set("fill_to", &Vector2::new(1., 0.5).to_variant());
        texture.set("width", &64i64.to_variant());
        texture.set("height", &64i64.to_variant());
        material.set_albedo(Color::from_rgb(3.0, 0.1, 0.05));
        material.set("albedo_texture", &texture.to_variant());
    } else {
        material.set_albedo(Color::from_rgb(4.0, 0.12, 0.06));
        material.set("vertex_color_use_as_albedo", &true.to_variant());
    }
    material
}
fn beam() -> Gd<ArrayMesh> {
    let mut vertices = PackedVector3Array::new();
    let mut colours = PackedColorArray::new();
    let near = Color::from_rgba(1., 1., 1., 0.9);
    let far = Color::from_rgba(1., 1., 1., 0.3);
    for across in [Vector3::RIGHT, Vector3::UP] {
        for p in [
            -across,
            across,
            across + Vector3::FORWARD,
            -across,
            across + Vector3::FORWARD,
            -across + Vector3::FORWARD,
        ] {
            vertices.push(p);
        }
        for c in [near, near, far, near, far, far] {
            colours.push(c);
        }
    }
    let mut arrays = VarArray::new();
    arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
    arrays.set(ArrayType::VERTEX.ord() as usize, &vertices.to_variant());
    arrays.set(ArrayType::COLOR.ord() as usize, &colours.to_variant());
    let mut mesh = ArrayMesh::new_gd();
    mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
    mesh
}
fn shared() -> Option<Gd<Script>> {
    let mut script = godot::tools::try_load::<Script>(LASER).ok()?;
    if script.get("_beam_mesh").is_nil() {
        let mut dot = QuadMesh::new_gd();
        dot.set_size(Vector2::ONE);
        script.set("_beam_mesh", &beam().to_variant());
        script.set("_beam_material", &glow(false).to_variant());
        script.set("_dot_mesh", &dot.to_variant());
        script.set("_dot_material", &glow(true).to_variant());
    }
    Some(script)
}
pub(crate) fn enter(node: &mut Gd<Node3D>) {
    let mut parent = node.get_parent();
    let mut first = false;
    let mut camera = None;
    while let Some(up) = parent {
        parent = up.get_parent();
        if FIRST.extends(&up) {
            first = true;
            camera = parent.and_then(|node| node.try_cast::<Camera3D>().ok());
            break;
        }
    }
    node.set("_first_person", &first.to_variant());
    node.set("_camera", &camera.to_variant());
}
fn hang(node: &mut Gd<Node3D>, script: &Gd<Script>, layers: u32, dot: bool) -> Gd<MeshInstance3D> {
    let (name, mesh, material) = if dot {
        ("Dot", "_dot_mesh", "_dot_material")
    } else {
        ("Beam", "_beam_mesh", "_beam_material")
    };
    let mut part = MeshInstance3D::new_alloc();
    part.set_name(name);
    part.set_mesh(&script.get(mesh).to::<Gd<Mesh>>());
    part.set("material_override", &script.get(material));
    part.set_as_top_level(true);
    part.set("cast_shadow", &0i64.to_variant());
    part.set_layer_mask(layers);
    part.set("sorting_offset", &100.0f64.to_variant());
    part.set_visible(false);
    node.add_child(&part);
    part
}
pub(crate) fn mount(node: &mut Gd<Node3D>, stock: bool) {
    if !stock && HOOKS.own(node) & 1 != 0 {
        node.call("build", &[]);
        return;
    }
    if !node.get("_beam").is_nil() {
        return;
    }
    let Some(script) = shared() else { return };
    let layers = if HOOKS.own(node) & 2 != 0 {
        node.call("_part_layers", &[]).to::<i64>() as u32
    } else {
        node.get_parent()
            .and_then(|p| {
                p.find_children_ex("*")
                    .type_("MeshInstance3D")
                    .owned(false)
                    .done()
                    .get(0)
            })
            .and_then(|m| m.try_cast::<MeshInstance3D>().ok())
            .map_or(1, |m| m.get_layer_mask())
    };
    let world = if node.get("_first_person").booleanize() {
        node.get("world_layers").to::<i64>() as u32
    } else {
        layers
    };
    let beam = hang(node, &script, layers, false);
    let dot = hang(node, &script, world, true);
    node.set("_beam", &beam.to_variant());
    node.set("_dot", &dot.to_variant());
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_collision_mask(node.get("mask").to::<i64>() as u32);
    ray.set_collide_with_areas(false);
    ray.set_hit_from_inside(false);
    if let Ok(mut drawn) = node.get("_drawn").try_to::<Gd<GSSimLaserSight>>() {
        drawn.bind_mut().hold(beam, dot, ray);
    }
}

names!(LaserNames {
    reach,
    first_person_beam,
    beam_radius,
    dot_per_metre,
    dot_min,
    converge_cos,
    hit,
    hit_point,
});

/// One per laser.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLaserSight {
    names: LaserNames,
    beam: Option<Gd<MeshInstance3D>>,
    dot: Option<Gd<MeshInstance3D>>,
    ray: Option<Gd<PhysicsRayQueryParameters3D>>,
}

#[godot_api]
impl GSSimLaserSight {
    #[func]
    pub(crate) fn create(at: Vector3) -> Option<Gd<Node3D>> {
        let mut script = godot::tools::try_load::<Script>(LASER).ok()?;
        let mut laser = script.call("new", &[]).try_to::<Gd<Node3D>>().ok()?;
        laser.set_name("LaserSight");
        laser.set_position(at);
        Some(laser)
    }
    #[func]
    fn build_node(mut node: Gd<Node3D>) {
        let _entered = crate::stock::entered(&node, "build");
        mount(&mut node, true)
    }
    #[func]
    fn hold(
        &mut self,
        beam: Gd<MeshInstance3D>,
        dot: Gd<MeshInstance3D>,
        ray: Gd<PhysicsRayQueryParameters3D>,
    ) {
        crate::calls::hit("GSSimLaserSight.hold");
        self.beam = Some(beam);
        self.dot = Some(dot);
        self.ray = Some(ray);
    }

    /// One frame. `camera` is the first-person camera, or null for a gun seen from outside.
    #[func]
    pub(crate) fn step(
        &mut self,
        laser: Gd<Node3D>,
        camera: Option<Gd<Camera3D>>,
        first_person: bool,
    ) {
        crate::calls::hit("GSSimLaserSight.step");
        if !laser.is_visible_in_tree() {
            for mesh in [self.beam.as_mut(), self.dot.as_mut()]
                .into_iter()
                .flatten()
            {
                mesh.set_visible(false);
            }
            return;
        }
        let from = laser.get_global_position();
        let forward = ahead(&laser.get_global_transform());
        let (mut origin, mut aim) = (from, forward);
        // The dot is where the shot goes: while the gun points about where the eye looks, the ray leaves the eye.
        if let Some(camera) = camera {
            let eye = camera.get_global_transform();
            let look = ahead(&eye);
            if f64::from(forward.dot(look)) > read::<f64>(&laser, &self.names.converge_cos) {
                origin = eye.origin;
                aim = look;
            }
        }
        let reach: f64 = read(&laser, &self.names.reach);
        let mut target = origin + aim * reach as f32;
        let mut normal = Vector3::ZERO;
        let mut landed = false;
        let space = laser
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state());
        if let (Some(mut space), Some(ray)) = (space, self.ray.as_mut()) {
            ray.set_from(origin);
            ray.set_to(target);
            let found = space.intersect_ray(&*ray);
            if let Some(at) = found.get("position") {
                target = at.try_to().unwrap_or(target);
                normal = found
                    .get("normal")
                    .and_then(|n| n.try_to().ok())
                    .unwrap_or_default();
                landed = true;
            }
        }
        let way = target - from;
        let distance = way.length();
        let toward = if distance > 0.0 {
            way / distance
        } else {
            Vector3::ZERO
        };
        self.place(
            laser,
            first_person,
            from,
            toward,
            f64::from(distance),
            normal,
            landed,
        );
        if way.dot(aim) <= 0.0
            && let Some(beam) = self.beam.as_mut()
        {
            beam.set_visible(false);
        }
    }

    /// Draws the beam from `from` along `forward` and the dot where it `landed`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        mut laser: Gd<Node3D>,
        first_person: bool,
        from: Vector3,
        forward: Vector3,
        distance: f64,
        normal: Vector3,
        landed: bool,
    ) {
        crate::calls::hit("GSSimLaserSight.place");
        let at = from + forward * distance as f32;
        write(&mut laser, &self.names.hit, landed);
        write(&mut laser, &self.names.hit_point, at);
        let (Some(beam), Some(dot)) = (self.beam.as_mut(), self.dot.as_mut()) else {
            return;
        };
        let shown = if first_person {
            distance.min(read(&laser, &self.names.first_person_beam))
        } else {
            distance
        };
        let radius: f64 = read(&laser, &self.names.beam_radius);
        let side = unit(across(forward, Vector3::UP, Vector3::RIGHT));
        let up = unit(side.cross(forward));
        let basis = Basis::from_cols(
            side * radius as f32,
            up * radius as f32,
            -forward * shown as f32,
        );
        beam.set_global_transform(Transform3D::new(basis, from));
        beam.set_visible(true);
        dot.set_visible(landed);
        if !landed {
            return;
        }
        let least: f64 = read(&laser, &self.names.dot_min);
        let per_metre: f64 = read(&laser, &self.names.dot_per_metre);
        let size = least.max(distance * per_metre) as f32;
        let z = if normal.length_squared() > 0.0001 {
            unit(normal)
        } else {
            Vector3::BACK
        };
        let x = unit(-across(z, Vector3::UP, Vector3::RIGHT));
        let facing = Basis::from_cols(x * size, z.cross(x) * size, z * size);
        dot.set_global_transform(Transform3D::new(facing, at + normal * 0.01));
    }
}

/// `along` crossed with `first`, or with `second` when it runs along `first`.
fn across(along: Vector3, first: Vector3, second: Vector3) -> Vector3 {
    let side = along.cross(first);
    if side.length_squared() < 0.0001 {
        along.cross(second)
    } else {
        side
    }
}

/// The unit vector, or zero for a zero one (the engine's own rule; `normalized` panics on it here).
fn unit(v: Vector3) -> Vector3 {
    v.try_normalized().unwrap_or(Vector3::ZERO)
}

fn ahead(at: &Transform3D) -> Vector3 {
    -unit(at.basis.col_c())
}
