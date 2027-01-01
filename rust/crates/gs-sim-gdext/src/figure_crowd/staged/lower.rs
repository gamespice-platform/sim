//! The lower stage of the figures posed in stages, then their close: arms and wall run off the clip, the floor under the
//! body, the legs' plan, stride and turn limits, the ladder and swim poses. Script is called for a pose that is on, never
//! for a body that only stands or runs.

use super::*;
use crate::body_poses::{self, Posed};
use crate::figure_frame::toward;
use crate::figure_strike::GSSimFigureStrike;
use crate::moves::GSSimMove;
use crate::traverse::GSSimTraverse;
use crate::wall_run_pose::GSSimWallRun;
use godot::classes::Skeleton3D;
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use gs_sim_figure::floor_plan::{PLAN_ROW, TOLD_ROW};

const ANIM_FAR: f64 = super::clip::ANIM_FAR;
const SUPPORT_RANGE: f64 = 22.0;
const RUN: usize = 2;
const CLIMB: usize = 8;
const SWIM: usize = 9;
const DEAD: usize = 10;
const STRIDES: [usize; 3] = [1, RUN, 4];
const FOOT_HOLD_HEIGHT: f64 = 0.04;
const FOOT_HOLD_RELEASE: f64 = 0.12;
const FOOT_HOLD_SETTLE: f64 = 1.0;
const FOOT_STEP_LIFT: f64 = 0.16;
/// Where the told limits say that the shoes are part of the legs' own pass.
const SHOES_AT: usize = 9;
const HOLDING: i64 = 8;
const LANDS: i64 = 16;
const TOLD_SEEN: i64 = 64;
const TOLD_AIR: i64 = 128;
/// Seconds the raised arms take to give way to a strike, and to come back.
const STRIKE_IN: f64 = 0.08;
const STRIKE_OUT: f64 = 0.2;
/// Seconds a move pose eases in and out; one found on the floor after `MOVE_LANDS` has landed and eases out.
const MOVE_IN: f64 = 0.08;
const MOVE_OUT: f64 = 0.18;
const MOVE_LANDS: f64 = 0.15;

names! {
    _apply_swim, _cap, _hand, _in_slide, _leg_turns, _mesh_layers, _raw, _shadow,
    _left, _struck_gun, _step_rate, _time, _to_figure, _traverse, _traverse_weight, air_legs_free, alive, ankle_deg, sling_back, dash,
    direction, ease_seconds, emote_stows_gun, hips, lean_deg, reach, rides_grip, side, sole_deg, struck, _strike_n, _struck, foot_hold_reach, foot_land_plant, foot_step_off, free_hand, gives_way, ladder_reach, ladder_rung, on_floor,
    launch, posed, punch, slash, stab, strength, strike, strike_turn_rate, velocity, vertical, wall_jump,
}
thread_local! { static LOWER: Rc<Names> = Rc::new(Names::new()); }

pub(super) fn set(of: &Script, name: &StringName, value: impl ToGodot) {
    put(&mut of.clone(), name, value.to_variant());
}

pub(super) fn vec(of: &Script, name: &StringName) -> Vector3 {
    field::<Vector3>(of, name).unwrap_or(Vector3::ZERO)
}

pub(super) fn state_at(k: &Kit, f: &Script) -> Option<usize> {
    let state = field::<StringName>(f, &k.b.state)?;
    k.states.iter().position(|known| *known == state)
}

pub(super) fn said(motion: &Option<AnyDictionary>, name: &StringName) -> Option<Variant> {
    motion.as_ref()?.get(&name.to_variant())
}

pub(super) fn on(motion: &Option<AnyDictionary>, name: &StringName, or: bool) -> bool {
    said(motion, name).map_or(or, |v| v.booleanize())
}

/// Seated, driving or down: a body whose legs belong to another pose.
fn held_down(k: &Kit, f: &Script) -> bool {
    yes(f, &k.b.downed) || yes(f, &k.b.seated) || yes(f, &k.b.driving)
}

/// The planted feet of a crawl; `at` is empty and `weight` 0 on a body that is not down.
fn crawl_feet(k: &Kit, f: &Script, delta: f64) -> Option<()> {
    let mut crawl = part(f, &k.b._crawl)?;
    let downed = yes(f, &k.b.downed);
    if !downed && real(&crawl, &k.b.weight) == 0.0 && !crawl.get(&k.b.at).booleanize() {
        return None;
    }
    let figure = f.clone().try_cast::<Node3D>().ok()?;
    let mut skeleton = field::<Gd<Skeleton3D>>(f, &k.b._skeleton)?;
    let active = downed && !yes(f, &k.b.propped) && {
        let crawls: StringName = field::<AnyDictionary>(f, &k.n.downed_clips)?
            .get(&k.n.crawl.to_variant())?
            .try_to_relaxed()
            .ok()?;
        let plays = match field::<Gd<GSSimClipPlayer>>(f, &k.b._clips) {
            Some(player) => player.bind().current_animation(),
            None => field::<Gd<AnimationPlayer>>(f, &k.b._anim)?.get_current_animation(),
        };
        field::<StringName>(f, &k.b.clip)? == crawls && plays == crawls
    };
    let speed = real(f, &k.b._st_speed);
    crate::crawl::step(&mut crawl, &figure, &mut skeleton, active, speed, delta);
    Some(())
}

/// One frame of the wall run's weight. Answers how much of the pose is on.
fn on_wall(k: &Kit, n: &Names, f: &Script, run: &Script, delta: f64) -> f64 {
    let motion = field::<AnyDictionary>(f, &k.b._motion);
    let mut runs = in_tree(f) && on(&motion, &k.n.wall_running, false);
    let raw = real(run, &n._raw);
    if !runs && raw == 0.0 {
        set(run, &k.b.weight, 0.0_f64);
        return 0.0;
    }
    if runs {
        let told = said(&motion, &k.n.wall).and_then(|v| v.try_to::<Plane>().ok());
        if let Some(wall) = told.filter(|wall| wall.normal != Vector3::ZERO) {
            set(run, &k.n.wall, wall);
        } else if field::<Plane>(run, &k.n.wall).is_none_or(|wall| wall.normal == Vector3::ZERO) {
            runs = false;
        }
    }
    let to = if runs { 1.0 } else { 0.0 };
    let ease = real(run, &n.ease_seconds);
    let now = if ease <= 0.0 {
        to
    } else {
        toward(raw, to, delta.max(0.0) / ease)
    };
    let weight = now * now * (3.0 - 2.0 * now);
    set(run, &n._raw, now);
    set(run, &k.b.weight, weight);
    weight
}

/// Puts the model on the floor under it. A body that has not moved asks the world nothing.
fn lift(k: &Kit, f: &Script, state: Option<usize>, native: bool) {
    let Ok(mut node) = f.clone().try_cast::<Node3D>() else {
        return;
    };
    let allowed = part(f, &k.b._skeleton).is_some()
        && !(yes(f, &k.b.seated) || yes(f, &k.b.driving))
        && !matches!(state, Some(SWIM | CLIMB | DEAD));
    crate::figure_tick::lift(&mut node, field(f, &k.b._model), allowed, native);
}

/// Feet that may be held to a floor.
fn grounded(k: &Kit, n: &Names, f: &Script, state: Option<usize>, wall_run: f64) -> bool {
    if part(f, &k.b._skeleton).is_none() || held_down(k, f) || wall_run > 0.0 {
        return false;
    }
    if matches!(state, Some(CLIMB | SWIM | DEAD | JUMP | FALL)) {
        return false;
    }
    let motion = field::<AnyDictionary>(f, &k.b._motion);
    on(&motion, &n.on_floor, true)
        && !on(&motion, &k.n.wall_running, false)
        && part(f, &k.b.move_pose).is_none_or(|pose| real(&pose, &k.b.weight) <= 0.0)
}

fn plan_bits(
    k: &Kit,
    n: &Names,
    f: &Script,
    state: Option<usize>,
    wall_run: f64,
    seen: bool,
    delta: f64,
) -> i64 {
    let floor = grounded(k, n, f, state, wall_run);
    let clip = field::<StringName>(f, &k.b.clip).unwrap_or_default();
    let mut bits = i64::from(seen && floor);
    bits |= i64::from(state.is_some_and(|s| STRIDES.contains(&s)) && k.clips.strides(&clip)) << 1;
    bits |= i64::from(in_tree(f)) << 2;
    bits |= i64::from(yes(f, &k.b._on_floor_before)) << 3;
    bits |= i64::from(yes(f, &k.b._landing)) << 4;
    bits |= i64::from(seen && real(f, &k.b.run_flight_floor_m) > 0.0 && state == Some(RUN)) << 5;
    if delta > 0.0 {
        set(f, &k.b._on_floor_before, floor);
    }
    bits
}

/// How fast the legs may turn, radians a second. 0: as fast as the clip does.
fn leg_rate(k: &Kit, n: &Names, f: &Script, seen: bool, wall: f64, moving: f64) -> f64 {
    let limit = real(f, &k.b.limb_turn_rate);
    if limit <= 0.0 || !seen || moving > 0.0 {
        return 0.0;
    }
    let clip = field::<StringName>(f, &k.b.clip).unwrap_or_default();
    let flies = [CLIP_JUMP, CLIP_FALL, CLIP_LAND, CLIP_AIR_TUCK]
        .iter()
        .any(|at| k.clips.all[*at] == clip);
    if wall <= 0.0 && flies {
        return 0.0;
    }
    let turns = field::<AnyDictionary>(f, &n._leg_turns)
        .and_then(|turns| turns.get(&clip.to_variant()))
        .and_then(|turn| turn.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0);
    limit.to_radians().max(turns * real(f, &k.b._st_speed))
}

/// How fast the arms may turn, radians a second. Under 0: no limit was asked.
fn arm_rate(k: &Kit, n: &Names, f: &Script, arms: &Option<Script>, seen: bool) -> f64 {
    if strikes(k, n, f)
        || arms
            .as_ref()
            .is_some_and(|arms| real(arms, &k.b.release_at) < 1.0)
    {
        return real(f, &n.strike_turn_rate).to_radians();
    }
    let rate = real(f, &k.b.arm_turn_rate);
    if rate > 0.0 && seen {
        rate.to_radians()
    } else {
        -1.0
    }
}

/// Legs that belong to the air or to a move, which no floor holds.
fn airborne(
    k: &Kit,
    n: &Names,
    f: &Script,
    state: Option<usize>,
    seen: bool,
    wall: f64,
    moving: f64,
) -> bool {
    if moving > 0.0 {
        return true;
    }
    if !yes(f, &n.air_legs_free)
        || !seen
        || wall > 0.0
        || held_down(k, f)
        || matches!(state, Some(SWIM | CLIMB))
    {
        return false;
    }
    let motion = field::<AnyDictionary>(f, &k.b._motion);
    said(&motion, &n.on_floor).is_some_and(|floor| !floor.booleanize())
        && !on(&motion, &k.n.wall_running, false)
}

/// The poses laid over the clip before the legs are planned. Answers the wall run's and the move pose's weights.
fn poses(
    k: &Kit,
    n: &Names,
    f: &Script,
    run: &Script,
    arms: &Option<Script>,
    seen: bool,
    delta: f64,
) -> (f64, f64) {
    let near = seen && real(f, &k.b._st_far) <= ANIM_FAR;
    let hold = field::<i64>(f, &k.b.hold).unwrap_or(0);
    let posed = || -> Option<Posed> {
        let clip = field::<StringName>(f, &k.b.clip)?;
        Some(Posed {
            skeleton: field(f, &k.b._skeleton)?,
            model: field(f, &k.b._model)?,
            animation: field::<Gd<AnimationPlayer>>(f, &k.b._anim)?.get_animation(&clip)?,
            to_figure: pose::space(f),
        })
    };
    if let Some(arms) = arms.as_ref().filter(|_| near && hold != HOLD_GUN) {
        if yes(arms, &n.gives_way) && delta > 0.0 {
            let (to, seconds) = if strikes(k, n, f) {
                (1.0, STRIKE_IN)
            } else {
                (0.0, STRIKE_OUT)
            };
            set(
                arms,
                &n.strike,
                toward(real(arms, &n.strike), to, delta / seconds),
            );
        }
        let bent = real(arms, &k.b.wind) > 0.0
            || real(arms, &k.b.release_at) < 1.0
            || real(arms, &k.b.run) > 0.0
            || real(arms, &k.b.ready) > 0.0;
        if bent && let Some(mut on) = posed() {
            body_poses::arms(arms, &mut on);
        }
        let fist = real(arms, &k.b.fist);
        if (fist > 0.0 || real(arms, &n.free_hand) > fist)
            && let Some(mut skeleton) = field::<Gd<Skeleton3D>>(f, &k.b._skeleton)
            && let Some(model) = field::<Gd<Node>>(f, &k.b._model)
            && let Some(anim) = field::<Gd<AnimationPlayer>>(f, &k.b._anim)
        {
            body_poses::close_hands(&mut arms.clone(), &mut skeleton, &model, &anim);
        }
    }
    blow(k, n, f, arms, near, hold, delta);
    let swims = state_at(k, f) == Some(SWIM)
        || real(f, &k.b._swim_pitch) != 0.0
        || real(f, &k.b._prop_pitch) != 0.0
        || real(f, &k.b._own_back) != 0.0
        || yes(f, &k.b.propped)
        || part(f, &k.b._own)
            .is_some_and(|own| field::<i64>(&own, &k.b.mode).unwrap_or(OWN_THIRD) != OWN_THIRD);
    if swims {
        pose::swim(k, f, delta);
    }
    crawl_feet(k, f, delta);
    let wall = on_wall(k, n, f, run, delta);
    wall_pose(k, n, f, run, near, wall, hold);
    let moving = part(f, &k.b.move_pose).map_or(0.0, |mut pose| {
        move_pose(k, n, f, &mut pose, near, delta, hold == 0)
    });
    (wall, moving)
}

/// Steps the stroke playing over the arms: posed when `near`, only timed otherwise. A gun, a fall, a full-body
/// action or death ends it.
fn blow(k: &Kit, n: &Names, f: &Script, arms: &Option<Script>, near: bool, hold: i64, delta: f64) {
    if !yes(f, &n._struck) {
        return;
    }
    let Some(mut native) = field::<Gd<GSSimFigureStrike>>(f, &n._strike_n) else {
        return;
    };
    // A gun bash is the one stroke thrown with the gun in hand; the arms keep the gun's own pose under it.
    let gun = yes(f, &n._struck_gun);
    let off = (hold == HOLD_GUN) != gun
        || yes(f, &k.b.downed)
        || field::<StringName>(f, &k.b._action_full).is_some_and(|action| !action.is_empty())
        || state_at(k, f) == Some(DEAD);
    let struck = if off {
        native.bind_mut().stop();
        false
    } else {
        let skeleton = field::<Gd<Skeleton3D>>(f, &k.b._skeleton).filter(|_| near);
        let to_figure = pose::space(f);
        native.bind_mut().pose(skeleton, to_figure, delta)
    };
    set(f, &n._struck, struck);
    if let Some(arms) = arms {
        set(arms, &n.struck, struck && !gun);
    }
}

/// Poses a body running a wall, the gun carried along with it, or gives back what the last pose wrote. A move pose
/// gives its bones back first: it is drawn again over this one.
fn wall_pose(k: &Kit, n: &Names, f: &Script, run: &Script, near: bool, weight: f64, hold: i64) {
    let shown = yes(run, &n.posed);
    if weight <= 0.0 && !shown {
        return;
    }
    let Some(skeleton) = field::<Gd<Skeleton3D>>(f, &k.b._skeleton) else {
        return;
    };
    if let Some(pose) = part(f, &k.b.move_pose).filter(|pose| yes(pose, &n.posed))
        && let Some(mut native) = field::<Gd<GSSimMove>>(&pose, &k.b._native)
    {
        set(&pose, &n.posed, false);
        let none = Transform3D::IDENTITY;
        native.bind_mut().apply(
            Some(skeleton.clone()),
            none,
            0,
            0.0,
            0.0,
            Vector3::ZERO,
            0.0,
            false,
            false,
        );
    }
    let wall = field::<Plane>(run, &k.n.wall).unwrap_or(Plane {
        normal: Vector3::ZERO,
        d: 0.0,
    });
    let side = real(run, &n.side);
    let nowhere = Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let native = field::<Gd<GSSimWallRun>>(run, &k.b._native);
    if !near || weight <= 0.0 || wall.normal == Vector3::ZERO {
        if let Some(mut native) = native.filter(|_| shown) {
            set(run, &n.posed, false);
            let none = Plane {
                normal: Vector3::ZERO,
                d: 0.0,
            };
            native.bind_mut().apply(
                Some(skeleton),
                Transform3D::IDENTITY,
                none,
                0.0,
                side,
                false,
                false,
                nowhere,
            );
        }
        return;
    }
    let mut native = native.unwrap_or_else(|| {
        let made = GSSimWallRun::new_gd();
        set(run, &k.b._native, made.clone());
        made
    });
    set(run, &n.rides_grip, true);
    set(run, &n.posed, true);
    let carry = part(f, &k.b.carry);
    let grip = carry
        .as_ref()
        .and_then(|carry| field::<Vector3>(carry, &k.b.support_grip))
        .unwrap_or(nowhere);
    let to_figure = pose::space(f);
    let out = {
        let mut pose = native.bind_mut();
        pose.lean = real(run, &n.lean_deg);
        pose.hips = real(run, &n.hips);
        pose.sole = real(run, &n.sole_deg);
        pose.reach = real(run, &n.reach);
        pose.apply(
            Some(skeleton),
            to_figure,
            wall,
            weight,
            side,
            hold == 0,
            hold != HOLD_GUN,
            grip,
        )
    };
    set(run, &n.side, f64::from(out.w));
    if let Some(carry) = carry {
        set(&carry, &k.b.support_grip, Vector3::new(out.x, out.y, out.z));
    }
}

/// Whether a stroke of the arms' own is drawn in place of the swing overlay playing.
pub(super) fn covered(k: &Kit, f: &Script) -> bool {
    LOWER.with(|n| yes(f, &n._struck) && swings(k, n, f))
}

/// Whether the figure plays a strike over its clip.
fn strikes(k: &Kit, n: &Names, f: &Script) -> bool {
    yes(f, &n._struck) || swings(k, n, f)
}

/// Whether the overlay playing is a swing of the arms.
fn swings(k: &Kit, n: &Names, f: &Script) -> bool {
    let overlay = field::<StringName>(f, &k.b.overlay).unwrap_or_default();
    overlay == n.slash || overlay == n.stab || overlay == n.punch
}

/// Advances a dash, launch or wall jump and draws it when `near`. Answers its weight. It belongs to a body on its own
/// feet: not downed, seated, driving, swimming or climbing.
fn move_pose(
    k: &Kit,
    n: &Names,
    f: &Script,
    pose: &mut Script,
    near: bool,
    delta: f64,
    bare: bool,
) -> f64 {
    let kind = field::<StringName>(pose, &k.b.kind).unwrap_or_default();
    let shown = yes(pose, &n.posed);
    if kind.is_empty() && !shown {
        return 0.0;
    }
    let skeleton = field::<Gd<Skeleton3D>>(f, &k.b._skeleton);
    let weight = if kind.is_empty() {
        0.0
    } else {
        move_step(k, n, f, pose, &kind, skeleton.is_some(), delta)
    };
    let Some(skeleton) = skeleton.filter(|_| near && (weight > 0.0 || shown)) else {
        return weight;
    };
    let strength = real(pose, &n.strength);
    let index = [&n.dash, &n.launch, &n.wall_jump]
        .iter()
        .position(|known| **known == kind);
    let native = field::<Gd<GSSimMove>>(pose, &k.b._native);
    let Some(index) = index.filter(|_| weight > 0.0 && strength > 0.0) else {
        if let Some(mut native) = native.filter(|_| shown) {
            set(pose, &n.posed, false);
            let none = Transform3D::IDENTITY;
            native.bind_mut().apply(
                Some(skeleton),
                none,
                0,
                0.0,
                0.0,
                Vector3::ZERO,
                0.0,
                false,
                false,
            );
        }
        return weight;
    };
    let mut native = native.unwrap_or_else(|| {
        let made = GSSimMove::new_gd();
        set(pose, &k.b._native, made.clone());
        made
    });
    set(pose, &n.posed, true);
    let to_figure = pose::space(f);
    let (time, way) = (real(pose, &n._time), vec(pose, &n.direction));
    native.bind_mut().apply(
        Some(skeleton),
        to_figure,
        index as i64,
        time,
        weight,
        way,
        strength,
        bare,
        bare,
    );
    weight
}

/// One step of the move `kind`: its travel taken on the first one, its time run on, and its eased weight.
fn move_step(
    k: &Kit,
    n: &Names,
    f: &Script,
    pose: &Script,
    kind: &StringName,
    posable: bool,
    delta: f64,
) -> f64 {
    let motion = field::<AnyDictionary>(f, &k.b._motion);
    let state = state_at(k, f);
    let live =
        posable && !held_down(k, f) && state != Some(SWIM) && state != Some(CLIMB) && in_tree(f);
    let clear = || {
        set(pose, &k.b.kind, StringName::default());
        set(pose, &k.b.weight, 0.0);
        0.0
    };
    if !live || on(&motion, &k.n.wall_running, false) || !on(&motion, &n.alive, true) {
        return clear();
    }
    if vec(pose, &n.direction) == Vector3::ZERO {
        let velocity = said(&motion, &n.velocity)
            .and_then(|v| v.try_to::<Vector3>().ok())
            .unwrap_or(Vector3::ZERO);
        let facing = f
            .clone()
            .try_cast::<Node3D>()
            .map_or(Basis::IDENTITY, |node| node.get_global_transform().basis);
        let mut local = facing.orthonormalized().inverse() * velocity;
        local.y = 0.0;
        let way = if local.length() > 0.5 {
            local.normalized()
        } else {
            Vector3::FORWARD
        };
        set(pose, &n.direction, way);
    }
    let dt = delta.max(0.0);
    let time = real(pose, &n._time) + dt;
    let mut left = real(pose, &n._left) - dt;
    if *kind != n.dash && time > MOVE_LANDS && on(&motion, &n.on_floor, false) {
        left = left.min(MOVE_OUT);
    }
    set(pose, &n._time, time);
    set(pose, &n._left, left);
    if left <= 0.0 {
        return clear();
    }
    let share = (time / MOVE_IN).min(left / MOVE_OUT).clamp(0.0, 1.0);
    let weight = share * share * (3.0 - 2.0 * share);
    set(pose, &k.b.weight, weight);
    weight
}

/// The whole row of a figure whose limits were not told, or that runs along a wall.
struct Whole {
    wall: Option<Plane>,
    up: Vector3,
    weight: f64,
    rate: f64,
    arm_rate: f64,
    air: bool,
    shoes: bool,
    bits: i64,
    delta: f64,
    lift_before: f64,
}

fn whole_row(k: &Kit, n: &Names, f: &Script, all: &Whole) -> [f64; PLAN_ROW] {
    let mut row = [0.0; PLAN_ROW];
    row[0] = if all.wall.is_some() { all.weight } else { 0.0 };
    row[1] = all.rate;
    row[2] = all.delta;
    row[5] = FOOT_HOLD_HEIGHT;
    row[8] = FOOT_HOLD_RELEASE;
    row[9] = real(f, &k.b.floor_lift);
    row[10] = all.arm_rate;
    row[11] = f64::from(u8::from(all.air));
    row[12] = f64::from(u8::from(all.shoes));
    if let Some(wall) = all.wall {
        row[13] = f64::from(wall.normal.x);
        row[14] = f64::from(wall.normal.y);
        row[15] = f64::from(wall.normal.z);
        row[16] = f64::from(wall.d);
    }
    row[17] = f64::from(all.up.x);
    row[18] = f64::from(all.up.y);
    row[19] = f64::from(all.up.z);
    row[20] = all.bits as f64;
    row[21] = all.lift_before;
    row[22] = real(f, &k.b.height);
    row[23] = real(f, &k.b.run_flight_floor_m);
    row[24] = real(f, &k.b._flight_drop);
    row[25] = real(f, &n.foot_hold_reach);
    row[26] = FOOT_HOLD_SETTLE;
    row[27] = FOOT_STEP_LIFT;
    row[28] = real(f, &n.foot_land_plant);
    // A slide's legs go straight out from the stride: no foot is stepped off (`_step_rate` in the script).
    row[29] = if yes(f, &n._in_slide) {
        0.0
    } else {
        real(f, &n.foot_step_off)
    };
    row
}

fn legs_of(this: &mut Gd<GSSimFigureSteps>, slot: i32) -> Option<Gd<crate::figure::GSSimLegs>> {
    this.bind_mut().bones(slot).map(|bones| bones.legs.clone())
}

/// Hands the body's floor settings to the list, after one changed. False: the list refused them.
fn tell_limits(
    this: &mut Gd<GSSimFigureSteps>,
    k: &Kit,
    n: &Names,
    f: &Script,
    slot: i32,
) -> bool {
    let limits = PackedFloat64Array::from(
        &[
            real(f, &k.b.height),
            real(f, &k.b.run_flight_floor_m),
            real(f, &n.foot_hold_reach),
            FOOT_HOLD_SETTLE,
            FOOT_STEP_LIFT,
            real(f, &n.foot_land_plant),
            real(f, &n._step_rate),
            FOOT_HOLD_HEIGHT,
            FOOT_HOLD_RELEASE,
            1.0,
        ][..],
    );
    set(f, &k.b._limit_args, limits.clone());
    if !this.bind_mut().limits_body(slot, limits) {
        return false;
    }
    set(f, &k.b._lower_tune, false);
    true
}

fn lower_figure(this: &mut Gd<GSSimFigureSteps>, k: &Kit, n: &Names, f: &Script) {
    let (Some(run), Some(legs)) = (part(f, &k.b.wall_run), part(f, &k.b.legs)) else {
        return;
    };
    let arms = part(f, &k.b.arms);
    let seen = yes(f, &k.b._st_seen);
    let delta = real(f, &k.b._st_delta);
    let slot = field::<i64>(f, &k.b._step_slot).unwrap_or(-1) as i32;
    let (on_wall, moving) = poses(k, n, f, &run, &arms, seen, delta);
    let state = state_at(k, f);
    let rate = leg_rate(k, n, f, seen, on_wall, moving);
    let air = airborne(k, n, f, state, seen, on_wall, moving);
    set(f, &k.b._air_legs, air);
    let arm_rate = arm_rate(k, n, f, &arms, seen);
    let weight = on_wall.clamp(0.0, 1.0);
    let run_weight = real(&run, &k.b.weight);
    let native = part(&legs, &k.b._n).is_some();
    set(&legs, &k.b.wall_weight, weight);
    set(f, &k.b._st_plan, 0_i64);
    let lift_before = real(f, &k.b.floor_lift);

    if weight <= 0.0 && run_weight <= 0.0 {
        lift(k, f, state, native);
        let told =
            !f.get(&k.b._lower_tune).booleanize() || tell_limits(this, k, n, f, slot);
        if told {
            let shoes = seen
                && field::<PackedFloat64Array>(f, &k.b._limit_args)
                    .and_then(|args| args.get(SHOES_AT))
                    .is_some_and(|shoes| shoes > 0.0);
            let mut bits = plan_bits(k, n, f, state, run_weight, seen, delta);
            bits |= if seen { TOLD_SEEN } else { 0 } | if air { TOLD_AIR } else { 0 };
            let drop = real(f, &k.b._flight_drop);
            let row: [f64; TOLD_ROW] = [
                bits as f64,
                delta,
                real(f, &k.b.floor_lift),
                lift_before,
                drop,
                rate,
                arm_rate,
            ];
            let mut steps = this.bind_mut();
            let limits = steps.bones(slot).and_then(|bones| bones.limits);
            let out = limits
                .and_then(|limits| steps.plan_one(slot, &limits.row(&row)))
                .unwrap_or([-1.0, drop]);
            std::mem::drop(steps);
            planned(this, k, f, slot, out, seen, run_weight, shoes);
            return;
        }
    }

    let skeleton = field::<Gd<Skeleton3D>>(f, &k.b._skeleton);
    let mut wall = field::<Plane>(&run, &k.n.wall).unwrap_or(Plane {
        normal: Vector3::ZERO,
        d: 0.0,
    });
    if weight > 0.0
        && let Some(own) = field::<Gd<crate::figure::GSSimLegs>>(&legs, &k.b._n)
    {
        wall = own.bind().feet_wall(skeleton.clone(), wall);
    }
    let up = field::<Basis>(f, &k.b._st_facing)
        .unwrap_or_default()
        .col_b()
        .normalized_or_zero();
    let against = weight > 0.0 && wall.normal != Vector3::ZERO;
    let to_skeleton = match &skeleton {
        Some(skeleton) if against => skeleton.get_global_transform().affine_inverse(),
        _ => Transform3D::IDENTITY,
    };
    lift(k, f, state, native);
    let shoes = seen && run_weight <= 0.0;
    let all = Whole {
        wall: against.then(|| to_skeleton * wall),
        up: (to_skeleton.basis * up).normalized_or_zero(),
        weight,
        rate,
        arm_rate,
        air,
        shoes,
        bits: plan_bits(k, n, f, state, run_weight, seen, delta),
        delta,
        lift_before,
    };
    let row = whole_row(k, n, f, &all);
    let out = this
        .bind_mut()
        .plan_one(slot, &row)
        .unwrap_or([-1.0, row[24]]);
    planned(this, k, f, slot, out, seen, run_weight, shoes);
}

/// Writes back what the plan said, and re-seats the hands and shoes that the turn limit moved.
#[allow(clippy::too_many_arguments)]
fn planned(
    this: &mut Gd<GSSimFigureSteps>,
    k: &Kit,
    f: &Script,
    slot: i32,
    out: [f64; 2],
    seen: bool,
    run_weight: f64,
    shoes: bool,
) {
    let answer = out[0] as i64;
    let plan = answer.max(0) & 7;
    set(f, &k.b._st_plan, plan);
    let mut landing = if answer >= 0 {
        answer & LANDS != 0
    } else {
        yes(f, &k.b._landing)
    };
    if out[1] != real(f, &k.b._flight_drop) {
        set(f, &k.b._flight_drop, out[1]);
        set(f, &k.b._frame_tf_ok, false);
    }
    if plan & 3 == 2 {
        landing = landing && answer >= 0 && answer & HOLDING != 0;
    }
    set(f, &k.b._landing, landing);
    if seen && real(f, &k.b._st_far) <= SUPPORT_RANGE {
        let turned = this.bind_mut().bones(slot).map(|bones| bones.turn.clone());
        let rides = LOWER.with(|n| {
            part(f, &k.b.wall_run)
                .is_some_and(|run| yes(&run, &n.rides_grip) && real(&run, &k.b.weight) > 0.0)
        });
        if rides || turned.is_some_and(|turn| turn.bind().turned()) {
            pose::regrip(k, f);
        }
    }
    if !shoes
        && seen
        && run_weight <= 0.0
        && let Some(mut legs) = legs_of(this, slot)
    {
        legs.bind_mut()
            .feet_on_legs(field::<Gd<Skeleton3D>>(f, &k.b._skeleton));
    }
}

/// The last of a staged figure's frame: ladder and swim hands, the wearer's own view, worn models.
fn close(this: &mut Gd<GSSimFigureSteps>, k: &Kit, n: &Names, f: &Script) {
    let state = state_at(k, f);
    let own = part(f, &k.b._own);
    let mode = own
        .as_ref()
        .and_then(|own| field::<i64>(own, &k.b.mode))
        .unwrap_or(OWN_THIRD);
    let rung = real(f, &n.ladder_rung);
    let swim = state == Some(SWIM);
    let climb = state == Some(CLIMB) && rung > 0.0;
    let was = real(f, &n._traverse_weight);
    // An emote puts a held gun on the back until it ends.
    let slung = yes(f, &LOWER.with(|n| n.emote_stows_gun.clone()))
        && field::<i64>(f, &k.b.hold) == Some(HOLD_GUN)
        && field::<StringName>(f, &k.b.action).is_some_and(|action| !action.is_empty())
        && !held_down(k, f)
        && mode == OWN_THIRD;
    if was > 0.0 || swim || climb || slung {
        let mut traverse = field::<Gd<GSSimTraverse>>(f, &n._traverse).unwrap_or_else(|| {
            let mut made = GSSimTraverse::new_gd();
            if let Some(deg) = field::<f64>(f, &n.ankle_deg) {
                made.set("ankle_deg", &deg.to_variant());
            }
            if let Some(back) = field::<f64>(f, &n.sling_back) {
                made.set("sling_back", &back.to_variant());
            }
            set(f, &n._traverse, made.clone());
            made
        });
        let off = held_down(k, f) || state == Some(DEAD) || mode != OWN_THIRD;
        let motion = field::<AnyDictionary>(f, &k.b._motion);
        let vertical = said(&motion, &n.vertical)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.0);
        let height = f
            .clone()
            .try_cast::<Node3D>()
            .map_or(0.0, |node| f64::from(node.get_global_position().y));
        let to_figure = pose::space(f);
        traverse.bind_mut().sling(slung);
        let weight = traverse.bind_mut().step(
            field::<Gd<Skeleton3D>>(f, &k.b._skeleton),
            field::<Gd<Node3D>>(f, &n._hand),
            to_figure,
            off,
            swim,
            climb,
            real(f, &k.b._st_delta),
            real(f, &k.b._speed),
            vertical,
            height,
            rung,
            real(f, &n.ladder_reach),
        );
        set(f, &n._traverse_weight, weight);
    }
    if let Some(mut own) = own {
        let plain = mode == OWN_THIRD
            && !yes(&own, &k.b.hide_head)
            && part(&own, &n._cap).is_none()
            && part(&own, &n._shadow).is_none()
            && field::<i64>(&own, &n._mesh_layers).unwrap_or(0) == 0
            && !own.get(&k.n._shrunk).booleanize();
        if plain {
            if let Some(mut mesh) = field::<Gd<godot::classes::GeometryInstance3D>>(f, &k.n._mesh)
                && mesh.get_cast_shadows_setting() != ShadowCastingSetting::ON
            {
                mesh.set_cast_shadows_setting(ShadowCastingSetting::ON);
            }
        } else if let Some(skeleton) = field::<Gd<Skeleton3D>>(f, &k.b._skeleton) {
            crate::figure_own::apply(&mut own, skeleton, field(f, &k.n._mesh));
        }
    }
    if part(f, &k.b._worn).is_some() {
        pose::worn(k, f);
    }
    set(f, &k.b._frame_tf_on, false);
    set(f, &k.b._frame_tf_ok, false);
    let slot = field::<i64>(f, &k.b._step_slot).unwrap_or(-1) as i32;
    this.bind_mut().shut_row(slot);
}

#[godot_api(secondary)]
impl GSSimFigureSteps {
    /// The lower stage and the close of every figure, one whole figure at a time: none reads another.
    #[func(gd_self)]
    pub(crate) fn lower_all(mut this: Gd<Self>, figures: AnyArray, states: AnyArray) {
        crate::calls::hit("GSSimFigureSteps.lower_all");
        let k = Kit {
            b: BASE.with(Rc::clone),
            n: OWN.with(Rc::clone),
            clips: CLIP_NAMES.with(Rc::clone),
            states: states
                .iter_shared()
                .map(|name| name.try_to().unwrap_or_default())
                .collect(),
        };
        let n = LOWER.with(Rc::clone);
        for figure in figures.iter_shared() {
            let Ok(f) = figure.try_to::<Script>() else {
                continue;
            };
            lower_figure(&mut this, &k, &n, &f);
            close(&mut this, &k, &n, &f);
        }
    }
}
