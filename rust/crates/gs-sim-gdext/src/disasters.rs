//! `GSSimDisasters`: the natural-disasters addon's tick and queries, one of these for each manager: every running event
//! over every loose body and player, its view, the camera shake and the wind (`gs_sim_disasters`). The state stays in the
//! addon's own objects; a kind, view or manager class of a game that overrides a step is asked in its place.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

mod director;
mod facts;
mod step;
mod views;

use facts::out;
use godot::builtin::AnyArray;
use godot::classes::RigidBody3D;
use godot::prelude::*;
use gs_sim_math::Vec3;
use std::collections::HashSet;

struct Names {
    immune: StringName,
    share: StringName,
}

impl Names {
    fn new() -> Self {
        Self {
            immune: "disaster_immune".into(),
            share: "disaster_wind_scale".into(),
        }
    }
}

/// A shake from a point: where, how strong, and its age in seconds.
type Pulse = (Vector3, f64, f64);

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDisasters {
    pulses: Vec<Pulse>,
    /// The world's loose bodies as last searched for, and how long ago in seconds.
    known: Vec<InstanceId>,
    #[init(val = f64::INFINITY)]
    age: f64,
    #[init(val = Names::new())]
    names: Names,
    impulses: i64,
}

fn collect(node: &Gd<Node>, seen: &mut HashSet<InstanceId>, found: &mut Vec<Gd<RigidBody3D>>) {
    for child in node.get_children().iter_shared() {
        if let Ok(body) = child.clone().try_cast::<RigidBody3D>()
            && seen.insert(body.instance_id())
        {
            found.push(body);
        }
        collect(&child, seen, found);
    }
}

fn under(host: &Gd<Node>, grouped: &AnyArray) -> Vec<Gd<RigidBody3D>> {
    let mut found: Vec<Gd<RigidBody3D>> = grouped
        .iter_shared()
        .filter_map(|b| b.try_to().ok())
        .collect();
    let mut seen = found.iter().map(|b| b.instance_id()).collect();
    collect(host, &mut seen, &mut found);
    found
}

impl GSSimDisasters {
    /// The manager's `impulse_body`.
    fn give(&mut self, body: &mut Gd<RigidBody3D>, impulse: Vec3, offset: Vec3) {
        if body.has_meta(&self.names.immune) {
            return;
        }
        body.set_sleeping(false);
        body.apply_impulse_ex(out(impulse))
            .position(out(offset))
            .done();
        self.impulses += 1;
    }

    /// The wind's `disaster_wind_scale` of a body.
    fn share(&self, body: &Gd<RigidBody3D>) -> f64 {
        if !body.has_meta(&self.names.share) {
            return 1.0;
        }
        body.get_meta(&self.names.share)
            .try_to_relaxed::<f64>()
            .unwrap_or(1.0)
    }

    /// Whether a disaster may move `body`: not immune and not frozen.
    fn loose(&self, body: &Gd<RigidBody3D>) -> bool {
        !body.has_meta(&self.names.immune) && !body.is_freeze_enabled()
    }
}

#[godot_api]
impl GSSimDisasters {
    /// `grouped`, then every other rigid body under `host`.
    #[func]
    fn under(&self, host: Gd<Node>, grouped: AnyArray) -> Array<Gd<RigidBody3D>> {
        crate::calls::hit("GSSimDisasters.under");
        under(&host, &grouped).into_iter().collect()
    }

    /// Impulses given here since this was made.
    #[func]
    fn impulses(&self) -> i64 {
        crate::calls::hit("GSSimDisasters.impulses");
        self.impulses
    }

    /// A short shake from a point.
    #[func]
    fn pulse(&mut self, at: Vector3, amount: f64) {
        crate::calls::hit("GSSimDisasters.pulse");
        self.pulses.push((at, amount.clamp(0.0, 1.0), 0.0));
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimDisasterNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimDisasterNode {
    fn physics_process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        turn(node, delta);
    }
}

/// One step of a `GSDisasterDirector` or a `GSDisasterManager`; a class with a `step` of its own is asked.
pub(crate) fn turn(mut node: Gd<Object>, delta: f64) {
    static DIRECTOR: crate::stock::Stock =
        crate::stock::Stock::new("gs_disaster_director.gd", &["step"]);
    static MANAGER: crate::stock::Stock =
        crate::stock::Stock::new("gs_disaster_manager.gd", &["step"]);
    let director = DIRECTOR.extends(&node);
    let own = if director {
        DIRECTOR.own(&node)
    } else {
        MANAGER.own(&node)
    };
    if own != 0 {
        node.call("step", vslice![delta]);
        return;
    }
    let Ok(native) = node.get("_native").try_to::<Gd<GSSimDisasters>>() else {
        return;
    };
    if director {
        GSSimDisasters::director_step(node, delta);
    } else {
        GSSimDisasters::step(native, node, delta);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimDisasterShakeNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimDisasterShakeNode {
    fn process(&mut self, delta: f64) {
        static SHAKE: crate::stock::Stock =
            crate::stock::Stock::new("gs_disaster_shake.gd", &["step"]);
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if SHAKE.own(&node) != 0 {
            node.call("step", vslice![delta]);
            return;
        }
        if let Ok(native) = node.get("_shake_native").try_to::<Gd<GSSimDisasters>>() {
            GSSimDisasters::shake(native, node, delta);
        }
    }
}
