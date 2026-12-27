//! `GSSimRemoteRender`'s end of a frame's presents: the anim gate, the clips and the tails of every remote body, the
//! ones the script queued and the ones the crowd rows presented (`remote_rows`), and the arming of the settled ones. The
//! script is called only for a body that has something to do. Nothing is bound across a script call: a body handing
//! itself back (`crowd_drop`) comes in through this same object.

use crate::remote_render::{GSSimRemoteRender, read_rules};
use crate::remote_rows::{Row, Stepped};
use godot::classes::Engine;
use godot::prelude::*;
use gs_sim_present::gate::{GateIn, REST_STEPS, REST_TAIL};
use gs_sim_present::rows::{
    EVENT_AIM, EVENT_SPRINT, EVENT_SPRINTING, EVENT_SWING, MOVE_DASH, MOVE_LAUNCH, MOVE_SHIFT,
    MOVE_WALL_JUMP, ROW_NUMS, WORK_STEPS, WORK_TAIL, WORK_TELL,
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
    _anim_min_dt, _animate_figure, _clip_arm, _f, _figure_move, _fore_figure, _fore_node, _gate_native, _held_fitted,
    _held_native, _held_sprite, _held_told_id, _near_hide_due, _present_tail, _row_armed, _row_drop, _step_figure,
    _stride_frame, _strike_figure, _tail_told, _tail_wanted, _tell_held, aim, beyond_figure, body_mesh, body_motion,
    body_roll, body_yaw, camera, controller, dash, equipped, figure, fire_seq, health, held, interpolate_body, is_alive,
    launch, mesh, mirror_charge, mirror_fire_seq, mirror_fitted, mirror_reloading, mirror_switching, mirror_weapon,
    mirrored, pitch, sprinting, state, visible, wall_jump, wall_normal, weapons, windup,
}

/// What [method GSSimRemoteRender.crowd_play] leaves for [method GSSimRemoteRender.crowd_close].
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
    obj.get(name).try_to::<T>().ok()
}

fn yes(obj: &Gd<Object>, name: &StringName) -> bool {
    field(obj, name).unwrap_or(false)
}

fn block(state: &Gd<Object>, k: &Names) -> Option<PackedFloat64Array> {
    field::<PackedFloat64Array>(state, &k._f).filter(|f| f.len() > CROUCH)
}

/// The bits the held gun is told for a remote body with it in hand.
fn held_bits(body: &Gd<Object>, k: &Names) -> i64 {
    (i64::from(yes(body, &k.mirror_reloading)) << 1) | 8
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
        alive: body.call(&k.is_alive, &[]).try_to().unwrap_or(false),
        delta,
    })
}

/// The refs and numbers a settled remote body is armed with, `None` while anything about it needs the script: it is
/// mirrored, alive, holding the gun it was last told of, and on no wall.
fn settled(body: &mut Gd<Object>, dead: &StringName, k: &Names) -> Option<([i64; 7], [f64; ROW_NUMS])> {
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
    let mut held = child(body, &k.held)?;
    let mut figure = child(body, &k.figure)?;
    let mut motion = child(body, &k.body_motion)?;
    let weapon = body.get(&k.mirror_weapon);
    if !yes(&held, &k.visible)
        || weapon != body.get(&k._held_told_id)
        || held.call(&k.equipped, &[]) != weapon
        || !body.call(&k.is_alive, &[]).try_to().unwrap_or(false)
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
    let yaw: f64 = motion.call(&k.body_yaw, &[]).try_to().ok()?;
    let roll: f64 = motion.call(&k.body_roll, &[]).try_to().ok()?;
    if yaw.abs() > SETTLED_DEG || roll.abs() > SETTLED_DEG {
        return None;
    }
    let skin = live(&figure.call(&k.mesh, &[])).map_or(0, |s| s.instance_id().to_i64());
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

/// The figures a frame steps, for one call at its end.
struct Batch {
    open: bool,
    figures: VarArray,
    speeds: PackedFloat64Array,
    deltas: PackedFloat64Array,
}

/// One clip step worked out here.
struct ClipStep {
    speed: f64,
    events: i64,
    aim: f64,
}

/// Tells the figure what a clip step changed, then steps it.
fn take_step(body: &mut Gd<Object>, figure: &mut Gd<Object>, c: &ClipStep, step: f64, out: &mut Batch, k: &Names) {
    body.set(
        &k._stride_frame,
        &(Engine::singleton().get_process_frames() as i64).to_variant(),
    );
    if c.events != 0 {
        let made = match (c.events >> MOVE_SHIFT) & 3 {
            MOVE_DASH => Some(&k.dash),
            MOVE_LAUNCH => Some(&k.launch),
            MOVE_WALL_JUMP => Some(&k.wall_jump),
            _ => None,
        };
        if let Some(name) = made {
            body.call(&k._figure_move, &[name.to_variant()]);
        }
        if c.events & EVENT_SPRINT != 0 {
            figure.set(
                &k.sprinting,
                &(c.events & EVENT_SPRINTING != 0).to_variant(),
            );
        }
        if c.events & EVENT_AIM != 0 {
            figure.call(&k.aim, &[c.aim.to_variant()]);
        }
        if c.events & EVENT_SWING != 0 {
            body.call(&k._strike_figure, &[]);
        }
    }
    if out.open {
        out.figures.push(&figure.to_variant());
        out.speeds.push(c.speed);
        out.deltas.push(step);
    } else {
        body.call(&k._step_figure, &[c.speed.to_variant(), step.to_variant()]);
    }
}

impl GSSimRemoteRender {
    fn close_names(&mut self) -> std::rc::Rc<Names> {
        self.closing
            .names
            .get_or_insert_with(|| std::rc::Rc::new(Names::new()))
            .clone()
    }

    /// Whether [param body] runs the player script itself, not one extending it.
    fn plain_body(&mut self, body: &Gd<Object>) -> bool {
        let Some(own) = body.get_script() else {
            return false;
        };
        let id = own.instance_id();
        if self.closing.plain.is_none()
            && own.get_path().to_string().ends_with("/fc_player.gd")
        {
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

#[godot_api(secondary)]
impl GSSimRemoteRender {
    /// Runs the anim gate of the first [param n] bodies of [param queue], presented by the script from [param drawn]
    /// after [param deltas], and then every step and gun retelling the last [method crowd_step] left for [param bodies].
    /// Answers the figures to step, their ground speeds and the times they step by, for one call at the frame's end;
    /// with [param batched] false they are stepped here and the answer is empty. [param rules] are [method rest]'s,
    /// [param wrap] the fire sequence's and [param dead] a dead figure's state. [method crowd_close] ends it.
    #[allow(clippy::too_many_arguments)]
    #[func(gd_self)]
    fn crowd_play(
        mut this: Gd<Self>,
        bodies: VarArray,
        queue: VarArray,
        drawn: VarArray,
        deltas: PackedFloat64Array,
        n: i64,
        rules: PackedFloat64Array,
        wrap: i64,
        batched: bool,
        dead: StringName,
    ) -> VarArray {
        crate::calls::hit("GSSimRemoteRender.crowd_play");
        let names = this.bind_mut().close_names();
        let k = &*names;
        let mut out = Batch {
            open: batched,
            figures: VarArray::new(),
            speeds: PackedFloat64Array::new(),
            deltas: PackedFloat64Array::new(),
        };
        let mut stepped = std::mem::take(&mut this.bind_mut().crowd.stepped);
        this.bind_mut().closing.tails.clear();

        for s in stepped.iter().filter(|s| s.flags & WORK_TELL != 0) {
            let Some(mut body) = bodies.get(s.at).as_ref().and_then(live) else {
                continue;
            };
            if child(&body, &k.held).is_some() {
                let told = body.get(&k._held_told_id);
                let bits = held_bits(&body, k).to_variant();
                let charge = body.get(&k.mirror_charge);
                body.call(&k._tell_held, &[told, bits, charge]);
            }
        }

        let Some(rules) = read_rules(rules.as_slice()) else {
            godot_error!("GSSimRemoteRender.crowd_play: {} rules, not 5", rules.len());
            return VarArray::new();
        };
        let n = usize::try_from(n).unwrap_or(0).min(queue.len());
        let (mut at, mut ids, mut inputs) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..n {
            let (Some(mut body), Some(state)) = (
                queue.get(i).as_ref().and_then(live),
                drawn.get(i).as_ref().and_then(live),
            ) else {
                continue;
            };
            let id = body.instance_id().to_i64();
            if !yes(&body, &k._gate_native) {
                body.set(&k._gate_native, &true.to_variant());
                let wants = body.call(&k._tail_wanted, &[]);
                body.set(&k._tail_told, &wants);
                this.bind_mut()
                    .rest
                    .set(id, wants.try_to().unwrap_or(false));
            }
            let delta = deltas.get(i).unwrap_or(0.0);
            if let Some(input) = gate_in(&mut body, &state, delta, k) {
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
            let i = at[row];
            if let Some(mut body) = queue.get(i).as_ref().and_then(live) {
                body.call(&k._animate_figure, &[drawn.at(i), step.to_variant()]);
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
                    body.call(
                        &k._animate_figure,
                        &[state.to_variant(), s.step.to_variant()],
                    );
                    continue;
                }
                Some(c) => take_step(&mut body, &mut figure, &c, s.step, &mut out, k),
                None => {
                    body.call(
                        &k._animate_figure,
                        &[state.to_variant(), s.step.to_variant()],
                    );
                }
            }
            if yes(&body, &k._row_armed)
                && field::<StringName>(&figure, &k.state).is_some_and(|f| f == dead)
            {
                body.call(&k._row_drop, &[]);
            }
        }
        this.bind_mut().crowd.stepped = stepped;
        varray![&out.figures, &out.speeds, &out.deltas]
    }

    /// Ends what [method crowd_play] began, with the same arguments, once the queued clips are written: the work after
    /// the figure of every body that has some, then every queued body that has settled is armed for [method crowd_step]
    /// and offered to [method crowd_clip_arm].
    #[func(gd_self)]
    fn crowd_close(
        mut this: Gd<Self>,
        bodies: VarArray,
        queue: VarArray,
        drawn: VarArray,
        deltas: PackedFloat64Array,
        n: i64,
        dead: StringName,
    ) {
        crate::calls::hit("GSSimRemoteRender.crowd_close");
        let names = this.bind_mut().close_names();
        let k = &*names;
        let tails = std::mem::take(&mut this.bind_mut().closing.tails);
        let stepped = std::mem::take(&mut this.bind_mut().crowd.stepped);
        for i in tails {
            if let Some(mut body) = queue.get(i).as_ref().and_then(live) {
                let delta = deltas.get(i).unwrap_or(0.0).to_variant();
                body.call(&k._present_tail, &[delta, drawn.at(i)]);
            }
        }
        for s in stepped.iter().filter(|s| s.flags & WORK_TAIL != 0) {
            let Some(mut body) = bodies.get(s.at).as_ref().and_then(live) else {
                continue;
            };
            if let Some(controller) = child(&body, &k.controller) {
                let state = controller.get(&k.state);
                body.call(&k._present_tail, &[s.delta.to_variant(), state]);
            }
        }
        for i in 0..usize::try_from(n).unwrap_or(0).min(queue.len()) {
            let Some(mut body) = queue.get(i).as_ref().and_then(live) else {
                continue;
            };
            if yes(&body, &k._row_armed) || !this.bind_mut().plain_body(&body) {
                continue;
            }
            let Some((refs, nums)) = settled(&mut body, &dead, k) else {
                continue;
            };
            let Some(row) = Row::read(&refs, &nums) else {
                continue;
            };
            this.bind_mut().crowd.rows.insert(refs[0], row);
            body.set(&k._row_armed, &true.to_variant());
            body.call(&k._clip_arm, &[]);
        }
        // Still armed, but the script stepped its clip: a gun not in the hand yet, a charge.
        for s in stepped.iter().filter(|s| s.flags & WORK_STEPS != 0) {
            if let Some(mut body) = bodies.get(s.at).as_ref().and_then(live)
                && yes(&body, &k._row_armed)
            {
                body.call(&k._clip_arm, &[]);
            }
        }
    }
}
