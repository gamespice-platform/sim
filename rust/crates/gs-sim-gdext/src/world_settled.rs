//! `GSSimWorldSettled`: the held guns with nothing to animate. A gun fc-weapons' `AwWorldModel` found at rest
//! hands its frame over here; this class owns the list, the wall-probe clocks and the loop, and names the guns
//! whose script has to run again. Presentation only: it never feeds the simulation.

use crate::figure_direct;
use crate::gun_wall::Tools;
use crate::world_hold::{gv, v3, xf};
use crate::world_wall_probe::Probe;
use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_hold::{Reload, reachable, support_point};
use gs_sim_math::Vec3 as V3;

/// `AwWorldModel.WALL_PROBE_EVERY`.
const PROBE_EVERY: f64 = 0.05;
/// `REACH_STRETCH` and `REACH_MARGIN` of `aw_world_model_carry.gd`.
const STRETCH: f64 = 1.25;
const MARGIN: f64 = 0.93;
/// What [method GSSimWorldSettled.step] gives as the clock of a gun to hand back to its script.
const WAKE: f64 = -1.0;

/// The support arm of the person holding the gun.
pub(crate) struct Arm {
    pub skeleton: InstanceId,
    pub shoulder: i32,
    pub rest: f64,
}

impl Arm {
    /// [param at] pulled in to what the arm reaches from [param hand]; none when the body was swapped under the
    /// gun, for the script to measure the new arm.
    pub fn reachable(&self, at: V3, hand: V3) -> Option<V3> {
        let sk = node::<Skeleton3D>(self.skeleton)?;
        if !sk.is_inside_tree() || sk.is_queued_for_deletion() {
            return None;
        }
        let world = sk.get_global_transform();
        let reach = self.rest * STRETCH * MARGIN * world.basis.get_scale().x as f64;
        let shoulder = xf(world).xform(v3(sk.get_bone_global_pose(self.shoulder).origin));
        Some(reachable(at, hand, shoulder, reach))
    }
}

struct Slot {
    model: InstanceId,
    holder: InstanceId,
    weapon: InstanceId,
    /// Told the support point every frame; none for a gun held in one hand.
    person: Option<InstanceId>,
    arm: Option<Arm>,
    support_local: V3,
    wall: bool,
    clock: f64,
    probe: Option<Probe>,
    on: bool,
}

enum Frame {
    Quiet,
    Wake,
    Probe,
}

pub(crate) fn node<T: GodotClass + Inherits<Object>>(id: InstanceId) -> Option<Gd<T>> {
    Gd::<T>::try_from_instance_id(id).ok()
}

impl Slot {
    /// One frame of a gun at rest: what `_tick` does once every animation is over.
    fn step(&mut self, delta: f64, grip: &StringName) -> Frame {
        if !self.on {
            return Frame::Quiet;
        }
        let Some(model) = node::<Node3D>(self.model) else {
            return Frame::Quiet;
        };
        if !model.is_inside_tree() || !model.can_process() {
            return Frame::Quiet;
        }
        let (Some(holder), Some(weapon)) =
            (node::<Node3D>(self.holder), node::<Node3D>(self.weapon))
        else {
            return Frame::Wake;
        };
        if !model.is_visible() || !weapon.is_visible() {
            return Frame::Wake;
        }
        if let Some(id) = self.person {
            let Some(mut person) = node::<Object>(id) else {
                return Frame::Wake;
            };
            let held = xf(holder.get_global_transform());
            let mut at = support_point(&held, self.support_local, Reload::default(), &[]);
            if let Some(arm) = &self.arm {
                let Some(near) = arm.reachable(at, held.origin) else {
                    return Frame::Wake;
                };
                at = near;
            }
            figure_direct::grip(&mut person, gv(at), grip);
        }
        self.clock += delta;
        if self.wall && self.clock >= PROBE_EVERY {
            Frame::Probe
        } else {
            Frame::Quiet
        }
    }
}

/// Every held gun at rest, in one call a frame. `aw_world_ticks.gd` opens a slot when a gun settles and closes
/// it when anything about the gun changes; [method step] sends each support hand its point, runs the wall-probe
/// clocks and gives back the guns that need their script.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimWorldSettled {
    slots: Vec<Option<Slot>>,
    grip: StringName,
    tools: Option<Tools>,
}

#[godot_api]
impl IRefCounted for GSSimWorldSettled {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            slots: Vec::new(),
            grip: StringName::from("set_support_grip"),
            tools: None,
        }
    }
}

#[godot_api]
impl GSSimWorldSettled {
    /// A slot for [param model] at rest; a closed slot is reused. [param person] is told the support point
    /// ([param support_local] in the holder's space) every frame, null for a one-handed gun. [param wall] runs
    /// the wall-probe clock from [param clock].
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn open(
        &mut self,
        model: Gd<Node3D>,
        holder: Gd<Node3D>,
        weapon: Gd<Node3D>,
        person: Option<Gd<Object>>,
        support_local: Vector3,
        wall: bool,
        clock: f64,
    ) -> i64 {
        crate::calls::hit("GSSimWorldSettled.open");
        let slot = Slot {
            model: model.instance_id(),
            holder: holder.instance_id(),
            weapon: weapon.instance_id(),
            person: person.map(|p| p.instance_id()),
            arm: None,
            support_local: v3(support_local),
            wall,
            clock,
            probe: None,
            on: true,
        };
        if let Some(i) = self.slots.iter().position(Option::is_none) {
            self.slots[i] = Some(slot);
            return i as i64;
        }
        self.slots.push(Some(slot));
        (self.slots.len() - 1) as i64
    }

    /// The support arm [param slot]'s point must stay within: the skeleton, its shoulder bone and the arm's
    /// rest length (`_arm_rest`). Without it the point is sent as it is.
    #[func]
    fn set_arm(&mut self, slot: i64, skeleton: Gd<Skeleton3D>, shoulder: i64, rest: f64) {
        crate::calls::hit("GSSimWorldSettled.set_arm");
        if let Some(Some(s)) = self.slots.get_mut(slot as usize) {
            s.arm = Some(Arm {
                skeleton: skeleton.instance_id(),
                shoulder: shoulder as i32,
                rest,
            });
        }
    }

    /// Answers [param slot]'s wall probes here (`AwWorldModel._probe_wall`): a ray along [param facing]'s forward past
    /// [param carrier] and any character, for the layers of [param mask]. [param muzzle] is in the weapon's space.
    /// [method step] then names the gun only when a wall is in its way.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn set_wall_probe(
        &mut self,
        slot: i64,
        facing: Gd<Node3D>,
        carrier: Rid,
        mask: i64,
        max_pull: f64,
        muzzle: Vector3,
    ) {
        crate::calls::hit("GSSimWorldSettled.set_wall_probe");
        if let Some(s) = self.slots.get_mut(slot as usize).and_then(Option::as_mut) {
            s.probe = Some(Probe::new(&facing, carrier, mask, max_pull, muzzle));
        }
    }

    /// Whether [param slot]'s frames run (`AwWorldModel.set_ticking`); a stopped one stands still.
    #[func]
    fn set_on(&mut self, slot: i64, on: bool) {
        crate::calls::hit("GSSimWorldSettled.set_on");
        if let Some(Some(s)) = self.slots.get_mut(slot as usize) {
            s.on = on;
        }
    }

    /// Frees [param slot] and gives back its wall-probe clock.
    #[func]
    fn close(&mut self, slot: i64) -> f64 {
        crate::calls::hit("GSSimWorldSettled.close");
        self.slots
            .get_mut(slot as usize)
            .and_then(Option::take)
            .map_or(0.0, |s| s.clock)
    }

    /// How many slots are open. For a suite.
    #[func]
    fn open_count(&self) -> i64 {
        crate::calls::hit("GSSimWorldSettled.open_count");
        self.slots.iter().filter(|s| s.is_some()).count() as i64
    }

    /// One frame of every slot. Gives `slot, clock` pairs for the guns the script must see: a clock below zero
    /// for one to wake before its frame (hidden, or a part of it is gone), else the seconds since its last wall
    /// probe, which is due; its clock starts again from zero.
    #[func]
    fn step(&mut self, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorldSettled.step");
        let mut out: Vec<f64> = Vec::new();
        let Self { slots, grip, tools } = self;
        for (i, entry) in slots.iter_mut().enumerate() {
            let Some(s) = entry else { continue };
            match s.step(delta, grip) {
                Frame::Quiet => {}
                Frame::Wake => out.extend([i as f64, WAKE]),
                Frame::Probe => {
                    let clock = std::mem::take(&mut s.clock);
                    let (holder, weapon) = (s.holder, s.weapon);
                    let open = s
                        .probe
                        .as_mut()
                        .and_then(|p| p.ask(tools, holder, weapon, clock, 0.0));
                    if open != Some(0.0) {
                        out.extend([i as f64, clock]);
                    }
                }
            }
        }
        PackedFloat64Array::from(out)
    }
}
