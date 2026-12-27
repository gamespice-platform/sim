//! `GSSimRagdollYard`: every falling and lying ragdoll of one `GSPlayerRagdolls`, ticked and drawn in one loop.
//!
//! A body starts under its own script (`GSPlayerRagdoll.advance`), which plans its poser. Once everything that tick
//! does is native the yard takes it over: the body's own processing stops and the yard reads what the tick needs
//! from the body's properties and writes back what it changed, so whatever else reads or writes the body (`expire`,
//! `wake`, a shot) finds it as the script would leave it. A tick with an event (a landing, a stall, a rest) runs the
//! script's own functions in the script's order, and gives the body back to its script until it is ready again.
//! A body whose script overrides a hook never joins (`GSPlayerRagdoll.can_yard`).

use super::pass::{
    BRAKE, CAP, CONES, DRIVE, GSSimRagdollFade, JOIN, NOTE, REACH, WALLS, about_fade,
};
use super::{GSSimRagdollPose, LANDED, from_godot, to_godot};
use crate::names::{held, names, read, write};
use godot::builtin::AnyArray;
use godot::classes::{Engine, INode, Node, Node3D, Script, Skeleton3D, Time};
use godot::prelude::*;
use gs_sim_math::clampf;

/// The script's `LIMB_SPIN_CEILING`, `LIMB_SPIN_START_CEILING` and `LIMB_SPIN_FREE_SECONDS`.
const SPIN_CEILING: f64 = 10.0;
const SPIN_START_CEILING: f64 = 18.0;
const SPIN_FREE_SECONDS: f64 = 0.4;
/// The script's `DRIVE_FULL`, `DRIVE_LAND_FADE` and `DRIVE_GRIP`.
const DRIVE_FULL: f64 = 0.35;
const DRIVE_LAND_FADE: f64 = 0.15;
const DRIVE_GRIP: f64 = 0.05;
/// The script's `LEAD` and `LEAD_STEPS`.
const LEAD: f64 = 1.0;
const LEAD_STEPS: f64 = 8.0;

names!(Keys {
    age, settled, expiring, landed, rules,
    skel = "_skel", skel_base = "_skel_base", parts = "_parts", body,
    poser = "_poser", keeper = "_keeper", keeper_copies = "_keeper_copies", fade_of = "_fade",
    armed = "_armed", stepping = "_stepping", fusable = "_fusable", sim_from = "_sim_from",
    offered_to = "_offered_to", reach_turns_native = "_reach_turns_native", cones_native = "_cones_native",
    tied_to = "_tied_to", ties_native = "_ties_native",
    bends = "_bends", brake_poser = "_brake_poser", brakes_native = "_brakes_native",
    driven = "_driven", driven_to = "_driven_to", drives_native = "_drives_native", drive_left = "_drive_left",
    plank_axis = "_plank_axis", jointed_on_land = "_jointed_on_land",
    reach_turn = "_reach_turn", steps_noted = "_steps_noted", still_for = "_still_for",
    fade_from = "_fade_from", fade_len = "_fade_len", fade_pivot = "_fade_pivot",
    lifetime, fade, hold_walls, collision_mask, drive_time, drive_strength,
    native_pose, fused, reach, keep_joined, brake, cone_brake, smooth, seeded, yarded,
    enabled, add_usec, ragdoll,
    can_yard, advance, expire, process = "_process", land = "_land", stall_or_settle = "_stall_or_settle",
    pose_bones = "_pose_bones", after_step_native = "_after_step_native", hold_together = "_hold_together",
    drive_to_clip = "_drive_to_clip", brake_bends = "_brake_bends", brake_cones = "_brake_cones",
    cap_limb_spin = "_cap_limb_spin", note_step = "_note_step", plan_fade = "_plan_fade",
});

/// `GSPlayerRagdoll`'s switches, read once a tick.
#[derive(Clone, Copy, Default)]
struct Switches {
    on: bool,
    reach: bool,
    keep_joined: bool,
    brake: bool,
    cone_brake: bool,
}

/// What a tick reads of one `GSPlayerRagdollRules`.
struct Limits {
    of: InstanceId,
    lifetime: f64,
    fade: f64,
    hold_walls: bool,
    mask: u32,
    drive_time: f64,
    drive_strength: f64,
}

/// A body the yard ticks. A lying one has no `fall`.
struct Resident {
    body: Gd<Node>,
    fall: Option<Falling>,
}

struct Falling {
    poser: Gd<GSSimRagdollPose>,
    skeleton: Gd<Skeleton3D>,
    base_inverse: Transform3D,
    steps_noted: i64,
}

/// What became of a resident's tick.
enum After {
    Stay,
    /// Its script has it again, and this tick is done.
    Leave,
    /// Its script has it again and still has to run this tick.
    Hand,
}

/// Ticks and draws the ragdolls of one `GSPlayerRagdolls`; a child of it, after the bodies.
#[derive(GodotClass)]
#[class(base = Node)]
pub struct GSSimRagdollYard {
    keys: Keys,
    script: Option<Gd<Script>>,
    cost: Option<Gd<Script>>,
    waiting: Vec<Gd<Node>>,
    residents: Vec<Resident>,
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimRagdollYard {
    fn init(base: Base<Node>) -> Self {
        Self {
            keys: Keys::default(),
            script: None,
            cost: None,
            waiting: Vec::new(),
            residents: Vec::new(),
            base,
        }
    }

    fn physics_process(&mut self, delta: f64) {
        if self.waiting.is_empty() && self.residents.is_empty() {
            return;
        }
        let Some(script) = self.script.clone() else {
            return;
        };
        let k = &self.keys;
        let since = self
            .cost
            .as_ref()
            .filter(|c| read::<bool>(c, &k.enabled))
            .map(|_| Time::singleton().get_ticks_usec());
        let switches = Switches {
            on: read::<bool>(&script, &k.yarded)
                && read::<bool>(&script, &k.native_pose)
                && read::<bool>(&script, &k.fused),
            reach: read(&script, &k.reach),
            keep_joined: read(&script, &k.keep_joined),
            brake: read(&script, &k.brake),
            cone_brake: read(&script, &k.cone_brake),
        };
        let mut limits: Option<Limits> = None;
        let mut waiting = Vec::new();
        let mut residents = Vec::with_capacity(self.residents.len() + self.waiting.len());
        for mut resident in std::mem::take(&mut self.residents) {
            if gone(&resident.body) {
                continue;
            }
            match tick(k, &mut resident, switches, &mut limits, delta) {
                After::Stay => residents.push(resident),
                After::Leave => waiting.push(resident.body),
                After::Hand => {
                    // Its own processing resumes with the next step; this one is run for it.
                    let mut body = resident.body;
                    body.call(&k.advance, &[delta.to_variant()]);
                    waiting.push(body);
                }
            }
        }
        // These ticked themselves before the yard did, so one that is ready joins from the next step on.
        for body in std::mem::take(&mut self.waiting) {
            if gone(&body) {
                continue;
            }
            match join(k, &body, switches, &mut limits, delta) {
                Some(resident) => residents.push(resident),
                None => waiting.push(body),
            }
        }
        self.residents = residents;
        self.waiting = waiting;
        if let (Some(since), Some(cost)) = (since, self.cost.as_mut()) {
            let spent = Time::singleton().get_ticks_usec().saturating_sub(since) as i64;
            let system = self.keys.ragdoll.to_variant();
            cost.call(&self.keys.add_usec, &[system, spent.to_variant()]);
        }
    }

    fn process(&mut self, delta: f64) {
        if self.residents.iter().all(|r| r.fall.is_none()) {
            return;
        }
        let Some(script) = self.script.as_ref() else {
            return;
        };
        let k = &self.keys;
        if !read::<bool>(script, &k.smooth) {
            return;
        }
        let seeded = read::<bool>(script, &k.seeded);
        let fraction = Engine::singleton().get_physics_interpolation_fraction();
        for resident in &mut self.residents {
            let Some(fall) = resident.fall.as_mut() else {
                continue;
            };
            let body = &mut resident.body;
            if gone(body) || read::<bool>(body, &k.settled) {
                continue;
            }
            if !same(body, &k.keeper, &fall.poser) || !fall.skeleton.is_instance_valid() {
                body.call(&k.process, &[delta.to_variant()]);
                continue;
            }
            let at = led(fraction, seeded, fall.steps_noted);
            let copies = !read::<bool>(body, &k.expiring);
            let mut poser = fall.poser.bind_mut();
            poser.draw_between(&mut fall.skeleton, &fall.base_inverse, at);
            if copies {
                poser.move_copies(at);
            }
        }
    }
}

#[godot_api]
impl GSSimRagdollYard {
    /// Gives the yard `GSPlayerRagdoll`'s script, whose static switches it obeys, and `GSFrameCost`'s to report to.
    #[func]
    fn open(&mut self, ragdoll: Gd<Script>, cost: Option<Gd<Script>>) {
        crate::calls::hit("GSSimRagdollYard.open");
        self.script = Some(ragdoll);
        self.cost = cost;
    }

    /// Takes a new body in. It ticks itself until the yard can. Call it deferred: a body may be built by a script
    /// the yard's own tick called.
    #[func]
    fn add(&mut self, body: Option<Gd<Node>>) {
        crate::calls::hit("GSSimRagdollYard.add");
        if let Some(body) = body {
            self.waiting.push(body);
        }
    }

    /// How many bodies the yard itself ticks now: x falling, y lying.
    #[func]
    fn held_count(&self) -> Vector2i {
        crate::calls::hit("GSSimRagdollYard.held_count");
        let falling = self.residents.iter().filter(|r| r.fall.is_some()).count();
        Vector2i::new(falling as i32, (self.residents.len() - falling) as i32)
    }
}

/// A property that holds an array, typed or not; empty when it does not. An array is shared, not copied.
fn list(of: &Gd<Node>, name: &StringName) -> AnyArray {
    of.get(name)
        .try_to()
        .unwrap_or_else(|_| VarArray::new().upcast_any_array())
}

fn gone(body: &Gd<Node>) -> bool {
    !body.is_instance_valid() || body.is_queued_for_deletion()
}

/// Whether [param name] holds [param poser].
fn same(body: &Gd<Node>, name: &StringName, poser: &Gd<GSSimRagdollPose>) -> bool {
    held::<GSSimRagdollPose>(body, name).is_some_and(|p| p == *poser)
}

/// The script's `_led`.
fn led(fraction: f64, seeded: bool, steps_noted: i64) -> f64 {
    if !seeded {
        return fraction;
    }
    let lead = LEAD * (1.0 - ((steps_noted - 1) as f64 + fraction) / LEAD_STEPS);
    fraction + if lead > 0.0 { lead } else { 0.0 }
}

/// Godot's `smoothstep`.
fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    let s = clampf((x - from) / (to - from), 0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// The body's rules, read again only when the last body had others.
fn limits_of<'a>(k: &Keys, body: &Gd<Node>, kept: &'a mut Option<Limits>) -> Option<&'a Limits> {
    let rules = held::<Object>(body, &k.rules)?;
    let of = rules.instance_id();
    if kept.as_ref().is_none_or(|l| l.of != of) {
        *kept = Some(Limits {
            of,
            lifetime: read(&rules, &k.lifetime),
            fade: read(&rules, &k.fade),
            hold_walls: read(&rules, &k.hold_walls),
            mask: u32::try_from(read::<i64>(&rules, &k.collision_mask)).unwrap_or_default(),
            drive_time: read(&rules, &k.drive_time),
            drive_strength: read(&rules, &k.drive_strength),
        });
    }
    kept.as_ref()
}

/// The passes a falling body's tick runs, with `poser`, all of them native; `None` when its script must.
fn passes(
    k: &Keys,
    body: &Gd<Node>,
    poser: &Gd<GSSimRagdollPose>,
    switches: Switches,
    limits: &Limits,
    delta: f64,
) -> Option<i64> {
    if !same(body, &k.poser, poser)
        || !same(body, &k.keeper, poser)
        || !same(body, &k.offered_to, poser)
        || !read::<bool>(body, &k.armed)
        || !body.is_inside_tree()
    {
        return None;
    }
    let mut flags = NOTE;
    if switches.reach && limits.hold_walls {
        if !read::<bool>(body, &k.reach_turns_native) {
            return None;
        }
        flags |= REACH;
    }
    if switches.keep_joined {
        if !same(body, &k.tied_to, poser) || !read::<bool>(body, &k.ties_native) {
            return None;
        }
        flags |= JOIN;
        if limits.hold_walls {
            flags |= WALLS;
        }
    }
    if switches.brake && delta > 0.0 && !list(body, &k.bends).is_empty() {
        if !same(body, &k.brake_poser, poser) || !read::<bool>(body, &k.brakes_native) {
            return None;
        }
        flags |= BRAKE;
    }
    if switches.cone_brake && delta > 0.0 {
        if !read::<bool>(body, &k.cones_native) {
            return None;
        }
        flags |= CONES;
    }
    if !list(body, &k.driven).is_empty() {
        if !same(body, &k.driven_to, poser) || !read::<bool>(body, &k.drives_native) {
            return None;
        }
        flags |= DRIVE;
    }
    Some(flags)
}

/// Takes a body over from its script, if every part of its tick is native now.
fn join(
    k: &Keys,
    body: &Gd<Node>,
    switches: Switches,
    limits: &mut Option<Limits>,
    delta: f64,
) -> Option<Resident> {
    let mut body = body.clone();
    if !switches.on || !body.is_physics_processing() {
        return None;
    }
    if read::<bool>(&body, &k.settled) {
        if body.is_processing() || !able(k, &mut body) {
            return None;
        }
        body.set_physics_process(false);
        return Some(Resident { body, fall: None });
    }
    if read::<i64>(&body, &k.stepping) != 1
        || read::<i64>(&body, &k.fusable) != 1
        || !body.is_processing()
        || !read::<bool>(&body, &k.keeper_copies)
        || read::<bool>(&body, &k.jointed_on_land)
        || read::<Vector3>(&body, &k.plank_axis) != Vector3::ZERO
    {
        return None;
    }
    let poser = held::<GSSimRagdollPose>(&body, &k.poser)?;
    let skeleton = held::<Skeleton3D>(&body, &k.skel)?;
    let _ready = passes(
        k,
        &body,
        &poser,
        switches,
        limits_of(k, &body, limits)?,
        delta,
    )?;
    if !able(k, &mut body) {
        return None;
    }
    let base: Transform3D = read(&body, &k.skel_base);
    let steps_noted = read(&body, &k.steps_noted);
    body.set_physics_process(false);
    body.set_process(false);
    Some(Resident {
        body,
        fall: Some(Falling {
            poser,
            skeleton,
            base_inverse: to_godot(&from_godot(&base).affine_inverse()),
            steps_noted,
        }),
    })
}

/// The script's answer whether its class leaves the tick to the yard; it keeps the answer itself.
fn able(k: &Keys, body: &mut Gd<Node>) -> bool {
    body.call(&k.can_yard, &[]).try_to().unwrap_or(false)
}

/// One physics step of a resident: the script's `advance`.
fn tick(
    k: &Keys,
    resident: &mut Resident,
    switches: Switches,
    limits: &mut Option<Limits>,
    delta: f64,
) -> After {
    let body = &mut resident.body;
    // Its script was switched on again by someone, and ticked it already.
    if body.is_physics_processing() {
        body.set_process(true);
        return After::Leave;
    }
    let settled = read::<bool>(body, &k.settled);
    let limits =
        limits_of(k, body, limits).filter(|_| switches.on && settled == resident.fall.is_none());
    let flags = match (&resident.fall, limits) {
        (None, Some(_)) => Some(0),
        (Some(fall), Some(limits)) if fall.skeleton.is_instance_valid() => {
            passes(k, body, &fall.poser, switches, limits, delta)
        }
        _ => None,
    };
    let (Some(flags), Some(limits)) = (flags, limits) else {
        release(body, resident.fall.is_some());
        return After::Hand;
    };
    let age = read::<f64>(body, &k.age) + delta;
    write(body, &k.age, age);
    let mut left = false;
    if let Some(fall) = resident.fall.as_mut() {
        let simulated = age - read::<f64>(body, &k.sim_from);
        let landed = read::<bool>(body, &k.landed);
        let asked = fall
            .poser
            .bind_mut()
            .advance(delta, age, simulated, landed, false);
        if asked == 0 {
            follow_step(k, body, fall, flags, limits, delta, age, landed);
        } else {
            release(body, true);
            left = true;
            answer(k, body, &fall.poser, asked, delta);
        }
    }
    if gone(body) {
        return After::Leave;
    }
    if !read::<bool>(body, &k.expiring) && age >= limits.lifetime {
        body.call(&k.expire, &[limits.fade.to_variant()]);
    }
    if read::<bool>(body, &k.expiring) {
        fade(k, body, age);
    }
    if left {
        // `answer` noted the step unless the native passes did.
        After::Leave
    } else {
        After::Stay
    }
}

/// Gives a body its own processing back.
fn release(body: &mut Gd<Node>, falling: bool) {
    body.set_physics_process(true);
    if falling {
        body.set_process(true);
    }
}

/// The script's `_after_step_native` for a tick without an event.
#[allow(clippy::too_many_arguments)]
fn follow_step(
    k: &Keys,
    body: &mut Gd<Node>,
    fall: &mut Falling,
    mut flags: i64,
    limits: &Limits,
    delta: f64,
    age: f64,
    landed: bool,
) {
    let mut grip = -1.0;
    if flags & DRIVE != 0 {
        grip = drive_grip(k, body, limits, delta, age, landed);
        if grip < 0.0 {
            flags &= !DRIVE;
        }
    }
    let mut turn = read::<i64>(body, &k.reach_turn);
    if flags & REACH != 0 {
        turn = 1 - turn;
        write(body, &k.reach_turn, turn);
    }
    flags |= CAP;
    let ceiling = if age >= SPIN_FREE_SECONDS {
        SPIN_CEILING
    } else {
        SPIN_START_CEILING
    };
    fall.steps_noted = read::<i64>(body, &k.steps_noted) + 1;
    write(body, &k.steps_noted, fall.steps_noted);
    fall.poser.bind_mut().run_passes(
        Some(fall.skeleton.clone()),
        fall.base_inverse,
        flags,
        turn,
        limits.mask,
        delta,
        age,
        grip,
        ceiling,
    );
}

/// The script's `_drive_grip`, for a body that still has driven joints.
fn drive_grip(
    k: &Keys,
    body: &mut Gd<Node>,
    limits: &Limits,
    delta: f64,
    age: f64,
    landed: bool,
) -> f64 {
    let mut left = read::<f64>(body, &k.drive_left);
    if landed {
        left -= delta / DRIVE_LAND_FADE;
        write(body, &k.drive_left, left);
    }
    let hold = (1.0 - smoothstep(DRIVE_FULL, 1.0, age / limits.drive_time)) * left;
    if hold <= 0.0 {
        list(body, &k.driven).clear();
        write(body, &k.driven_to, Variant::nil());
        return -1.0;
    }
    1.0 - (-delta * limits.drive_strength * hold / DRIVE_GRIP).exp()
}

/// A tick whose step answered: the script's `_step_native` from there on, its passes and its note.
fn answer(k: &Keys, body: &mut Gd<Node>, poser: &Gd<GSSimRagdollPose>, asked: i32, delta: f64) {
    if asked & LANDED != 0 {
        let hard = clampf(poser.bind().landing_speed() / 4.0, 0.3, 1.0);
        let at = list(body, &k.parts)
            .front()
            .and_then(|part| part.try_to::<Gd<Object>>().ok())
            .and_then(|part| held::<Node3D>(&part, &k.body))
            .map_or(Vector3::ZERO, |part| part.get_global_position());
        body.call(&k.land, &[at.to_variant(), hard.to_variant()]);
    }
    let still_for = poser.bind().rested();
    write(body, &k.still_for, still_for);
    body.call(&k.stall_or_settle, &[]);
    body.call(&k.pose_bones, &[]);
    let step = [delta.to_variant()];
    let ran: i64 = body.call(&k.after_step_native, &step).try_to().unwrap_or(0);
    if ran == 0 {
        body.call(&k.hold_together, &[]);
        body.call(&k.drive_to_clip, &step);
        body.call(&k.brake_bends, &step);
        body.call(&k.brake_cones, &step);
        body.call(&k.cap_limb_spin, &[]);
    }
    if ran != 2 {
        body.call(&k.note_step, &[]);
    }
}

/// The fade of a dying body, and its end.
fn fade(k: &Keys, body: &mut Gd<Node>, age: f64) {
    let from = read::<f64>(body, &k.fade_from);
    let length = read::<f64>(body, &k.fade_len);
    let left = 1.0 - clampf((age - from) / length.max(0.01), 0.0, 1.0);
    if held::<GSSimRagdollFade>(body, &k.fade_of).is_none() {
        body.call(&k.plan_fade, &[]);
    }
    if let Some(mut fade) = held::<GSSimRagdollFade>(body, &k.fade_of) {
        let about = about_fade(left, read(body, &k.fade_pivot));
        fade.bind_mut().fade_to(left, &about);
    }
    if left <= 0.0 {
        body.queue_free();
    }
}
