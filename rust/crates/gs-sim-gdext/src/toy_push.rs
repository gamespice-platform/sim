//! `GSSimToyPush`: people walking into the toys of a gs-props `GSPropBodyBox`, one person or the whole roster a call
//! (`gs_sim_present::shoves`). It pushes the loose toys itself and names the ones whose own script has to.

use crate::ribbons::v;
use godot::classes::RigidBody3D;
use godot::prelude::*;
use gs_sim_grid2d::cell_of;
use gs_sim_math::Vec3;
use gs_sim_present::shoves::{Person, impulse};

/// A loose toy pushed here.
const LOOSE: u8 = 1;
/// A toy whose own script takes the push.
const SCRIPTED: u8 = 2;
/// A toy that takes a person's weight.
const BEARS: u8 = 4;
/// A ball light enough to be kicked off the floor.
const LIGHT: u8 = 8;

struct Toy {
    node: Gd<Node3D>,
    body: Option<Gd<RigidBody3D>>,
    kind: u8,
    radius: f64,
    /// How far over its middle a push lands (a pin tips).
    tip: f64,
    /// The cells its node and its body were in at the last `refresh`.
    cells: Option<[(i64, i64); 2]>,
    /// Where the script found it at rest for good.
    settled: Option<Vector3>,
}

impl Toy {
    /// Its moving part, while both it and the toy are still there.
    fn live_body(&self) -> Option<&Gd<RigidBody3D>> {
        self.body
            .as_ref()
            .filter(|b| b.is_instance_valid() && self.node.is_instance_valid())
    }

    fn around(&self, (cx, cz): (i64, i64)) -> bool {
        self.cells.is_some_and(|cells| {
            cells
                .iter()
                .any(|&(x, z)| (x - cx).abs() <= 1 && (z - cz).abs() <= 1)
        })
    }

    /// The script's `GSPropBody.push_from`, prefilter included.
    fn push(&self, person: &Person, scale: f64) -> bool {
        let Some(body) = self.live_body() else {
            return false;
        };
        let centre = v(body.get_global_position());
        if !person.near(centre, self.radius)
            && !person.near(v(self.node.get_global_position()), self.radius)
        {
            return false;
        }
        let Some((n, want)) = person.meet(centre, self.radius, scale) else {
            return false;
        };
        let have = v(body.get_linear_velocity());
        let mass = f64::from(body.get_mass());
        let Some(push) = impulse(n, want, have, mass, self.kind & LIGHT != 0) else {
            return false;
        };
        let mut body = body.clone();
        if body.is_sleeping() {
            body.set_sleeping(false);
        }
        body.apply_impulse_ex(Vector3::new(push.x, push.y, push.z))
            .position(Vector3::new(0.0, self.tip as f32, 0.0))
            .done();
        true
    }
}

fn cell(at: Vec3, size: f64) -> (i64, i64) {
    (cell_of(at.x, size), cell_of(at.z, size))
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimToyPush {
    toys: Vec<Option<Toy>>,
    #[init(val = 8.0)]
    cell: f64,
    pushes: i64,
}

impl GSSimToyPush {
    /// Pushes what `person` walks into; `found` gets each pushed toy's index, or `-1 - index` for one whose script
    /// is to be asked.
    fn walk(&mut self, person: &Person, scale: f64, mut found: impl FnMut(i32)) {
        let here = cell(person.feet, self.cell);
        for (i, toy) in self.toys.iter().enumerate() {
            let Some(toy) = toy else { continue };
            if toy.kind & (LOOSE | SCRIPTED) == 0 || !toy.around(here) {
                continue;
            }
            if toy.kind & SCRIPTED != 0 {
                found(-1 - i as i32);
            } else if toy.push(person, scale) {
                self.pushes += 1;
                found(i as i32);
            }
        }
    }
}

#[godot_api]
impl GSSimToyPush {
    /// The box's toys, by index: the toy (null for a freed one), its moving part (null for none), its kind bits, its
    /// radius and how far over its middle a push lands. Call [method refresh] before asking about anybody.
    #[func]
    fn load(
        &mut self,
        nodes: VarArray,
        bodies: VarArray,
        kinds: PackedByteArray,
        radii: PackedFloat64Array,
        tips: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimToyPush.load");
        self.toys = nodes
            .iter_shared()
            .enumerate()
            .map(|(i, node)| {
                Some(Toy {
                    node: node.try_to().ok()?,
                    body: bodies.get(i).and_then(|b| b.try_to().ok()),
                    kind: kinds.get(i).unwrap_or_default(),
                    radius: radii.get(i).unwrap_or_default(),
                    tip: tips.get(i).unwrap_or_default(),
                    cells: None,
                    settled: None,
                })
            })
            .collect();
    }

    /// Looks at where every toy is now. Once a tick, before the people.
    #[func]
    fn refresh(&mut self) {
        crate::calls::hit("GSSimToyPush.refresh");
        let mut size = 8.0;
        for slot in &mut self.toys {
            if slot.as_ref().is_some_and(|t| !t.node.is_instance_valid()) {
                *slot = None;
            }
            if let Some(toy) = slot {
                size = gs_sim_math::maxf(size, 4.0 + toy.radius);
            }
        }
        self.cell = size;
        for toy in self.toys.iter_mut().flatten() {
            toy.cells = toy.live_body().map(|body| {
                [
                    cell(v(toy.node.get_global_position()), size),
                    cell(v(body.get_global_position()), size),
                ]
            });
        }
    }

    /// One person's capsule this tick. The toys it reached, by index: pushed, or `-1 - index` for one whose script
    /// the caller asks.
    #[func]
    fn push(
        &mut self,
        feet: Vector3,
        velocity: Vector3,
        radius: f64,
        height: f64,
        scale: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimToyPush.push");
        let person = Person {
            feet: v(feet),
            velocity: v(velocity),
            radius,
            height,
        };
        let mut out = PackedInt32Array::new();
        self.walk(&person, scale, |toy| out.push(toy));
        out
    }

    /// [method push] for everybody, in order: two numbers a toy reached, the toy as [method push] names it and the
    /// person. A single radius or height is everybody's.
    #[func]
    fn push_all(
        &mut self,
        feet: PackedVector3Array,
        velocities: PackedVector3Array,
        radii: PackedFloat64Array,
        heights: PackedFloat64Array,
        scale: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimToyPush.push_all");
        let (radii, heights) = (radii.as_slice(), heights.as_slice());
        let of = |all: &[f64], i: usize| all.get(i).or(all.last()).copied();
        let mut out = PackedInt32Array::new();
        for (i, (&at, &velocity)) in feet
            .as_slice()
            .iter()
            .zip(velocities.as_slice())
            .enumerate()
        {
            let (Some(radius), Some(height)) = (of(radii, i), of(heights, i)) else {
                break;
            };
            let person = Person {
                feet: v(at),
                velocity: v(velocity),
                radius,
                height,
            };
            self.walk(&person, scale, |toy| {
                out.push(toy);
                out.push(i as i32);
            });
        }
        out
    }

    /// The toys round [param feet] that take a person's weight.
    #[func]
    fn bearing(&self, feet: Vector3) -> PackedInt32Array {
        crate::calls::hit("GSSimToyPush.bearing");
        let here = cell(v(feet), self.cell);
        self.toys
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.as_ref()
                    .is_some_and(|t| t.kind & BEARS != 0 && t.around(here))
            })
            .map(|(i, _)| i as i32)
            .collect()
    }

    /// The toys the box's tick has something to do for: all but those asleep where [method settle] left them, over
    /// [param kill_y].
    #[func]
    fn stirring(&mut self, kill_y: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimToyPush.stirring");
        let mut out = PackedInt32Array::new();
        for (i, slot) in self.toys.iter_mut().enumerate() {
            let Some(toy) = slot else { continue };
            let Some(body) = toy.live_body() else {
                continue;
            };
            if body.is_sleeping() {
                let at = body.get_global_position();
                if toy.settled == Some(at) && f64::from(at.y) >= kill_y {
                    continue;
                }
            } else {
                toy.settled = None;
            }
            out.push(i as i32);
        }
        out
    }

    /// Toy [param index] sleeps at [param at] and has nothing left to do there.
    #[func]
    fn settle(&mut self, index: i64, at: Vector3) {
        crate::calls::hit("GSSimToyPush.settle");
        let toy = usize::try_from(index)
            .ok()
            .and_then(|i| self.toys.get_mut(i));
        if let Some(Some(toy)) = toy {
            toy.settled = Some(at);
        }
    }

    /// Every toy is looked at again, wherever it sleeps.
    #[func]
    fn unsettle(&mut self) {
        crate::calls::hit("GSSimToyPush.unsettle");
        for toy in self.toys.iter_mut().flatten() {
            toy.settled = None;
        }
    }

    /// Pushes given here since the table was made.
    #[func]
    fn pushes(&self) -> i64 {
        crate::calls::hit("GSSimToyPush.pushes");
        self.pushes
    }
}
