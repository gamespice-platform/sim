//! One figure's own frame (`GSHumanoidFigure._tick`): the speed an `auto_animate` body is drawn moving at, and the lift
//! that keeps the drawn body on the floor between steps. `GSSimFigureTicks` runs it for its whole list; the crowd's
//! lower stage and the kill camera share the lift. Nothing is bound across a script call.

use crate::figure_direct;
use std::rc::Rc;

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};

use crate::figure::{GSSimLegs, xf};
use crate::figure_crowd::floor_under;
use crate::figure_steps::GSSimFigureSteps;
use crate::figure_ticks::GSSimFigureTicks;
use crate::names::{held, names, read, read_dict, write};
use crate::world_hold::gt;

/// Seconds an auto-animated body may stand still between moves before it counts as stopped: longer than a physics tick
/// or a snapshot gap, short enough that a stop shows at once.
const AUTO_HOLD: f64 = 0.1;
/// Shortest span a speed is measured over: several ticks, so the frames between a stepped body's moves shake the measure
/// by a few percent, not a third.
const AUTO_WINDOW: f64 = 0.05;
/// Longest an auto-animated body keeps one pose while it stands between steps (its idle still breathes), and the share
/// of it that is due: a recorded or vsynced frame is rarely exactly 1/60 s, and would otherwise be skipped.
const AUTO_POSE_GAP: f64 = 1.0 / 60.0;
const AUTO_POSE_DUE: f64 = 0.9;
/// Vertical speed (m/s) under which an auto-animated body counts as on a floor.
const FLOOR_SPEED: f32 = 1.5;
/// The states a body is not stood on the floor in.
const UNLIFTED: [&str; 3] = ["swim", "climb", "dead"];

names!(Keys {
    auto_animate,
    auto_smooth_time,
    _auto_last,
    _auto_since,
    _auto_seen,
    _auto_still,
    _auto_pending,
    _auto_velocity,
    _auto_motion,
    _motion,
    _speed,
    _central,
    _tick_wanted,
    _ticked_frame,
    central_tick,
    _step_seen,
    _step_distance,
    _model,
    _skeleton,
    legs,
    _n,
    state,
    seated,
    driving,
    _lift_was,
    _lift_allowed,
    _lift_mask,
    _lift_reach,
    floor_mask,
    floor_reach,
    floor_lift,
    height,
    _swim_pitch,
    _prop_pitch,
    _own_back,
    _flight_drop,
    _model_basis,
    _model_origin,
    _frame_tf_ok,
    _tick_slot,
    _tick_native,
    _step_slot,
    _step_native,
    downed,
    wall_run,
    move_pose,
    weight,
    _skel_to_model,
    _floor_ankles,
});
thread_local! { static KEYS: Rc<Keys> = Rc::new(Keys::default()); }

/// What a figure's frame asks of its list.
pub(crate) enum Frame {
    /// Back on its own `_process`: drop it.
    Left,
    Done,
    /// Pose it at this ground speed over this many seconds.
    Pose(f64, f64),
}

/// A listed figure's frame, unless it is stopped, paused or already ticked in [param frame].
pub(crate) fn central(figure: &mut Gd<Node3D>, frame: i64, delta: f64, lift_range: f64) -> Frame {
    let k = KEYS.with(Rc::clone);
    let wanted: bool = read(figure, &k._tick_wanted);
    if !read::<bool>(figure, &k.central_tick) || !read::<bool>(figure, &k._central) {
        write(figure, &k._central, false);
        figure.set_process(wanted);
        return Frame::Left;
    }
    if !wanted
        || read::<i64>(figure, &k._ticked_frame) == frame
        || !figure.is_inside_tree()
        || !figure.can_process()
    {
        return Frame::Done;
    }
    write(figure, &k._ticked_frame, frame);
    match own(figure, delta, lift_range) {
        Some((speed, step)) => Frame::Pose(speed, step),
        None => Frame::Done,
    }
}

/// The figure's frame: the lift, or for an auto-animated body the speed and time to pose it at once it is due.
pub(crate) fn own(figure: &mut Gd<Node3D>, delta: f64, lift_range: f64) -> Option<(f64, f64)> {
    let k = KEYS.with(Rc::clone);
    let at = figure.get_global_position();
    if delta <= 0.0 || !read::<bool>(figure, &k.auto_animate) {
        let near = lift_range <= 0.0 || {
            // Read from the list's row: the properties are getters that call back into this library.
            let (seen, distance) = figure_direct::seen(figure)
                .unwrap_or_else(|| (read(figure, &k._step_seen), read(figure, &k._step_distance)));
            seen && distance <= lift_range
        };
        if near && at != read::<Vector3>(figure, &k._lift_was) {
            stand(figure);
        }
        return None;
    }
    // Measured over a window, not frame to frame: a body carried in physics ticks or snapshots stands still on the
    // frames between, and a per-frame measure flips the clip several times a tick.
    let stepped = at != read::<Vector3>(figure, &k._auto_seen);
    let last: Vector3 = read(figure, &k._auto_last);
    let mut velocity: Vector3 = read(figure, &k._auto_velocity);
    let mut since = read::<f64>(figure, &k._auto_since) + delta;
    let mut still = read::<f64>(figure, &k._auto_still) + delta;
    let pending = read::<f64>(figure, &k._auto_pending) + delta;
    let mut measured = true;
    if last == Vector3::splat(f32::INFINITY) {
        velocity = Vector3::ZERO;
        still = 0.0;
    } else if stepped {
        still = 0.0;
        measured = since >= AUTO_WINDOW;
        if measured {
            velocity = (at - last) / since as f32;
        }
    } else if still > AUTO_HOLD {
        velocity = Vector3::ZERO;
    } else {
        measured = false;
    }
    if measured {
        since = 0.0;
        write(figure, &k._auto_last, at);
        write(figure, &k._auto_velocity, velocity);
    }
    if stepped {
        write(figure, &k._auto_seen, at);
    }
    write(figure, &k._auto_since, since);
    write(figure, &k._auto_still, still);
    // Posed when the body steps, so each drawn place has its own pose and none is drawn twice; one standing between
    // steps keeps its last pose for a while (the skeleton untouched, so the engine skips the skin too).
    if !stepped && pending < AUTO_POSE_GAP * AUTO_POSE_DUE {
        write(figure, &k._auto_pending, pending);
        return None;
    }
    write(figure, &k._auto_pending, 0.0);
    // Written into the figure's own copy, never the caller's `set_motion` Dictionary; copied once per `set_motion`.
    let given = figure.get(&k._motion);
    let kept = figure.get(&k._auto_motion);
    let mut motion: VarDictionary = kept.try_to().unwrap_or_default();
    if !godot::global::is_same(&given, &kept) {
        motion.clear();
        motion.extend_dictionary(&given.try_to().unwrap_or_default(), true);
        write(figure, &k._motion, motion.clone());
    }
    motion.set("vertical", f64::from(velocity.y));
    motion.set("on_floor", velocity.y.abs() < FLOOR_SPEED);
    let mut ground = f64::from(Vector2::new(velocity.x, velocity.z).length());
    let smooth: f64 = read(figure, &k.auto_smooth_time);
    if smooth > 0.0 {
        let from: f64 = read(figure, &k._speed);
        ground = from + (ground - from) * (1.0 - (-pending / smooth).exp());
    }
    Some((ground, pending))
}

/// Stands the drawn body on the floor its origin is drawn inside: `GSHumanoidFigure._lift_body`.
pub(crate) fn stand(figure: &mut Gd<Node3D>) {
    let k = KEYS.with(Rc::clone);
    let state: StringName = read(figure, &k.state);
    let allowed = held::<Node>(figure, &k._skeleton).is_some()
        && !read::<bool>(figure, &k.seated)
        && !read::<bool>(figure, &k.driving)
        && !UNLIFTED.iter().any(|&name| state == name);
    let cast =
        held::<Object>(figure, &k.legs).is_some_and(|legs| held::<Object>(&legs, &k._n).is_some());
    let model = held::<Node3D>(figure, &k._model);
    lift(figure, model, allowed, cast);
}

/// Ends a replayed pose: the body stood on the floor under it, and where its clip stands on one, its feet put there.
/// Every leg bone was just written from the record, so the lift does not add up.
pub(crate) fn replayed(figure: &mut Gd<Node3D>) {
    stand(figure);
    let k = KEYS.with(Rc::clone);
    let state: StringName = read(figure, &k.state);
    let Some(skeleton) = held::<Skeleton3D>(figure, &k._skeleton) else {
        return;
    };
    let motion = read_dict(figure, &k._motion);
    let flag = |name: &str, unset: bool| motion.get(name).map_or(unset, |value| value.booleanize());
    let weight = |part: &StringName| {
        held::<Object>(figure, part).map_or(0.0, |part| read::<f64>(&part, &k.weight))
    };
    let off = [&k.downed, &k.seated, &k.driving]
        .iter()
        .any(|name| read::<bool>(figure, name))
        || !flag("on_floor", true)
        || flag("wall_running", false)
        || weight(&k.wall_run) > 0.0
        || weight(&k.move_pose) > 0.0
        || UNLIFTED
            .iter()
            .chain(["jump", "fall"].iter())
            .any(|&name| state == name);
    let legs = held::<Object>(figure, &k.legs).and_then(|legs| held::<GSSimLegs>(&legs, &k._n));
    if off {
        return;
    }
    let (Some(mut legs), Some(model)) = (legs, held::<Node3D>(figure, &k._model)) else {
        return;
    };
    let to_figure = model.get_transform() * read::<Transform3D>(figure, &k._skel_to_model);
    legs.bind_mut().on_floor(
        Some(skeleton),
        to_figure,
        read(figure, &k._floor_ankles),
        read(figure, &k.floor_lift),
    );
}

/// Raises [param model] to the floor under [param figure] at once, never eased: an eased rise is a body sunk into the
/// step it just climbed. [param allowed]: its state is stood on floors; [param cast]: the world may be asked.
/// Unmoved with the same mask, reach and state, the floor is the one already found and no ray is cast.
pub(crate) fn lift(figure: &mut Gd<Node3D>, model: Option<Gd<Node3D>>, allowed: bool, cast: bool) {
    let k = KEYS.with(Rc::clone);
    let inside = figure.is_inside_tree();
    let at = if inside {
        figure.get_global_position()
    } else {
        Vector3::splat(f32::INFINITY)
    };
    let was: Vector3 = read(figure, &k._lift_was);
    let Some(mut model) = model else {
        settle(&k, figure, was, at);
        return;
    };
    let mask: i64 = read(figure, &k.floor_mask);
    let reach: f64 = read(figure, &k.floor_reach);
    if at == was
        && at.is_finite()
        && allowed == read::<bool>(figure, &k._lift_allowed)
        && mask == read::<i64>(figure, &k._lift_mask)
        && reach == read::<f64>(figure, &k._lift_reach)
    {
        return;
    }
    settle(&k, figure, was, at);
    write(figure, &k._lift_allowed, allowed);
    write(figure, &k._lift_mask, mask);
    write(figure, &k._lift_reach, reach);
    let lifted = if allowed && cast && inside {
        floor_under(figure, at, mask, reach)
    } else {
        0.0
    };
    if lifted == read::<f64>(figure, &k.floor_lift) {
        return;
    }
    write(figure, &k.floor_lift, lifted);
    model.set_transform(model_transform(&k, figure, lifted));
    write(figure, &k._frame_tf_ok, false);
}

/// Notes where the floor was looked for, on the figure and on both lists that hold a copy of it.
fn settle(k: &Keys, figure: &mut Gd<Node3D>, was: Vector3, at: Vector3) {
    if at == was {
        return;
    }
    let ticks = held::<GSSimFigureTicks>(figure, &k._tick_native);
    let steps = held::<GSSimFigureSteps>(figure, &k._step_native);
    if let Some(mut list) = ticks {
        list.bind_mut().settle_row(read(figure, &k._tick_slot), at);
    }
    if let Some(mut list) = steps {
        list.bind_mut().settle_row(read(figure, &k._step_slot), at);
    }
    write(figure, &k._lift_was, at);
}

/// `_model_transform`.
fn model_transform(k: &Keys, f: &Gd<Node3D>, lift: f64) -> Transform3D {
    let num = |name: &StringName| read::<f64>(f, name);
    let moved = |origin: Vec3| Xform {
        origin,
        ..Xform::IDENTITY
    };
    let hips = (num(&k.height) * 0.55) as f32;
    let tilt = Xform::from_axis_angle(
        Vec3::new(1.0, 0.0, 0.0),
        -(num(&k._swim_pitch) + num(&k._prop_pitch)) as f32,
    );
    let about = moved(Vec3::new(0.0, hips, 0.0))
        .mul(&tilt)
        .mul(&moved(Vec3::new(-0.0, -hips, -0.0)));
    let raised = Vec3::new(
        0.0,
        (lift - num(&k._flight_drop)) as f32,
        num(&k._own_back) as f32,
    );
    let own = Transform3D::new(read(f, &k._model_basis), read(f, &k._model_origin));
    gt(moved(raised).mul(&about).mul(&xf(&own)))
}
