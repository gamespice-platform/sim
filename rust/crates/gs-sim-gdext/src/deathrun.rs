//! `GSSimCoursePose` and `GSSimCourseBots` (`gs_sim_deathrun`): a trap course's nodes placed for a moment, the carry
//! and the wind a tick gives one player, and every stand-in runner of a tick steered in one call.

use crate::traps::{GSSimTraps, index, out, v3};
use godot::classes::physics_server_3d::BodyState;
use godot::classes::{
    CollisionObject3D, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
    PhysicsServer3D,
};
use godot::prelude::*;
use gs_sim_deathrun::{Bots, Button, Point, Posed, Rules, Runner, TrapPose, choose_button};
use gs_sim_math::{Vec3, Xform};
use gs_sim_traps::{Body, Course, Presses};
use std::collections::HashMap;

/// A part of a trap that moves or is switched, and the node it is drawn by.
struct Part {
    part: usize,
    node: Gd<Node3D>,
    moving: bool,
    switched: bool,
}

struct Trap {
    pose: TrapPose,
    parts: Vec<Part>,
    /// The lamp and the button as the game was last told of them.
    drawn: Option<(bool, bool)>,
}

/// What a collider carries a player by.
enum Carrier {
    Mover(usize),
    Part(usize, usize),
}

/// Moves `node`, and its body at once: a static body the engine moves a step late would carry late.
fn place(node: &mut Gd<Node3D>, at: Xform) {
    if !node.is_instance_valid() {
        return;
    }
    let [x, y, z] = at.rows.map(out);
    node.set_transform(Transform3D::new(Basis::from_rows(x, y, z), out(at.origin)));
    if !node.is_inside_tree() {
        return;
    }
    if let Ok(body) = node.clone().try_cast::<CollisionObject3D>() {
        PhysicsServer3D::singleton().body_set_state(
            body.get_rid(),
            BodyState::TRANSFORM,
            &body.get_global_transform().to_variant(),
        );
    }
}

/// The nodes of a course over its table (`GSSimTraps`), which must outlive no rebuild: set up again with the course.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCoursePose {
    table: Option<Gd<GSSimTraps>>,
    traps: Vec<Trap>,
    movers: Vec<(usize, Gd<Node3D>)>,
    carriers: HashMap<i64, Carrier>,
}

#[godot_api]
impl GSSimCoursePose {
    /// Forgets every node and takes [param table], whose traps, parts and movers the later calls number.
    #[func]
    fn setup(&mut self, table: Gd<GSSimTraps>) {
        crate::calls::hit("GSSimCoursePose.setup");
        self.table = Some(table);
        self.traps.clear();
        self.movers.clear();
        self.carriers.clear();
    }

    /// Adds the next trap, in the table's order: seconds until it rests after a press, its button's cooldown and the
    /// seconds its tell flashes (0 for none).
    #[func]
    fn add_trap(&mut self, settle: f64, cooldown: f64, tell: f64) {
        crate::calls::hit("GSSimCoursePose.add_trap");
        self.traps.push(Trap {
            pose: TrapPose::new(settle, cooldown, tell),
            parts: Vec::new(),
            drawn: None,
        });
    }

    /// The node of part [param part] of trap [param trap]: [param moving] places it, [param switched] shows it from
    /// half extension on. False without that trap.
    #[func]
    fn add_part(
        &mut self,
        trap: i64,
        part: i64,
        node: Gd<Node3D>,
        moving: bool,
        switched: bool,
    ) -> bool {
        crate::calls::hit("GSSimCoursePose.add_part");
        let Some(trap) = self.traps.get_mut(index(trap)) else {
            return false;
        };
        trap.parts.push(Part {
            part: index(part),
            node,
            moving,
            switched,
        });
        true
    }

    /// The node of the table's mover [param mover].
    #[func]
    fn add_mover(&mut self, mover: i64, node: Gd<Node3D>) {
        crate::calls::hit("GSSimCoursePose.add_mover");
        self.movers.push((index(mover), node));
    }

    /// Whoever stands on the collider with instance id [param collider] rides part [param item] of trap
    /// [param trap], or mover [param item] when [param trap] is negative.
    #[func]
    fn add_carrier(&mut self, collider: i64, trap: i64, item: i64) {
        crate::calls::hit("GSSimCoursePose.add_carrier");
        let carrier = if trap < 0 {
            Carrier::Mover(index(item))
        } else {
            Carrier::Part(index(trap), index(item))
        };
        self.carriers.insert(collider, carrier);
    }

    /// Places every node for [param seconds] of the round, with [param fired] the press tick of each trap (negative:
    /// none). Pairs of a trap index and its lamp (1) and button (2) flags, for the traps whose flags changed.
    #[func]
    pub(crate) fn pose(
        &mut self,
        seconds: f64,
        fired: PackedInt32Array,
        rate: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimCoursePose.pose");
        let mut changed = PackedInt32Array::new();
        let Some(table) = &self.table else {
            return changed;
        };
        let table = table.bind();
        for (mover, node) in &mut self.movers {
            if let Some(mover) = table.course.movers.get(*mover) {
                place(node, mover.frame(seconds));
            }
        }
        let presses = Presses {
            fired: fired.as_slice(),
            rate,
        };
        for (i, (trap, spec)) in self.traps.iter_mut().zip(&table.course.traps).enumerate() {
            let Some(posed) = trap.pose.at(i, &spec.timing, seconds, presses) else {
                continue;
            };
            let Posed {
                extension,
                running,
                lit,
                ready,
            } = posed;
            for part in &mut trap.parts {
                let Some(spec) = spec.parts.get(part.part) else {
                    continue;
                };
                if part.moving {
                    place(&mut part.node, spec.frame(extension, running));
                }
                if part.switched && part.node.is_instance_valid() {
                    part.node.set_visible(extension >= 0.5);
                }
            }
            if trap.drawn != Some((lit, ready)) {
                trap.drawn = Some((lit, ready));
                changed.push(i as i32);
                changed.push(i32::from(lit) | i32::from(ready) << 1);
            }
        }
        changed
    }

    /// How far what [param ground] is (a collider's instance id) moves a point at [param at] between [param tick] and
    /// the next. Zero for anything that does not move.
    #[func]
    fn carry(
        &self,
        ground: i64,
        at: Vector3,
        tick: i64,
        fired: PackedInt32Array,
        rate: i64,
    ) -> Vector3 {
        crate::calls::hit("GSSimCoursePose.carry");
        let Some(table) = &self.table else {
            return Vector3::ZERO;
        };
        let presses = Presses {
            fired: fired.as_slice(),
            rate,
        };
        out(self.carry_of(&table.bind().course, ground, v3(at), tick, presses))
    }

    /// Where a player with its feet at [param at] is once what it stands on ([param ground], a collider's instance
    /// id, or 0) and the wind have moved it for [param tick].
    #[func]
    pub(crate) fn moved(
        &self,
        ground: i64,
        at: Vector3,
        crouched: bool,
        tick: i64,
        fired: PackedInt32Array,
        rate: i64,
    ) -> Vector3 {
        crate::calls::hit("GSSimCoursePose.moved");
        let Some(table) = &self.table else {
            return at;
        };
        let table = table.bind();
        let presses = Presses {
            fired: fired.as_slice(),
            rate,
        };
        let mut feet = v3(at);
        let still = Vec3::default();
        let carry = self.carry_of(&table.course, ground, feet, tick, presses);
        if carry != still {
            feet = feet + carry;
        }
        let wind = table.course.push(Body { feet, crouched }, tick, presses);
        if wind != still {
            feet = feet + wind;
        }
        out(feet)
    }
}

impl GSSimCoursePose {
    fn carry_of(
        &self,
        course: &Course,
        ground: i64,
        at: Vec3,
        tick: i64,
        presses: Presses,
    ) -> Vec3 {
        match self.carriers.get(&ground) {
            Some(Carrier::Mover(mover)) => course.carry_mover(*mover, at, tick, presses.rate),
            Some(Carrier::Part(trap, part)) => course.carry_part(*trap, *part, at, tick, presses),
            None => Vec3::default(),
        }
    }
}

const WALK: i64 = 1;
const CROUCH: i64 = 2;
const JUMP: i64 = 4;
const TAKE_OFF: i64 = 8;

/// The stand-in runners of a course.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCourseBots {
    bots: Bots,
    #[init(val = PhysicsRayQueryParameters3D::new_gd())]
    ray: Gd<PhysicsRayQueryParameters3D>,
}

#[godot_api]
impl GSSimCourseBots {
    /// Forgets the route and every runner.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimCourseBots.clear");
        self.bots = Bots::default();
    }

    /// Adds the next point of the route: [param flags] is walk 1, crouch 2, a landing to jump to 4.
    #[func]
    fn add_point(&mut self, at: Vector3, reach: f64, flags: i64) {
        crate::calls::hit("GSSimCourseBots.add_point");
        self.bots.route.push(Point {
            at: v3(at),
            reach,
            walk: flags & WALK != 0,
            crouch: flags & CROUCH != 0,
            jump: flags & JUMP != 0,
        });
    }

    /// Forgets what runner [param id] remembers.
    #[func]
    fn forget(&mut self, id: i64) {
        crate::calls::hit("GSSimCourseBots.forget");
        self.bots.forget(id);
    }

    /// Steers every runner one tick. The arrays are one entry a runner: its id, feet, velocity, whether it is
    /// grounded and the route point it is heading for. [param clock] is the tick and the tick rate, [param rules]
    /// run speed, gravity, jump height and air acceleration; floors are asked of [param space] on [param mask], and
    /// without a space there is floor everywhere. Four numbers a runner: yaw in degrees, forward, flags (walk 1,
    /// crouch 2, jump 4, at a take-off 8) and the point it heads for next. Empty when the arrays or the rules do not
    /// match, or without a route.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn steer(
        &mut self,
        ids: PackedInt64Array,
        at: PackedVector3Array,
        velocity: PackedVector3Array,
        grounded: PackedByteArray,
        goals: PackedInt32Array,
        clock: Vector2i,
        rules: PackedFloat64Array,
        mask: i64,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimCourseBots.steer");
        let mut steps = PackedFloat64Array::new();
        let &[run_speed, gravity, jump_height, air_accelerate] = rules.as_slice() else {
            return steps;
        };
        let count = ids.len();
        if [at.len(), velocity.len(), grounded.len(), goals.len()] != [count; 4] {
            return steps;
        }
        let rules = Rules {
            tick: i64::from(clock.x),
            tick_rate: i64::from(clock.y),
            run_speed,
            gravity,
            jump_height,
            air_accelerate,
        };
        self.ray.set_collision_mask(mask as u32);
        let mut space = space;
        let ray = &mut self.ray;
        let mut floor = |point: Vec3| {
            let Some(space) = space.as_mut() else {
                return true;
            };
            ray.set_from(out(point + Vec3::new(0.0, 0.5, 0.0)));
            ray.set_to(out(point + Vec3::new(0.0, -1.5, 0.0)));
            !space.intersect_ray(&*ray).is_empty()
        };
        for i in 0..count {
            let runner = Runner {
                id: ids[i],
                at: v3(at[i]),
                velocity: v3(velocity[i]),
                grounded: grounded[i] != 0,
                goal: i64::from(goals[i]),
            };
            let Some(step) = self.bots.steer(&runner, &rules, &mut floor) else {
                return PackedFloat64Array::new();
            };
            let mut flags = 0;
            for (on, flag) in [
                (step.walk, WALK),
                (step.crouch, CROUCH),
                (step.unstick, JUMP),
                (step.take_off, TAKE_OFF),
            ] {
                if on {
                    flags |= flag;
                }
            }
            for value in [step.yaw, step.forward, flags as f64, step.goal as f64] {
                steps.push(value);
            }
        }
        steps
    }

    /// The trap of [param table] a stand-in activator should press for [param runners] (their feet) on the route of
    /// [param route] (the same table or another), or -1. [param traps] are the ones it can press and [param arrive] the seconds until it is at each one's button.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn choose_trap(
        &self,
        table: Gd<GSSimTraps>,
        route: Gd<GSSimTraps>,
        traps: PackedInt32Array,
        arrive: PackedFloat64Array,
        runners: PackedVector3Array,
        run_speed: f64,
    ) -> i64 {
        crate::calls::hit("GSSimCourseBots.choose_trap");
        let table = table.bind();
        let course = &table.course;
        let route = route.bind();
        let route = &route.course;
        let buttons: Vec<Button> = traps
            .as_slice()
            .iter()
            .zip(arrive.as_slice())
            .filter_map(|(&trap, &arrive)| {
                let (from, size) = course.traps.get(index(i64::from(trap)))?.zone;
                let centre = from + size.scale(0.5);
                Some(Button {
                    trap,
                    centre,
                    from_z: from.z,
                    along: route.progress(centre),
                    arrive,
                })
            })
            .collect();
        let runners: Vec<(Vec3, i32)> = runners
            .as_slice()
            .iter()
            .map(|at| (v3(*at), route.progress(v3(*at))))
            .collect();
        i64::from(choose_button(&buttons, &runners, run_speed))
    }
}
