//! `GSSimWorldAwake`: the held guns with something to animate (a swing, a throw, a reload, an inspect, a sprint, a
//! wall). fc-weapons' `AwWorldModel` hands its animation state over and tells this class of each change as it is
//! made, so no frame reads the script back. Presentation only: it never feeds the simulation.

use crate::figure_direct;
use crate::gun_wall::Tools;
use crate::weapon_fx::world_round::{Clock, carry_at};
use crate::world_hold::{gt, gv, v3, xf};
use crate::world_settled::{Arm, node};
use crate::world_wall_probe::Probe;
use godot::classes::{MeshInstance3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_hold::awake::{Awake, BACK, RELEASE};
use gs_sim_hold::{Key, keys_from_rows, sample_field, smoothstep01, support_point};
use gs_sim_math::Vec3 as V3;

/// What [method GSSimWorldAwake.begin] gives as the clock of a gun to hand back to its script.
const WAKE: f64 = -1.0;
/// [method GSSimWorldAwake.finish]'s bits: put the weapon in the hand or take it out, finish the frame's loose
/// parts (magazine, round), look whether the gun may settle.
const SHOW: i32 = 1;
const HIDE: i32 = 2;
const PARTS: i32 = 4;
const REST: i32 = 8;
/// `finish`: a two-handed gun has no measured arm, so the script should measure it and `set_arm`.
const ARM: i32 = 16;
/// `finish`: the reload is over and the magazine is back on the gun.
const MAGAZINE: i32 = 32;
/// Floats in [method GSSimWorldAwake.set_state].
const STATE: usize = 22;

struct Slot {
    model: InstanceId,
    holder: InstanceId,
    weapon: InstanceId,
    person: Option<InstanceId>,
    carry: Option<InstanceId>,
    /// The person had no `carry` when the gun was opened: one they get since wakes the script.
    bare: bool,
    /// Two hands: the person is told the support point every frame.
    two: bool,
    arm: Option<Arm>,
    support_local: V3,
    support_sent: bool,
    gun: Awake,
    probe: Option<Probe>,
    /// How far from the camera the wall is felt (0 for anywhere), and whether it is off screen too.
    view: Option<(f32, bool)>,
    /// The person's sprint blend is above zero, so it is read.
    sprinting: bool,
    /// The weapon is in the hand (a throw empties it).
    shown: bool,
    /// The art has a magazine out or a round to move after the pose.
    parts: bool,
    on: bool,
    /// [method GSSimWorldAwake.begin] ran this frame.
    live: bool,
    told_rest: bool,
    /// The person has no `sprint_shown_changed`: read their sprint every frame.
    polled: bool,
    /// The reload sequence places the support hand ([method GSSimWorldAwake.set_reload_hand]).
    reload_hand: bool,
    /// Seconds a hidden gun has been owed since its first hidden frame.
    hidden: Option<f64>,
    /// This frame's delta with the hidden time in it.
    step: f64,
    arm_clock: f64,
    moving: Parts,
}

enum Begin {
    Quiet,
    Wake,
    Probe(f64),
}

/// The parts of one held gun that move with it: its folding bipod and the magazine in the support hand.
#[derive(Default)]
struct Parts {
    bipod: Option<(InstanceId, Transform3D, Vector3)>,
    magazine: Option<(InstanceId, Transform3D)>,
    /// A magazine of its own for the support hand, seen in the middle of a reload, and its scale.
    spare: Option<(InstanceId, f32)>,
}

const FOLD: f64 = std::f64::consts::FRAC_PI_2;
/// Seconds between two asks for an arm that was not measured, or is gone.
const ARM_EVERY: f64 = 0.5;

fn number(of: &Gd<Object>, key: &StringName) -> Option<f64> {
    of.get(key).try_to_relaxed::<f64>().ok()
}

fn ramp(from: f64, to: f64, at: f64) -> f64 {
    smoothstep01(((at - from) / (to - from)).clamp(0.0, 1.0))
}

/// The share of the reload in which the spare magazine is in the hand.
const SPARE: std::ops::RangeInclusive<f64> = 0.26..=0.74;

impl Parts {
    /// The spare magazine in the support hand while the reload has it there, else hidden.
    fn show_spare(&self, gun: &Awake, held: &Transform3D, support: V3, keys: &[Key]) {
        let Some((id, scale)) = self.spare else {
            return;
        };
        let Some(mut mag) = node::<Node3D>(id) else {
            return;
        };
        let reload = gun.reload;
        let at = (reload.time / reload.period.max(0.01)).rem_euclid(1.0);
        let shown = reload.blend > 0.5 && SPARE.contains(&at);
        if mag.is_visible() != shown {
            mag.set_visible(shown);
        }
        if shown {
            let hand = gv(support_point(&xf(*held), support, reload, keys));
            let down = held.basis.col_b().normalized() * 0.03;
            let basis = held.basis.orthonormalized().scaled(Vector3::splat(scale));
            mag.set_global_transform(Transform3D::new(basis, hand - down));
        }
    }

    /// The bipod folds with a sprint, off a crouch, and while a carry holds the gun.
    fn fold(&self, person: &Gd<Object>, sprint: f64, names: &Names) {
        let Some((id, rest, hinge)) = self.bipod else {
            return;
        };
        let Some(mut bipod) = node::<Node3D>(id) else {
            return;
        };
        if !hinge.is_finite() {
            bipod.set_scale(if sprint >= 0.5 {
                Vector3::ZERO
            } else {
                Vector3::ONE
            });
            return;
        }
        let run = number(person, &names.sprint_raw).map_or(sprint, |raw| raw.clamp(0.0, 1.0));
        let stowed = number(person, &names.crouch).map_or(0.0, |c| 1.0 - ramp(0.4, 0.8, c));
        let carried = if person.get(&names.carry).is_nil() {
            0.0
        } else {
            1.0
        };
        let fold = ramp(0.25, 0.75, run).max(stowed).max(carried);
        let swing = Basis::from_axis_angle(Vector3::RIGHT, (FOLD * fold) as f32);
        let turn = Transform3D::new(swing, hinge - swing * hinge);
        bipod.set_transform(turn * rest);
        bipod.set_visible(fold < 0.999);
    }

    /// The magazine leaves the gun for the support hand in the middle of the reload, its long side turned down.
    fn carry(&self, gun: &Awake, hand: Vector3, keys: &[Key]) {
        let Some((id, local)) = self.magazine else {
            return;
        };
        let Some(mut mag) = node::<Node3D>(id) else {
            return;
        };
        mag.set_transform(local);
        if !gun.reloading || gun.reload.blend <= 0.0 {
            return;
        }
        let at = (gun.reload.time / gun.reload.period).rem_euclid(1.0);
        if !(0.25..0.75).contains(&at) {
            return;
        }
        let out = sample_field(keys, at, false).y;
        let w = ramp(0.0, 0.3, f64::from(out.clamp(0.0, 1.0))) as f32;
        let shape = mag
            .clone()
            .try_cast::<MeshInstance3D>()
            .ok()
            .and_then(|m| m.get_mesh());
        let bounds = shape.map(|mesh| mesh.get_aabb());
        let centre = bounds.map_or(Vector3::ZERO, |b| b.position + b.size * 0.5);
        let mut to = mag.get_global_transform();
        to.origin += (hand - to * centre) * w;
        mag.set_global_transform(to);
        let Some(size) = bounds.map(|b| b.size) else {
            return;
        };
        if w <= 0.0 {
            return;
        }
        let axis = if size.y >= size.x.max(size.z) {
            Vector3::UP
        } else if size.x >= size.z {
            Vector3::RIGHT
        } else {
            Vector3::BACK
        };
        let long = to.basis * axis;
        if long.length_squared() < 1e-12 {
            return;
        }
        let long = long.normalized();
        let down = if long.dot(Vector3::DOWN) >= 0.0 {
            Vector3::DOWN
        } else {
            Vector3::UP
        };
        let near = long.dot(down);
        if near > 0.9999 {
            return;
        }
        let pivot = long.cross(down);
        if pivot.length_squared() < 1e-12 {
            return;
        }
        let turn = Basis::from_axis_angle(pivot.normalized(), near.clamp(-1.0, 1.0).acos() * w);
        let middle = to * centre;
        mag.set_global_transform(Transform3D::new(
            turn * to.basis,
            middle + turn * (to.origin - middle),
        ));
    }
}

impl Slot {
    /// Up to the wall probe. Every reason to hand the gun back is found before anything moves, so the script's own
    /// frame can still run.
    fn begin(&mut self, delta: f64, support_keys: &[Key], names: &Names) -> Begin {
        self.live = false;
        if !self.on {
            return Begin::Quiet;
        }
        let Some(model) = node::<Node3D>(self.model) else {
            return Begin::Quiet;
        };
        if !model.is_inside_tree() || !model.can_process() {
            return Begin::Quiet;
        }
        let (Some(holder), Some(weapon)) =
            (node::<Node3D>(self.holder), node::<Node3D>(self.weapon))
        else {
            return Begin::Wake;
        };
        let mut person = self.person.and_then(node::<Object>);
        let gone = |id: InstanceId| node::<Object>(id).is_none();
        if (self.person.is_some() && person.is_none()) || self.carry.is_some_and(gone) {
            return Begin::Wake;
        }
        if self.bare
            && person
                .as_ref()
                .is_some_and(|p| !p.get(&names.carry).is_nil())
        {
            return Begin::Wake;
        }
        // A hidden gun runs one frame, then only counts: the time is given back on the frame it shows again.
        let mut delta = delta;
        if model.is_visible() {
            delta += self.hidden.take().unwrap_or(0.0);
        } else if let Some(owed) = &mut self.hidden {
            *owed += delta;
            return Begin::Quiet;
        } else {
            self.hidden = Some(0.0);
        }
        self.step = delta;
        // Off a carry nobody else lets go for a hidden body, so its grip goes with the model.
        let drawn = weapon.is_visible() && (self.gun.carried || model.is_visible());
        self.gun.begin(delta);
        if self.reload_hand {
            // The reload sequence owns the grip.
        } else if let (true, true, Some(person)) = (self.two, drawn, person.as_mut()) {
            let held = xf(holder.get_global_transform());
            let mut at = support_point(&held, self.support_local, self.gun.reload, support_keys);
            if let Some(arm) = &self.arm {
                match arm.reachable(at, held.origin) {
                    Some(near) => at = near,
                    None => self.arm = None,
                }
            }
            figure_direct::grip(person, gv(at), &names.grip);
            self.support_sent = true;
        } else if self.support_sent {
            if let Some(person) = person.as_mut() {
                figure_direct::grip(person, Vector3::INF, &names.grip);
            }
            self.support_sent = false;
        }
        self.gun.sprint = match &person {
            Some(person) if self.sprinting || self.polled => {
                number(person, &names.sprint).unwrap_or(0.0).clamp(0.0, 1.0)
            }
            _ => 0.0,
        };
        if let Some(person) = &person {
            self.moving.fold(person, self.gun.sprint, names);
        }
        self.live = true;
        match self.gun.probe_due(delta, drawn) {
            Some(since) => Begin::Probe(since),
            None => Begin::Quiet,
        }
    }

    /// Whether the wall is worth a ray from here: near enough to the camera and, unless asked, on screen.
    fn in_view(&self) -> bool {
        let Some((range, offscreen)) = self.view else {
            return true;
        };
        let Some(holder) = node::<Node3D>(self.holder) else {
            return false;
        };
        let Some(camera) = holder.get_viewport().and_then(|v| v.get_camera_3d()) else {
            return true;
        };
        let at = holder.get_global_position();
        if range > 0.0 && camera.get_global_position().distance_squared_to(at) > range * range {
            return false;
        }
        offscreen || camera.is_position_in_frustum(at)
    }

    /// From the wall's ease to the holder's transform; the bits for the script, 0 for none.
    fn finish(&mut self, support_keys: &[Key], inspect_keys: &[Key], names: &Names) -> i32 {
        if !std::mem::take(&mut self.live) {
            return 0;
        }
        let delta = self.step;
        let posed = self.gun.finish(delta, inspect_keys);
        let mut bits = if self.parts { PARTS } else { 0 };
        if self.two && self.arm.is_none() && !self.reload_hand {
            self.arm_clock += delta;
            if self.arm_clock >= ARM_EVERY {
                self.arm_clock = 0.0;
                bits |= ARM;
            }
        }
        if let (Some(pull), Some(mut carry)) =
            (posed.wall_pull, self.carry.and_then(node::<Object>))
        {
            carry.set(&names.wall_pull, &pull.to_variant());
        }
        let Some(at) = posed.holder else {
            let resting = posed.at_rest && self.moving.magazine.is_none() && !self.parts;
            let first = resting && !self.told_rest;
            self.told_rest = resting;
            return self.end_magazine(bits) | if first { REST } else { 0 };
        };
        self.told_rest = false;
        if let Some(mut holder) = node::<Node3D>(self.holder) {
            holder.set_transform(gt(at));
            if self.moving.magazine.is_some() && !self.reload_hand {
                let held = xf(holder.get_global_transform());
                let hand = support_point(&held, self.support_local, self.gun.reload, support_keys);
                self.moving.carry(&self.gun, gv(hand), support_keys);
            }
            if self.moving.spare.is_some() {
                let held = holder.get_global_transform();
                self.moving
                    .show_spare(&self.gun, &held, self.support_local, support_keys);
            }
        }
        if posed.shown != self.shown {
            self.shown = posed.shown;
            bits |= if posed.shown { SHOW } else { HIDE };
        }
        self.end_magazine(bits)
    }

    /// The magazine is on the gun again once the reload has eased out; the script merges it back.
    fn end_magazine(&mut self, bits: i32) -> i32 {
        if self.gun.reloading || self.gun.reload.blend > 0.0 {
            return bits;
        }
        match self.moving.magazine.take() {
            Some((id, local)) => {
                if let Some(mut mag) = node::<Node3D>(id) {
                    mag.set_transform(local);
                }
                bits | MAGAZINE
            }
            None => bits,
        }
    }
}

struct Names {
    grip: StringName,
    sprint: StringName,
    wall_pull: StringName,
    sprint_raw: StringName,
    crouch: StringName,
    carry: StringName,
}

/// Every held gun that is animating, in two calls a frame around the script's wall rays. `aw_world_ticks.gd` opens
/// a slot when a gun's own frame leaves it animating and closes it when the gun itself changes (art, person, tree).
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimWorldAwake {
    slots: Vec<Option<Slot>>,
    support_keys: Vec<Key>,
    inspect_keys: Vec<Key>,
    names: Names,
    tools: Option<Tools>,
}

#[godot_api]
impl IRefCounted for GSSimWorldAwake {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            slots: Vec::new(),
            support_keys: Vec::new(),
            inspect_keys: Vec::new(),
            names: Names {
                grip: StringName::from("set_support_grip"),
                sprint: StringName::from("sprint_blend"),
                wall_pull: StringName::from("wall_pull"),
                sprint_raw: StringName::from("sprint_raw"),
                crouch: StringName::from("crouch_amount"),
                carry: StringName::from("carry"),
            },
            tools: None,
        }
    }
}

impl GSSimWorldAwake {
    fn slot(&mut self, slot: i64) -> Option<&mut Slot> {
        self.slots.get_mut(slot as usize)?.as_mut()
    }

    /// The model in `slot`, for a call made with nothing bound: it may give its slot back.
    fn model(&mut self, slot: i64) -> Option<Gd<Node3D>> {
        self.slot(slot).and_then(|s| node::<Node3D>(s.model))
    }

    /// Moves a launcher's round after the pose; the last frame of its reload puts it away.
    fn carry_round(this: &mut Gd<Self>, slot: i64, model: &mut Gd<Node3D>) {
        let now = this.bind_mut().slot(slot).map(|s| {
            let reload = s.gun.reload;
            s.parts = s.gun.reloading || reload.blend > 0.0;
            Clock {
                blend: reload.blend,
                time: reload.time,
            }
        });
        if let Some(now) = now {
            carry_at(model, now);
        }
    }
}

#[godot_api]
impl GSSimWorldAwake {
    /// The keys every gun shares: the support hand over a reload, and the look-over. Packed
    /// `t, pos.x, pos.y, pos.z, rot.x, rot.y, rot.z` per key.
    #[func]
    pub(crate) fn set_shared_keys(
        &mut self,
        support: PackedFloat64Array,
        inspect: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimWorldAwake.set_shared_keys");
        self.support_keys = keys_from_rows(support.as_slice());
        self.inspect_keys = keys_from_rows(inspect.as_slice());
    }

    /// A slot for [param model], its weapon in the hand; a closed slot is reused. [param two] tells
    /// [param person] the support point ([param support_local] in the holder's space) every frame.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn open(
        &mut self,
        model: Gd<Node3D>,
        holder: Gd<Node3D>,
        weapon: Gd<Node3D>,
        person: Option<Gd<Object>>,
        carry: Option<Gd<Object>>,
        two: bool,
        support_local: Vector3,
        support_sent: bool,
    ) -> i64 {
        crate::calls::hit("GSSimWorldAwake.open");
        let bare = person
            .as_ref()
            .is_some_and(|p| p.get(&self.names.carry).is_nil());
        let slot = Slot {
            model: model.instance_id(),
            holder: holder.instance_id(),
            weapon: weapon.instance_id(),
            person: person.map(|p| p.instance_id()),
            carry: carry.map(|c| c.instance_id()),
            bare,
            two,
            arm: None,
            support_local: v3(support_local),
            support_sent,
            gun: Awake::default(),
            probe: None,
            view: None,
            sprinting: false,
            shown: true,
            parts: false,
            on: true,
            live: false,
            told_rest: false,
            polled: false,
            reload_hand: false,
            hidden: None,
            step: 0.0,
            arm_clock: 0.0,
            moving: Parts::default(),
        };
        if let Some(i) = self.slots.iter().position(Option::is_none) {
            self.slots[i] = Some(slot);
            return i as i64;
        }
        self.slots.push(Some(slot));
        (self.slots.len() - 1) as i64
    }

    /// The support arm, as [method GSSimWorldSettled.set_arm].
    #[func]
    pub(crate) fn set_arm(
        &mut self,
        slot: i64,
        skeleton: Gd<Skeleton3D>,
        shoulder: i64,
        rest: f64,
    ) {
        crate::calls::hit("GSSimWorldAwake.set_arm");
        if let Some(s) = self.slot(slot) {
            s.arm = Some(Arm {
                skeleton: skeleton.instance_id(),
                shoulder: shoulder as i32,
                rest,
            });
        }
    }

    /// The art's rest transform in the holder and its sprint carry's offset and degrees.
    #[func]
    pub(crate) fn set_art(
        &mut self,
        slot: i64,
        rest: Transform3D,
        offset: Vector3,
        degrees: Vector3,
    ) {
        crate::calls::hit("GSSimWorldAwake.set_art");
        if let Some(s) = self.slot(slot) {
            s.gun.rest = xf(rest);
            s.gun.sprint_offset = v3(offset);
            s.gun.sprint_degrees = v3(degrees);
        }
    }

    /// The script's animation state as the gun joins, in [method state]'s order, with the playing action's keys.
    #[func]
    pub(crate) fn set_state(
        &mut self,
        slot: i64,
        state: PackedFloat64Array,
        keys: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimWorldAwake.set_state");
        let v = state.as_slice();
        if v.len() != STATE {
            godot_error!(
                "GSSimWorldAwake.set_state takes {STATE} floats, not {}",
                v.len()
            );
            return;
        }
        let Some(s) = self.slot(slot) else { return };
        let g = &mut s.gun;
        g.keys = keys_from_rows(keys.as_slice());
        g.action = v[0];
        g.action_seconds = v[1];
        g.action_hides = v[2] != 0.0;
        g.kick = v[3];
        g.reloading = v[4] != 0.0;
        g.reload.blend = v[5];
        g.reload.time = v[6];
        g.reload.period = v[7];
        g.inspect = v[8];
        g.inspect_shown = v[9];
        g.inspect_told = v[10] != 0.0;
        g.inspect_was_on = v[11] != 0.0;
        g.sprint = v[12];
        g.sprint_was_on = v[13] != 0.0;
        g.wall_response = v[14] != 0.0;
        g.wall_rate = v[15];
        g.wall_clock = v[16];
        g.wall_target = v[17];
        g.carry_wall = v[18];
        g.release = v[19];
        g.back = v[20];
        g.back_scale = v[21];
        s.sprinting = g.sprint > 0.0;
        let away = g.action_hides && g.action >= g.release && g.action < g.back;
        if away {
            s.shown = false;
        }
    }

    /// The gun's animation state now: action, its seconds, whether it hides the weapon, kick, reloading, the
    /// reload's blend, time and period, inspect, its share, told, was on, sprint, was on, wall response, rate,
    /// clock, target, the carry's pull, and the throw's release, back and size (see [method set_throw]).
    #[func]
    pub(crate) fn state(&self, slot: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorldAwake.state");
        let Some(Some(s)) = self.slots.get(slot as usize) else {
            return PackedFloat64Array::new();
        };
        let g = &s.gun;
        let bit = |on: bool| f64::from(u8::from(on));
        let all: [f64; STATE] = [
            g.action,
            g.action_seconds,
            bit(g.action_hides),
            g.kick,
            bit(g.reloading),
            g.reload.blend,
            g.reload.time,
            g.reload.period,
            g.inspect,
            g.inspect_shown,
            bit(g.inspect_told),
            bit(g.inspect_was_on),
            g.sprint,
            bit(g.sprint_was_on),
            bit(g.wall_response),
            g.wall_rate,
            g.wall_clock,
            g.wall_target,
            g.carry_wall,
            g.release,
            g.back,
            g.back_scale,
        ];
        PackedFloat64Array::from(all.as_slice())
    }

    /// How far into [param slot]'s reload, 0 to 1 per cycle; -1 when none is showing.
    #[func]
    fn reload_fraction(&self, slot: i64) -> f64 {
        crate::calls::hit("GSSimWorldAwake.reload_fraction");
        match self.slots.get(slot as usize) {
            Some(Some(s)) if s.gun.reload.blend > 0.0 => {
                (s.gun.reload.time / s.gun.reload.period).rem_euclid(1.0)
            }
            _ => -1.0,
        }
    }

    /// Whether [param slot]'s person has the support point (true) or was told to let go.
    #[func]
    pub(crate) fn support_sent(&self, slot: i64) -> bool {
        crate::calls::hit("GSSimWorldAwake.support_sent");
        matches!(self.slots.get(slot as usize), Some(Some(s)) if s.support_sent)
    }

    /// `AwWorldModel._start_action`.
    #[func]
    pub(crate) fn start_action(
        &mut self,
        slot: i64,
        keys: PackedFloat64Array,
        seconds: f64,
        hides: bool,
    ) {
        crate::calls::hit("GSSimWorldAwake.start_action");
        if let Some(s) = self.slot(slot) {
            s.gun.keys = keys_from_rows(keys.as_slice());
            s.gun.action_seconds = seconds;
            s.gun.action_hides = hides;
            s.gun.action = 0.0;
            s.gun.kick = 0.0;
            s.gun.release = RELEASE;
            s.gun.back = BACK;
            s.gun.back_scale = 1.0;
        }
    }

    /// The playing action's own empty hand, after [method start_action]: gone from [param release] to
    /// [param back], then growing in from [param scale] of its size.
    #[func]
    pub(crate) fn set_throw(&mut self, slot: i64, release: f64, back: f64, scale: f64) {
        crate::calls::hit("GSSimWorldAwake.set_throw");
        if let Some(s) = self.slot(slot) {
            s.gun.release = release;
            s.gun.back = back;
            s.gun.back_scale = scale;
        }
    }

    /// `AwWorldModel.on_reloading`: a reload that starts runs its clock from zero over [param period].
    #[func]
    pub(crate) fn set_reloading(&mut self, slot: i64, reloading: bool, period: f64) {
        crate::calls::hit("GSSimWorldAwake.set_reloading");
        if let Some(s) = self.slot(slot) {
            if reloading && !s.gun.reloading {
                s.gun.reload.time = 0.0;
                s.gun.reload.period = period;
            }
            s.gun.reloading = reloading;
        }
    }

    /// How far a reload lowers this gun ([method open] gives the magazine guns' dip): a launcher's is smaller.
    #[func]
    pub(crate) fn set_reload_dip(&mut self, slot: i64, dip: Vector3) {
        crate::calls::hit("GSSimWorldAwake.set_reload_dip");
        if let Some(s) = self.slot(slot) {
            s.gun.reload_dip = v3(dip);
        }
    }

    /// `AwWorldModel.on_inspect`, told every frame the owner looks the gun over.
    #[func]
    pub(crate) fn inspect(&mut self, slot: i64, fraction: f64) {
        crate::calls::hit("GSSimWorldAwake.inspect");
        if let Some(s) = self.slot(slot) {
            s.gun.inspect = fraction;
            s.gun.inspect_shown = 1.0;
            s.gun.inspect_told = true;
        }
    }

    /// The person's sprint left zero (true) or came back to it.
    #[func]
    fn set_sprinting(&mut self, slot: i64, shown: bool) {
        crate::calls::hit("GSSimWorldAwake.set_sprinting");
        if let Some(s) = self.slot(slot) {
            s.sprinting = shown;
        }
    }

    /// What the wall probe [method begin] asked for found: metres to pull in by.
    #[func]
    fn set_wall(&mut self, slot: i64, target: f64) {
        crate::calls::hit("GSSimWorldAwake.set_wall");
        if let Some(s) = self.slot(slot) {
            s.gun.wall_target = target;
        }
    }

    /// Answers [param slot]'s wall probes here (`AwWorldModel._probe_wall`): a ray along [param facing]'s forward past
    /// [param carrier] and any character, for the layers of [param mask]. [param muzzle] is in the weapon's space.
    /// [method begin] then names the gun only to wake it.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn set_wall_probe(
        &mut self,
        slot: i64,
        facing: Gd<Node3D>,
        carrier: Rid,
        mask: i64,
        max_pull: f64,
        muzzle: Vector3,
    ) {
        crate::calls::hit("GSSimWorldAwake.set_wall_probe");
        if let Some(s) = self.slot(slot) {
            let mut probe = Probe::new(&facing, carrier, mask, max_pull, muzzle);
            if !s.gun.carried {
                probe.draw = f64::INFINITY;
            }
            s.probe = Some(probe);
        }
    }

    /// Feels the wall only within `range` metres of the camera (0 for anywhere) and, unless `offscreen`, in its view.
    #[func]
    pub(crate) fn set_wall_view(&mut self, slot: i64, range: f64, offscreen: bool) {
        crate::calls::hit("GSSimWorldAwake.set_wall_view");
        if let Some(s) = self.slot(slot) {
            s.view = Some((range as f32, offscreen));
        }
    }

    /// Whether [method finish] names [param slot] after each pose, for its magazine or round to move.
    #[func]
    pub(crate) fn set_parts(&mut self, slot: i64, on: bool) {
        crate::calls::hit("GSSimWorldAwake.set_parts");
        if let Some(s) = self.slot(slot) {
            s.parts = on;
        }
    }

    /// This gun hangs on no carry: it is pushed back off a wall itself, tilting `tilt` degrees per metre, from
    /// `amount` on. Say it before `set_wall_probe`.
    #[func]
    pub(crate) fn set_free_hand(&mut self, slot: i64, tilt: f64, amount: f64, was: bool) {
        crate::calls::hit("GSSimWorldAwake.set_free_hand");
        if let Some(s) = self.slot(slot) {
            s.gun.carried = false;
            s.gun.wall_tilt = tilt;
            s.gun.carry_wall = amount;
            s.gun.wall_was = was;
        }
    }

    /// This person does not say when their sprint shows, so it is read every frame and the gun is never at rest.
    #[func]
    pub(crate) fn set_polled(&mut self, slot: i64) {
        crate::calls::hit("GSSimWorldAwake.set_polled");
        if let Some(s) = self.slot(slot) {
            s.polled = true;
        }
    }

    /// Whether a composed reload ([GSSimWorldReload]) places the support hand: this class then leaves the grip alone.
    #[func]
    pub(crate) fn set_reload_hand(&mut self, slot: i64, on: bool) {
        crate::calls::hit("GSSimWorldAwake.set_reload_hand");
        if let Some(s) = self.slot(slot) {
            s.reload_hand = on;
        }
    }

    /// The gun's folding bipod, as it stands open, and the hinge it turns about (not finite: it only hides).
    #[func]
    pub(crate) fn set_bipod(
        &mut self,
        slot: i64,
        bipod: Gd<Node3D>,
        rest: Transform3D,
        hinge: Vector3,
    ) {
        crate::calls::hit("GSSimWorldAwake.set_bipod");
        if let Some(s) = self.slot(slot) {
            s.moving.bipod = Some((bipod.instance_id(), rest, hinge));
        }
    }

    /// A shot on [param slot]: its kick rises by [param by], to [param most] at the highest.
    #[func]
    pub(crate) fn kick(&mut self, slot: i64, by: f64, most: f64) {
        crate::calls::hit("GSSimWorldAwake.kick");
        if let Some(s) = self.slot(slot) {
            s.gun.kick = (s.gun.kick + by).min(most);
        }
    }

    /// Both halves of a frame at once. A gun that must wake calls `on_awake_lost()` on its model, one that is drawn
    /// or hidden by its throw `on_awake_shown(shown)`; nothing else is told. For guns with their own wall probe.
    #[func(gd_self)]
    pub(crate) fn step(mut this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimWorldAwake.step");
        if !delta.is_finite() || delta < 0.0 {
            return;
        }
        let due = this.bind_mut().begin(delta);
        for at in due.as_slice().as_chunks::<3>().0 {
            if at[1] >= 0.0 {
                continue;
            }
            let model = this.bind_mut().slot(at[0] as i64).map(|s| s.model);
            if let Some(mut model) = model.and_then(node::<Node>) {
                if !crate::gs_weapon::zee::awake_lost(&mut model.clone().upcast()) {
                    model.call("on_awake_lost", &[]);
                }
            }
        }
        let done = this.bind_mut().finish(delta);
        for pair in done.as_slice().as_chunks::<2>().0 {
            if pair[1] & (SHOW | HIDE) == 0 {
                continue;
            }
            let model = this.bind_mut().slot(pair[0] as i64).map(|s| s.model);
            if let Some(mut model) = model.and_then(node::<Node>) {
                let shown = pair[1] & SHOW != 0;
                if !crate::gs_weapon::zee::awake_shown(&mut model.clone().upcast(), shown) {
                    model.call("on_awake_shown", &[shown.to_variant()]);
                }
            }
        }
    }

    /// The whole frame of every gun: posed, its wall felt, a launcher's round carried. A model is called only as something
    /// about it changes: `_wake()` to take the gun back (hidden, or a part of it gone), `_show_in_hand(shown)` as a throw
    /// empties or fills the hand, `_tell_arm(this, slot)` twice a second while its arm is not measured, `_clear_magazine()`
    /// when the reload has eased out, `_awake_rest()` once nothing of it moves.
    #[func(gd_self)]
    pub(crate) fn frame(mut this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimWorldAwake.frame");
        if !delta.is_finite() || delta < 0.0 {
            return;
        }
        let due = this.bind_mut().begin(delta);
        for at in due.as_slice().as_chunks::<3>().0 {
            let slot = at[0] as i64;
            if at[1] >= 0.0 {
                // No ray was given for this gun: nothing pulls it in.
                if let Some(s) = this.bind_mut().slot(slot) {
                    s.gun.wall_target = 0.0;
                }
                continue;
            }
            let held = this.bind_mut().model(slot);
            if let Some(mut model) = held {
                crate::aw_world_ticks::lost(&mut model);
            }
        }
        let done = this.bind_mut().finish(delta);
        for pair in done.as_slice().as_chunks::<2>().0 {
            let (slot, bits) = (i64::from(pair[0]), pair[1]);
            let held = this.bind_mut().model(slot);
            let Some(mut model) = held else { continue };
            if bits & (SHOW | HIDE) != 0 {
                crate::aw_world_ticks::show(&mut model, bits & SHOW != 0);
            }
            if bits & PARTS != 0 {
                Self::carry_round(&mut this, slot, &mut model);
            }
            if bits & ARM != 0 {
                crate::aw_world_ticks::tell_arm(&mut this, &mut model, slot);
            }
            if bits & MAGAZINE != 0 {
                crate::aw_world_ticks::magazine(&mut model);
            }
            if bits & REST != 0 {
                crate::aw_world_ticks::rest(&mut model, slot);
            }
        }
    }

    /// A magazine of the script's own that the support hand carries in the middle of a reload, at `scale`.
    #[func]
    pub(crate) fn set_spare(&mut self, slot: i64, magazine: Gd<Node3D>, scale: f64) {
        crate::calls::hit("GSSimWorldAwake.set_spare");
        if let Some(s) = self.slot(slot) {
            s.moving.spare = Some((magazine.instance_id(), scale as f32));
        }
    }

    /// The magazine the support hand takes out in this reload, where it sits on the gun.
    #[func]
    pub(crate) fn set_magazine(&mut self, slot: i64, magazine: Gd<Node3D>, local: Transform3D) {
        crate::calls::hit("GSSimWorldAwake.set_magazine");
        if let Some(s) = self.slot(slot) {
            s.moving.magazine = Some((magazine.instance_id(), local));
        }
    }

    /// Whether [param slot]'s frames run (`AwWorldModel.set_ticking`); a stopped one stands still.
    #[func]
    pub(crate) fn set_on(&mut self, slot: i64, on: bool) {
        crate::calls::hit("GSSimWorldAwake.set_on");
        if let Some(s) = self.slot(slot) {
            s.on = on;
        }
    }

    /// Frees [param slot]. Read [method state] first.
    #[func]
    pub(crate) fn close(&mut self, slot: i64) {
        crate::calls::hit("GSSimWorldAwake.close");
        if let Some(s) = self.slots.get_mut(slot as usize) {
            *s = None;
        }
    }

    /// How many slots are open. For a suite.
    #[func]
    fn open_count(&self) -> i64 {
        crate::calls::hit("GSSimWorldAwake.open_count");
        self.slots.iter().filter(|s| s.is_some()).count() as i64
    }

    /// The first half of every gun's frame. Gives `slot, clock, pull` for each gun the script must see: a clock
    /// below zero for one to wake before its frame (hidden, or a part of it is gone), else the seconds since its
    /// last wall probe, which is due, and the carry's wall pull now. Answer a probe with [method set_wall].
    #[func]
    fn begin(&mut self, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorldAwake.begin");
        let mut out: Vec<f64> = Vec::new();
        let Self {
            slots,
            support_keys,
            names,
            tools,
            ..
        } = self;
        for (i, entry) in slots.iter_mut().enumerate() {
            let Some(s) = entry else { continue };
            match s.begin(delta, support_keys, names) {
                Begin::Quiet => {}
                Begin::Wake => out.extend([i as f64, WAKE, 0.0]),
                Begin::Probe(_) if !s.in_view() => {}
                Begin::Probe(since) => {
                    let (holder, weapon, pull) = (s.holder, s.weapon, s.gun.carry_wall);
                    let found = s
                        .probe
                        .as_mut()
                        .and_then(|p| p.ask(tools, holder, weapon, since, pull));
                    match found {
                        Some(target) => s.gun.wall_target = target,
                        None => out.extend([i as f64, since, pull]),
                    }
                }
            }
        }
        PackedFloat64Array::from(out)
    }

    /// The second half: every holder posed. Gives `slot, bits` pairs for the guns with something left for the
    /// script: 1 show the weapon, 2 hide it, 4 move the magazine and round, 8 nothing animates any more.
    #[func]
    fn finish(&mut self, _delta: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimWorldAwake.finish");
        // Each gun steps by the time its own `begin` took, which has the seconds it was hidden in it.
        let mut out: Vec<i32> = Vec::new();
        let Self {
            slots,
            support_keys,
            inspect_keys,
            names,
            ..
        } = self;
        for (i, entry) in slots.iter_mut().enumerate() {
            let Some(s) = entry else { continue };
            let bits = s.finish(support_keys, inspect_keys, names);
            if bits != 0 {
                out.extend([i as i32, bits]);
            }
        }
        PackedInt32Array::from(out)
    }
}
