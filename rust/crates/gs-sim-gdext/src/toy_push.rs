//! `GSSimToyPush`: people walking into the toys of a gs-props `GSPropBodyBox`, one person or the whole roster a call
//! (`gs_sim_present::shoves`). It pushes the loose toys itself and names the ones whose own script has to.

use crate::ribbons::v;
use godot::classes::RigidBody3D;
use godot::prelude::*;
use gs_sim_grid2d::cell_of;
use gs_sim_math::Vec3;
use gs_sim_present::shoves::{Person, impulse};

/// A loose toy pushed here.
pub(crate) const LOOSE: u8 = 1;
/// A toy whose own script takes the push.
pub(crate) const SCRIPTED: u8 = 2;
/// A toy that takes a person's weight.
pub(crate) const BEARS: u8 = 4;
/// A ball light enough to be kicked off the floor.
pub(crate) const LIGHT: u8 = 8;
/// A toy on a hinge, moved by its angle and never asleep.
pub(crate) const DRIVEN: u8 = 16;
/// How many numbers `rests` has a toy.
const REST_FIELDS: usize = 7;

pub(crate) struct Toy {
    pub(crate) node: Gd<Node3D>,
    pub(crate) body: Option<Gd<RigidBody3D>>,
    pub(crate) kind: u8,
    pub(crate) radius: f64,
    /// How far over its middle a push lands (a pin tips).
    tip: f64,
    /// The cells its node and its body were in at the last `refresh`.
    cells: Option<[(i64, i64); 2]>,
    /// Where the script found it at rest for good.
    settled: Option<Vector3>,
    /// Where it was this tick.
    pub(crate) at: Vector3,
    pub(crate) rest: Rest,
}

/// What the box's tick remembers of a toy: `GSPropBodyBox`'s `_calm` and `_rested`, and the toy's `still_for`.
#[derive(Clone, Copy, Default)]
pub(crate) struct Rest {
    /// Seconds it has been nearly still, for being at rest somewhere and for being put to sleep.
    pub(crate) calm: f64,
    still_for: f64,
    pub(crate) rested: Option<Vector3>,
    /// The height it was placed at.
    pub(crate) home_y: f64,
}

/// When the box's tick loses a toy and when it puts one to sleep.
pub(crate) struct Bounds {
    pub(crate) delta: f64,
    pub(crate) kill_y: f64,
    pub(crate) fall_limit: f64,
    pub(crate) sleep_after: f64,
}

impl Toy {
    pub(crate) fn new(
        node: Gd<Node3D>,
        body: Gd<RigidBody3D>,
        kind: u8,
        radius: f64,
        tip: f64,
        rest: Rest,
    ) -> Self {
        Self {
            node,
            body: Some(body),
            kind,
            radius,
            tip,
            cells: None,
            settled: None,
            at: Vector3::ZERO,
            rest,
        }
    }

    /// Notes the cells of `size` metres it is in now.
    pub(crate) fn look(&mut self, size: f64) {
        self.cells = self.live_body().map(|body| {
            [
                cell(v(self.node.get_global_position()), size),
                cell(v(body.get_global_position()), size),
            ]
        });
    }

    /// The script's `_settled`, for a body that sleeps.
    pub(crate) fn is_settled(&self, kill_y: f64) -> bool {
        self.kind & DRIVEN == 0
            && self.rest.calm >= 0.3
            && f64::from(self.at.y) >= kill_y
            && self.rest.rested == Some(self.at)
    }

    /// Whether the script's `_lost` would lose it where it is.
    pub(crate) fn is_lost(&self, bounds: &Bounds) -> bool {
        let y = f64::from(self.at.y);
        let floor = self
            .rest
            .rested
            .map_or(self.rest.home_y, |at| f64::from(at.y));
        y < bounds.kill_y
            || !self.at.is_finite()
            || (bounds.fall_limit > 0.0 && y < floor - bounds.fall_limit)
    }

    /// The script's tick of a toy that is not lost: its rest, then its sleep. True when it is awake after it.
    pub(crate) fn tend(&mut self, bounds: &Bounds) -> bool {
        let Some(mut body) = self.live_body().cloned() else {
            return false;
        };
        let speed = f64::from(body.get_linear_velocity().length_squared());
        self.rest.calm = if speed < 0.04 {
            self.rest.calm + bounds.delta
        } else {
            0.0
        };
        if self.rest.calm >= 0.3 {
            self.rest.rested = Some(self.at);
        }
        if self.kind & DRIVEN != 0 || body.is_freeze_enabled() || body.is_sleeping() {
            return false;
        }
        if bounds.sleep_after <= 0.0 {
            return true;
        }
        let still =
            speed < 0.0025 && f64::from(body.get_angular_velocity().length_squared()) < 0.01;
        self.rest.still_for = if still {
            self.rest.still_for + bounds.delta
        } else {
            0.0
        };
        if self.rest.still_for < bounds.sleep_after {
            return true;
        }
        self.rest.still_for = 0.0;
        body.set_linear_velocity(Vector3::ZERO);
        body.set_angular_velocity(Vector3::ZERO);
        body.set_sleeping(true);
        false
    }

    /// Its moving part, while both it and the toy are still there.
    pub(crate) fn live_body(&self) -> Option<&Gd<RigidBody3D>> {
        self.body
            .as_ref()
            .filter(|b| b.is_instance_valid() && self.node.is_instance_valid())
    }

    pub(crate) fn around(&self, (cx, cz): (i64, i64)) -> bool {
        self.cells.is_some_and(|cells| {
            cells
                .iter()
                .any(|&(x, z)| (x - cx).abs() <= 1 && (z - cz).abs() <= 1)
        })
    }

    /// The script's `GSPropBody.push_from`, prefilter included.
    pub(crate) fn push(&self, person: &Person, scale: f64) -> bool {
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

pub(crate) fn cell(at: Vec3, size: f64) -> (i64, i64) {
    (cell_of(at.x, size), cell_of(at.z, size))
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimToyPush {
    toys: Vec<Option<Toy>>,
    #[init(val = 8.0)]
    cell: f64,
    pushes: i64,
    /// Scratch of `tend`: the toys it has something to do for.
    busy: Vec<usize>,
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
                    at: Vector3::ZERO,
                    rest: Rest::default(),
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
            toy.look(size);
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

    /// `bearing` for everybody who stands: the toy, then the person, for each toy near a foot.
    #[func]
    fn bearing_all(&self, feet: PackedVector3Array) -> PackedInt32Array {
        crate::calls::hit("GSSimToyPush.bearing_all");
        let mut out: Vec<i32> = Vec::new();
        for (who, at) in feet.as_slice().iter().enumerate() {
            for toy in self.bearing(*at).as_slice() {
                out.extend([*toy, who as i32]);
            }
        }
        PackedInt32Array::from(out)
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

    /// The box's whole tick for its toys: who lies still where, who goes to sleep. The toys awake after it, by index;
    /// or only `-1`, and nothing done, when the box is about to lose one, which its script does.
    #[func]
    fn tend(
        &mut self,
        delta: f64,
        kill_y: f64,
        fall_limit: f64,
        sleep_after: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimToyPush.tend");
        let bounds = Bounds {
            delta,
            kill_y,
            fall_limit,
            sleep_after,
        };
        self.busy.clear();
        for (i, slot) in self.toys.iter_mut().enumerate() {
            let Some(toy) = slot else { continue };
            let Some(body) = toy.live_body() else {
                continue;
            };
            let sleeps = body.is_sleeping();
            let at = body.get_global_position();
            toy.at = at;
            if sleeps && toy.is_settled(kill_y) {
                continue;
            }
            if toy.is_lost(&bounds) {
                return PackedInt32Array::from([-1]);
            }
            self.busy.push(i);
        }
        let mut awake = PackedInt32Array::new();
        for &i in &self.busy {
            if self.toys[i].as_mut().is_some_and(|t| t.tend(&bounds)) {
                awake.push(i as i32);
            }
        }
        awake
    }

    /// What [method tend] remembers, seven numbers a toy: seconds calm, whether it has rested, where (x, y, z), seconds
    /// still, and the height it was placed at.
    #[func]
    fn rests(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimToyPush.rests");
        let mut out = Vec::with_capacity(self.toys.len() * REST_FIELDS);
        for toy in &self.toys {
            let rest = toy.as_ref().map(|t| t.rest).unwrap_or_default();
            let at = rest.rested.unwrap_or(Vector3::ZERO);
            out.extend([
                rest.calm,
                f64::from(u8::from(rest.rested.is_some())),
                f64::from(at.x),
                f64::from(at.y),
                f64::from(at.z),
                rest.still_for,
                rest.home_y,
            ]);
        }
        out.into()
    }

    /// Takes what [method rests] gives.
    #[func]
    fn set_rests(&mut self, all: PackedFloat64Array) {
        crate::calls::hit("GSSimToyPush.set_rests");
        for (slot, row) in self
            .toys
            .iter_mut()
            .zip(all.as_slice().as_chunks::<REST_FIELDS>().0)
        {
            let (Some(toy), &[calm, has, x, y, z, still_for, home_y]) = (slot, row) else {
                continue;
            };
            toy.rest = Rest {
                calm,
                still_for,
                rested: (has > 0.0).then(|| Vector3::new(x as f32, y as f32, z as f32)),
                home_y,
            };
        }
    }

    /// Whether toy [param index] has lain still anywhere.
    #[func]
    fn rested_at(&self, index: i64) -> bool {
        crate::calls::hit("GSSimToyPush.rested_at");
        usize::try_from(index)
            .ok()
            .and_then(|i| self.toys.get(i))
            .is_some_and(|t| t.as_ref().is_some_and(|t| t.rest.rested.is_some()))
    }

    /// Pushes given here since the table was made.
    #[func]
    fn pushes(&self) -> i64 {
        crate::calls::hit("GSSimToyPush.pushes");
        self.pushes
    }
}
