//! A frame's armed figures stepped whole: what each needs is read off its node, checked against what its slot was told,
//! stepped by `frames_run` and written back, with no script per figure. A figure that needs any script (an event, a
//! hook, a setting its slot was not told) is left untouched and named, and the script steps it. Drawing only.

pub(crate) mod staged;

use std::rc::Rc;

use godot::builtin::math::ApproxEq;
use godot::builtin::{AnyArray, AnyDictionary, VarArray};
use godot::classes::{Animation, AnimationPlayer, Engine, Node3D, PhysicsRayQueryParameters3D};
use godot::obj::InstanceId;
use godot::prelude::*;

use crate::figure_batch::{CARRY_CHANGED, CARRY_STEPPED, MIND_ROW};
use crate::figure_frame::{BEFORE, DRAWN, EXPLICIT, GIVEN, LANDING, OUT, ROW, SEEN, toward};
use crate::figure_held::to_figure;
use crate::figure_steps::GSSimFigureSteps;
use crate::figure_ticks::GSSimFigureTicks;
use crate::killview_roster::names;
use crate::roster_tick::{field, is, put};
pub(crate) use staged::Settling;

/// A due figure as `run` answers it: entry, owed seconds, speed, seen, distance.
const DUE: usize = 5;
/// A figure handed back: its place in `due`, its answer (or `LEFT`) from the step, what script is owed.
const BACK: usize = 2 + OUT;
const LEFT: f64 = -1.0;

/// What a drawn figure still owes its script.
const NOTE_SPRINT: i64 = 1;
const NOTE_SUPPORT: i64 = 2;
const NOTE_REGRIP: i64 = 4;
const NOTE_WORN: i64 = 8;
const NOTE_CARRY: i64 = 16;

const HOLD_GUN: i64 = 1;
const OWN_THIRD: i64 = 0;
const FREE_FROM: f64 = 0.3;
const FLOOR_NORMAL: f32 = 0.7;
pub(crate) const FIST_SECONDS: f64 = 0.15;
const RUN_SECONDS: f64 = 0.2;
const RUN_STRIDE: f64 = 2.4;

const IN_TREE: i64 = 1;
const GRIP: i64 = 2;
const TWO_HANDED: i64 = 4;

const PUMPING: i64 = 4;
const BACKWARD: i64 = 16;
const SPRINT_CLIP: i64 = 32;

const EASED: i64 = 1;
const SUPPORTED: i64 = 2;
const RESOLVED: i64 = 4;

names! {
    _action_full, _action_left, _anim, _applied_twist, _applied_up, _bound_carry, _bound_mind, _bound_motion, _carry_n,
    _climb, _clip_seeded, _clips, _clips_far, _crawl, _ease, _flight_drop, _fold, _frame_armed, _frame_clips,
    _frame_done, _frame_gain, _frame_over, _frame_rates, _frame_source, _frame_span, _frame_tf_ok, _frame_tf_on,
    _frame_up, _hold_left, _holds, _air_legs, _landing, _lift_allowed, _lift_mask, _lift_reach, _lift_was, _limit_args,
    _lower_tune, _mind, _mind_flags, _mind_tune, _model, _model_basis, _model_origin, _mood_frame, _motion, _n, _native,
    _native_stale, _on_floor_before, _overlay_blend, _overlay_gain, _overlay_loop, _overlay_n, _overlay_rate,
    _overlay_time, _overlay_tracks, _overlay_weight, _overlay_wrote, _own, _own_back, _prop_pitch, _rate_anim,
    _rate_clips, _rate_set, _rig, _rig_carry, _rig_clip, _rig_ease, _rig_skeleton, _skeleton, _speed, _sprint,
    _sprint_clip, _sprint_shown, _st_delta, _st_facing, _st_far, _st_held, _st_plan, _st_seen, _st_speed,
    _st_supported, _st_up, _st_wanted, _state, _step_bound, _step_plans, _step_slot, _support_local, _support_weight,
    _swim_pitch, _tick_native, _tick_slot, _told_arm, _told_basis, _told_clips, _told_hand, _told_height, _told_node,
    _told_offset, _told_origin, _told_slot, _told_style, _told_wrap, _tuned, _worn, _wrap_w, action, aim, aim_pitch,
    along_speed, arm_turn_rate, arms, at, backward, carry, charge, clip, cocked, crouch_amount, downed, driving, eased,
    explicit, fist, fist_to, floor_lift, floor_mask, floor_reach, height, hide_head, hold, kind, left, legs,
    limb_turn_rate, mode, move_pose, overlay, propped, ready, release_at, reload, run, run_flight_floor_m, run_phase,
    scripted, seated, secondary, side_yaw, state, stride_max_rate, stride_rate_span, style, support_grip, support_node,
    support_node_offset, support_point, swap, switching, travel, twist, two_handed, wall_run, wall_weight, weight, wind,
    _struck, _traverse_weight, posed,
}

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::new());
}

/// What arming told a slot for stepping it here: the parts its hooks were checked on, the state and the clip's strides.
pub(crate) struct Crowd {
    /// carry, arms, legs, secondary, wall run, move pose
    parts: [InstanceId; 6],
    state: StringName,
    table: PackedFloat32Array,
}

/// One figure ready to step, and what writing it back needs.
struct Ready {
    figure: Gd<Object>,
    carry: Gd<Object>,
    arms: Gd<Object>,
    legs: Gd<Object>,
    due: usize,
    row: [f64; ROW],
    over: bool,
}

pub(crate) type Part = Option<Gd<Object>>;

pub(crate) fn part(obj: &Gd<Object>, name: &StringName) -> Part {
    field::<Gd<Object>>(obj, name)
}

pub(crate) fn on(obj: &Gd<Object>, name: &StringName) -> Option<bool> {
    field::<bool>(obj, name)
}

pub(crate) fn num(obj: &Gd<Object>, name: &StringName) -> Option<f64> {
    field::<f64>(obj, name)
}

/// Whether a figure's ease is over, or is the one its armed frame steps.
fn eased(blend: &Gd<Object>, left: &StringName, known: Option<&Gd<Object>>) -> Option<bool> {
    let same = known.is_some_and(|k| k.instance_id() == blend.instance_id());
    Some(same || num(blend, left)? <= 0.0)
}

/// Whether a value is unset: an empty text, list or dictionary, or no object.
fn empty(obj: &Gd<Object>, name: &StringName) -> bool {
    !obj.get(name).booleanize()
}

/// Both fields hold the same object, or none.
fn same(a: &Gd<Object>, x: &StringName, b: &Gd<Object>, y: &StringName) -> bool {
    a.get(x).object_id_unchecked() == b.get(y).object_id_unchecked()
}

/// `move_toward` on one of an arm pose's eases.
fn ease(arms: &mut Gd<Object>, name: &StringName, to: f64, by: f64) -> f64 {
    let Some(was) = num(arms, name) else {
        return to;
    };
    let now = toward(was, to, by);
    if now != was {
        put(arms, name, now);
    }
    now
}

/// The floor under a figure's feet, as metres over them: `GSHumanoidLegs.floor_lift`.
pub(crate) fn floor_under(node: &Gd<Node3D>, at: Vector3, mask: i64, reach: f64) -> f64 {
    if mask == 0 || reach <= 0.0 {
        return 0.0;
    }
    let space = node
        .get_world_3d()
        .and_then(|world| world.get_direct_space_state());
    let (Some(mut space), Some(mut query)) = (space, Some(PhysicsRayQueryParameters3D::new_gd()))
    else {
        return 0.0;
    };
    query.set_from(at + Vector3::UP * reach as f32);
    query.set_to(at);
    query.set_collision_mask(mask as u32);
    query.set_hit_back_faces(false);
    let hit = space.intersect_ray(&query);
    let read = |key: &str| {
        hit.get(&key.to_variant())
            .and_then(|v| v.try_to::<Vector3>().ok())
    };
    match (read("position"), read("normal")) {
        (Some(on), Some(normal)) if normal.y >= FLOOR_NORMAL => {
            (f64::from(on.y) - f64::from(at.y)).clamp(0.0, reach)
        }
        _ => 0.0,
    }
}

#[godot_api(secondary)]
impl GSSimFigureSteps {
    /// An armed slot may be stepped by `crowd`: its `parts` (carry, arms, legs, secondary, wall run, move pose) are the
    /// ones no script overrides, `state` its state, `table` its clip's strides. False when the slot is not armed.
    #[func]
    pub(crate) fn frame_crowd(
        &mut self,
        slot: i32,
        parts: AnyArray,
        state: StringName,
        table: PackedFloat32Array,
    ) -> bool {
        crate::calls::hit("GSSimFigureSteps.frame_crowd");
        let ids: Vec<InstanceId> = parts
            .iter_shared()
            .filter_map(|v| v.object_id_unchecked())
            .collect();
        let Ok(parts) = <[InstanceId; 6]>::try_from(ids) else {
            return false;
        };
        let Some(frame) = self.figure(slot).and_then(|figure| figure.frame.as_mut()) else {
            return false;
        };
        frame.crowd = Some(Crowd {
            parts,
            state,
            table,
        });
        true
    }

    /// Steps every figure of `due` (rows of `run`) that needs no script, whole. Answers the rest, `BACK` numbers each:
    /// the place in `due`, what script is owed, then the frame's answer; an answer of -1 left the figure untouched.
    #[func]
    fn crowd(
        &mut self,
        figures: AnyArray,
        due: PackedFloat64Array,
        hit: StringName,
        blend_out: f64,
        threads: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFigureSteps.crowd");
        let names = NAMES.with(Rc::clone);
        let mood = Engine::singleton().get_process_frames() as i64;
        let mut back: Vec<[f64; BACK]> = Vec::new();
        let mut ready = Vec::new();
        for (at, row) in due.as_slice().as_chunks::<DUE>().0.iter().enumerate() {
            let figure = figures
                .get(row[0] as usize)
                .and_then(|v| v.try_to::<Gd<Object>>().ok());
            match figure.and_then(|f| self.gather(&names, f, at, row, &hit, blend_out, mood)) {
                Some(one) => ready.push(one),
                None => {
                    let mut left = [0.0; BACK];
                    left[0] = at as f64;
                    left[2] = LEFT;
                    back.push(left);
                }
            }
        }
        let rows: Vec<[f64; ROW]> = ready.iter().map(|one| one.row).collect();
        let outs = self.frames_run(&rows, threads);
        for (one, out) in ready.iter_mut().zip(&outs) {
            let notes = if out[0] == DRAWN {
                self.write_back(&names, one, out).unwrap_or_else(|| {
                    godot_error!("GSSimFigureSteps.crowd: a figure's field is gone or of another type; it is half written");
                    0
                })
            } else {
                0
            };
            if out[0] != DRAWN || notes != 0 {
                let mut row = [0.0; BACK];
                row[0] = one.due as f64;
                row[1] = notes as f64;
                row[2..].copy_from_slice(out);
                back.push(row);
            }
        }
        PackedFloat64Array::from(back.as_flattened())
    }
}

impl GSSimFigureSteps {
    /// A figure's row for the frame, or none when anything about it needs its script. Nothing is written until every
    /// check has passed.
    #[allow(clippy::too_many_arguments)]
    fn gather(
        &mut self,
        n: &Names,
        mut f: Gd<Object>,
        due: usize,
        told: &[f64; DUE],
        hit: &StringName,
        blend_out: f64,
        mood: i64,
    ) -> Option<Ready> {
        let [_, delta, speed, seen, far] = *told;
        let seen = seen != 0.0;
        if !on(&f, &n._frame_armed)?
            || on(&f, &n._mind_tune)?
            || on(&f, &n._mind_flags)?
            || on(&f, &n._lower_tune)?
        {
            return None;
        }
        let slot = field::<i64>(&f, &n._step_slot)?;
        if slot < 0 || slot != field::<i64>(&f, &n._told_slot)? {
            return None;
        }
        let figure = self.figure(slot as i32)?;
        let (frame, mind, bones, held) = (
            figure.frame.as_mut()?,
            figure.mind.as_mut()?,
            figure.bones.as_ref()?,
            figure.held.as_ref()?,
        );
        let crowd = frame.crowd.as_ref()?;
        let near = seen && far <= frame.far;

        // The figure is in a plain armed state.
        let clip = field::<StringName>(&f, &n.clip)?;
        let plain = field::<StringName>(&f, &n.state)? == crowd.state
            && clip == frame.clip
            && clip == field::<StringName>(&f, &n._rig_clip)?
            && field::<i64>(&f, &n.hold)? == HOLD_GUN
            && !on(&f, &n.downed)?
            && !on(&f, &n.seated)?
            && !on(&f, &n.driving)?
            && !on(&f, &n.propped)?
            && empty(&f, &n._action_full)
            && empty(&f, &n.action)
            && num(&f, &n._action_left)? == f64::INFINITY
            && eased(&part(&f, &n._ease)?, &n.left, frame.ease.as_ref())?
            && on(&f, &n._clips_far)? == (far > frame.far)
            && on(&f, &n._holds)?
            && on(&f, &n._step_plans)?
            && on(&f, &n._step_bound)?
            && num(&f, &n._swim_pitch)? + num(&f, &n._prop_pitch)? == 0.0
            && num(&f, &n._own_back)? == 0.0
            // A blow or a sling is the full step's to pose.
            && empty(&f, &n._struck)
            && empty(&f, &n._traverse_weight);
        if !plain {
            return None;
        }

        // Its parts are the ones whose hooks were checked, at rest.
        let parts = [
            &n.carry,
            &n.arms,
            &n.legs,
            &n.secondary,
            &n.wall_run,
            &n.move_pose,
        ];
        if parts
            .iter()
            .zip(crowd.parts)
            .any(|(name, id)| !is(&f.get(*name), id))
        {
            return None;
        }
        let (carry, arms, legs) = (part(&f, &n.carry)?, part(&f, &n.arms)?, part(&f, &n.legs)?);
        let secondary = part(&f, &n.secondary)?;
        let (own, crawl) = (part(&f, &n._own)?, part(&f, &n._crawl)?);
        if num(&part(&f, &n.wall_run)?, &n.weight)? > 0.0
            || !empty(&part(&f, &n.wall_run)?, &n.posed)
            || !empty(&part(&f, &n.move_pose)?, &n.kind)
            || field::<i64>(&own, &n.mode)? != OWN_THIRD
            || on(&own, &n.hide_head)?
            || num(&crawl, &n.weight)? != 0.0
            || !empty(&crawl, &n.at)
            || empty(&secondary, &n._native)
            || !on(&secondary, &n._tuned)?
            || empty(&legs, &n._n)
            || empty(&f, &n._rig)
        {
            return None;
        }

        // Its arms carry a gun as the slot was told.
        let explicit = on(&carry, &n.explicit)?;
        let two_handed = match part(&carry, &n.style) {
            Some(style) => on(&style, &n.two_handed)?,
            None => false,
        };
        if on(&carry, &n.scripted)?
            // A change under way may cross FREE_FROM inside the step (the script's `_arms_plain` asks the same).
            || (explicit && two_handed && (on(&carry, &n.switching)? || num(&carry, &n.swap)? >= FREE_FROM))
            || num(&arms, &n.release_at)? < 1.0
            || num(&arms, &n.charge)? >= 0.0
            || num(&arms, &n._hold_left)? > 0.0
        {
            return None;
        }
        let state = carry.get(&n._state).object_id_unchecked();
        if state.is_none()
            || state != mind.carry.as_ref().map(|c| c.instance_id())
            || f.get(&n._mind).object_id_unchecked() != Some(mind.mind.instance_id())
            || empty(&carry, &n._ease)
            || !same(&f, &n._rig_ease, &carry, &n._ease)
            || !is(&f.get(&n._rig_carry), carry.instance_id())
            || !same(&f, &n._told_style, &carry, &n.style)
            || !same(&f, &n._rig_skeleton, &f, &n._skeleton)
            || !is(&f.get(&n._clips), frame.clips.instance_id())
            || !same(&f, &n._told_clips, &f, &n._clips)
            || !same(&f, &n._frame_clips, &f, &n._clips)
        {
            return None;
        }
        let told_arm = on(&f, &n._told_arm)?;
        if near
            && (!told_arm
                || (num(&carry, &n.weight)? > 0.001
                    && (on(&carry, &n._native_stale)?
                        || !same(&carry, &n._native, &f, &n._carry_n))))
        {
            return None;
        }

        // Nothing it was told has moved since.
        let height = num(&f, &n.height)?;
        let model_basis = field::<Basis>(&f, &n._model_basis)?;
        let model_origin = field::<Vector3>(&f, &n._model_origin)?;
        let rates = Vector4::new(
            num(&f, &n.limb_turn_rate)? as f32,
            num(&f, &n.arm_turn_rate)? as f32,
            num(&f, &n.run_flight_floor_m)? as f32,
            num(&f, &n.stride_max_rate)? as f32,
        );
        let gain = num(&f, &n._overlay_gain)?;
        if !on(&f, &n._told_hand)?
            || num(&f, &n._told_height)? != height
            || !same(&f, &n._told_node, &f, &n.support_node)
            || f.get(&n._told_offset) != f.get(&n.support_node_offset)
            || field::<Basis>(&f, &n._told_basis)? != model_basis
            || field::<Vector3>(&f, &n._told_origin)? != model_origin
            || num(&f, &n._frame_span)? != num(&f, &n.stride_rate_span)?
            || field::<Vector4>(&f, &n._frame_rates)? != rates
            || num(&f, &n._frame_gain)? != gain
        {
            return None;
        }
        let local = field::<Vector3>(&f, &n._support_local)?;
        let given = field::<Vector3>(&f, &n.support_point)?.is_finite();
        if given
            && (!local.is_finite() || (near && told_arm && two_handed && !on(&f, &n._told_wrap)?))
        {
            return None;
        }
        let up = field::<Vector3>(&f, &n._frame_up)?;
        let now_up = to_figure(held.base, bones, &bones.skeleton()?)?
            .basis
            .inverse()
            * Vector3::UP;
        if !now_up.try_normalized()?.approx_eq(&up) {
            return None;
        }

        // A flinch over it plays on, or there is none to rest.
        let wrote = on(&f, &n._overlay_wrote)?;
        let anim = field::<Gd<AnimationPlayer>>(&f, &n._anim)?;
        let overlay = field::<StringName>(&f, &n.overlay)?;
        let over = if overlay.is_empty() {
            if wrote && !on(&f, &n._frame_source)? {
                return None;
            }
            None
        } else {
            if overlay != *hit
                || on(&f, &n._overlay_loop)?
                || frame.overlay.is_none()
                || !anim.has_animation(&overlay)
            {
                return None;
            }
            let clip: Gd<Animation> = anim.get_animation(&overlay)?;
            let tracks = field::<AnyDictionary>(&f, &n._overlay_tracks)?;
            let t = num(&f, &n._overlay_time)? + delta * num(&f, &n._overlay_rate)?;
            let length = f64::from(clip.get_length());
            if !tracks.contains_key(&clip.to_variant()) || t >= length {
                return None;
            }
            let rise = (t / num(&f, &n._overlay_blend)?).min(1.0);
            let weight = rise * ((length - t) / blend_out).min(1.0);
            Some((clip.instance_id().to_i64(), t, weight.clamp(0.0, 1.0), gain))
        };

        let node =
            field::<Gd<Node3D>>(&f, &n._skeleton).and(f.clone().try_cast::<Node3D>().ok())?;
        if !node.is_inside_tree() {
            return None;
        }
        let mut model = field::<Gd<Node3D>>(&f, &n._model)?;
        let motion = field::<AnyDictionary>(&f, &n._motion)?;
        let grip = field::<Vector3>(&carry, &n.support_grip)?;
        let (mask, reach) = (field::<i64>(&f, &n.floor_mask)?, num(&f, &n.floor_reach)?);
        let before = num(&f, &n.floor_lift)?;
        let drop = num(&f, &n._flight_drop)?;
        let (pitch, side) = (num(&f, &n.aim_pitch)?, num(&legs, &n.side_yaw)?);
        let (stood, landing) = (on(&f, &n._on_floor_before)?, on(&f, &n._landing)?);
        let at = node.get_global_position();
        let still = at.is_finite()
            && at == field::<Vector3>(&f, &n._lift_was)?
            && on(&f, &n._lift_allowed)?
            && mask == field::<i64>(&f, &n._lift_mask)?
            && reach == num(&f, &n._lift_reach)?;
        let ticks = if field::<i64>(&f, &n._tick_slot)? >= 0 {
            Some((
                field::<Gd<GSSimFigureTicks>>(&f, &n._tick_native)?,
                field::<i64>(&f, &n._tick_slot)? as i32,
            ))
        } else {
            None
        };

        // Every check has passed: from here the figure is this frame's.
        frame.over = over;
        let bound = f.get(&n._mind);
        put(&mut f, &n._bound_mind, bound);
        put(&mut f, &n._bound_carry, carry.get(&n._state));
        put(&mut f, &n._bound_motion, motion.clone());
        put(&mut f, &n._mood_frame, mood);
        mind.motion = motion;
        let mut lift = before;
        if !still {
            put(&mut f, &n._lift_was, at);
            put(&mut f, &n._lift_allowed, true);
            put(&mut f, &n._lift_mask, mask);
            put(&mut f, &n._lift_reach, reach);
            figure.row.lift_at = crate::arms::v3(at);
            if let Some((mut ticks, tick)) = ticks {
                ticks.bind_mut().settle_row(tick, at);
            }
            lift = floor_under(&node, at, mask, reach);
            if lift != before {
                put(&mut f, &n.floor_lift, lift);
                let rise = Vector3::new(0.0, (lift - drop) as f32, 0.0);
                model.set_transform(Transform3D::new(model_basis, model_origin + rise));
            }
        }
        put(&mut f, &n._speed, speed);
        put(&mut f, &n._st_speed, speed);
        put(&mut f, &n._st_delta, delta);
        put(&mut f, &n._st_seen, seen);
        put(&mut f, &n._st_far, far);
        put(&mut f, &n._frame_done, false);
        put(&mut f, &n._frame_tf_on, true);
        put(&mut f, &n._frame_tf_ok, false);
        put(&mut f, &n._frame_over, over.is_some());

        let mut bits = IN_TREE;
        if given || grip.is_finite() {
            bits |= GRIP;
        }
        if explicit && two_handed {
            bits |= TWO_HANDED;
        }
        let flags = [
            (seen, SEEN),
            (explicit, EXPLICIT),
            (given, GIVEN),
            (stood, BEFORE),
            (landing, LANDING),
        ];
        let flags: i64 = flags
            .iter()
            .filter(|(set, _)| *set)
            .map(|(_, bit)| *bit)
            .sum();
        let (g, l) = (grip, local);
        let row = [
            slot as f64,
            delta,
            speed,
            bits as f64,
            far,
            flags as f64,
            pitch,
            f64::from(g.x),
            f64::from(g.y),
            f64::from(g.z),
            f64::from(l.x),
            f64::from(l.y),
            f64::from(l.z),
            lift,
            before,
            drop,
            side,
        ];
        Some(Ready {
            figure: f,
            carry,
            arms,
            legs,
            due,
            row,
            over: over.is_some(),
        })
    }

    /// Writes a drawn figure back onto its node, as the script's `done`. Answers what its script still owes it.
    fn write_back(&mut self, n: &Names, one: &mut Ready, out: &[f64; OUT]) -> Option<i64> {
        let Ready {
            figure: f,
            carry,
            arms,
            legs,
            row,
            ..
        } = one;
        let (delta, speed) = (row[1], row[2]);
        let seen = row[5] as i64 & SEEN != 0;
        let mind = &out[1..1 + MIND_ROW];
        let bits = mind[1] as i64;
        let mut notes = 0;
        put(f, &n.crouch_amount, mind[2]);
        put(f, &n._fold, mind[3]);
        put(f, &n._sprint, mind[4]);
        put(f, &n._climb, mind[5]);
        put(f, &n._support_weight, mind[6]);
        put(f, &n._sprint_clip, bits & SPRINT_CLIP != 0);
        self.write_carry(n, carry, bits, &mind[11..15], &mut notes);

        let shown = mind[4] * (1.0 - num(carry, &n.weight)?) > 0.0;
        if shown != on(f, &n._sprint_shown)? {
            notes |= NOTE_SPRINT;
        }

        let slot = row[0] as i32;
        let figure = self.figure(slot)?;
        let stride = match figure.frame.as_ref() {
            Some(frame) => match frame.crowd.as_ref() {
                Some(crowd) if !crowd.table.is_empty() => frame
                    .clips
                    .bind()
                    .stride_fraction(frame.clip.clone(), crowd.table.clone()),
                _ => -1.0,
            },
            None => -1.0,
        };
        write_arms(n, arms, delta, bits & PUMPING != 0, speed, stride);

        let node = f.clone().try_cast::<Node3D>().ok()?;
        put(f, &n._st_facing, node.get_global_transform().basis);
        put(legs, &n.travel, mind[7]);
        put(legs, &n.along_speed, mind[8]);
        put(legs, &n.backward, bits & BACKWARD != 0);
        if let Some(mut wanted) = field::<VarArray>(f, &n._st_wanted) {
            wanted.set(1, &mind[10].to_variant());
        }
        put(f, &n._clip_seeded, true);
        write_rate(
            n,
            f,
            if out[1 + MIND_ROW].is_nan() {
                mind[10]
            } else {
                out[1 + MIND_ROW]
            },
        );

        put(f, &n._overlay_weight, 0.0);
        let wrote = one.over || on(f, &n._frame_source)?;
        put(f, &n._overlay_wrote, wrote);
        if one.over {
            let t = num(f, &n._overlay_time)? + delta * num(f, &n._overlay_rate)?;
            put(f, &n._overlay_time, t);
        }

        let up = field::<Vector3>(f, &n._frame_up)?;
        put(f, &n._st_up, up);
        put(legs, &n.twist, out[23]);
        put(legs, &n.side_yaw, out[24]);
        put(legs, &n._applied_twist, out[23]);
        put(legs, &n._applied_up, up);

        // The arms' answer.
        let (rig, held) = (out[20] as i64, out[22] > 0.0);
        put(f, &n._st_held, held);
        put(
            carry,
            &n.support_grip,
            Vector3::new(out[17] as f32, out[18] as f32, out[19] as f32),
        );
        put(carry, &n.eased, rig & EASED != 0);
        put(f, &n._wrap_w, out[21]);
        put(f, &n._st_supported, rig & SUPPORTED != 0);
        if held && rig & (EASED | SUPPORTED | RESOLVED) == EASED | SUPPORTED {
            notes |= NOTE_SUPPORT;
        }

        // The legs' answer.
        put(f, &n._air_legs, false);
        put(legs, &n.wall_weight, 0.0);
        if delta > 0.0 {
            put(f, &n._on_floor_before, true);
        }
        let plan = out[25] as i64;
        put(f, &n._st_plan, plan.max(0) & 7);
        if plan >= 0 {
            let steps = plan & 3 != 2 || plan & 8 != 0;
            put(f, &n._landing, plan & 16 != 0 && steps);
        }
        put(f, &n._flight_drop, out[26]);
        if out[27] != 0.0 {
            notes |= NOTE_REGRIP;
        }
        if seen && field::<PackedFloat64Array>(f, &n._limit_args)?.get(9)? <= 0.0 {
            let bones = figure.bones.as_mut()?;
            let skeleton = bones.skeleton();
            bones.legs.bind_mut().feet_on_legs(skeleton);
        }
        if !empty(f, &n._worn) {
            notes |= NOTE_WORN;
        }
        put(f, &n._frame_tf_on, false);
        put(f, &n._frame_tf_ok, false);
        put(f, &n._frame_done, true);
        Some(notes)
    }

    /// The carry's eases as the mind left them. Its state is lifted off meanwhile, so no setter answers back.
    fn write_carry(
        &self,
        n: &Names,
        carry: &mut Gd<Object>,
        bits: i64,
        eases: &[f64],
        notes: &mut i64,
    ) {
        if bits & CARRY_STEPPED == 0 {
            *notes |= NOTE_CARRY;
            return;
        }
        if bits & CARRY_CHANGED == 0 {
            return;
        }
        let state = carry.get(&n._state);
        put(carry, &n._state, Variant::nil());
        for (name, value) in [&n.weight, &n.aim, &n.reload, &n.swap]
            .into_iter()
            .zip(eases)
        {
            if num(carry, name) != Some(*value) {
                put(carry, name, *value);
            }
        }
        put(carry, &n._state, state);
    }
}

/// `GSHumanoidArmPose.step` with nothing charged, thrown or held.
fn write_arms(
    n: &Names,
    arms: &mut Gd<Object>,
    delta: f64,
    running: bool,
    speed: f64,
    stride: f64,
) {
    put(arms, &n.fist_to, 0.0);
    if !delta.is_finite() || delta <= 0.0 {
        return;
    }
    ease(arms, &n.fist, 0.0, delta / FIST_SECONDS);
    ease(arms, &n.ready, 0.0, delta / RUN_SECONDS);
    if ease(arms, &n.wind, 0.0, delta / RUN_SECONDS) <= 0.0 {
        put(arms, &n.cocked, 0.0);
    }
    ease(
        arms,
        &n.run,
        if running { 1.0 } else { 0.0 },
        delta / RUN_SECONDS,
    );
    let phase = if stride >= 0.0 {
        stride
    } else {
        (num(arms, &n.run_phase).unwrap_or(0.0) + delta * speed.max(0.0) / RUN_STRIDE)
            .rem_euclid(1.0)
    };
    put(arms, &n.run_phase, phase);
}

/// The clip's rate, told to its player only when it differs from the last one.
fn write_rate(n: &Names, f: &mut Gd<Object>, rate: f64) {
    let set = num(f, &n._rate_set) == Some(rate)
        && same(f, &n._rate_clips, f, &n._clips)
        && same(f, &n._rate_anim, f, &n._anim);
    if rate.is_nan() || set {
        return;
    }
    put(f, &n._rate_set, rate);
    let (clips, anim) = (f.get(&n._clips), f.get(&n._anim));
    put(f, &n._rate_clips, clips);
    put(f, &n._rate_anim, anim);
    if let Some(mut anim) = field::<Gd<AnimationPlayer>>(f, &n._anim) {
        anim.set_speed_scale(rate as f32);
    }
}
