//! `GSSimNavEdit`: gs-npc `GSNpcNavEdits` and the nav editor's whole-graph work, one call each: replaying manual
//! edits over a graph, the connectivity check, the window of points an editor shows, and its picking and drawing.
//! There is no GDScript twin: without the library the script refuses to edit.

mod workbench;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navbuild::edit::{self, Graph, Op, Window};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavEdit {}

#[inline]
fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[inline]
fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

fn points_of(points: &PackedVector3Array) -> Vec<Vec3> {
    points.as_slice().iter().map(|v| v3(*v)).collect()
}

fn vectors(points: &[Vec3]) -> PackedVector3Array {
    points.iter().map(|&p| gv(p)).collect()
}

fn window_of(packed: &PackedByteArray) -> Window {
    Window::unpack(packed.as_slice()).unwrap_or_default()
}

#[godot_api]
impl GSSimNavEdit {
    /// The graph with the ops (parallel arrays: kind, position a, position b, value) replayed, a point matched
    /// within [param across] on the plane and [param up] in height. `points`, `areas`, `flags`, `edges`,
    /// `applied` and `stale` (the ops that found nothing).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn apply(
        points: PackedVector3Array,
        areas: PackedInt32Array,
        flags: PackedInt32Array,
        edges: PackedInt32Array,
        kinds: PackedInt32Array,
        a: PackedVector3Array,
        b: PackedVector3Array,
        values: PackedInt32Array,
        across: f64,
        up: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimNavEdit.apply");
        let count = points.len() as i32;
        let graph = Graph {
            points: points_of(&points),
            areas: areas.to_vec(),
            flags: flags.to_vec(),
            edges: edges
                .as_slice()
                .as_chunks::<2>()
                .0
                .iter()
                .filter(|e| e.iter().all(|&i| (0..count).contains(&i)))
                .flatten()
                .copied()
                .collect(),
        };
        let ops: Vec<Op> = kinds
            .as_slice()
            .iter()
            .zip(a.as_slice())
            .zip(b.as_slice())
            .zip(values.as_slice())
            .map(|(((&kind, &a), &b), &value)| Op {
                kind,
                a: v3(a),
                b: v3(b),
                value,
            })
            .collect();
        let got = edit::apply(graph, &ops, across as f32, up as f32);
        let mut out = VarDictionary::new();
        out.set("points", &vectors(&got.graph.points));
        out.set("areas", &PackedInt32Array::from(got.graph.areas.as_slice()));
        out.set("flags", &PackedInt32Array::from(got.graph.flags.as_slice()));
        out.set("edges", &PackedInt32Array::from(got.graph.edges.as_slice()));
        out.set("applied", got.applied as i64);
        out.set("stale", &PackedInt32Array::from(got.stale.as_slice()));
        out
    }

    /// `pieces`, `main`, `unreachable` and `trapped` for [param count] points with two-way [param edges] and
    /// [param oneway] pairs.
    #[func]
    fn check(count: i64, edges: PackedInt32Array, oneway: PackedInt32Array) -> VarDictionary {
        crate::calls::hit("GSSimNavEdit.check");
        let got = edit::check(count.max(0) as usize, edges.as_slice(), oneway.as_slice());
        let mut out = VarDictionary::new();
        out.set("pieces", got.pieces as i64);
        out.set("main", got.main as i64);
        out.set(
            "unreachable",
            &PackedInt32Array::from(got.unreachable.as_slice()),
        );
        out.set("trapped", &PackedInt32Array::from(got.trapped.as_slice()));
        out
    }

    /// The nearest [param max] points within [param range] of [param centre] and their edges, packed.
    #[func]
    fn window(
        points: PackedVector3Array,
        flags: PackedInt32Array,
        edges: PackedInt32Array,
        oneway: PackedInt32Array,
        centre: Vector3,
        range: f64,
        max: i64,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimNavEdit.window");
        let got = edit::window(
            &points_of(&points),
            flags.as_slice(),
            edges.as_slice(),
            oneway.as_slice(),
            v3(centre),
            range as f32,
            max.max(0) as usize,
        );
        PackedByteArray::from(got.pack().as_slice())
    }

    /// The positions of a packed window's points.
    #[func]
    fn window_points(packed: PackedByteArray) -> PackedVector3Array {
        crate::calls::hit("GSSimNavEdit.window_points");
        vectors(&window_of(&packed).points)
    }

    /// The flags of a packed window's points.
    #[func]
    fn window_flags(packed: PackedByteArray) -> PackedInt32Array {
        crate::calls::hit("GSSimNavEdit.window_flags");
        window_of(&packed)
            .flags
            .iter()
            .map(|&f| i32::from(f))
            .collect()
    }

    /// The window's point the ray passes within [param radius], nearest the eye; -1 for none.
    #[func]
    fn pick(packed: PackedByteArray, from: Vector3, dir: Vector3, radius: f64) -> i64 {
        crate::calls::hit("GSSimNavEdit.pick");
        window_of(&packed)
            .pick(v3(from), v3(dir), radius as f32)
            .map_or(-1, |i| i as i64)
    }

    /// `verts` and `colours` for a line mesh of the window, the colours taken from [param palette] (point,
    /// flagged, selected, edge, one-way).
    #[func]
    fn lines(
        packed: PackedByteArray,
        selected: PackedInt32Array,
        palette: PackedColorArray,
    ) -> VarDictionary {
        crate::calls::hit("GSSimNavEdit.lines");
        let (verts, colours) = window_of(&packed).lines(selected.as_slice());
        let colours: PackedColorArray = colours
            .iter()
            .map(|&c| {
                palette
                    .get(c as usize)
                    .unwrap_or(Color::from_rgb(1.0, 1.0, 1.0))
            })
            .collect();
        let mut out = VarDictionary::new();
        out.set("verts", &vectors(&verts));
        out.set("colours", &colours);
        out
    }
}
