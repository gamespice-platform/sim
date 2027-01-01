//! `GSSimRemoteRender`'s end of a frame's presents: the anim gate, the clips and the tails of every remote body, the
//! ones the script queued and the ones the crowd rows presented (`remote_rows`), and the arming of the settled ones. The
//! script is called only for a body that has something to do. Nothing is bound across a script call: a body handing
//! itself back (`crowd_drop`) comes in through this same object.

use crate::fc_client::figure::{self, GSSimFcFigures};
use crate::fc_client::held;
use crate::remote_render::{GSSimRemoteRender, read_rules};
use crate::remote_rows::{Row, Stepped};
use godot::classes::Engine;
use godot::prelude::*;
use gs_sim_present::gate::{GateIn, REST_STEPS, REST_TAIL};
use gs_sim_present::rows::{
    EVENT_AIM, EVENT_SPRINT, EVENT_SPRINTING, EVENT_SWING, MOVE_SHIFT, ROW_NUMS, WORK_STEPS,
    WORK_TAIL, WORK_TELL,
};

/// The most a turned body may be off its own pose and still count as settled, in degrees (the script's
/// `POSE_SETTLED_DEG`).
const SETTLED_DEG: f64 = 1e-3;
/// A state block's values read here.
const VELOCITY: usize = 3;
const MODE: usize = 9;
const YAW: usize = 12;
const WALL_RUN_TIME: usize = 22;
const CROUCH: usize = 30;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}
names! {
    _anim_min_dt, _animate_figure, _clip_armed, _clip_figure, _clip_figure_plain, _clip_plain, _figure_fire_seq,
    _figure_frozen, _figure_hold_id, _figure_hold_kind, _figure_hold_wait, _figure_motion, _figure_throws, _motion,
    _move_dash, _move_launch, _move_walls, _stride_from, _stride_scale, _stride_seeded, _windup_was, ladder,
    mirror_fire_kind, mode_id, swim, view_model, _f, _fore_figure, _fore_node, _gate_native, _held_fitted,
    _held_native, _held_sprite, _held_told_id, _near_hide_due, _row_armed, _row_drop,
    _stride_frame, _tail_told, _tail_wanted, aim, beyond_figure, body_mesh, body_motion,
    body_roll, body_yaw, camera, controller, equipped, figure, fire_seq, health, held, interpolate_body, is_alive,
    mesh, mirror_charge, mirror_fire_seq, mirror_fitted, mirror_reloading, mirror_aiming, mirror_switching, mirror_weapon,
    mirrored, pitch, sprinting, state, visible, wall_normal, weapons, windup,
}

/// A remote body presented this frame whose figure and tail wait for the frame's close.
pub(crate) struct Waiting {
    pub(crate) body: Gd<Object>,
    pub(crate) drawn: Gd<Object>,
    pub(crate) delta: f64,
}

impl Waiting {
    /// The body and the state it was drawn from, `None` when either is gone since.
    fn live(&self) -> Option<(Gd<Object>, Gd<Object>)> {
        (self.body.is_instance_valid() && self.drawn.is_instance_valid())
            .then(|| (self.body.clone(), self.drawn.clone()))
    }
}

/// What [fn crowd_play] leaves for [fn crowd_close].
#[derive(Default)]
pub(crate) struct Closing {
    /// The queued bodies with work after their figure.
    tails: Vec<usize>,
    names: Option<std::rc::Rc<Names>>,
    /// The player script itself, once seen: a script extending it may override any part of a present, so it never arms.
    plain: Option<InstanceId>,
}

/// The object [param v] holds, `None` for null and for a freed one.
fn live(v: &Variant) -> Option<Gd<Object>> {
    v.try_to::<Gd<Object>>().ok()
}

fn child(obj: &Gd<Object>, name: &StringName) -> Option<Gd<Object>> {
    live(&obj.get(name))
}

fn field<T: FromGodot>(obj: &Gd<Object>, name: &StringName) -> Option<T> {
    obj.get(name).try_to_relaxed::<T>().ok()
}

fn yes(obj: &Gd<Object>, name: &StringName) -> bool {
    field(obj, name).unwrap_or(false)
}

fn block(state: &Gd<Object>, k: &Names) -> Option<PackedFloat64Array> {
    field::<PackedFloat64Array>(state, &k._f).filter(|f| f.len() > CROUCH)
}

/// The bits the held gun is told for a remote body with it in hand.
fn held_bits(body: &Gd<Object>, k: &Names) -> i64 {
    (i64::from(yes(body, &k.mirror_reloading)) << 1)
        | (i64::from(yes(body, &k.mirror_aiming)) << 2)
        | 8
}

/// The shot count the still test compares: the mirrored one, else the gun's.
fn shots_seen(body: &Gd<Object>, k: &Names) -> i64 {
    if yes(body, &k.mirrored) {
        return field(body, &k.mirror_fire_seq).unwrap_or(0);
    }
    child(body, &k.weapons).map_or(0, |w| field(&w, &k.fire_seq).unwrap_or(0))
}

fn gate_in(body: &mut Gd<Object>, state: &Gd<Object>, delta: f64, k: &Names) -> Option<GateIn> {
    let f = block(state, k)?;
    let f = f.as_slice();
    let pitch: f64 = field(state, &k.pitch)?;
    Some(GateIn {
        min_dt: field(body, &k._anim_min_dt)?,
        key: [
            f[YAW] as f32,
            pitch as f32,
            f[CROUCH] as f32,
            f[MODE] as f32,
        ],
        seq: shots_seen(body, k),
        windup: field(body, &k.windup)?,
        velocity: [
            f[VELOCITY] as f32,
            f[VELOCITY + 1] as f32,
            f[VELOCITY + 2] as f32,
        ],
        alive: body.call(&k.is_alive, &[]).try_to_relaxed().unwrap_or(false),
        delta,
    })
}

/// The refs and numbers a settled remote body is armed with, `None` while anything about it needs the script: it is
/// mirrored, alive, holding the gun it was last told of, and on no wall.
fn settled(
    body: &mut Gd<Object>,
    dead: &StringName,
    k: &Names,
) -> Option<([i64; 7], [f64; ROW_NUMS])> {
    if !yes(body, &k.mirrored)
        || !yes(body, &k._held_native)
        || !yes(body, &k._gate_native)
        || yes(body, &k.interpolate_body)
        || yes(body, &k.beyond_figure)
        || yes(body, &k.mirror_switching)
        || yes(body, &k._near_hide_due)
        || body.get(&k.camera).object_id_unchecked().is_some()
        || body.get(&k._held_sprite).object_id_unchecked().is_some()
        || body.get(&k.mirror_fitted) != body.get(&k._held_fitted)
    {
        return None;
    }
    let controller = child(body, &k.controller)?;
    let health = child(body, &k.health)?;
    let body_mesh = child(body, &k.body_mesh)?;
    let held = child(body, &k.held)?;
    let figure = child(body, &k.figure)?;
    let mut motion = child(body, &k.body_motion)?;
    let weapon = body.get(&k.mirror_weapon);
    if !yes(&held, &k.visible)
        || weapon != body.get(&k._held_told_id)
        || figure::stock::equipped(&held) != weapon
        || !figure::stock::alive(body)
        || field::<StringName>(&figure, &k.state)? == *dead
        || block(&child(&controller, &k.state)?, k)?.as_slice()[WALL_RUN_TIME] >= 0.0
    {
        return None;
    }
    if child(body, &k._fore_figure)?.instance_id() != figure.instance_id() {
        return None;
    }
    let fore = body.get(&k._fore_node);
    let fore = match fore.object_id_unchecked() {
        None => 0,
        Some(_) => live(&fore)?.instance_id().to_i64(),
    };
    let (yaw, roll) = crate::player_controller::view_motion::body_angles(&mut motion);
    if yaw.abs() > SETTLED_DEG || roll.abs() > SETTLED_DEG {
        return None;
    }
    let skin = live(&figure::stock::mesh(&figure)).map_or(0, |s| s.instance_id().to_i64());
    let refs = [
        body.instance_id().to_i64(),
        controller.instance_id().to_i64(),
        health.instance_id().to_i64(),
        body_mesh.instance_id().to_i64(),
        skin,
        held.instance_id().to_i64(),
        fore,
    ];
    let nums = [
        yaw,
        roll,
        held_bits(body, k) as f64,
        field::<i64>(body, &k.mirror_fire_seq)? as f64,
        field(body, &k.mirror_charge)?,
        field(body, &k.windup)?,
        field(body, &k._anim_min_dt)?,
        0.0, // its tag is GSSimNameTags' work, never looked at here
    ];
    Some((refs, nums))
}

/// One clip step worked out here.
struct ClipStep {
    speed: f64,
    events: i64,
    aim: f64,
}

/// Tells the figure what a clip step changed, then steps it.
fn take_step(
    body: &mut Gd<Object>,
    figure: &mut Gd<Object>,
    c: &ClipStep,
    step: f64,
    figures: &mut Gd<GSSimFcFigures>,
    k: &Names,
) {
    body.set(
        &k._stride_frame,
        &(Engine::singleton().get_process_frames() as i64).to_variant(),
    );
    if c.events != 0 {
        figure::play_move(figures, body, figure, (c.events >> MOVE_SHIFT) & 3);
        if c.events & EVENT_SPRINT != 0 {
            figure.set(
                &k.sprinting,
                &(c.events & EVENT_SPRINTING != 0).to_variant(),
            );
        }
        if c.events & EVENT_AIM != 0 {
            figure::stock::aim(figure, c.aim);
        }
        if c.events & EVENT_SWING != 0 {
            figure::strike(figures, body, figure);
        }
    }
    figure::step(figures, body, figure, c.speed, step);
}

/// The clip step of a body the crowd rows do not step: gs-sim's, or its own in a script extending the player's.
fn animate(
    this: &mut Gd<GSSimRemoteRender>,
    figures: &mut Gd<GSSimFcFigures>,
    body: &mut Gd<Object>,
    drawn: &Gd<Object>,
    step: f64,
    wrap: i64,
    k: &Names,
) {
    if this.bind_mut().plain_body(body) {
        figure::animate(figures, body, drawn, step, wrap);
    } else {
        body.call(&k._animate_figure, &[drawn.to_variant(), step.to_variant()]);
    }
}

/// One clip step of a body outside the batch.
pub(crate) fn step_figure(
    this: &mut Gd<GSSimRemoteRender>,
    figures: &mut Gd<GSSimFcFigures>,
    body: &mut Gd<Object>,
    drawn: &Gd<Object>,
    step: f64,
    wrap: i64,
) {
    let names = this.bind_mut().close_names();
    animate(this, figures, body, drawn, step, wrap, &names);
}

impl GSSimRemoteRender {
    fn close_names(&mut self) -> std::rc::Rc<Names> {
        self.closing
            .names
            .get_or_insert_with(|| std::rc::Rc::new(Names::new()))
            .clone()
    }

    /// Whether [param body] runs the player script itself, not one extending it.
    pub(crate) fn plain_body(&mut self, body: &Gd<Object>) -> bool {
        let Some(own) = body.get_script() else {
            return false;
        };
        let id = own.instance_id();
        if self.closing.plain.is_none() && own.get_path().to_string().ends_with("/fc_player.gd") {
            self.closing.plain = Some(id);
        }
        self.closing.plain == Some(id)
    }

    /// The step of a crowd row's clip kept here, `None` when the script steps it.
    fn clip_step(&mut self, s: &mut Stepped, wrap: i64) -> Option<ClipStep> {
        let clip = self.crowd.rows.get_mut(&s.id)?.clip.as_mut()?;
        s.flags &= !WORK_STEPS;
        let step = clip.row.step(&s.drawn, s.step, wrap);
        clip.write(step.motion);
        Some(ClipStep {
            speed: f64::from(step.speed),
            events: step.events,
            aim: step.motion.aim,
        })
    }
}

/// Runs the anim gate of every body of [param queue], and then every step and gun retelling the last
/// [method GSSimRemoteRender.crowd_step] left for [param bodies]. The figures are stepped through [param figures], which
/// queues them while its batch is open. [param rules] are [method GSSimRemoteRender.rest]'s, [param wrap] the fire
/// sequence's and [param dead] a dead figure's state. [fn crowd_close] ends it.
pub(crate) fn crowd_play(
    this: &mut Gd<GSSimRemoteRender>,
    bodies: &VarArray,
    queue: &[Waiting],
    rules: &PackedFloat64Array,
    wrap: i64,
    figures: &mut Gd<GSSimFcFigures>,
    dead: &StringName,
) {
    let names = this.bind_mut().close_names();
    let k = &*names;
    let mut stepped = std::mem::take(&mut this.bind_mut().crowd.stepped);
    this.bind_mut().closing.tails.clear();

    for s in stepped.iter().filter(|s| s.flags & WORK_TELL != 0) {
        let Some(body) = bodies.get(s.at).as_ref().and_then(live) else {
            continue;
        };
        if child(&body, &k.held).is_some() {
            let told = body.get(&k._held_told_id).try_to().unwrap_or_default();
            let charge = body.get(&k.mirror_charge).try_to_relaxed().unwrap_or(0.0);
            held::tell(&body, &told, held_bits(&body, k), charge);
        }
    }

    let Some(rules) = read_rules(rules.as_slice()) else {
        godot_error!("GSSimFcCrowd.close: {} rules, not 5", rules.len());
        return;
    };
    let (mut at, mut ids, mut inputs) = (Vec::new(), Vec::new(), Vec::new());
    for (i, w) in queue.iter().enumerate() {
        let Some((mut body, state)) = w.live() else {
            continue;
        };
        let id = body.instance_id().to_i64();
        if !yes(&body, &k._gate_native) {
            body.set(&k._gate_native, &true.to_variant());
            let wants = body.call(&k._tail_wanted, &[]);
            body.set(&k._tail_told, &wants);
            this.bind_mut()
                .rest
                .set(id, wants.try_to_relaxed().unwrap_or(false));
        }
        if let Some(input) = gate_in(&mut body, &state, w.delta, k) {
            at.push(i);
            ids.push(id);
            inputs.push(input);
        }
    }
    let due = {
        let mut me = this.bind_mut();
        let me = &mut *me;
        me.rest.step(&mut me.gate, &ids, &inputs, &rules);
        me.closing.tails.extend(
            me.rest
                .due
                .iter()
                .filter(|(_, flags, _)| flags & REST_TAIL != 0)
                .map(|(row, _, _)| at[*row]),
        );
        me.rest.due.clone()
    };
    for (row, flags, step) in due {
        if flags & REST_STEPS == 0 {
            continue;
        }
        if let Some((mut body, state)) = queue[at[row]].live() {
            animate(this, figures, &mut body, &state, step, wrap, k);
        }
    }

    for s in stepped.iter_mut().filter(|s| s.flags & WORK_STEPS != 0) {
        let clip = this.bind_mut().clip_step(s, wrap);
        let Some(mut body) = bodies.get(s.at).as_ref().and_then(live) else {
            continue;
        };
        let (Some(controller), Some(mut figure)) =
            (child(&body, &k.controller), child(&body, &k.figure))
        else {
            continue;
        };
        let Some(mut state) = child(&controller, &k.state) else {
            continue;
        };
        // An armed body is on no wall.
        if field::<Vector3>(&state, &k.wall_normal).is_some_and(|w| w != Vector3::ZERO) {
            state.set(&k.wall_normal, &Vector3::ZERO.to_variant());
        }
        let shown = child(&body, &k.body_mesh).is_some_and(|m| yes(&m, &k.visible));
        match clip {
            Some(_) if !shown => {
                // Hidden: the script freezes it.
                body.call(&k._row_drop, &[]);
                animate(this, figures, &mut body, &state, s.step, wrap, k);
                continue;
            }
            Some(c) => take_step(&mut body, &mut figure, &c, s.step, figures, k),
            None => {
                animate(this, figures, &mut body, &state, s.step, wrap, k);
            }
        }
        if yes(&body, &k._row_armed)
            && field::<StringName>(&figure, &k.state).is_some_and(|f| f == *dead)
        {
            body.call(&k._row_drop, &[]);
        }
    }
    this.bind_mut().crowd.stepped = stepped;
}

/// Ends what [fn crowd_play] began, with the same arguments, once the queued clips are written: the work after the
/// figure of every body that has some, then every queued body that has settled is armed for
/// [method GSSimRemoteRender.crowd_step] and offered to [method GSSimRemoteRender.crowd_clip_arm].
pub(crate) fn crowd_close(
    this: &mut Gd<GSSimRemoteRender>,
    bodies: &VarArray,
    queue: &[Waiting],
    dead: &StringName,
) {
    let names = this.bind_mut().close_names();
    let k = &*names;
    let tails = std::mem::take(&mut this.bind_mut().closing.tails);
    let stepped = std::mem::take(&mut this.bind_mut().crowd.stepped);
    for i in tails {
        let Some(w) = queue.get(i) else { continue };
        if let Some((body, state)) = w.live() {
            held::tail(&body, w.delta, &state);
        }
    }
    for s in stepped.iter().filter(|s| s.flags & WORK_TAIL != 0) {
        let Some(body) = bodies.get(s.at).as_ref().and_then(live) else {
            continue;
        };
        if let Some(state) = child(&body, &k.controller).and_then(|c| child(&c, &k.state)) {
            held::tail(&body, s.delta, &state);
        }
    }
    for w in queue {
        let Some((mut body, _)) = w.live() else {
            continue;
        };
        if yes(&body, &k._row_armed) || !this.bind_mut().plain_body(&body) {
            continue;
        }
        let Some((refs, nums)) = settled(&mut body, dead, k) else {
            continue;
        };
        let Some(row) = Row::read(&refs, &nums) else {
            continue;
        };
        this.bind_mut().crowd.rows.insert(refs[0], row);
        body.set(&k._row_armed, &true.to_variant());
        arm_clip(this, &mut body, k);
    }
    // Still armed, but the script stepped its clip: a gun not in the hand yet, a charge.
    for s in stepped.iter().filter(|s| s.flags & WORK_STEPS != 0) {
        if let Some(mut body) = bodies.get(s.at).as_ref().and_then(live)
            && yes(&body, &k._row_armed)
        {
            arm_clip(this, &mut body, k);
        }
    }
}

/// `FcPlayer.HOLD_GUN` and `HOLD_MELEE`, and `AwWeaponNet.KIND_SWING`.
const HOLD_GUN: i64 = 1;
const HOLD_MELEE: i64 = 2;
const KIND_SWING: i64 = 2;

/// Hands a row-armed body's clip state to the rows, when its next steps need nothing of the script but the figure's
/// own.
fn arm_clip(this: &mut Gd<GSSimRemoteRender>, body: &mut Gd<Object>, k: &Names) -> Option<()> {
    if yes(body, &k._clip_armed) || yes(body, &k._figure_frozen) || yes(body, &k._figure_hold_wait)
    {
        return None;
    }
    let figure = child(body, &k.figure)?;
    if !yes(&child(body, &k.body_mesh)?, &k.visible) {
        return None;
    }
    let kind: i64 = field(body, &k._figure_hold_kind)?;
    let hold: StringName = field(body, &k._figure_hold_id)?;
    if kind < 0
        || hold != field::<StringName>(body, &k.mirror_weapon)?
        || yes(body, &k._figure_throws)
    {
        return None;
    }
    if field::<f64>(body, &k.windup)? >= 0.0 || field::<f64>(body, &k._windup_was)? >= 0.0 {
        return None;
    }
    if let Some(weapons) = child(body, &k.weapons)
        && figure::stock::view_model(&weapons).is_some()
    {
        return None;
    }
    // The figure reads this dictionary itself from its first step on; the rows write the changed keys into it.
    let shared = body.get(&k._figure_motion);
    if !godot::global::is_same(&figure.get(&k._motion), &shared) {
        return None;
    }
    // Which figure methods a script replaces is asked of the script, once per figure.
    let plain = if field::<i64>(body, &k._clip_figure) == Some(figure.instance_id().to_i64()) {
        yes(body, &k._clip_plain)
    } else {
        let plain = figure::stock::motion_plain(&figure);
        body.set(&k._clip_figure, &figure.instance_id().to_i64().to_variant());
        body.set(&k._clip_plain, &plain.to_variant());
        plain
    };
    if !plain {
        return None;
    }
    let mut motion: VarDictionary = shared.try_to().ok()?;
    motion.set("alive", true);
    motion.set(
        "wall",
        Plane {
            normal: Vector3::ZERO,
            d: 0.0,
        },
    );
    motion.set("wall_running", false);
    let number = |name: &StringName| field::<f64>(body, name).unwrap_or_default();
    let whole = |name: &StringName| field::<i64>(body, name).unwrap_or_default() as f64;
    let mode = |name: &StringName| {
        child(body, name)
            .and_then(|m| field::<i64>(&m, &k.mode_id))
            .map_or(-1.0, |id| id as f64)
    };
    let swings = kind == HOLD_MELEE
        || (kind == HOLD_GUN && field::<i64>(body, &k.mirror_fire_kind) == Some(KIND_SWING));
    let from: Vector3 = field(body, &k._stride_from)?;
    let sprinting = motion.get("sprinting").is_some_and(|v| v.booleanize());
    let nums = PackedFloat64Array::from([
        whole(&k._figure_fire_seq),
        whole(&k.mirror_fire_seq),
        f64::from(swings),
        f64::from(from.x),
        f64::from(from.z),
        f64::from(yes(body, &k._stride_seeded)),
        number(&k._stride_scale),
        number(&k._move_dash),
        number(&k._move_launch),
        whole(&k._move_walls),
        mode(&k.swim),
        mode(&k.ladder),
        f64::from(sprinting),
        f64::from(yes(&figure, &k.sprinting)),
    ]);
    let id = body.instance_id().to_i64();
    let armed = this.bind_mut().crowd_clip_arm(id, motion, nums);
    body.set(&k._clip_armed, &armed.to_variant());
    Some(())
}
