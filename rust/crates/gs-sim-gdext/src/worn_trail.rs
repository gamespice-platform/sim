//! `GSSimWornTrail`: the ribbon one player wears (`gs_sim_present::worn`), for gs-trail's 3D and 2D emitters. It owns
//! the points, their times and the clock; the script reads the camera and passes the trail's look with each step.

use crate::ribbons::{Surface, rgba, v};
use godot::classes::mesh::PrimitiveType;
use godot::classes::{ImmediateMesh, RenderingServer};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::ribbon::Vertex;
use gs_sim_present::worn::{Look, Rules, Worn};

fn finite_eye(eye: Vector3) -> Option<Vec3> {
    (eye != Vector3::INF).then(|| v(eye))
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWornTrail {
    worn: Worn,
    rules: Rules,
    look: Look,
    cull: f64,
    surface: Surface,
    vertices: Vec<Vertex>,
}

#[godot_api]
impl GSSimWornTrail {
    /// Draws the 3D ribbon into [param mesh] from now on; without one only the points are kept.
    #[func]
    fn attach(&mut self, mesh: Gd<ImmediateMesh>) {
        crate::calls::hit("GSSimWornTrail.attach");
        self.surface.mesh = Some(mesh);
    }

    /// Which points are kept, in world units and seconds; 0 for [param teleport] or [param max_points] is no limit.
    #[func]
    fn set_rules(&mut self, lifetime: f64, min_step: f64, teleport: f64, max_points: i64) {
        crate::calls::hit("GSSimWornTrail.set_rules");
        self.rules = Rules {
            lifetime,
            min_step,
            teleport,
            max_points,
        };
    }

    /// How the ribbon looks: [param fade] is the seconds it fades over, [param cull] the farthest it is drawn at
    /// (0 is always).
    #[func]
    fn set_look(&mut self, width: f64, fade: f64, lift: f64, color: Color, cull: f64) {
        crate::calls::hit("GSSimWornTrail.set_look");
        self.look = Look {
            width,
            fade,
            lift,
            color: rgba(color),
        };
        self.cull = cull;
    }

    /// `GSTrailEmitter.sample`: ages the points and, when [param recording], records [param at] (INF does not) and
    /// rebuilds the mesh facing [param eye] (INF is no camera), its vertices through [param to_local].
    #[func]
    fn step(
        &mut self,
        delta: f64,
        at: Vector3,
        recording: bool,
        eye: Vector3,
        to_local: Transform3D,
    ) {
        crate::calls::hit("GSSimWornTrail.step");
        self.worn.age(delta, self.rules.lifetime);
        if !recording || at == Vector3::INF {
            return;
        }
        self.worn.record(v(at), &self.rules, false);
        let changed = self.worn.take_dirty();
        if self.surface.mesh.is_none() || !(changed || self.worn.points().len() > 1) {
            return;
        }
        let eye = finite_eye(eye);
        self.vertices.clear();
        if self.cull <= 0.0 || eye.is_none_or(|e| self.worn.newest(e) <= self.cull) {
            self.worn.strip(&self.look, eye, &mut self.vertices);
        }
        if to_local != Transform3D::IDENTITY {
            for p in &mut self.vertices {
                p.at = v(to_local * Vector3::new(p.at.x, p.at.y, p.at.z));
            }
        }
        self.surface
            .write(PrimitiveType::TRIANGLE_STRIP, &self.vertices, true);
    }

    /// `GSTrailEmitter2D.sample`: ages the points and records [param at] when [param recording] (INF does not).
    #[func]
    fn step_flat(&mut self, delta: f64, at: Vector2, recording: bool) {
        crate::calls::hit("GSSimWornTrail.step_flat");
        self.worn.age(delta, self.rules.lifetime);
        if recording && at != Vector2::INF {
            self.worn
                .record(Vec3::new(at.x, at.y, 0.0), &self.rules, true);
        }
    }

    /// `GSTrailEmitter2D._draw`: the ribbon as indexed triangles on canvas item [param item]. A quad folded by a sharp
    /// turn makes a polygon's triangulation fail, so the indices are given.
    #[func]
    fn draw_flat(&mut self, item: Rid, texture: Rid) {
        crate::calls::hit("GSSimWornTrail.draw_flat");
        let Some(&last) = self.worn.points().last() else {
            return;
        };
        let eye = Vec3::new(last.x, last.y, 1_000_000.0);
        self.worn.strip(&self.look, Some(eye), &mut self.vertices);
        if self.vertices.is_empty() {
            return;
        }
        let points: PackedVector2Array = self
            .vertices
            .iter()
            .map(|p| Vector2::new(p.at.x, p.at.y))
            .collect();
        let uvs: PackedVector2Array = self
            .vertices
            .iter()
            .map(|p| Vector2::new(p.uv[0], p.uv[1]))
            .collect();
        let colors: PackedColorArray = self
            .vertices
            .iter()
            .map(|p| Color::from_rgba(p.color[0], p.color[1], p.color[2], p.color[3]))
            .collect();
        let indices: PackedInt32Array = (0..self.vertices.len() as i32 - 2)
            .step_by(2)
            .flat_map(|i| [i, i + 1, i + 3, i, i + 3, i + 2])
            .collect();
        RenderingServer::singleton()
            .canvas_item_add_triangle_array_ex(item, &indices, &points, &colors)
            .uvs(&uvs)
            .texture(texture)
            .done();
    }

    /// Forgets the points; the mesh follows at the next recorded [method step].
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimWornTrail.clear");
        self.worn.clear();
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimWornTrail.count");
        self.worn.points().len() as i64
    }

    /// The points, oldest first, for a caller that builds its own geometry.
    #[func]
    fn points(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimWornTrail.points");
        self.worn
            .points()
            .iter()
            .map(|p| Vector3::new(p.x, p.y, p.z))
            .collect()
    }

    /// When each of [method points] was recorded, on [method clock].
    #[func]
    fn times(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWornTrail.times");
        PackedFloat64Array::from(self.worn.times())
    }

    #[func]
    fn clock(&self) -> f64 {
        crate::calls::hit("GSSimWornTrail.clock");
        self.worn.clock()
    }
}
