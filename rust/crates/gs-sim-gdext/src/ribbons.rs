//! `GSSimMapTrail`, `GSSimTracers` and `GSSimKnifeTrail`: camera-facing ribbons (`gs_sim_present::ribbon`). Each owns
//! its samples, clock and geometry and writes the `ImmediateMesh` it was given; the script makes the mesh, its material
//! and its node and pushes the look when it changes.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::mesh::PrimitiveType;
use godot::classes::{GeometryInstance3D, ImmediateMesh, Material, VisualInstance3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::ribbon::{
    KnifeStyle, KnifeTrail, TracerStyle, Tracers, Trail, TrailStyle, Vertex,
};

pub(crate) fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

pub(crate) fn rgba(c: Color) -> [f32; 4] {
    [c.r, c.g, c.b, c.a]
}

/// The mesh a ribbon draws in, and whether it holds a surface (an idle one is left alone).
#[derive(Default)]
pub(crate) struct Surface {
    pub(crate) mesh: Option<Gd<ImmediateMesh>>,
    material: Option<Gd<Material>>,
    drawn: bool,
}

impl Surface {
    pub(crate) fn write(&mut self, kind: PrimitiveType, vertices: &[Vertex], uv: bool) {
        let Some(mesh) = self.mesh.as_mut() else {
            return;
        };
        if self.drawn {
            mesh.clear_surfaces();
            self.drawn = false;
        }
        if vertices.is_empty() {
            return;
        }
        match &self.material {
            Some(m) => mesh.surface_begin_ex(kind).material(m).done(),
            None => mesh.surface_begin(kind),
        }
        for p in vertices {
            let [r, g, b, a] = p.color;
            mesh.surface_set_color(Color::from_rgba(r, g, b, a));
            if uv {
                mesh.surface_set_uv(Vector2::new(p.uv[0], p.uv[1]));
            }
            mesh.surface_add_vertex(Vector3::new(p.at.x, p.at.y, p.at.z));
        }
        mesh.surface_end();
        self.drawn = true;
    }
}

/// gs-map's `GSMapTrail`: one `env_spritetrail`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapTrail {
    trail: Trail,
    surface: Surface,
    vertices: Vec<Vertex>,
}

#[godot_api]
impl GSSimMapTrail {
    /// Draws into [param mesh] from now on.
    #[func]
    fn attach(&mut self, mesh: Gd<ImmediateMesh>) {
        crate::calls::hit("GSSimMapTrail.attach");
        self.surface.mesh = Some(mesh);
    }

    /// The trail's look; the script pushes it when one of its properties is set.
    #[func]
    fn set_style(
        &mut self,
        lifetime: f64,
        start_width: f64,
        end_width: f64,
        color: Color,
        max_samples: i64,
        min_step: f64,
    ) {
        crate::calls::hit("GSSimMapTrail.set_style");
        self.trail.style = TrailStyle {
            lifetime,
            start_width,
            end_width,
            color: rgba(color),
            max_samples,
            min_step,
        };
    }

    /// `GSMapTrail.advance`: samples [param at] and rebuilds the strip facing [param eye]. Returns the sample count.
    #[func]
    fn advance(&mut self, delta: f64, at: Vector3, eye: Vector3) -> i64 {
        crate::calls::hit("GSSimMapTrail.advance");
        let n = self.trail.advance(delta, v(at), v(eye), &mut self.vertices);
        self.surface
            .write(PrimitiveType::TRIANGLE_STRIP, &self.vertices, false);
        n as i64
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimMapTrail.count");
        self.trail.count() as i64
    }
}

/// The engine's frame entry for a map trail, sharing the configured ribbon and mesh.
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimMapTrailNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimMapTrailNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        let Ok(mut trail) = node.get("_native").try_to::<Gd<GSSimMapTrail>>() else {
            return;
        };
        let at = node.get("follow").try_to::<Gd<Node3D>>().ok().map_or_else(
            || node.get_global_position(),
            |follow| follow.get_global_position(),
        );
        let eye = node
            .get_viewport()
            .and_then(|viewport| viewport.get_camera_3d())
            .map_or_else(
                || at + Vector3::UP * 10.0,
                |camera| camera.get_global_position(),
            );
        trail.bind_mut().advance(delta, at, eye);
    }
}

/// gs-weapon's `GSWeaponTracers`: every bullet streak in flight.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTracers {
    tracers: Tracers,
    surface: Surface,
    vertices: Vec<Vertex>,
}

#[godot_api]
impl GSSimTracers {
    /// Draws into [param mesh] from now on.
    #[func]
    fn attach(&mut self, mesh: Gd<ImmediateMesh>) {
        crate::calls::hit("GSSimTracers.attach");
        self.surface.mesh = Some(mesh);
    }

    /// A bullet's tuning at the moment its tracer signal was delivered.
    #[cfg(feature = "weapon")]
    #[func(gd_self)]
    fn segment(
        mut this: Gd<Self>,
        id: i64,
        from: Vector3,
        to: Vector3,
        mut node: Gd<Object>,
        bullets: Option<Gd<Object>>,
    ) {
        let tuning = bullets.and_then(|mut bullets| {
            static BULLETS: crate::stock::Stock =
                crate::stock::Stock::new("gs_weapon_bullets.gd", &["tuning_of"]);
            if !BULLETS.extends(&bullets) || BULLETS.own(&bullets) != 0 {
                return bullets
                    .call("tuning_of", vslice![id])
                    .try_to::<Gd<Object>>()
                    .ok();
            }
            let native = bullets
                .get("_native")
                .try_to::<Gd<crate::bullets::GSSimBullets>>()
                .ok()?;
            native.bind().tuning_of(id)
        });
        let (width, streak) = tuning.map_or((0.0, 0.0), |tuning| {
            (
                tuning.get("tracer_width").to(),
                tuning.get("tracer_length").to(),
            )
        });
        static TRACERS: crate::stock::Stock =
            crate::stock::Stock::new("gs_weapon_tracers.gd", &["add_sized", "lifetime"]);
        if TRACERS.own(&node) & 1 != 0 {
            node.call("add_sized", vslice![from, to, width, streak]);
            return;
        }
        let distance = f64::from(from.distance_to(to));
        let speed = node.get("speed").to::<f64>();
        let life = if TRACERS.own(&node) & 2 != 0 {
            node.call("lifetime", vslice![distance]).to()
        } else if speed <= 0.0 {
            node.get("life").to()
        } else {
            (distance / speed).max(node.get("min_seconds").to())
        };
        let most = node.get("max_segments").to();
        this.bind_mut()
            .add_sized(from, to, life, most, width, streak);
        node.set("_flying", &true.to_variant());
    }

    /// The streaks' look; the script pushes it when one of its properties is set.
    #[func]
    fn set_style(&mut self, width: f64, color: Color, speed: f64, streak_length: f64) {
        crate::calls::hit("GSSimTracers.set_style");
        self.tracers.style = TracerStyle {
            width,
            color: rgba(color),
            speed,
            streak: streak_length,
        };
    }

    /// One segment shown for [param life] seconds; past [param most] (above 0) the oldest goes.
    #[func]
    fn add(&mut self, from: Vector3, to: Vector3, life: f64, most: i64) {
        crate::calls::hit("GSSimTracers.add");
        self.tracers.add(v(from), v(to), life, most);
    }

    /// [method add] with the segment's own [param width] and [param streak] length in metres, 0 for the style's.
    #[func]
    fn add_sized(
        &mut self,
        from: Vector3,
        to: Vector3,
        life: f64,
        most: i64,
        width: f64,
        streak: f64,
    ) {
        crate::calls::hit("GSSimTracers.add_sized");
        self.tracers
            .add_sized(v(from), v(to), life, most, (width, streak));
    }

    /// `GSWeaponTracers._process`: ages the segments and rebuilds the ribbons facing [param eye]. Returns how many are
    /// left; at 0 the mesh is empty and the script need not call again until the next [method add].
    #[func]
    pub(crate) fn step(&mut self, delta: f64, eye: Vector3) -> i64 {
        crate::calls::hit("GSSimTracers.step");
        let left = self.tracers.age(delta);
        self.tracers.draw(v(eye), &mut self.vertices);
        self.surface
            .write(PrimitiveType::TRIANGLES, &self.vertices, false);
        left as i64
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimTracers.count");
        self.tracers.count() as i64
    }
}

/// Fatal Contact's `fc_knife_trail.gd`: one thrown knife's streak.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKnifeTrail {
    trail: KnifeTrail,
    surface: Surface,
    vertices: Vec<Vertex>,
    model: KnifeModel,
}

/// What [method GSSimKnifeTrail.fly] keeps of the knife's model between frames.
#[derive(Default)]
struct KnifeModel {
    /// The scaled model and its own scale.
    scaled: Option<(InstanceId, Vector3)>,
    hidden: bool,
    layers: u32,
}

impl KnifeModel {
    /// The model's meshes, every child of `model` but `trail`, off while `hidden`.
    fn hide(&mut self, model: &Gd<Node3D>, trail: InstanceId, hidden: bool) {
        if hidden == self.hidden {
            return;
        }
        self.hidden = hidden;
        // A model that is itself the mesh: off its render layers, as hiding it would hide the streak too.
        if let Ok(mut mesh) = model.clone().try_cast::<VisualInstance3D>() {
            if hidden {
                self.layers = mesh.get_layer_mask();
                mesh.set_layer_mask(0);
            } else {
                mesh.set_layer_mask(self.layers);
            }
        }
        for child in model.get_children().iter_shared() {
            if child.instance_id() == trail {
                continue;
            }
            if let Ok(mut part) = child.try_cast::<Node3D>() {
                part.set_visible(!hidden);
            }
        }
    }

    /// The model `by` times its own size.
    fn scale(&mut self, model: &mut Gd<Node3D>, by: f64) {
        let id = model.instance_id();
        let rest = match self.scaled {
            Some((known, rest)) if known == id => rest,
            _ => model.get_scale(),
        };
        self.scaled = Some((id, rest));
        model.set_scale(rest * by as f32);
    }
}

#[godot_api]
impl GSSimKnifeTrail {
    /// Draws into [param mesh] with [param material] from now on.
    #[func]
    fn attach(&mut self, mesh: Gd<ImmediateMesh>, material: Gd<Material>) {
        crate::calls::hit("GSSimKnifeTrail.attach");
        self.surface.mesh = Some(mesh);
        self.surface.material = Some(material);
    }

    /// The streak's look: its life, width, least angle and least speed, and its colour.
    #[func]
    fn set_style(&mut self, life: f64, width: f64, min_angle: f64, min_speed: f64, color: Color) {
        crate::calls::hit("GSSimKnifeTrail.set_style");
        self.trail.style = KnifeStyle {
            life,
            width,
            min_angle,
            min_speed,
            color: rgba(color),
            ..self.trail.style
        };
    }

    /// Where the flight look is held back from a camera close by, and for how long after the knife appears.
    #[func]
    fn set_near(&mut self, near_hide: f64, near_full: f64, near_window: f64) {
        crate::calls::hit("GSSimKnifeTrail.set_near");
        self.trail.style = KnifeStyle {
            near_hide,
            near_full,
            near_window,
            ..self.trail.style
        };
    }

    /// One frame with the knife at [param at], seen from [param eye] when [param seen]: ages and lays the points and
    /// rebuilds the strip. Returns how much of the flight look is on, 0 to 1.
    #[func]
    fn step(&mut self, delta: f64, at: Vector3, seen: bool, eye: Vector3) -> f64 {
        crate::calls::hit("GSSimKnifeTrail.step");
        self.trail
            .step(delta, v(at), seen.then(|| v(eye)), &mut self.vertices);
        self.surface
            .write(PrimitiveType::TRIANGLE_STRIP, &self.vertices, true);
        self.trail.flying()
    }

    /// A whole frame of the thrown knife [param trail] is a child of: [method step] at the knife's middle for the
    /// viewport's camera, the [param glint] there and as clear as the flight look says, the model hidden with the camera
    /// on it and drawn up to [param flight_scale] times its size in flight. Returns [method step]'s answer.
    #[func]
    pub(crate) fn fly(
        &mut self,
        trail: Gd<Node3D>,
        glint: Option<Gd<GeometryInstance3D>>,
        delta: f64,
        flight_scale: f64,
    ) -> f64 {
        crate::calls::hit("GSSimKnifeTrail.fly");
        // By the plain parent: the trail is `top_level`, which has no 3D parent to Godot.
        let Some(mut model) = trail.get_parent().and_then(|p| p.try_cast::<Node3D>().ok()) else {
            return self.trail.flying();
        };
        // The holder, as the model spins about it: the model's own origin would draw a corkscrew.
        let at = match model.get_parent_node_3d() {
            Some(holder) => holder.get_global_position(),
            None => model.get_global_position(),
        };
        let eye = trail
            .get_viewport()
            .and_then(|view| view.get_camera_3d())
            .map(|camera| v(camera.get_global_position()));
        self.trail.step(delta, v(at), eye, &mut self.vertices);
        self.surface
            .write(PrimitiveType::TRIANGLE_STRIP, &self.vertices, true);
        let (flying, near) = (self.trail.flying(), self.trail.near());
        self.model.hide(&model, trail.instance_id(), near >= 1.0);
        if let Some(mut glint) = glint {
            glint.set_visible(flying > 0.01);
            glint.set_global_position(at);
            glint.set_transparency((1.0 - flying) as f32);
        }
        if flight_scale != 1.0 && flight_scale.is_finite() && flight_scale > 0.0 {
            let by = 1.0 + (flight_scale - 1.0) * (flying * (1.0 - near));
            self.model.scale(&mut model, by);
        }
        flying
    }

    /// How near the camera was at the last [method step]: 1 hides the knife, 0 shows it all.
    #[func]
    fn near(&self) -> f64 {
        crate::calls::hit("GSSimKnifeTrail.near");
        self.trail.near()
    }
}
