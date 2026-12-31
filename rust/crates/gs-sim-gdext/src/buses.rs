//! `GSSimBuses`: which runners and props each of Buses from Hell's buses is near this tick, all of them in one call.
//!
//! It only narrows. The script repeats its own test on what comes back, in its own order, and does the work; what does
//! not read here is handed back too. Nothing is written. A whole tick of the buses is `turns.rs`.

use godot::builtin::AnyArray;
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;
use gs_sim_buses::Frame;

pub(crate) mod turns;

fn point(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn row(at: usize) -> i32 {
    i32::try_from(at).unwrap_or(i32::MAX)
}

/// A node's transform while it is alive and in the tree.
fn placed(node: &Gd<Node3D>) -> Option<Transform3D> {
    (node.is_instance_valid() && node.is_inside_tree()).then(|| node.get_global_transform())
}

fn frame(body: &Variant) -> Option<Frame> {
    let at = placed(&body.try_to::<Gd<Node3D>>().ok()?)?;
    Frame::new(at.basis.rows.map(point), point(at.origin))
}

/// Appends how many of `points` are `wanted`, then their rows.
fn list(out: &mut Vec<i32>, points: impl Iterator<Item = bool>) {
    let head = out.len();
    out.push(0);
    out.extend(
        points
            .enumerate()
            .filter(|(_, w)| *w)
            .map(|(at, _)| row(at)),
    );
    out[head] = row(out.len() - head - 1);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBuses {
    /// The rigid body of each prop, by the script's row; none for a prop that has no body to hit.
    props: Vec<Option<Gd<Node3D>>>,
    /// Where each stands this scan; none when it could not be read.
    at: Vec<Option<[f32; 3]>>,
    /// The live list the held props came from, and how the game measures a bus (turns.rs).
    live: Variant,
    shape: turns::Shape,
}

#[godot_api]
impl GSSimBuses {
    /// Holds the bodies of `props` (gs-props instances) until the next call. Returns how many have one.
    #[func]
    fn set_props(&mut self, props: AnyArray) -> i64 {
        crate::calls::hit("GSSimBuses.set_props");
        let node = StringName::from("node");
        self.props = props
            .iter_shared()
            .map(|prop| {
                let prop = prop.try_to::<Gd<Object>>().ok()?;
                if !prop.is_instance_valid() {
                    return None;
                }
                let body = prop.get(&node).try_to::<Gd<Object>>().ok()?;
                if !body.is_instance_valid() {
                    return None;
                }
                body.try_cast::<RigidBody3D>().ok().map(Gd::upcast)
            })
            .collect();
        i64::from(row(self.props.iter().flatten().count()))
    }

    /// For each of `bodies` in turn: a count and that many rows of `feet` within `reach` of it, then a count and that
    /// many rows of the held props inside its box of `half` sizes, none of those for one slower than `min_speed`.
    #[func]
    fn scan(
        &mut self,
        bodies: AnyArray,
        speeds: PackedFloat64Array,
        feet: PackedVector3Array,
        reach: f64,
        half: Vector3,
        min_speed: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimBuses.scan");
        let half = point(half).map(f64::from);
        let speeds = speeds.as_slice();
        let slow = |bus: usize| speeds.get(bus).is_some_and(|speed| *speed < min_speed);
        self.at.clear();
        if (0..bodies.len()).any(|bus| !slow(bus)) {
            self.at.extend(self.props.iter().map(|body| {
                let body = body.as_ref()?;
                placed(body).map(|at| point(at.origin))
            }));
        }
        let mut out = Vec::with_capacity(bodies.len() * 2);
        for (bus, body) in bodies.iter_shared().enumerate() {
            let frame = frame(&body);
            list(
                &mut out,
                feet.as_slice()
                    .iter()
                    .map(|p| frame.is_none_or(|f| f.may_reach(point(*p), reach))),
            );
            if slow(bus) {
                out.push(0);
                continue;
            }
            list(
                &mut out,
                self.props.iter().zip(&self.at).map(|(body, at)| {
                    body.is_some()
                        && match (frame, at) {
                            (Some(f), Some(p)) => f.may_cover(*p, half),
                            _ => true,
                        }
                }),
            );
        }
        PackedInt32Array::from(out)
    }
}
