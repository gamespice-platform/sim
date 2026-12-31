//! `GSSimRagdollStep`: a whole physics step of a ragdoll its own script ticks: one the yard has not taken over yet,
//! one still in one piece, a topple, or any step with an event. The script is asked back for what happens once: the
//! plan of a new set of parts, a landing, a plank let go, coming to rest, the fade's start.

use super::bodies::{GSSimRagdollBodies, drive, hooks, live, skeleton};
use super::pass::{BRAKE, CAP, CONES, DRIVE, JOIN, NOTE, REACH, WALLS};
use super::topple::GSSimRagdollTopple;
use super::yard::{Keys, Limits, Switches, ceiling, drive_grip, fade, gone, limits_of, list, same};
use super::{GSSimRagdollPose, LANDED, from_godot, to_godot};
use crate::names::{held, read, write};
use godot::classes::{Node, Node3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_math::clampf;
use std::rc::Rc;

/// `GSPlayerRagdollRules.Style.TOPPLE`.
const TOPPLE: i64 = 2;
/// The script's `PLANK_PUSH_SECONDS`, `PLANK_STALL_SECONDS` and `PLANK_GIVE_UP_AGE`.
const PUSH_SECONDS: f64 = 1.0;
const STALL_SECONDS: f64 = 0.15;
const GIVE_UP_AGE: f64 = 2.5;
/// A stalled plank leaning no further than this (its up against the world's) still stands: it lets go.
const STALL_UP: f32 = 0.55;

thread_local! {
    static KEYS: Rc<Keys> = Rc::new(Keys::default());
}

/// Steps one `GSPlayerRagdoll` for its script.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRagdollStep {}

#[godot_api]
impl GSSimRagdollStep {
    /// Ages [param body] by [param delta]: the topple or the fall, the land check, settling and the fade.
    #[func(gd_self)]
    fn advance(_this: Gd<Self>, body: Option<Gd<Node>>, delta: f64) {
        crate::calls::hit("GSSimRagdollStep.advance");
        if let Some(mut body) = body {
            advance(&KEYS.with(Rc::clone), &mut body, delta);
        }
    }
}

pub(crate) fn tick(mut body: Gd<Node>, delta: f64) {
    advance(&KEYS.with(Rc::clone), &mut body, delta);
}

/// One physics step of a body the yard does not hold.
pub(super) fn advance(k: &Keys, body: &mut Gd<Node>, delta: f64) {
    let age = read::<f64>(body, &k.age) + delta;
    write(body, &k.age, age);
    let mut noted = false;
    if read::<i64>(body, &k.style) == TOPPLE {
        if !read::<bool>(body, &k.settled) {
            topple(k, body, delta);
            pose(k, body);
        }
    } else if !read::<bool>(body, &k.settled)
        && held::<Object>(body, &k.rules).is_some()
        && held::<Object>(body, &k.reaction).is_some()
    {
        keep_tipping(k, body, delta);
        step(k, body, delta, age);
        noted = follow(k, body, delta, age);
    }
    if gone(body) {
        return;
    }
    if let Some(rules) = held::<Object>(body, &k.rules)
        && !read::<bool>(body, &k.expiring)
        && age >= read::<f64>(&rules, &k.lifetime)
    {
        if hooks::stock(body) {
            live::expire(&mut body.clone().cast(), read(&rules, &k.fade));
        } else {
            body.call(&k.expire, &[rules.get(&k.fade)]);
        }
    }
    if read::<bool>(body, &k.expiring) {
        fade(k, body, age);
    }
    if !noted {
        note(k, body);
    }
}

/// Notes where the step left the parts. The script's `_note_step` is asked only for the first step of a set of parts
/// and for a body come to rest.
fn note(k: &Keys, body: &mut Gd<Node>) {
    let settled = read::<bool>(body, &k.settled);
    if !settled
        && body.is_processing()
        && let Some(mut keeper) = held::<GSSimRagdollPose>(body, &k.keeper)
    {
        let noted = read::<i64>(body, &k.steps_noted) + 1;
        write(body, &k.steps_noted, noted);
        keeper.bind_mut().note_between();
    } else if !settled || body.is_processing() {
        if hooks::stock(body) {
            hooks::note(&mut body.clone().cast());
        } else {
            body.call(&k.note_step, &[]);
        }
    }
}

/// The body's poser; its script plans one for a new set of parts.
fn poser(k: &Keys, body: &mut Gd<Node>) -> Option<Gd<GSSimRagdollPose>> {
    if let Some(poser) = held(body, &k.poser) {
        return Some(poser);
    }
    if hooks::stock(body) {
        return Some(skeleton::plan(&mut body.clone().cast()));
    }
    body.call(&k.plan_native, &[]);
    held(body, &k.poser)
}

/// The skeleton and what takes the world into its bones' space.
fn space(k: &Keys, body: &Gd<Node>) -> (Option<Gd<Skeleton3D>>, Transform3D) {
    match held::<Skeleton3D>(body, &k.skel) {
        Some(skeleton) => {
            let base: Transform3D = read(body, &k.skel_base);
            let inverse = to_godot(&from_godot(&base).affine_inverse());
            (Some(skeleton), inverse)
        }
        None => (None, Transform3D::IDENTITY),
    }
}

/// Puts every carried bone where its part now is.
fn pose(k: &Keys, body: &mut Gd<Node>) {
    let (Some(mut skeleton), inverse) = space(k, body) else {
        return;
    };
    if let Some(mut poser) = poser(k, body) {
        poser
            .bind_mut()
            .write_bones(&mut skeleton, &from_godot(&inverse));
    }
}

/// Turns a toppling body on; flat, it has landed and lies still.
fn topple(k: &Keys, body: &mut Gd<Node>, delta: f64) {
    let Some(mut turning) = held::<GSSimRagdollTopple>(body, &k.topple) else {
        return;
    };
    let flat = turning.bind_mut().turn_on(delta);
    if flat {
        let pivot = body.get(&k.topple_pivot);
        if hooks::stock(body) {
            GSSimRagdollBodies::land(body.clone().cast(), pivot.to(), 1.0);
        } else {
            body.call(&k.land, &[pivot, 1.0.to_variant()]);
        }
        write(body, &k.settled, true);
        body.emit_signal(&k.settled_now, &[]);
    }
}

/// The body's only part and its node; `None` once it is more than one piece.
fn one_piece(k: &Keys, body: &Gd<Node>) -> Option<(Gd<Object>, Gd<Node3D>)> {
    let parts = list(body, &k.parts);
    if parts.len() != 1 {
        return None;
    }
    let part = parts.front()?.try_to::<Gd<Object>>().ok()?;
    let node = held::<Node3D>(&part, &k.body)?;
    Some((part, node))
}

/// Keeps a face plant turning until its weight is past the toes: one shove is lost to contact when a box lies
/// flush, so below the tipping angle the spin is topped up. A wall still stops it, and the push gives up after a
/// second. One that lands limp lets go once it leans.
fn keep_tipping(k: &Keys, body: &mut Gd<Node>, delta: f64) {
    let landed = read::<bool>(body, &k.landed);
    let limp = read::<bool>(body, &k.jointed_on_land);
    let axis = read::<Vector3>(body, &k.plank_axis);
    if (!limp || landed) && axis == Vector3::ZERO {
        return;
    }
    let piece = one_piece(k, body);
    if limp
        && !landed
        && let Some((_, node)) = &piece
    {
        let up = node.get_global_basis().col_b().y;
        if f64::from(up) < read::<f64>(body, &k.plank_let_go_up) {
            if hooks::stock(body) {
                GSSimRagdollBodies::release_plank(body.clone().cast());
            } else {
                body.call(&k.let_go, &[]);
            }
            return;
        }
    }
    if axis == Vector3::ZERO {
        return;
    }
    let time = read::<f64>(body, &k.plank_time) + delta;
    write(body, &k.plank_time, time);
    let pushed = match piece {
        Some((part, _)) if !landed && time <= PUSH_SECONDS => {
            let size = read(&part, &k.size);
            let middle = read(&part, &k.local_centre);
            let pivot = read(body, &k.plank_pivot);
            poser(k, body).is_some_and(|mut p| p.bind_mut().tip(size, middle, axis, pivot))
        }
        _ => false,
    };
    if !pushed {
        write(body, &k.plank_axis, Vector3::ZERO);
    }
}

/// The wall checks, the rest clock and the bones, and what the step asks for.
fn step(k: &Keys, body: &mut Gd<Node>, delta: f64, age: f64) {
    if held::<GSSimRagdollPose>(body, &k.poser).is_none() || !read::<bool>(body, &k.armed) {
        if hooks::stock(body) {
            hooks::arm(&mut body.clone().cast());
        } else {
            body.call(&k.arm_native, &[]);
        }
    }
    let Some(mut poser) = held::<GSSimRagdollPose>(body, &k.poser) else {
        return;
    };
    let simulated = age - read::<f64>(body, &k.sim_from);
    let landed = read(body, &k.landed);
    let limp = read(body, &k.jointed_on_land);
    let asked = poser
        .bind_mut()
        .advance(delta, age, simulated, landed, limp);
    if asked != 0 {
        answer(k, body, &poser, asked, age);
    }
}

/// A step that asked for something: a landing, a stalled plank or a body at rest; its bones are posed after it.
pub(super) fn answer(
    k: &Keys,
    body: &mut Gd<Node>,
    poser: &Gd<GSSimRagdollPose>,
    asked: i32,
    age: f64,
) {
    if asked & LANDED != 0 {
        let hard = clampf(poser.bind().landing_speed() / 4.0, 0.3, 1.0);
        let at = list(body, &k.parts)
            .front()
            .and_then(|part| part.try_to::<Gd<Object>>().ok())
            .and_then(|part| held::<Node3D>(&part, &k.body))
            .map_or(Vector3::ZERO, |part| part.get_global_position());
        if hooks::stock(body) {
            GSSimRagdollBodies::land(body.clone().cast(), at, hard);
        } else {
            body.call(&k.land, &[at.to_variant(), hard.to_variant()]);
        }
    }
    let still = poser.bind().rested();
    write(body, &k.still_for, still);
    stall_or_settle(k, body, still, age);
    pose(k, body);
}

/// Lets a plank that stopped short of flat go limp, and stops a body that has come to rest.
fn stall_or_settle(k: &Keys, body: &mut Gd<Node>, still: f64, age: f64) {
    if read::<bool>(body, &k.jointed_on_land)
        && !read::<bool>(body, &k.landed)
        && (still >= STALL_SECONDS || age >= GIVE_UP_AGE)
        && let Some((_, node)) = one_piece(k, body)
        && node.get_global_basis().col_b().y.abs() > STALL_UP
    {
        if hooks::stock(body) {
            GSSimRagdollBodies::release_plank(body.clone().cast());
        } else {
            body.call(&k.let_go, &[]);
        }
        return;
    }
    let Some(rules) = held::<Object>(body, &k.rules) else {
        return;
    };
    let simulated = age - read::<f64>(body, &k.sim_from);
    if still >= read::<f64>(&rules, &k.settle_time)
        || simulated >= read::<f64>(&rules, &k.max_sim_time)
    {
        if hooks::stock(body) {
            GSSimRagdollBodies::freeze_all(body.clone().cast());
        } else {
            body.call(&k.freeze_all, &[]);
        }
    }
}

/// The passes after the step: parts held out of walls, joints tied back, the clip drive, the brakes on bends,
/// cones and spin. True when they noted the step.
pub(super) fn follow(k: &Keys, body: &mut Gd<Node>, delta: f64, age: f64) -> bool {
    let Some(mut poser) = poser(k, body) else {
        return false;
    };
    let mut kept: Option<Limits> = None;
    let Some(limits) = limits_of(k, body, &mut kept) else {
        return false;
    };
    let switches = Switches::of(k, body);
    let mut flags = plan(k, body, &poser, switches, limits, delta);
    let landed = read::<bool>(body, &k.landed);
    let mut grip = -1.0;
    if !list(body, &k.driven).is_empty() {
        if !same(body, &k.driven_to, &poser) {
            if hooks::stock(body) {
                drive::hand_driven(&mut body.clone().cast(), &poser);
            } else {
                body.call(&k.hand_driven, &[]);
            }
        }
        grip = drive_grip(k, body, limits, delta, age, landed);
        if grip >= 0.0 && read::<bool>(body, &k.drives_native) {
            flags |= DRIVE;
        }
    }
    let mut turn = read::<i64>(body, &k.reach_turn);
    if flags & REACH != 0 {
        turn = 1 - turn;
        write(body, &k.reach_turn, turn);
    }
    let noted =
        !read::<bool>(body, &k.settled) && same(body, &k.keeper, &poser) && body.is_processing();
    if noted {
        flags |= NOTE;
        let steps = read::<i64>(body, &k.steps_noted) + 1;
        write(body, &k.steps_noted, steps);
    }
    let (skeleton, inverse) = space(k, body);
    poser.bind_mut().run_passes(
        skeleton,
        inverse,
        flags | CAP,
        turn,
        limits.mask,
        delta,
        age,
        grip,
        ceiling(age),
    );
    noted
}

/// The passes that run this step; the script hands a new poser its limbs, joints and bends first.
fn plan(
    k: &Keys,
    body: &mut Gd<Node>,
    poser: &Gd<GSSimRagdollPose>,
    switches: Switches,
    limits: &Limits,
    delta: f64,
) -> i64 {
    if !same(body, &k.offered_to, poser) {
        if hooks::stock(body) {
            drive::offer(&mut body.clone().cast(), poser);
        } else {
            body.call(&k.offer_limbs, &[]);
        }
    }
    let walls = limits.hold_walls && body.is_inside_tree();
    let mut flags = 0;
    if switches.reach && walls && read::<bool>(body, &k.reach_turns_native) {
        flags |= REACH;
    }
    if switches.keep_joined {
        if !same(body, &k.tied_to, poser) {
            if hooks::stock(body) {
                drive::links(&mut body.clone().cast(), poser);
            } else {
                body.call(&k.tie_native, &[]);
            }
        }
        if read::<bool>(body, &k.ties_native) {
            flags |= JOIN;
            if walls {
                flags |= WALLS;
            }
        }
    }
    if switches.brake && delta > 0.0 && !list(body, &k.bends).is_empty() {
        if !same(body, &k.brake_poser, poser) {
            write(body, &k.brake_poser, poser.clone());
            let taken = if hooks::stock(body) {
                drive::bends(&body.clone().cast(), poser).to_variant()
            } else {
                body.call(&k.hand_bends, &[])
            };
            body.set(&k.brakes_native, &taken);
        }
        if read::<bool>(body, &k.brakes_native) {
            flags |= BRAKE;
        }
    }
    if switches.cone_brake && delta > 0.0 && read::<bool>(body, &k.cones_native) {
        flags |= CONES;
    }
    flags
}
