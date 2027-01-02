//! `GSSimWornTrail`: the ribbon one player wears (`gs_sim_present::worn`), for gs-trail's 3D and 2D emitters. It owns
//! the points, their times and the clock, and reads the emitter's trail, config, figure and camera itself.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

mod client;
mod preview;
use crate::names::{held, names, read};
use crate::ribbons::{Surface, rgba, v};
use godot::classes::mesh::PrimitiveType;
use godot::classes::{ImmediateMesh, Node2D, Node3D, RenderingServer};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::ribbon::Vertex;
use gs_sim_present::worn::{Look, Rules, Worn};

names!(Keys {
    def,
    config,
    lift,
    units,
    width,
    lifetime,
    color,
    enabled,
    min_step,
    teleport_distance,
    max_points,
    max_width,
    max_lifetime,
    cull_distance,
    trail_units,
});

/// An id as it may travel: empty, or up to 32 of a-z, 0-9, _.
pub(crate) fn wire_id(id: &GString) -> bool {
    let id = id.to_string();
    id.len() <= 32
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

/// `value`, at most `most`; 0 is no limit.
fn capped(value: f64, most: f64) -> f64 {
    if most <= 0.0 { value } else { value.min(most) }
}

/// World units per metre of a 2D emitter: its figure's `trail_units()` when it has one, else its own `units`.
fn units_of(k: &Keys, emitter: &Gd<Node2D>) -> f64 {
    static RIDER: crate::stock::Stock =
        crate::stock::Stock::new("hungry_rider.gd", &["trail_units"]);
    let figure = emitter
        .get_parent()
        .filter(|figure| figure.has_method(&k.trail_units));
    let units = match figure {
        Some(figure) if RIDER.extends(&figure) && RIDER.own(&figure) == 0 => {
            Some(crate::game_frame::num(&figure.clone().upcast(), "scale_radius") * 2.)
        }
        Some(mut figure) => figure.call(&k.trail_units, &[]).try_to_relaxed().ok(),
        None => emitter.get(&k.units).try_to_relaxed().ok(),
    };
    units.unwrap_or(0.0_f64).max(0.001)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWornTrail {
    keys: Keys,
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

    /// One frame of [param emitter], a `GSTrailEmitter`: ages the points and records where [param target] is (nothing when
    /// it is gone), then rebuilds the mesh facing the camera.
    #[func]
    pub(crate) fn follow(&mut self, emitter: Gd<Node3D>, target: Variant, delta: f64) {
        crate::calls::hit("GSSimWornTrail.follow");
        let target = target.try_to::<Gd<Node3D>>().ok();
        let at = target
            .filter(|node| node.is_instance_valid())
            .map_or(Vector3::INF, |node| node.get_global_position());
        self.step(&emitter, at, delta);
    }

    /// [method follow] with the point given: INF only ages the ribbon.
    #[func]
    fn sample(&mut self, emitter: Gd<Node3D>, at: Vector3, delta: f64) {
        crate::calls::hit("GSSimWornTrail.sample");
        self.step(&emitter, at, delta);
    }

    /// One frame of [param emitter], a `GSTrailEmitter2D`: ages the points and records where its figure stands, when that
    /// one is seen.
    #[func(gd_self)]
    pub(crate) fn follow_flat(this: Gd<Self>, emitter: Gd<Node2D>, delta: f64) {
        crate::calls::hit("GSSimWornTrail.follow_flat");
        let at = emitter
            .get_parent()
            .and_then(|figure| figure.try_cast::<Node2D>().ok())
            .filter(|figure| figure.is_visible_in_tree())
            .map_or(Vector2::INF, |figure| figure.get_global_position());
        Self::step_flat(this, emitter, at, delta);
    }

    /// [method follow_flat] with the point given: INF only ages the ribbon.
    #[func(gd_self)]
    fn sample_flat(this: Gd<Self>, emitter: Gd<Node2D>, at: Vector2, delta: f64) {
        crate::calls::hit("GSSimWornTrail.sample_flat");
        Self::step_flat(this, emitter, at, delta);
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

impl GSSimWornTrail {
    /// Takes the emitter's trail and limits, either of which may change at any time, for a world of `units` to the metre.
    /// Whether a point may be recorded.
    fn take(&mut self, emitter: &Gd<Object>, units: f64, flat: bool) -> bool {
        let k = &self.keys;
        let (Some(def), Some(config)) = (
            held::<Object>(emitter, &k.def),
            held::<Object>(emitter, &k.config),
        ) else {
            self.rules = Rules::default();
            return false;
        };
        let lifetime = read::<f64>(&def, &k.lifetime);
        let kept = capped(lifetime, read(&config, &k.max_lifetime));
        self.rules = Rules {
            lifetime: kept,
            min_step: read::<f64>(&config, &k.min_step) * units,
            teleport: read::<f64>(&config, &k.teleport_distance) * units,
            max_points: read(&config, &k.max_points),
        };
        self.look = Look {
            width: capped(read(&def, &k.width), read(&config, &k.max_width)) * units,
            fade: if flat { kept } else { lifetime },
            lift: if flat { 0.0 } else { read(emitter, &k.lift) },
            color: rgba(read(&def, &k.color)),
        };
        self.cull = if flat {
            0.0
        } else {
            read(&config, &k.cull_distance)
        };
        read(&config, &k.enabled)
    }

    fn step(&mut self, emitter: &Gd<Node3D>, at: Vector3, delta: f64) {
        let recording = self.take(&emitter.clone().upcast(), 1.0, false);
        self.worn.age(delta, self.rules.lifetime);
        if !recording || at == Vector3::INF {
            return;
        }
        self.worn.record(v(at), &self.rules, false);
        let changed = self.worn.take_dirty();
        if self.surface.mesh.is_none() || !(changed || self.worn.points().len() > 1) {
            return;
        }
        let (mut eye, mut into) = (None, Transform3D::IDENTITY);
        if emitter.is_inside_tree() {
            eye = emitter
                .get_viewport()
                .and_then(|view| view.get_camera_3d())
                .map(|camera| v(camera.get_global_position()));
            into = emitter.get_global_transform().affine_inverse();
        }
        self.vertices.clear();
        if self.cull <= 0.0 || eye.is_none_or(|e| self.worn.newest(e) <= self.cull) {
            self.worn.strip(&self.look, eye, &mut self.vertices);
        }
        if into != Transform3D::IDENTITY {
            for p in &mut self.vertices {
                p.at = v(into * Vector3::new(p.at.x, p.at.y, p.at.z));
            }
        }
        self.surface
            .write(PrimitiveType::TRIANGLE_STRIP, &self.vertices, true);
    }

    /// The figure's own `trail_units()` runs first, with nothing of the ribbon borrowed.
    fn step_flat(mut this: Gd<Self>, mut emitter: Gd<Node2D>, at: Vector2, delta: f64) {
        let units = units_of(&this.bind().keys, &emitter);
        {
            let mut me = this.bind_mut();
            let recording = me.take(&emitter.clone().upcast(), units, true);
            let rules = me.rules;
            me.worn.age(delta, rules.lifetime);
            if recording && at != Vector2::INF {
                me.worn.record(Vec3::new(at.x, at.y, 0.0), &rules, true);
            }
        }
        emitter.queue_redraw();
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimTrailNode {
    base: Base<Node3D>,
}

#[godot_api]
impl GSSimTrailNode {}
#[godot_api]
impl INode3D for GSSimTrailNode {
    fn physics_process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if let Ok(mut trail) = node.get("_native").try_to::<Gd<GSSimWornTrail>>() {
            let target = node.get("_target");
            trail.bind_mut().follow(node, target, delta);
        }
    }
}
#[derive(GodotClass)]
#[class(base=Node2D,init)]
pub struct GSSimTrail2DNode {
    base: Base<Node2D>,
}

#[godot_api]
impl GSSimTrail2DNode {}
#[godot_api]
impl INode2D for GSSimTrail2DNode {
    fn draw(&mut self) {
        let node = self.to_gd().upcast::<Node2D>();
        let _free = self.base_mut();
        client::draw(node);
    }
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node2D>();
        let _free = self.base_mut();
        if let Ok(trail) = node.get("_native").try_to::<Gd<GSSimWornTrail>>() {
            GSSimWornTrail::follow_flat(trail, node, delta);
        }
    }
}
