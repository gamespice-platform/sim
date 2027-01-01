//! The start of a frame's step for every figure: the entries counted, the settled figures stepped whole, and the minds of
//! the rest run and written on their nodes and their clips stepped, ready to be posed in stages. Script is called for events only.

use super::*;
use super::{NAMES as BASE, Names as Base};
use crate::carry_state::GSSimCarryState;
use crate::clips::GSSimClipPlayer;
use crate::figure_mind::GSSimFigureMind;

mod bind;
mod carry_args;
mod clip;
mod grip;
mod lower;
mod play;
mod pose;
mod settle;
pub(crate) mod upper;

type Script = Gd<Object>;

/// The mind's answers after its state, bits, crouch, fold, sprint, climb and support.
const TWIST_AT: usize = 7;
const ALONG_AT: usize = 8;
const CLIP_AT: usize = 9;
const RATE_AT: usize = 10;
const EASES_AT: usize = 11;
/// The step answered the mind only.
const MINDED: f64 = 1.0;

const STOP: i64 = 1;
const CARRYING: i64 = 2;
const STANDING: i64 = 8;
const ON_WALL: i64 = 8;
const CLIP_ACTION: i64 = -1;
const CLIP_PROPPED: i64 = -2;
const HOLD_MELEE: i64 = 2;

const JUMP: usize = 5;
const FALL: usize = 6;
const LAND: usize = 7;

const SIDE_YAW: f64 = std::f64::consts::FRAC_PI_4;
const SIDE_ENTER: f64 = 50.0 * (std::f64::consts::PI / 180.0);
const SIDE_EXIT: f64 = 35.0 * (std::f64::consts::PI / 180.0);
const SIDE_SECONDS: f64 = 0.15;

const WIND_IN: f64 = 0.1;
const WIND_OUT: f64 = 0.2;
const WIND_HOLD: f64 = 0.15;
const RELEASE_SECONDS: f64 = 0.42;
const COCK_RATE: f64 = -18.0;

/// How many staged steps in a row a figure takes before the script is asked again whether it has settled.
const ASK_EVERY: u32 = 10;

/// The clips by the mind's numbers, as `GSHumanoidNativeMind.CLIPS`.
const CLIPS: [&str; 22] = [
    "idle",
    "idle_gun",
    "walk",
    "walk_gun",
    "run",
    "run_gun",
    "crouch",
    "crouch_walk",
    "jump",
    "fall",
    "land",
    "death",
    "crawl",
    "sit",
    "drive",
    "climb",
    "swim",
    "ual_sprint",
    "ual_slide",
    "ual_zombie_idle",
    "ual_zombie_walk",
    "air_tuck",
];
/// The clips with a left and a right one: their number in [`CLIPS`] and the name after `left_` and `right_`.
const SIDED: [(usize, &str); 6] = [
    (2, "walk"),
    (3, "walk_gun"),
    (4, "run"),
    (5, "run_gun"),
    (7, "crouch_walk"),
    (17, "sprint"),
];
const CLIP_CROUCH: usize = 6;
const CLIP_JUMP: usize = 8;
const CLIP_FALL: usize = 9;
const CLIP_LAND: usize = 10;
const CLIP_DRIVE: usize = 14;
const CLIP_SPRINT: usize = 17;
const CLIP_SLIDE: usize = 18;
const CLIP_ZOMBIE_IDLE: usize = 19;
const CLIP_ZOMBIE_WALK: usize = 20;
const CLIP_AIR_TUCK: usize = 21;

names! {
    _apply_support, _details, _machine, _mesh, _overlay_stopping, _regrip, _shrunk, _skeleton_up,
    _step_join, _step_shut, _stop_time, _stride_for, _strides, _tell_sprint, _worn_step, air_grace,
    brake_accel, crawl, crouched, downed_clips, emote_stows_gun, idle_clip_rate, jump_speed, land_stride_speed,
    land_threshold, land_time, mesh, move_exit_speed, move_speed, ready_pose, run_clip_max_speed, run_exit_speed,
    run_speed, settle, side, sprint_min_speed, sprint_speed, sprinting, start_run_accel, step, stop_action,
    variation_seed, wall, wall_reach, wall_running, zombie_gait,
}

/// The clip names, made once.
struct Clips {
    all: Vec<StringName>,
    /// Number in `all`, left clip, right clip.
    sided: Vec<(usize, StringName, StringName)>,
}

impl Clips {
    fn new() -> Self {
        Self {
            all: CLIPS.iter().map(|name| StringName::from(*name)).collect(),
            sided: SIDED
                .iter()
                .map(|(at, name)| {
                    (
                        *at,
                        StringName::from(&format!("left_{name}")),
                        StringName::from(&format!("right_{name}")),
                    )
                })
                .collect(),
        }
    }

    /// Whether a clip strides, sideways ones too (`GSHumanoidFigure.STRIDE_CLIPS`).
    fn strides(&self, clip: &StringName) -> bool {
        self.sided
            .iter()
            .any(|(at, left, right)| self.all[*at] == *clip || left == clip || right == clip)
    }

    fn side_of(&self, clip: &StringName, side: f64) -> Option<&StringName> {
        self.sided
            .iter()
            .find(|(at, ..)| self.all[*at] == *clip)
            .map(|(_, left, right)| if side > 0.0 { left } else { right })
    }
}

/// The names both halves use, held for one call.
struct Kit {
    b: Rc<Base>,
    n: Rc<Names>,
    clips: Rc<Clips>,
    states: Vec<StringName>,
}

thread_local! {
    static OWN: Rc<Names> = Rc::new(Names::new());
    static CLIP_NAMES: Rc<Clips> = Rc::new(Clips::new());
}

/// What a figure's settling hangs on; the script is asked again when one of these changes.
#[derive(Clone, PartialEq)]
pub(crate) struct Settling {
    clip: StringName,
    state: StringName,
    overlay: StringName,
    hold: i64,
    wrote: bool,
}

fn yes(of: &Script, name: &StringName) -> bool {
    field(of, name).unwrap_or(false)
}

fn real(of: &Script, name: &StringName) -> f64 {
    field(of, name).unwrap_or(0.0)
}

fn call(of: &Script, name: &StringName, args: &[Variant]) -> Variant {
    of.clone().call(name, args)
}

fn local(f: &Script) -> Option<Transform3D> {
    let node = f.clone().try_cast::<Node3D>().ok()?;
    Some(if node.is_inside_tree() {
        node.get_global_transform()
    } else {
        node.get_transform()
    })
}

fn in_tree(f: &Script) -> bool {
    f.clone()
        .try_cast::<Node3D>()
        .is_ok_and(|node| node.is_inside_tree())
}

/// What a drawn figure's change asks of its script.
fn owed(k: &Kit, f: &Script, notes: i64, bits: i64) {
    if notes & NOTE_CARRY != 0
        && let Some(carry) = part(f, &k.b.carry)
    {
        let delta = f.get(&k.b._st_delta);
        call(
            &carry,
            &k.n.step,
            &[delta, (bits & CARRYING != 0).to_variant()],
        );
    }
    if notes & (NOTE_SPRINT | NOTE_CARRY) != 0 {
        pose::sprint(k, f);
    }
    if notes & NOTE_SUPPORT != 0 {
        grip::support(k, f, None);
    }
    if notes & NOTE_REGRIP != 0 {
        pose::regrip(k, f);
    }
    if notes & NOTE_WORN != 0 {
        pose::worn(k, f);
    }
}

/// An action's time runs out.
fn count_action(k: &Kit, f: &mut Script, delta: f64) {
    let left = real(f, &k.b._action_left);
    if left.is_infinite() {
        return;
    }
    put(f, &k.b._action_left, left - delta);
    if left - delta <= 0.0 {
        pose::stop(k, f);
    }
}

/// Hands the mind the settings it decides by, after one of them changed.
fn tell_tune(k: &Kit, f: &mut Script, mind: &mut Gd<GSSimFigureMind>) {
    let (b, n) = (&k.b, &k.n);
    put(f, &b._mind_tune, false);
    let mut values = vec![
        real(f, &b.height),
        real(f, &n.sprint_speed),
        real(f, &n.run_clip_max_speed),
        real(f, &n.wall_reach),
        field::<i64>(f, &b.floor_mask).unwrap_or(1) as f64,
    ];
    if let Some(machine) = part(f, &n._machine) {
        values.extend(
            [
                &n.run_speed,
                &n.run_exit_speed,
                &n.move_speed,
                &n.move_exit_speed,
                &n.air_grace,
                &n.jump_speed,
                &n.land_time,
                &n.land_threshold,
            ]
            .map(|name| real(&machine, name)),
        );
        values.push(real(f, &n.land_stride_speed));
    }
    let seed = part(f, &b.secondary)
        .and_then(|second| field::<i64>(&second, &n.variation_seed))
        .unwrap_or_default();
    let spread = (seed as f64 * 0.618034).rem_euclid(1.0);
    let mut mind = mind.bind_mut();
    mind.tune(PackedFloat64Array::from(values));
    mind.gait(
        real(f, &n.start_run_accel),
        real(f, &n.brake_accel),
        real(f, &n.sprint_min_speed),
    );
    mind.idle_rate(real(f, &n.idle_clip_rate) * (0.85 + 0.3 * spread));
}

/// The figure's switches as `GSHumanoidNativeMind.Flag` bits.
fn mind_bits(k: &Kit, f: &Script) -> i64 {
    let (b, n) = (&k.b, &k.n);
    let (downed, seated, driving) = (yes(f, &b.downed), yes(f, &b.seated), yes(f, &b.driving));
    let acting = !empty(f, &b.action);
    let clip = field::<StringName>(f, &b.clip).unwrap_or_default();
    let sprint = &k.clips.all[CLIP_SPRINT];
    let sprints = clip == *sprint
        || k.clips
            .sided
            .iter()
            .any(|(at, left, right)| *at == CLIP_SPRINT && (*left == clip || *right == clip));
    // An emote puts the gun on the back, so neither hand holds it through the gesture.
    let slung = yes(f, &n.emote_stows_gun)
        && field::<i64>(f, &b.hold) == Some(HOLD_GUN)
        && acting
        && !(downed || seated || driving)
        && part(f, &b._own).is_some_and(|own| field::<i64>(&own, &b.mode) == Some(OWN_THIRD));
    let mut on = vec![
        (0, downed),
        (1, yes(f, &b.propped)),
        (2, seated),
        (3, driving),
        (4, yes(f, &n.sprinting)),
        (5, yes(f, &n.zombie_gait)),
        (6, !empty(f, &b.overlay)),
        (7, yes(f, &b._overlay_loop)),
        (8, acting),
        (9, !empty(f, &b._action_full)),
        (10, sprints),
        (19, slung),
    ];
    if let Some(anim) = field::<Gd<AnimationPlayer>>(f, &b._anim) {
        let has = |clip: usize| anim.has_animation(&k.clips.all[clip]);
        on.extend([
            (11, true),
            (12, has(CLIP_DRIVE)),
            (13, has(CLIP_SLIDE)),
            (14, has(CLIP_ZOMBIE_IDLE)),
            (15, has(CLIP_ZOMBIE_WALK)),
            (16, has(CLIP_SPRINT)),
            (17, true),
            (18, has(CLIP_AIR_TUCK)),
        ]);
    }
    on.iter()
        .fold(0, |bits, (bit, set)| bits | i64::from(*set) << bit)
}

/// Tells the mind what changed since its last step.
fn tell_mind(k: &Kit, f: &mut Script) {
    let (tune, flags) = (yes(f, &k.b._mind_tune), yes(f, &k.b._mind_flags));
    if !tune && !flags {
        return;
    }
    let Some(mut mind) = field::<Gd<GSSimFigureMind>>(f, &k.b._mind) else {
        return;
    };
    if tune {
        tell_tune(k, f, &mut mind);
    }
    if flags {
        put(f, &k.b._mind_flags, false);
        let hold = field(f, &k.b.hold).unwrap_or_default();
        let bits = mind_bits(k, f);
        if let Some(clips) = field::<AnyDictionary>(f, &k.n.downed_clips) {
            mind.bind_mut().flags(hold, bits, clips);
        }
    }
}

/// The bits the mind is stepped with.
fn told_bits(k: &Kit, f: &Script) -> i64 {
    let b = &k.b;
    let mut bits = if in_tree(f) { IN_TREE } else { 0 };
    let finite = |of: &Script, name: &StringName| {
        field::<Vector3>(of, name).is_some_and(|at| at.is_finite())
    };
    if let Some(carry) = part(f, &b.carry) {
        if finite(f, &b.support_point) || finite(&carry, &b.support_grip) {
            bits |= GRIP;
        }
        if yes(&carry, &b.explicit)
            && part(&carry, &b.style).is_some_and(|style| yes(&style, &b.two_handed))
        {
            bits |= TWO_HANDED;
        }
    }
    if part(f, &b.wall_run).is_some_and(|wall| real(&wall, &b.weight) > 0.0) {
        bits |= ON_WALL;
    }
    bits
}

/// The arms' own clocks (`GSHumanoidArmPose.step`), charging, throwing and holding included.
fn arms_step(k: &Kit, arms: &mut Script, delta: f64, running: bool, speed: f64, stride: f64) {
    let b = &k.b;
    if !delta.is_finite() || delta <= 0.0 {
        return;
    }
    let fist = real(arms, &b.fist_to).clamp(0.0, 1.0);
    ease(arms, &b.fist, fist, delta / FIST_SECONDS);
    let ready = if yes(arms, &k.n.ready_pose) {
        fist
    } else {
        0.0
    };
    ease(arms, &b.ready, ready, delta / RUN_SECONDS);
    let charge = real(arms, &b.charge);
    if charge.is_finite() && charge >= 0.0 {
        ease(arms, &b.wind, 1.0, delta / WIND_IN);
        let cocked = real(arms, &b.cocked);
        let by = 1.0 - (COCK_RATE * delta).exp();
        put(
            arms,
            &b.cocked,
            cocked + (charge.clamp(0.0, 1.0) - cocked) * by,
        );
        put(arms, &b._hold_left, WIND_HOLD);
    } else {
        let held = real(arms, &b._hold_left);
        if held > 0.0 {
            put(arms, &b._hold_left, held - delta);
        } else if ease(arms, &b.wind, 0.0, delta / WIND_OUT) <= 0.0 {
            put(arms, &b.cocked, 0.0);
        }
    }
    let release = real(arms, &b.release_at);
    if release < 1.0 {
        put(
            arms,
            &b.release_at,
            (release + delta / RELEASE_SECONDS).min(1.0),
        );
    }
    ease(
        arms,
        &b.run,
        if running { 1.0 } else { 0.0 },
        delta / RUN_SECONDS,
    );
    let phase = if stride >= 0.0 {
        stride
    } else {
        (real(arms, &b.run_phase) + delta * speed.max(0.0) / RUN_STRIDE).rem_euclid(1.0)
    };
    put(arms, &b.run_phase, phase);
}

/// How far through its stride the playing clip is, -1 for one that does not stride.
fn stride_fraction(k: &Kit, f: &Script) -> f64 {
    let clip: StringName = field(f, &k.b.clip).unwrap_or_default();
    if !k.clips.strides(&clip) {
        return -1.0;
    }
    let Some(player) = field::<Gd<GSSimClipPlayer>>(f, &k.b._clips) else {
        return play::mixer_fraction(k, f, &clip);
    };
    let table = clip::stride_table(k, f, &clip);
    player.bind().stride_fraction(clip, table)
}

/// Off the wall and in the air: the air clips, and the tuck for a crouched jump.
fn tuck_in_air(k: &Kit, f: &Script, state: usize, wanted: &mut (StringName, f64)) {
    let Some(motion) = field::<AnyDictionary>(f, &k.b._motion) else {
        return;
    };
    let told = |name: &StringName| motion.get(&name.to_variant());
    let flag = |name: &StringName| told(name).is_some_and(|v| v.booleanize());
    let clips = &k.clips.all;
    if k.clips.strides(&wanted.0)
        && flag(&k.n.wall_running)
        && told(&k.n.wall)
            .and_then(|v| v.try_to::<Plane>().ok())
            .is_some_and(|wall| wall.normal == Vector3::ZERO)
    {
        match state {
            JUMP => *wanted = (clips[CLIP_JUMP].clone(), 1.0),
            FALL => *wanted = (clips[CLIP_FALL].clone(), 1.0),
            LAND => *wanted = (clips[CLIP_LAND].clone(), 1.4),
            _ => {}
        }
    }
    let in_air = [CLIP_JUMP, CLIP_FALL, CLIP_LAND]
        .iter()
        .any(|at| clips[*at] == wanted.0);
    if in_air && flag(&k.n.crouched) {
        let tuck = &clips[CLIP_AIR_TUCK];
        let has =
            field::<Gd<AnimationPlayer>>(f, &k.b._anim).is_some_and(|a| a.has_animation(tuck));
        let at = if has { CLIP_AIR_TUCK } else { CLIP_CROUCH };
        *wanted = (clips[at].clone(), 1.0);
    }
}

/// The clip for walking sideways, and the hips' turn left over (`GSHumanoidSideStep.choose`).
fn side_step(k: &Kit, f: &Script, legs: &mut Script, wanted: &mut StringName, delta: f64) {
    let b = &k.b;
    let travel = real(legs, &b.travel);
    let toward_side = if travel > 0.0 {
        1.0
    } else if travel < 0.0 {
        -1.0
    } else {
        0.0
    };
    let bound = if real(legs, &k.n.side) == toward_side {
        SIDE_EXIT
    } else {
        SIDE_ENTER
    };
    let mut to = 0.0;
    if travel.abs() >= bound
        && let Some(clip) = k.clips.side_of(wanted, toward_side)
        && field::<Gd<AnimationPlayer>>(f, &b._anim).is_some_and(|a| a.has_animation(clip))
    {
        *wanted = clip.clone();
        to = toward_side;
    }
    put(legs, &k.n.side, to);
    let by = SIDE_YAW * delta.max(0.0) / SIDE_SECONDS;
    let yaw = toward(real(legs, &b.side_yaw), to * SIDE_YAW, by);
    put(legs, &b.side_yaw, yaw);
    put(legs, &b.twist, travel - yaw);
}

/// Writes a stepped mind's answers on its figure and picks the clip. False for a figure with nothing to animate.
fn mind_done(
    this: &Gd<GSSimFigureSteps>,
    k: &Kit,
    f: &mut Script,
    out: &[f64],
    facing: Basis,
) -> Option<bool> {
    let (b, n) = (&k.b, &k.n);
    let bits = out[1] as i64;
    let state = out[0] as usize;
    let delta = real(f, &b._st_delta);
    let named = k.states.get(state)?;
    if field::<StringName>(f, &b.state).as_ref() != Some(named) {
        put(f, &b.state, named.clone());
    }
    for (name, value) in [
        (&b.crouch_amount, out[2]),
        (&b._fold, out[3]),
        (&b._sprint, out[4]),
        (&b._climb, out[5]),
        (&b._support_weight, out[6]),
    ] {
        put(f, name, value);
    }
    put(f, &b._sprint_clip, bits & SPRINT_CLIP != 0);
    if bits & STOP != 0 {
        pose::stop(k, f);
    }

    let mut carry = part(f, &b.carry)?;
    let mut notes = 0;
    this.bind()
        .write_carry(b, &mut carry, bits, &out[EASES_AT..MIND_ROW], &mut notes);
    if notes & NOTE_CARRY != 0 {
        call(
            &carry,
            &n.step,
            &[delta.to_variant(), (bits & CARRYING != 0).to_variant()],
        );
    }
    let shown = out[4] * (1.0 - real(&carry, &b.weight)) > 0.0;
    if shown != yes(f, &b._sprint_shown) {
        pose::sprint(k, f);
    }

    let mut arms = part(f, &b.arms)?;
    let standing = bits & STANDING != 0;
    let melee = field::<i64>(f, &b.hold) == Some(HOLD_MELEE);
    put(
        &mut arms,
        &b.fist_to,
        if melee && standing { 1.0 } else { 0.0 },
    );
    if !standing {
        put(&mut arms, &b.charge, -1.0);
    }
    let animated = !empty(f, &b._anim);
    let stride = if animated {
        stride_fraction(k, f)
    } else {
        -1.0
    };
    let speed = real(f, &b._speed);
    arms_step(k, &mut arms, delta, bits & PUMPING != 0, speed, stride);
    if !animated {
        return Some(false);
    }

    put(f, &b._st_facing, facing);
    let mut legs = part(f, &b.legs)?;
    put(&mut legs, &b.travel, out[TWIST_AT]);
    put(&mut legs, &b.along_speed, out[ALONG_AT]);
    put(&mut legs, &b.backward, bits & BACKWARD != 0);
    let which = out[CLIP_AT] as i64;
    let named = if which >= 0 {
        k.clips.all.get(which as usize)?.clone()
    } else if which == CLIP_ACTION {
        field(f, &b._action_full)?
    } else {
        let key = if which == CLIP_PROPPED {
            &b.propped
        } else {
            &n.crawl
        };
        field::<AnyDictionary>(f, &n.downed_clips)?
            .get(&key.to_variant())?
            .try_to()
            .ok()?
    };
    let mut wanted = (named, out[RATE_AT]);
    // Playing an action or downed: the mind picked no clip of its own.
    if which < 0 {
        tuck_in_air(k, f, state, &mut wanted);
    }
    side_step(k, f, &mut legs, &mut wanted.0, delta);
    if let Some(mut kept) = field::<VarArray>(f, &b._st_wanted) {
        kept.set(0, &wanted.0.to_variant());
        kept.set(1, &wanted.1.to_variant());
    }
    if !empty(f, &b.overlay) {
        let time = real(f, &b._overlay_time) + delta * real(f, &b._overlay_rate);
        put(f, &b._overlay_time, time);
        if yes(f, &n._overlay_stopping) {
            let stop = real(f, &n._stop_time) + delta;
            put(f, &n._stop_time, stop);
        }
    }
    let up =
        field::<i64>(f, &b._step_slot).and_then(|slot| this.clone().bind_mut().up(slot as i32));
    let up = up.or_else(|| skeleton_up(f, n)).unwrap_or(Vector3::UP);
    put(f, &b._st_up, up);
    Some(true)
}

/// Up in the skeleton's space, for a figure outside the list (`_skeleton_up`).
fn skeleton_up(f: &Script, n: &Names) -> Option<Vector3> {
    static UP: crate::stock::Stock = crate::stock::Stock::new("gs_humanoid_figure_clips.gd", &["_skeleton_up"]);
    if UP.extends(f) && UP.own(f) == 0 {
        let up = pose::space(f).basis.inverse() * Vector3::UP;
        return Some(up.try_normalized().unwrap_or(Vector3::ZERO));
    }
    call(f, &n._skeleton_up, &[]).try_to().ok()
}

/// `_step_shut` for a figure in the list's slot, without the call into its script.
fn shut(this: &Gd<GSSimFigureSteps>, k: &Kit, f: &mut Script) {
    let slot = field::<i64>(f, &k.b._step_slot).unwrap_or(-1) as i32;
    if slot < 0 {
        put(f, &"_grip_stale".into(), false);
        let age = field::<i64>(f, &"_grip_age".into()).unwrap_or_default();
        put(f, &"_grip_age".into(), age + 1);
    } else {
        this.clone().bind_mut().shut_row(slot);
    }
    put(f, &k.b._frame_tf_on, false);
    put(f, &k.b._frame_tf_ok, false);
}

/// Ends the open of a figure whose mind was stepped: into `live` to be posed, or shut.
fn opened(this: &Gd<GSSimFigureSteps>, k: &Kit, f: &mut Script, out: &[f64], live: &mut VarArray) {
    let facing = local(f).map_or(Basis::IDENTITY, |at| at.basis);
    if mind_done(this, k, f, out, facing) != Some(true) {
        shut(this, k, f);
        return;
    }
    if let Some(own) = part(f, &k.b._own)
        && !empty(&own, &k.n._shrunk)
        && let Some(mut skeleton) = field::<Gd<godot::classes::Skeleton3D>>(f, &k.b._skeleton)
    {
        crate::figure_own::scale_hidden(&own, &mut skeleton, false);
    }
    live.push(&f.to_variant());
}

/// Steps one figure's mind and opens it.
fn think(this: &Gd<GSSimFigureSteps>, k: &Kit, f: &mut Script, live: &mut VarArray) {
    let slot = field::<i64>(f, &k.b._step_slot).unwrap_or(-1);
    tell_mind(k, f);
    let row = [
        slot as f64,
        real(f, &k.b._st_delta),
        real(f, &k.b._st_speed),
        told_bits(k, f) as f64,
    ];
    let out = this.clone().bind_mut().think_one(&row);
    opened(this, k, f, &out.unwrap_or([0.0; MIND_ROW]), live);
}

/// Gives the slot the figure's mind, its carry's clocks and its motion when one of them is another object.
fn mind_bind(this: &Gd<GSSimFigureSteps>, b: &Base, f: &mut Script) {
    let state = part(f, &b.carry).map_or_else(Variant::nil, |carry| carry.get(&b._state));
    let motion = f.get(&b._motion);
    let bound = same(f, &b._bound_mind, f, &b._mind)
        && f.get(&b._bound_carry).object_id_unchecked() == state.object_id_unchecked()
        && match (
            field::<AnyDictionary>(f, &b._bound_motion),
            field::<AnyDictionary>(f, &b._motion),
        ) {
            (Some(was), Some(now)) => one_dictionary(&was, &now),
            _ => false,
        };
    if !bound && let Ok(kept) = motion.try_to::<AnyDictionary>() {
        let mind = f.get(&b._mind);
        put(f, &b._bound_mind, mind.clone());
        put(f, &b._bound_carry, state.clone());
        put(f, &b._bound_motion, motion);
        let slot = field::<i64>(f, &b._step_slot).unwrap_or(-1) as i32;
        this.clone().bind_mut().bind_mind(
            slot,
            mind.try_to::<Gd<GSSimFigureMind>>().ok(),
            state.try_to::<Gd<GSSimCarryState>>().ok(),
            kept,
        );
    }
    let frame = Engine::singleton().get_process_frames();
    put(f, &b._mood_frame, frame as i64);
}

/// `is_same` for two dictionaries: one object, not equal contents.
fn one_dictionary(a: &AnyDictionary, b: &AnyDictionary) -> bool {
    godot::global::is_same(&a.to_variant(), &b.to_variant())
}

/// Asks the script whether a figure stepped in stages has settled: when what it hangs on changed, or now and then.
fn settle(this: &Gd<GSSimFigureSteps>, k: &Kit, f: &mut Script, frame: &Script) {
    let b = &k.b;
    let slot = field::<i64>(f, &b._step_slot).unwrap_or(-1) as i32;
    if yes(f, &b._frame_armed) {
        // Armed, yet it could not be stepped whole: the stages take it, so its row is let go first.
        put(f, &b._frame_armed, false);
        this.clone().bind_mut().frame_drop(slot);
    }
    if field::<i64>(f, &b.hold) != Some(HOLD_GUN) {
        return;
    }
    let now = Settling {
        clip: field(f, &b.clip).unwrap_or_default(),
        state: field(f, &b.state).unwrap_or_default(),
        overlay: field(f, &b.overlay).unwrap_or_default(),
        hold: HOLD_GUN,
        wrote: yes(f, &b._overlay_wrote),
    };
    if this.clone().bind_mut().asks(slot, now) {
        settle::arm(this, k, f, frame);
    }
}

impl GSSimFigureSteps {
    /// The way up in the skeleton's own space, of a slot with a bound body.
    fn up(&mut self, slot: i32) -> Option<Vector3> {
        let to = self.bones(slot)?.to_figure()?;
        (to.basis.inverse() * Vector3::UP).try_normalized()
    }

    /// Whether the figure in a slot is due to be asked if it has settled.
    fn asks(&mut self, slot: i32, now: Settling) -> bool {
        let Some(figure) = self.figure(slot) else {
            return false;
        };
        let (was, steps) = &mut figure.settling;
        *steps += 1;
        if was.as_ref() == Some(&now) && *steps < ASK_EVERY {
            return false;
        }
        (*was, *steps) = (Some(now), 0);
        true
    }
}

#[godot_api(secondary)]
impl GSSimFigureSteps {
    /// Starts the step of the first [param count] of [param figures]: counts their entries as `run` does, steps the
    /// settled ones whole, and runs the minds of the others that are due. Answers those, to be posed in stages.
    /// [param frame] is the script asked when a figure may have settled, [param states] the movement states' names in the
    /// mind's order, [param watchers] the further cameras.
    #[allow(clippy::too_many_arguments)]
    #[func(gd_self)]
    pub(crate) fn open(
        this: Gd<Self>,
        figures: AnyArray,
        speeds: PackedFloat64Array,
        deltas: PackedFloat64Array,
        count: i64,
        lods: PackedFloat32Array,
        watchers: AnyArray,
        frame: Gd<Object>,
        hit: StringName,
        blend_out: f64,
        threads: i64,
        states: AnyArray,
    ) -> VarArray {
        crate::calls::hit("GSSimFigureSteps.open");
        let k = Kit {
            b: BASE.with(Rc::clone),
            n: OWN.with(Rc::clone),
            clips: CLIP_NAMES.with(Rc::clone),
            states: states
                .iter_shared()
                .map(|name| name.try_to().unwrap_or_default())
                .collect(),
        };
        let b = &k.b;
        let mut live = VarArray::new();
        let at = |entry: f64| -> Option<Script> { figures.get(entry as usize)?.try_to().ok() };
        // A camera freed since the script listed it answers no object, and is left out.
        let watchers: PackedInt64Array = watchers
            .iter_shared()
            .filter_map(|camera| camera.try_to::<Gd<Object>>().ok())
            .map(|camera| camera.instance_id().to_i64())
            .collect();
        let count_all = || {
            this.clone().bind_mut().run(
                figures.clone(),
                speeds.clone(),
                deltas.clone(),
                count,
                lods.clone(),
                watchers.clone(),
            )
        };

        let mut told = count_all();
        if told.get(0).is_some_and(|n| n < 0.0) {
            for entry in &told.as_slice()[1..] {
                let Some(mut f) = at(*entry) else {
                    continue;
                };
                if field::<i64>(&f, &b._step_slot).unwrap_or(-1) < 0 {
                    call(&f, &k.n._step_join, &[this.to_variant()]);
                    put(&mut f, &b._bound_mind, Variant::nil());
                }
            }
            told = count_all();
        }
        let told = told.as_slice();
        if told.len() < 3 || told[0] < 0.0 {
            return live;
        }
        let lifts = 3 + told[0] as usize * DUE;
        let details = lifts + told[1] as usize;
        for pair in told[details..].as_chunks::<2>().0 {
            let Some(f) = at(pair[0]) else {
                continue;
            };
            let level =
                field::<AnyArray>(&f, &k.n._details).and_then(|all| all.get(pair[1] as usize));
            if let (Some(mut mesh), Some(level)) = (part(&f, &k.n._mesh), level) {
                put(&mut mesh, &k.n.mesh, level);
            }
        }
        for entry in &told[lifts..details] {
            if let Some(f) = at(*entry)
                && let Ok(mut node) = f.try_cast::<Node3D>()
            {
                crate::figure_tick::stand(&mut node);
            }
        }

        let due = &told[3..lifts];
        let back = this.clone().bind_mut().crowd(
            figures.clone(),
            PackedFloat64Array::from(due),
            hit,
            blend_out,
            threads,
        );
        let due = due.as_chunks::<DUE>().0;
        let mut left = Vec::new();
        for row in back.as_slice().as_chunks::<BACK>().0 {
            let from = &due[row[0] as usize];
            if row[2] == LEFT {
                left.push(from);
                continue;
            }
            let Some(mut f) = at(from[0]) else {
                continue;
            };
            if row[2] == DRAWN {
                owed(&k, &f, row[1] as i64, row[4] as i64);
                continue;
            }
            // Left its settled step this frame, its mind mostly stepped already.
            put(&mut f, &b._frame_done, true);
            put(&mut f, &b._frame_armed, false);
            if row[2] == MINDED {
                opened(&this, &k, &mut f, &row[3..3 + MIND_ROW], &mut live);
            } else {
                think(&this, &k, &mut f, &mut live);
            }
        }

        for &&[entry, delta, speed, seen, far] in &left {
            let Some(mut f) = at(entry) else {
                continue;
            };
            let still = empty(&f, &b._anim);
            put(&mut f, &b._frame_done, false);
            put(&mut f, &b._speed, speed);
            put(&mut f, &b._st_speed, speed);
            put(&mut f, &b._frame_tf_on, true);
            put(&mut f, &b._st_delta, delta);
            put(&mut f, &b._st_seen, seen != 0.0 || still);
            put(&mut f, &b._st_far, if still { 0.0 } else { far });
            count_action(&k, &mut f, delta);
            mind_bind(&this, b, &mut f);
            settle(&this, &k, &mut f, &frame);
            think(&this, &k, &mut f, &mut live);
        }

        let mut posed: Vec<Script> = live.iter_shared().filter_map(|f| f.try_to().ok()).collect();
        if !posed.is_empty() {
            clip::step(&this, &k, &mut posed, threads);
        }
        live
    }
}

impl Kit {
    fn hooks() -> Self {
        Self {
            b: BASE.with(Rc::clone),
            n: OWN.with(Rc::clone),
            clips: CLIP_NAMES.with(Rc::clone),
            states: Vec::new(),
        }
    }
}

#[godot_api(secondary)]
impl GSSimFigureSteps {
    // These four are the stock hooks' bodies, so an override that calls `super` lands here.
    #[func]
    fn figure_space(figure: Gd<Object>) -> Transform3D {
        let _entered = crate::stock::entered(&figure, "_to_figure");
        pose::space(&figure)
    }
    #[func]
    pub(crate) fn figure_carry(figure: Gd<Object>) {
        bind::replay(&Kit::hooks(), &figure);
    }
    #[func(rename = figure_support)]
    fn stock_support(figure: Gd<Object>) {
        let blend = field::<f64>(&figure, &"_regrip_blend".into()).filter(|blend| *blend != 1.0);
        let _entered = crate::stock::entered(&figure, "_apply_support");
        grip::support(&Kit::hooks(), &figure, blend);
    }
    pub(crate) fn figure_support(figure: Gd<Object>) {
        grip::support(&Kit::hooks(), &figure, None);
    }
    /// Where [param figure]'s support hand is sent now, for checks and tools: `target` in skeleton space (not finite with
    /// nothing to hold), `on_node` when that is the weapon's own fore-end node, `handed` while a handed-over grip is fresh,
    /// and `reach`, the arm's weight.
    #[func]
    fn figure_grip(figure: Gd<Object>) -> VarDictionary {
        let mut out = VarDictionary::new();
        let aim = grip::aim(&Kit::hooks(), &figure, 1.0, true);
        out.set(
            "target",
            aim.as_ref().map_or(Vector3::INF, |aim| aim.point),
        );
        out.set("on_node", aim.as_ref().is_some_and(|aim| aim.on_node));
        out.set("handed", aim.as_ref().is_some_and(|aim| aim.handed));
        out.set("reach", aim.as_ref().map_or(0.0, |aim| aim.reach));
        out
    }
    #[func(rename = figure_worn)]
    fn stock_worn(figure: Gd<Object>) {
        let _entered = crate::stock::entered(&figure, "_worn_step");
        pose::worn(&Kit::hooks(), &figure);
    }
    pub(crate) fn figure_worn(figure: Gd<Object>) {
        pose::worn(&Kit::hooks(), &figure);
    }
    #[func]
    fn figure_stop(figure: Gd<Object>) {
        let _entered = crate::stock::entered(&figure, "stop_action");
        pose::stop(&Kit::hooks(), &figure);
    }
    /// Plays [param clip] on [param figure] outside its step: the clip it is built in.
    #[func]
    fn figure_play(figure: Gd<Object>, clip: StringName, rate: f64) {
        play::play(&Kit::hooks(), &mut figure.clone(), clip, rate);
    }
    /// The skeleton-space origins of [param feet] at [param steps] + 1 even steps through [param animation], each step's
    /// feet in order. [param prefix] is the skeleton's path in the animation's tracks.
    #[func]
    fn foot_origins(
        animation: Gd<Animation>,
        skeleton: Gd<godot::classes::Skeleton3D>,
        prefix: GString,
        feet: PackedInt32Array,
        steps: i64,
    ) -> PackedVector3Array {
        let steps = usize::try_from(steps).unwrap_or(0);
        let prefix = prefix.to_string();
        let walk = play::walk(&animation, &skeleton, &prefix, feet.as_slice(), steps);
        PackedVector3Array::from(walk.as_slice())
    }
}
