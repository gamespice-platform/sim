//! `GSSimDoorState`: game-hide-n-seek's doors (`HsDoors`) as a table the tick reads: poses, sweeps
//! and the two searches its bots run over every door (`HsBots._door_detour`,
//! `_open_door_index_near`).
//!
//! The map document is written once (`set_specs`), a door's last use as it happens (`set_state`);
//! no call writes anything per tick but `due`, which remembers what it said was posed. To the
//! script's bit (`gs_sim_doors::state`; the game's `HS_DOORS_VERIFY` holds the two together).

use crate::doors::GSSimDoorReach;
use godot::builtin::AnyArray;
use godot::classes::{CollisionObject3D, Node3D, PhysicsServer3D, physics_server_3d::BodyState};
use godot::prelude::*;
use gs_sim_doors::Panel;
use gs_sim_doors::state::{Body, Door, Motion, Spec, Swing, detour, due, open_near};
use gs_sim_math::{Vec3, Xform};

/// Numbers per door in `set_specs`.
const SPEC: usize = 12;

/// A map's doors: how each opens and its last use.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDoorState {
    doors: Vec<Door>,
    body: Option<Body>,
    due: Vec<i32>,
    points: [Vec3; 5],
}

impl GSSimDoorState {
    /// Every door, for a module that asks about many in one call.
    pub(crate) fn doors(&self) -> &[Door] {
        &self.doors
    }

    /// The body the doors are measured against.
    pub(crate) fn body(&self) -> Option<Body> {
        self.body
    }
}

#[godot_api]
impl GSSimDoorState {
    /// Every door as the map document has it, at rest and shut, twelve numbers each: centre x, y,
    /// z, box size x, y, z, yaw, angle, travel, hinge side (1 right, -1 left), motion (0 swing, 1
    /// slide, 2 lift) and whether it opens away from its user. Returns whether the length agreed
    /// (no doors are kept when it did not).
    #[func]
    fn set_specs(&mut self, rows: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimDoorState.set_specs");
        self.doors.clear();
        let (rows, rest) = rows.as_slice().as_chunks::<SPEC>();
        if !rest.is_empty() {
            godot_error!(
                "GSSimDoorState.set_specs: {} numbers over a whole door ({SPEC} each)",
                rest.len()
            );
            return false;
        }
        self.doors.extend(rows.iter().map(|r| Door {
            spec: Spec {
                at: [r[0], r[1], r[2]],
                size: [r[3], r[4], r[5]],
                yaw: r[6],
                angle: r[7],
                travel: r[8],
                side: r[9],
                motion: match r[10] as i64 {
                    1 => Motion::Slide,
                    2 => Motion::Lift,
                    _ => Motion::Swing,
                },
                away: r[11] != 0.0,
            },
            swing: Swing {
                since: -1,
                ticks: 1,
                ..Swing::default()
            },
            posed: None,
        }));
        true
    }

    /// How many doors are held.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimDoorState.count");
        self.doors.len() as i64
    }

    /// Door [param index]'s last use: which way, whether it swung the other way, the tick it set
    /// off (-1 at rest) and how many ticks it takes.
    #[func]
    pub(crate) fn set_state(&mut self, index: i64, open: bool, flip: bool, since: i64, ticks: i64) {
        crate::calls::hit("GSSimDoorState.set_state");
        let held = self.doors.len();
        let Some(door) = usize::try_from(index)
            .ok()
            .and_then(|i| self.doors.get_mut(i))
        else {
            godot_error!("GSSimDoorState.set_state: index {index} outside {held} doors");
            return;
        };
        door.swing = Swing {
            open,
            flip,
            since,
            ticks: ticks.max(1),
        };
    }

    /// The bots' body: its radius, how far over the feet a panel's foot may be, how far over them
    /// its head must be, and how far ahead a walk is looked along.
    #[func]
    pub(crate) fn set_body(&mut self, radius: f64, below: f64, above: f64, look: f64) {
        crate::calls::hit("GSSimDoorState.set_body");
        self.body = Some(Body {
            radius,
            below,
            above,
            look,
        });
    }

    /// The doors `pose_at` has to write for [param tick]. They count as posed after.
    #[func]
    fn due(&mut self, tick: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimDoorState.due");
        due(&mut self.doors, tick, &mut self.due);
        PackedInt32Array::from(self.due.as_slice())
    }

    /// `HsDoors.fraction`: 0 shut, 1 open.
    #[func]
    pub(crate) fn fraction(&self, index: i64, tick: i64) -> f64 {
        crate::calls::hit("GSSimDoorState.fraction");
        self.door(index, "fraction")
            .map_or(0.0, |d| d.swing.fraction(tick))
    }

    /// `HsDoors.moving`.
    #[func]
    pub(crate) fn moving(&self, index: i64, tick: i64) -> bool {
        crate::calls::hit("GSSimDoorState.moving");
        self.door(index, "moving")
            .is_some_and(|d| d.swing.moving(tick))
    }

    /// `HsDoors.flips_for`.
    #[func]
    pub(crate) fn flips_for(&self, index: i64, user: Vector3) -> bool {
        crate::calls::hit("GSSimDoorState.flips_for");
        self.door(index, "flips_for")
            .is_some_and(|d| d.spec.flips_for(v3(user)))
    }

    /// `HsDoors.panel_transform`: [param flip] below zero is the way the door swings now.
    #[func]
    fn panel(&self, index: i64, f: f64, flip: i64) -> Transform3D {
        crate::calls::hit("GSSimDoorState.panel");
        self.door(index, "panel")
            .map_or(Transform3D::IDENTITY, |d| {
                tf(&d.spec.panel(f, flipped(d, flip)))
            })
    }

    /// `HsDoors.sweeps`: whether a body at [param feet] is where the panel passes.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn sweeps(
        &self,
        index: i64,
        feet: Vector3,
        radius: f64,
        height: f64,
        from: f64,
        to: f64,
        flip: i64,
    ) -> bool {
        crate::calls::hit("GSSimDoorState.sweeps");
        self.door(index, "sweeps").is_some_and(|d| {
            d.spec
                .sweeps(v3(feet), radius, height, from, to, flipped(d, flip))
        })
    }

    /// Every door that moved since it was last posed, put where it is at [param tick]: its node of [param bodies], its body
    /// in the physics server (a node's transform reaches it a frame late) and its panel in [param reach]. Returns how many.
    #[func]
    pub(crate) fn pose(
        &mut self,
        tick: i64,
        bodies: AnyArray,
        reach: Option<Gd<GSSimDoorReach>>,
    ) -> i64 {
        crate::calls::hit("GSSimDoorState.pose");
        due(&mut self.doors, tick, &mut self.due);
        let mut reach = reach;
        let mut server = PhysicsServer3D::singleton();
        for &index in &self.due {
            let index = index as usize;
            let door = &self.doors[index];
            let frame = door.spec.panel(door.swing.fraction(tick), door.swing.flip);
            if let Some(reach) = &mut reach {
                let size = door.spec.size;
                reach.bind_mut().set_panel(
                    index,
                    Panel {
                        frame,
                        inverse: frame.affine_inverse(),
                        size: Vec3::new(size[0] as f32, size[1] as f32, size[2] as f32),
                    },
                );
            }
            let Some(mut body) = bodies
                .get(index)
                .and_then(|body| body.try_to::<Gd<Node3D>>().ok())
            else {
                continue;
            };
            body.set_transform(tf(&frame));
            if !body.is_inside_tree() {
                continue;
            }
            let world = body.get_global_transform().to_variant();
            if let Ok(solid) = body.try_cast::<CollisionObject3D>() {
                server.body_set_state(solid.get_rid(), BodyState::TRANSFORM, &world);
            }
        }
        self.due.len() as i64
    }

    /// [method pose] for [param doors], a script that overrides `fraction` or `_is_posed`: asked for every door, and told
    /// to `_pose` those that are not where they should be.
    #[func(gd_self)]
    fn pose_by(_this: Gd<Self>, doors: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimDoorState.pose_by");
        let mut doors = doors;
        let count = doors
            .call("count", &[])
            .try_to_relaxed::<i64>()
            .unwrap_or(0);
        for index in 0..count {
            let index = index.to_variant();
            let f = doors.call("fraction", &[index.clone(), tick.to_variant()]);
            if !doors
                .call("_is_posed", &[index.clone(), f.clone()])
                .booleanize()
            {
                doors.call("_pose", &[index, f]);
            }
        }
    }

    /// Whether [param door], a door's row, was last posed at [param f] of the way open.
    #[func]
    fn posed_at(&self, door: VarDictionary, f: f64) -> bool {
        crate::calls::hit("GSSimDoorState.posed_at");
        door.get("posed")
            .and_then(|at| at.try_to_relaxed::<f64>().ok())
            .is_some_and(|at| (at - f).abs() < (1e-5 * at.abs()).max(1e-5))
    }

    /// The open swinging door whose panel the walk from [param at] to [param corner] crosses, or
    /// -1. `detour_points` then says how to go round it; the lines are the caller's to check.
    #[func]
    fn detour(&mut self, at: Vector3, corner: Vector3, tick: i64) -> i64 {
        crate::calls::hit("GSSimDoorState.detour");
        let Some(body) = self.checked_body("detour") else {
            return -1;
        };
        let Some(found) = detour(&self.doors, v3(at), v3(corner), tick, &body) else {
            return -1;
        };
        let [first, second] = found.points;
        self.points = [first, second, found.edge, found.reach, found.pinch];
        found.index as i64
    }

    /// The last detour's five points: the two waypoints, the free edge at waist height, and the
    /// ends of the lines from it that must be clear for a body and for a seeker.
    #[func]
    fn detour_points(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimDoorState.detour_points");
        self.points
            .iter()
            .map(|p| Vector3::new(p.x, p.y, p.z))
            .collect()
    }

    /// The nearest open door whose panel is within [param reach] of [param at], or -1.
    #[func]
    fn open_near(&self, at: Vector3, reach: f64, tick: i64) -> i64 {
        crate::calls::hit("GSSimDoorState.open_near");
        self.checked_body("open_near")
            .and_then(|body| open_near(&self.doors, v3(at), reach, tick, &body))
            .map_or(-1, |i| i as i64)
    }
}

impl GSSimDoorState {
    fn door(&self, index: i64, method: &str) -> Option<&Door> {
        let door = usize::try_from(index).ok().and_then(|i| self.doors.get(i));
        if door.is_none() {
            godot_error!(
                "GSSimDoorState.{method}: index {index} outside {} doors",
                self.doors.len()
            );
        }
        door
    }

    fn checked_body(&self, method: &str) -> Option<Body> {
        if self.body.is_none() {
            godot_error!("GSSimDoorState.{method}: asked before set_body");
        }
        self.body
    }
}

fn flipped(door: &Door, flip: i64) -> bool {
    if flip < 0 { door.swing.flip } else { flip == 1 }
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn tf(x: &Xform) -> Transform3D {
    let [a, b, c] = x.rows.map(|r| Vector3::new(r.x, r.y, r.z));
    let o = x.origin;
    Transform3D::new(Basis::from_rows(a, b, c), Vector3::new(o.x, o.y, o.z))
}
