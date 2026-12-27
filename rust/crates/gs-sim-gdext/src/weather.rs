//! `GSSimSnowBake` and `GSSimWindLoop`: GameSpice Weather's two bakes, a slice a frame. Its `gs_snow_bake.gd` and
//! `gs_wind_loop.gd` are the specification, with the same calls.

use godot::prelude::*;
use gs_sim_weather::{Field, Placement, SnowBake, WindLoop};

/// A surface waiting for its turn.
struct Surface {
    vertices: PackedVector3Array,
    indices: PackedInt32Array,
    place: Placement,
}

/// Where snow can lie on a map.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSnowBake {
    bake: SnowBake,
    waiting: std::collections::VecDeque<Surface>,
    finished: bool,
}

#[godot_api]
impl GSSimSnowBake {
    #[constant]
    const API: i64 = 1;

    /// Starts a bake over nx by nz cells from a corner; see `GSSnowBake.begin`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin(
        &mut self,
        min_x: f64,
        min_z: f64,
        nx: i64,
        nz: i64,
        cell: f64,
        up_min: f64,
        clearance: f64,
        chunk: f64,
    ) {
        crate::calls::hit("GSSimSnowBake.begin");
        self.waiting.clear();
        self.finished = false;
        self.bake.begin(Field {
            min: [min_x, min_z],
            cells: [nx.max(1) as usize, nz.max(1) as usize],
            cell,
            up_min,
            clearance,
            chunk,
        });
    }

    /// Queues one surface's triangles, by index or in threes when there is none.
    #[func]
    pub(crate) fn push(
        &mut self,
        vertices: PackedVector3Array,
        indices: PackedInt32Array,
        xform: Transform3D,
    ) {
        crate::calls::hit("GSSimSnowBake.push");
        let axis = |v: Vector3| [v.x, v.y, v.z].map(f64::from);
        self.waiting.push_back(Surface {
            vertices,
            indices,
            place: Placement {
                x: axis(xform.basis.col_a()),
                y: axis(xform.basis.col_b()),
                z: axis(xform.basis.col_c()),
                origin: axis(xform.origin),
            },
        });
    }

    /// Nothing more will be pushed.
    #[func]
    pub(crate) fn finish(&mut self) {
        crate::calls::hit("GSSimSnowBake.finish");
        self.finished = true;
    }

    /// Does about [param budget] cells of work; true when nothing is left to do.
    #[func]
    pub(crate) fn step(&mut self, budget: i64) -> bool {
        crate::calls::hit("GSSimSnowBake.step");
        let mut left = budget;
        while let Some(surface) = self.waiting.front() {
            let vertices = surface.vertices.as_slice();
            let indices = surface.indices.as_slice();
            let count = if indices.is_empty() {
                vertices.len()
            } else {
                indices.len()
            } / 3;
            let corner = |at: usize| {
                let at = if indices.is_empty() {
                    at
                } else {
                    usize::try_from(indices[at]).ok()?
                };
                vertices.get(at).map(|v| [v.x, v.y, v.z])
            };
            if left <= 0 || !self.bake.raster(count, corner, &surface.place, &mut left) {
                return false;
            }
            self.waiting.pop_front();
        }
        !self.finished || self.bake.cull(&mut left)
    }

    /// The highest solid thing of every cell, row by row along z.
    #[func]
    pub(crate) fn heights(&self) -> PackedFloat32Array {
        crate::calls::hit("GSSimSnowBake.heights");
        PackedFloat32Array::from(self.bake.heights())
    }

    #[func]
    pub(crate) fn chunk_count(&self) -> i64 {
        crate::calls::hit("GSSimSnowBake.chunk_count");
        self.bake.chunks().len() as i64
    }

    /// A chunk's triangles, three corners each.
    #[func]
    pub(crate) fn chunk_vertices(&self, index: i64) -> PackedVector3Array {
        crate::calls::hit("GSSimSnowBake.chunk_vertices");
        self.chunk(index)
            .map_or_else(PackedVector3Array::new, |c| points(&c.vertices))
    }

    #[func]
    pub(crate) fn chunk_normals(&self, index: i64) -> PackedVector3Array {
        crate::calls::hit("GSSimSnowBake.chunk_normals");
        self.chunk(index)
            .map_or_else(PackedVector3Array::new, |c| points(&c.normals))
    }
}

impl GSSimSnowBake {
    fn chunk(&self, index: i64) -> Option<&gs_sim_weather::Chunk> {
        self.bake.chunks().get(usize::try_from(index).ok()?)
    }
}

fn points(from: &[[f32; 3]]) -> PackedVector3Array {
    from.iter()
        .map(|p| Vector3::new(p[0], p[1], p[2]))
        .collect()
}

/// A soft wind as a seamless 16 bit mono loop.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWindLoop {
    wind: WindLoop,
}

#[godot_api]
impl GSSimWindLoop {
    #[constant]
    const API: i64 = 1;

    /// Starts a loop of [param count] samples, the last [param fade] of its noise folded into the head.
    #[func]
    pub(crate) fn begin(&mut self, rate: f64, count: i64, fade: i64, noise_seed: i64) {
        crate::calls::hit("GSSimWindLoop.begin");
        self.wind = WindLoop::new(
            rate,
            count.max(2) as usize,
            fade.max(1) as usize,
            noise_seed as u32,
        );
    }

    /// Makes up to [param samples] more; true when the loop is done.
    #[func]
    pub(crate) fn step(&mut self, samples: i64) -> bool {
        crate::calls::hit("GSSimWindLoop.step");
        self.wind.step(samples.max(0) as usize)
    }

    #[func]
    pub(crate) fn pcm(&self) -> PackedByteArray {
        crate::calls::hit("GSSimWindLoop.pcm");
        PackedByteArray::from(self.wind.pcm())
    }
}
