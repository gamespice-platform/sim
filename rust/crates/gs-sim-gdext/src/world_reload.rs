//! `GSSimWorldReload`: every third-person gun being reloaded, played by its own composed sequence
//! (fc-weapons' `AwReloadSequence` in the holder's space). The script composes it and hands the nodes over as the
//! reload starts; one `step` a frame then places the support hand, the carried parts, the gun's own magazine, the
//! feed cover and the drum. Presentation only: it never feeds the simulation.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_hold::reload_seq::watched_share;

use crate::reload_seq::GSSimReloadSequence;
use crate::world_hold::{gt, gv, xf};
use crate::world_settled::{Arm, node};

/// The gun's own magazine node: its seated transform, and its rest about its middle for a hand to carry it by.
struct OwnMagazine {
    node: InstanceId,
    seated: Transform3D,
    carried: Transform3D,
}

/// A feed cover off its seat, and the optic mount bolted to it (`aw_feed_cover.gd`).
struct Cover {
    node: InstanceId,
    pivot: Vector3,
    /// Radians fully open.
    open: f32,
    /// The mount, where it stands with the cover shut, and the cover's parent in the mount's space.
    optic: Option<(InstanceId, Transform3D, Transform3D)>,
}

struct Drum {
    node: InstanceId,
    rest: Transform3D,
    pivot: Vector3,
    /// The line it turns about: along the bore, or across the gun for barrels that break open.
    axis: Vector3,
}

struct Slot {
    model: InstanceId,
    holder: InstanceId,
    person: Option<InstanceId>,
    sequence: Gd<GSSimReloadSequence>,
    /// A node per track, none for a track the gun's own magazine plays.
    parts: Vec<Option<InstanceId>>,
    own: Option<OwnMagazine>,
    cover: Option<Cover>,
    drum: Option<Drum>,
    arm: Option<Arm>,
    size: f64,
    time: f64,
    period: f64,
    /// The sequence is one round, played again for each.
    per_round: bool,
}

impl Slot {
    /// One frame; false when the gun or its holder is gone. A support hand to place goes in `grips`.
    fn step(&mut self, delta: f64, grips: &mut Vec<(Gd<Object>, Vector3)>) -> bool {
        let (Some(model), Some(holder)) = (node::<Node3D>(self.model), node::<Node3D>(self.holder))
        else {
            return false;
        };
        self.time += delta;
        if !model.is_inside_tree() || !model.is_visible_in_tree() {
            return true;
        }
        let f = watched_share(self.time, self.period, self.per_round);
        let bound = self.sequence.bind();
        let seq = bound.sequence();

        if let Some(person) = self.person.and_then(node::<Object>) {
            let held = xf(holder.get_global_transform());
            let mut at = held.xform(seq.left_hand(f));
            if let Some(near) = self.arm.as_ref().and_then(|a| a.reachable(at, held.origin)) {
                at = near;
            }
            grips.push((person, gv(at)));
        }

        let seat = self.own.as_ref().map(|own| xf(own.carried));
        let placed = seq.placed(f, &xf(Transform3D::IDENTITY), self.size, seat.as_ref());
        let mut own_moves = false;
        for (k, at) in placed.into_iter().enumerate() {
            let at = at.map(gt).filter(|t| t.origin.is_finite());
            match self.parts.get(k).copied().flatten() {
                Some(id) => {
                    let Some(mut part) = node::<Node3D>(id) else {
                        continue;
                    };
                    if let Some(t) = at {
                        part.set_transform(t);
                    }
                    part.set_visible(at.is_some());
                }
                None => {
                    let (Some(own), Some(t)) = (&self.own, at) else {
                        continue;
                    };
                    if let Some(mut mag) = node::<Node3D>(own.node) {
                        mag.set_global_transform(holder.get_global_transform() * t);
                        mag.set_visible(true);
                        own_moves = true;
                    }
                }
            }
        }
        if let Some(own) = &self.own
            && !own_moves
            && let Some(mut mag) = node::<Node3D>(own.node)
        {
            // In its well until the hand pulls it, out of sight while the hand fetches the next.
            mag.set_transform(own.seated);
            mag.set_visible(!seq.own_magazine_out(f));
        }

        if let Some(cover) = &self.cover
            && let Some(mut lid) = node::<Node3D>(cover.node)
        {
            let angle = -cover.open * (seq.cover(f) as f32).min(1.0);
            let turn = Basis::from_axis_angle(Vector3::RIGHT, angle);
            let made = Transform3D::new(turn, cover.pivot - turn * cover.pivot);
            lid.set_transform(made);
            if let Some((id, rest, body)) = cover.optic
                && let Some(mut mount) = node::<Node3D>(id)
            {
                mount.set_transform(body * made * body.affine_inverse() * rest);
            }
        }

        if let Some(drum) = &self.drum
            && let Some(mut turned) = node::<Node3D>(drum.node)
        {
            let angle = (seq.drum_angle(f) as f32).to_radians();
            let spin = Basis::from_axis_angle(drum.axis, angle);
            let about = Transform3D::new(spin, drum.pivot - spin * drum.pivot);
            turned.set_transform(about * drum.rest);
        }
        true
    }

    /// Everything back where the gun carries it. Gives who lets go of it with the support hand.
    fn close(&self) -> Option<Gd<Object>> {
        for id in self.parts.iter().copied().flatten() {
            if let Some(mut part) = node::<Node3D>(id) {
                part.set_visible(false);
            }
        }
        if let Some(own) = &self.own
            && let Some(mut mag) = node::<Node3D>(own.node)
        {
            mag.set_transform(own.seated);
            mag.set_visible(true);
        }
        if let Some(drum) = &self.drum
            && let Some(mut turned) = node::<Node3D>(drum.node)
        {
            turned.set_transform(drum.rest);
        }
        self.person.and_then(node::<Object>)
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimWorldReload {
    slots: Vec<Option<Slot>>,
    grip: StringName,
}

#[godot_api]
impl IRefCounted for GSSimWorldReload {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            slots: Vec::new(),
            grip: StringName::from("set_support_grip"),
        }
    }
}

impl GSSimWorldReload {
    fn slot(&mut self, slot: i64) -> Option<&mut Slot> {
        self.slots.get_mut(slot as usize)?.as_mut()
    }
}

#[godot_api]
impl GSSimWorldReload {
    /// A reload of [param model] starting now over [param period] seconds: [param parts] holds a node of
    /// [param holder]'s per track of [param sequence], null where the gun's own magazine plays it; [param size]
    /// scales the built parts. With [param per_round] the sequence is one round and repeats. Gives the slot.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn open(
        &mut self,
        model: Gd<Node3D>,
        holder: Gd<Node3D>,
        person: Option<Gd<Object>>,
        sequence: Gd<GSSimReloadSequence>,
        parts: VarArray,
        size: f64,
        period: f64,
        per_round: bool,
    ) -> i64 {
        crate::calls::hit("GSSimWorldReload.open");
        let slot = Slot {
            model: model.instance_id(),
            holder: holder.instance_id(),
            person: person.map(|p| p.instance_id()),
            sequence,
            parts: parts
                .iter_shared()
                .map(|v| v.try_to::<Gd<Node3D>>().ok().map(|n| n.instance_id()))
                .collect(),
            own: None,
            cover: None,
            drum: None,
            arm: None,
            size,
            time: 0.0,
            period,
            per_round,
        };
        match self.slots.iter().position(Option::is_none) {
            Some(free) => {
                self.slots[free] = Some(slot);
                free as i64
            }
            None => {
                self.slots.push(Some(slot));
                self.slots.len() as i64 - 1
            }
        }
    }

    /// The gun's own magazine [param mag], seated at [param seated] and carried by [param carried].
    #[func]
    pub(crate) fn set_own(
        &mut self,
        slot: i64,
        mag: Gd<Node3D>,
        seated: Transform3D,
        carried: Transform3D,
    ) {
        crate::calls::hit("GSSimWorldReload.set_own");
        if let Some(s) = self.slot(slot) {
            s.own = Some(OwnMagazine {
                node: mag.instance_id(),
                seated,
                carried,
            });
        }
    }

    /// The support arm, as [method GSSimWorldSettled.set_arm]: the hand is pulled in to what it reaches.
    #[func]
    pub(crate) fn set_arm(
        &mut self,
        slot: i64,
        skeleton: Gd<Skeleton3D>,
        shoulder: i32,
        rest: f64,
    ) {
        crate::calls::hit("GSSimWorldReload.set_arm");
        if let Some(s) = self.slot(slot) {
            s.arm = Some(Arm {
                skeleton: skeleton.instance_id(),
                shoulder,
                rest,
            });
        }
    }

    /// The feed cover [param lid], hinged at [param pivot] and [param open] degrees fully open.
    #[func]
    pub(crate) fn set_cover(&mut self, slot: i64, lid: Gd<Node3D>, pivot: Vector3, open: f64) {
        crate::calls::hit("GSSimWorldReload.set_cover");
        if let Some(s) = self.slot(slot) {
            s.cover = Some(Cover {
                node: lid.instance_id(),
                pivot,
                open: (open as f32).to_radians(),
                optic: None,
            });
        }
    }

    /// The optic mount the cover carries: [param rest] with the cover shut, [param body] the cover's parent in the
    /// mount's space.
    #[func]
    pub(crate) fn set_optic(
        &mut self,
        slot: i64,
        mount: Gd<Node3D>,
        rest: Transform3D,
        body: Transform3D,
    ) {
        crate::calls::hit("GSSimWorldReload.set_optic");
        if let Some(cover) = self.slot(slot).and_then(|s| s.cover.as_mut()) {
            cover.optic = Some((mount.instance_id(), rest, body));
        }
    }

    /// A drum, cylinder or break-open barrels turning about the line along [param axis] (unit) through [param pivot].
    #[func]
    pub(crate) fn set_drum(
        &mut self,
        slot: i64,
        drum: Gd<Node3D>,
        rest: Transform3D,
        pivot: Vector3,
        axis: Vector3,
    ) {
        crate::calls::hit("GSSimWorldReload.set_drum");
        if let Some(s) = self.slot(slot) {
            s.drum = Some(Drum {
                node: drum.instance_id(),
                rest,
                pivot,
                axis,
            });
        }
    }

    /// The reload is over or the gun changed: parts away, magazine seated, hand let go.
    #[func(gd_self)]
    pub(crate) fn close(mut this: Gd<Self>, slot: i64) {
        crate::calls::hit("GSSimWorldReload.close");
        let (closed, grip) = {
            let mut this = this.bind_mut();
            let closed = this.slots.get_mut(slot as usize).and_then(Option::take);
            (closed, this.grip.clone())
        };
        if let Some(mut person) = closed.and_then(|s| s.close()) {
            person.call(&grip, &[Vector3::INF.to_variant()]);
        }
    }

    /// Every open reload, one frame on.
    #[func(gd_self)]
    pub(crate) fn step(mut this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimWorldReload.step");
        let mut grips = Vec::new();
        let grip = {
            let mut this = this.bind_mut();
            for entry in this.slots.iter_mut() {
                if let Some(s) = entry
                    && !s.step(delta, &mut grips)
                {
                    *entry = None;
                }
            }
            this.grip.clone()
        };
        for (mut person, at) in grips {
            if person.is_instance_valid() {
                person.call(&grip, &[at.to_variant()]);
            }
        }
    }

    /// How many reloads are playing.
    #[func]
    fn open_count(&self) -> i64 {
        crate::calls::hit("GSSimWorldReload.open_count");
        self.slots.iter().flatten().count() as i64
    }

    /// The share of its sequence [param slot] stands at; -1 for none.
    #[func]
    fn share(&mut self, slot: i64) -> f64 {
        crate::calls::hit("GSSimWorldReload.share");
        self.slot(slot)
            .map_or(-1.0, |s| watched_share(s.time, s.period, s.per_round))
    }
}
