//! `GSSimLitWorld`: gs-map's per-leaf ambient (`GSMapBspMesh.ambient_at`) and the frame that lights a baked world's
//! actors by it (`GSMapLitWorld`).

use godot::classes::environment::AmbientSource;
use godot::classes::{DirectionalLight3D, Environment, INode};
use godot::prelude::*;

use crate::game_frame::float;

/// `GSMapLitWorld.INTERVAL`, `BLEND` and `MAX_TINT_RATIO`.
const INTERVAL: f64 = 0.2;
const BLEND: f64 = 0.4;
const MAX_TINT_RATIO: f32 = 1.5;
/// Floats a sample: its place, then +x, -x, +y, -y, +z, -z in rgb.
const STRIDE: usize = 21;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLitWorld {
    places: Vec<[f32; 3]>,
    samples: PackedFloat32Array,
    clock: f64,
    asked: bool,
}

#[godot_api]
impl GSSimLitWorld {
    /// The map's ambient samples, 21 floats each.
    #[func]
    fn set_samples(&mut self, samples: PackedFloat32Array) {
        crate::calls::hit("GSSimLitWorld.set_samples");
        self.hold(samples);
    }

    /// The sample nearest [param point], the lower index on a tie; -1 with none.
    #[func]
    fn nearest(&self, point: Vector3) -> i64 {
        crate::calls::hit("GSSimLitWorld.nearest");
        self.find(point).map_or(-1, |i| i as i64)
    }

    /// The nearest sample's cube weighted by [param normal]; black with none.
    #[func]
    fn ambient_at(&self, point: Vector3, normal: Vector3) -> Color {
        crate::calls::hit("GSSimLitWorld.ambient_at");
        self.sample(point, normal)
    }

    /// [param c] over the visibility floor, its channels no further apart than the tint limit and [param max_chroma].
    #[func]
    fn lifted(c: Color, floor: f64, max_chroma: f64) -> Color {
        crate::calls::hit("GSSimLitWorld.lifted");
        lift(c, floor, max_chroma)
    }

    /// The node, a child of [param node] (a `GSMapLitWorld`), that runs [`Self::frame`] on every drawn frame.
    #[func(gd_self)]
    fn ticker(this: Gd<Self>, node: Gd<Node>) -> Gd<Node> {
        crate::calls::hit("GSSimLitWorld.ticker");
        let mut ticker = GSSimLitWorldTicker::new_alloc();
        ticker.bind_mut().of = Some((this, node));
        ticker.upcast()
    }

    /// One drawn frame of a `GSMapLitWorld`, [param node]: the sun's floor, and five times a second the ambient at the camera.
    #[func]
    fn frame(&mut self, node: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimLitWorld.frame");
        let least = float(&node.get("min_sun_energy"));
        if least > 0.0
            && let Ok(mut sun) = node.get("sun").try_to::<Gd<DirectionalLight3D>>()
            && f64::from(sun.get_param(godot::classes::light_3d::Param::ENERGY)) < least
        {
            sun.set_param(godot::classes::light_3d::Param::ENERGY, least as f32);
        }
        self.clock -= delta;
        if self.clock > 0.0 {
            return;
        }
        let Ok(mut world) = node.get("world").try_to::<Gd<Object>>() else {
            return;
        };
        let Ok(mut environment) = node.get("environment").try_to::<Gd<Environment>>() else {
            return;
        };
        self.clock = INTERVAL;
        if !self.asked {
            self.asked = true;
            if world
                .call("_ambient_count", &[])
                .try_to_relaxed()
                .unwrap_or(0i64)
                > 0
            {
                self.hold(world.get("_ambient").try_to().unwrap_or_default());
            }
        }
        let Some(camera) = node.get_viewport().and_then(|v| v.get_camera_3d()) else {
            return;
        };
        let mut at = camera.get_global_position();
        if let Ok(frame) = node.get("frame").try_to::<Gd<Node3D>>()
            && frame.is_inside_tree()
        {
            at = frame.to_local(at);
        }
        let c = lift(
            self.sample(at, Vector3::UP),
            float(&world.get("visibility_floor")),
            float(&world.get("lightmap_max_chroma_ratio")),
        );
        if c.luminance() <= 0.0 {
            return;
        }
        environment.set_ambient_source(AmbientSource::COLOR);
        let was = environment.get_ambient_light_color();
        environment.set_ambient_light_color(was.lerp(c, BLEND));
        environment.set_ambient_light_energy(1.0);
    }
}

impl GSSimLitWorld {
    fn hold(&mut self, samples: PackedFloat32Array) {
        self.places = samples
            .as_slice()
            .as_chunks::<STRIDE>()
            .0
            .iter()
            .map(|s| [s[0], s[1], s[2]])
            .collect();
        self.samples = samples;
    }

    fn find(&self, p: Vector3) -> Option<usize> {
        let mut best = None;
        let mut near = f32::INFINITY;
        for (i, s) in self.places.iter().enumerate() {
            let (x, y, z) = (s[0] - p.x, s[1] - p.y, s[2] - p.z);
            let d = x * x + y * y + z * z;
            if d < near {
                near = d;
                best = Some(i);
            }
        }
        best
    }

    fn sample(&self, point: Vector3, normal: Vector3) -> Color {
        let Some(best) = self.find(point) else {
            return Color::BLACK;
        };
        let faces = &self.samples.as_slice()[best * STRIDE + 3..(best + 1) * STRIDE];
        let n = normal.try_normalized().unwrap_or(Vector3::ZERO);
        let mut c = [0.0f32; 3];
        for (axis, way) in [n.x, n.y, n.z].into_iter().enumerate() {
            let face = axis * 6 + if way >= 0.0 { 0 } else { 3 };
            for (k, sum) in c.iter_mut().enumerate() {
                *sum += faces[face + k] * way * way;
            }
        }
        Color::from_rgb(c[0], c[1], c[2])
    }
}

fn lift(c: Color, floor: f64, max_chroma: f64) -> Color {
    let mut v = Vector3::new(c.r, c.g, c.b);
    let lum = c.luminance();
    if floor > 0.0 && lum < floor {
        v = if lum > 0.0 {
            v * (floor / lum) as f32
        } else {
            Vector3::new(floor as f32, floor as f32, floor as f32)
        };
    }
    let v = limit_chroma(limit_chroma(v, MAX_TINT_RATIO), max_chroma as f32);
    Color::from_rgb(v.x, v.y, v.z)
}

/// `GSMapSurfaces.limit_chroma`.
fn limit_chroma(c: Vector3, ratio: f32) -> Vector3 {
    if ratio <= 0.0 {
        return c;
    }
    let g = (c.x + c.y + c.z) / 3.0;
    let denom = c.x.max(c.y).max(c.z) + (ratio - 1.0) * g - ratio * c.x.min(c.y).min(c.z);
    if g <= 0.0 || denom <= 0.0 {
        return c;
    }
    let k = ((ratio - 1.0) * g / denom).min(1.0);
    let grey = Vector3::new(g, g, g);
    grey + (c - grey) * k
}

/// `GSSimLitWorldTicker`: lights the actors of its `GSMapLitWorld` on every drawn frame.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimLitWorldTicker {
    of: Option<(Gd<GSSimLitWorld>, Gd<Node>)>,
}

#[godot_api]
impl INode for GSSimLitWorldTicker {
    fn process(&mut self, delta: f64) {
        if let Some((lit, node)) = self.of.as_mut().filter(|(_, n)| n.is_instance_valid()) {
            lit.bind_mut().frame(node.clone(), delta);
        }
    }
}
