//! `GSSimMapTrail`, `GSSimTracers` and `GSSimKnifeTrail`: camera-facing ribbons (`gs_sim_present::ribbon`). Each owns
//! its samples, clock and geometry and writes the `ImmediateMesh` it was given; the script makes the mesh, its material
//! and its node, reads the camera and pushes the look when it changes.

use godot::classes::mesh::PrimitiveType;
use godot::classes::{ImmediateMesh, Material};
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
    fn step(&mut self, delta: f64, eye: Vector3) -> i64 {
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

    /// How near the camera was at the last [method step]: 1 hides the knife, 0 shows it all.
    #[func]
    fn near(&self) -> f64 {
        crate::calls::hit("GSSimKnifeTrail.near");
        self.trail.near()
    }
}
