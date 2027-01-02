//! `GSSimFcFigures`: the clip step of Fatal Contact's drawn people (`game/fc_player_figure.gd`), from the state a body is
//! drawn from to its figure, and the frame's queue of figure steps. A body calls it once per present; the crowd's close
//! (`remote_close`) calls the same functions directly. Nothing is bound across a script call.

pub(crate) mod stock;
use crate::figure_crowd::FIST_SECONDS;
use crate::killview_roster::names;
use crate::roster_tick::{field, put, vec3};
use crate::traverse::GSSimTraverse;
use godot::classes::{Engine, Time};
use godot::prelude::*;
use gs_sim_present::render::{Stride, stride_velocity, uses_between};
use gs_sim_present::rows::{DrawnRow, MOVE_DASH, MOVE_LAUNCH, MOVE_WALL_JUMP, move_made, wrap_deg};
use std::rc::Rc;

/// `GSHumanoidFigure.Hold`.
const HOLD_NONE: i64 = 0;
const HOLD_GUN: i64 = 1;
const HOLD_MELEE: i64 = 2;
/// `AwWeaponNet.KIND_SWING` and `KIND_THROW`.
const KIND_SWING: i64 = 2;
const KIND_THROW: i64 = 5;
/// A gun with no model to draw is not waited for past this many steps.
const HOLD_WAIT_STEPS: i64 = 90;
/// The fewest figures stepped per call while a budget is set (the budget is looked at between calls).
const CHUNK: usize = 8;
/// How much of the cost of one figure's step each call's own measure replaces.
const COST_EASE: f64 = 0.25;
/// The controller's radius when a body has none.
const RADIUS: f64 = 0.35;
const POSITION: usize = 0;
const WALL_RUN_TIME: usize = 22;

names! {
    _f, _figure_fire_seq, _figure_fist, _figure_frozen, _figure_gun_drawn, _figure_hold_id, _figure_hold_kind,
    _figure_hold_wait, _figure_hold_waited, _figure_motion, _figure_take_up, _figure_throws, _move_dash, _move_launch,
    _move_walls, _riding, _stride_from, _stride_frame, _stride_scale, _stride_seeded, _stride_v, _windup_was, animate,
    animate_all, arms, first_person, arsenal, body_mesh, carry, controller, dash, figure, fire_seq, fire_kind, throws_blade, bash, fist, id, is_alive,
    ladder, launch, mirror_fire_seq, mirror_fire_kind, mirror_weapon, mirrored, mode_id, move_poses_drawn, on_throw, on_windup, pitch,
    play_move, radius, resume, set_hold, set_motion, set_throw_charge, sprinting, swim, swing, throw_release, tunables,
    view_model, visible, wall_jump, wall_normal, weapons, weight, windup, action, stop_action, mirror_reloading,
    mirror_switching,
    _traverse, _traverse_weight,
}

fn child(obj: &Gd<Object>, name: &StringName) -> Option<Gd<Object>> {
    field::<Gd<Object>>(obj, name)
}

fn yes(obj: &Gd<Object>, name: &StringName) -> bool {
    field(obj, name).unwrap_or(false)
}

struct Queued {
    figure: Gd<Object>,
    speed: f64,
    delta: f64,
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimFcFigures {
    queue: Vec<Queued>,
    /// `GSHumanoidFigureBatch` while a frame's steps are queued for it.
    batch: Option<Gd<Object>>,
    /// Microseconds one figure's step has cost lately.
    #[init(val = 60.0)]
    usec: f64,
    /// Frames in a row that left figures in the queue.
    carried: i64,
    names: Option<Rc<Names>>,
}

fn names_of(this: &mut Gd<GSSimFcFigures>) -> Rc<Names> {
    this.bind_mut()
        .names
        .get_or_insert_with(|| Rc::new(Names::new()))
        .clone()
}

/// Steps the figure of [param body] by [param delta] seconds at [param speed], now or with the frame's batch.
pub(crate) fn step(
    this: &mut Gd<GSSimFcFigures>,
    body: &Gd<Object>,
    figure: &mut Gd<Object>,
    speed: f64,
    delta: f64,
) {
    let names = names_of(this);
    let k = &*names;
    if yes(body, &k._figure_throws)
        && field::<i64>(body, &k._figure_hold_kind) == Some(HOLD_MELEE)
        && let Some(mut arms) = child(figure, &k.arms)
    {
        // A grenade's hand closes to its own size as the fist would.
        let own: f64 = field(body, &k._figure_fist).unwrap_or(1.0);
        let fist: f64 = field(&arms, &k.fist).unwrap_or(0.0);
        put(&mut arms, &k.fist, fist.min(own - delta / FIST_SECONDS));
    }
    {
        let mut me = this.bind_mut();
        if me.batch.is_some() {
            me.queue.push(Queued {
                figure: figure.clone(),
                speed,
                delta,
            });
            return;
        }
    }
    stock::single(figure, speed, delta, k);
}

pub(crate) fn replay(figure: &mut Gd<Object>, motion: &VarDictionary, speed: f64) {
    let k = Names::new();
    let kind = figure
        .get("hold")
        .try_to_relaxed::<i64>()
        .unwrap_or_default();
    stock::motion(figure, motion, kind, &k);
    static FRAME: crate::stock::Stock =
        crate::stock::Stock::new("gs_humanoid_figure.gd", &["frame_delta"]);
    let delta = if FRAME.extends(figure) && FRAME.own(figure) == 0 {
        let now = godot::classes::Engine::singleton().get_process_frames() as i64;
        let last = figure.get("_posed_frame").to::<i64>();
        figure.set("_posed_frame", &now.to_variant());
        if last < 0 {
            0.0
        } else {
            figure
                .clone()
                .try_cast::<godot::classes::Node>()
                .ok()
                .filter(|n| n.is_inside_tree())
                .map_or(0.0, |n| {
                    (n.get_process_delta_time() * (now - last) as f64).clamp(0.0, 0.1)
                })
        }
    } else {
        figure
            .call("frame_delta", &[])
            .try_to_relaxed::<f64>()
            .unwrap_or_default()
    };
    stock::single(figure, speed, delta, &k);
}

/// A move the body made: its pose, counted in `move_poses_drawn` when the figure drew it. [param made] is a
/// `gs_sim_present::rows` move, 0 for none.
pub(crate) fn play_move(
    this: &mut Gd<GSSimFcFigures>,
    body: &Gd<Object>,
    figure: &mut Gd<Object>,
    made: i64,
) {
    let names = names_of(this);
    let k = &*names;
    let named = match made {
        MOVE_DASH => &k.dash,
        MOVE_LAUNCH => &k.launch,
        MOVE_WALL_JUMP => &k.wall_jump,
        _ => return,
    };
    if !stock::play_move(figure, named, k) {
        return;
    }
    if let Some(mut drawn) = field::<VarDictionary>(body, &k.move_poses_drawn) {
        let count = drawn
            .get(&named.to_variant())
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        drawn.set(&named.to_variant(), count + 1);
    }
}

/// What the body last did with its weapon (`AwWeaponNet.KIND_*`): the mirrored one, else the gun's.
fn used_kind(body: &Gd<Object>, k: &Names) -> i64 {
    if yes(body, &k.mirrored) {
        return field(body, &k.mirror_fire_kind).unwrap_or(0);
    }
    child(body, &k.weapons).map_or(0, |w| field(&w, &k.fire_kind).unwrap_or(0))
}

/// The throw of the arm: a knife thrown by a stabbing hand looks unlike a grenade.
fn throw(body: &Gd<Object>, figure: &mut Gd<Object>, k: &Names) {
    figure.set(
        &k.throws_blade,
        &(!yes(body, &k._figure_throws)).to_variant(),
    );
    figure.call(&k.throw_release, &[]);
}

/// A use of what the figure holds: a blade is swung, a grenade thrown overhand, a gun driven into them.
pub(crate) fn strike(this: &mut Gd<GSSimFcFigures>, body: &Gd<Object>, figure: &mut Gd<Object>) {
    let names = names_of(this);
    let k = &*names;
    if yes(body, &k._figure_throws) || used_kind(body, k) == KIND_THROW {
        throw(body, figure, k);
    } else if field::<i64>(body, &k._figure_hold_kind) == Some(HOLD_GUN) {
        if figure.has_method(&k.bash) {
            figure.call(&k.bash, &[]);
        }
    } else {
        figure.call(&k.swing, &[]);
    }
}

/// A shot, a reload or a switch ends an emote: the gun is on the back through it. A shot has the gun back in the hand
/// at once, so its flash and tracer leave from there.
fn end_emote(body: &Gd<Object>, figure: &mut Gd<Object>, was: i64, seq: i64, wrap: i64, k: &Names) {
    if field::<StringName>(figure, &k.action).is_none_or(|a| a.is_empty()) {
        return;
    }
    let busy = if yes(body, &k.mirrored) {
        yes(body, &k.mirror_reloading) || yes(body, &k.mirror_switching)
    } else {
        child(body, &k.arsenal).is_some_and(|a| {
            crate::held_slot::is_reloading(&a) || crate::held_slot::is_switching(&a)
        })
    };
    let used = uses_between(was, seq, wrap) > 0;
    if busy || used {
        figure.call(&k.stop_action, &[]);
    }
    if used && let Some(mut traverse) = field::<Gd<GSSimTraverse>>(figure, &k._traverse) {
        traverse.bind_mut().unsling();
        put(figure, &k._traverse_weight, 0.0);
    }
}

/// The velocity [param body] strides and leans by: the drawn one, its ground part cut to the ground the drawn body
/// covered since its clip last stepped. Stepped once a frame, whoever asks.
fn stride(body: &mut Gd<Object>, velocity: Vector3, at: Vector3, delta: f64, k: &Names) -> Vector3 {
    let frame = Engine::singleton().get_process_frames() as i64;
    if field::<i64>(body, &k._stride_frame) == Some(frame) {
        return field(body, &k._stride_v).unwrap_or(velocity);
    }
    let from: Vector3 = field(body, &k._stride_from).unwrap_or(at);
    let mut stride = Stride {
        from: yes(body, &k._stride_seeded).then_some([from.x, from.z]),
        scale: field(body, &k._stride_scale).unwrap_or(1.0),
    };
    let v = stride_velocity(
        &mut stride,
        [velocity.x, velocity.y, velocity.z],
        [at.x, at.z],
        delta,
    );
    let v = Vector3::new(v[0], v[1], v[2]);
    put(body, &k._stride_frame, frame);
    put(body, &k._stride_from, at);
    put(body, &k._stride_seeded, true);
    put(body, &k._stride_scale, stride.scale);
    put(body, &k._stride_v, v);
    v
}

/// The figure's hold for the weapon in hand: `_figure_take_up` looks it up when the weapon changes. A gun not drawn yet
/// is not held.
fn hold(body: &mut Gd<Object>, k: &Names) -> i64 {
    let id: StringName = if yes(body, &k.mirrored) {
        field(body, &k.mirror_weapon).unwrap_or_default()
    } else {
        child(body, &k.arsenal)
            .and_then(|a| {
                crate::held_slot::current_def(&a)
                    .try_to::<Gd<Object>>()
                    .ok()
            })
            .and_then(|def| field(&def, &k.id))
            .unwrap_or_default()
    };
    if yes(body, &k._figure_hold_wait) {
        let waited = field::<i64>(body, &k._figure_hold_waited).unwrap_or(0) + 1;
        put(body, &k._figure_hold_waited, waited);
        if waited > HOLD_WAIT_STEPS || stock::drawn(body, k) {
            put(body, &k._figure_hold_wait, false);
            // First seen now: eased up from hanging arms, the gun pointed back over the shoulder for two frames.
            if let Some(mut carry) = child(body, &k.figure).and_then(|f| child(&f, &k.carry)) {
                put(&mut carry, &k.weight, 1.0f64);
            }
        }
    }
    let kind = |body: &Gd<Object>| field::<i64>(body, &k._figure_hold_kind).unwrap_or(HOLD_NONE);
    if kind(body) < 0 || field::<StringName>(body, &k._figure_hold_id).is_none_or(|was| was != id) {
        body.call(&k._figure_take_up, &[id.to_variant()]);
    }
    if yes(body, &k._figure_hold_wait) {
        HOLD_NONE
    } else {
        kind(body)
    }
}

/// The wind-up of a throw on the figure and the view model, and the release when it ends with the knife away from the
/// hand, not on a cancel.
fn wind_up(
    body: &mut Gd<Object>,
    figure: &mut Gd<Object>,
    weapons: Option<&mut Gd<Object>>,
    alive: bool,
    k: &Names,
) {
    let windup: f64 = field(body, &k.windup).unwrap_or(-1.0);
    let was: f64 = field(body, &k._windup_was).unwrap_or(-1.0);
    if windup >= 0.0 || was >= 0.0 {
        stock::charge(figure, windup, k);
    }
    // The hands are told each time: a gun put away mid-throw keeps its last one.
    let mut hands = weapons.and_then(|w| stock::view_model(w));
    if let Some(hands) = &mut hands {
        stock::hands(hands, windup, k);
    }
    if was >= 0.0 && windup < 0.0 && alive {
        throw(body, figure, k);
        // The owner's knife leaves on the server, so no throw outcome reaches the hands: the release plays from here.
        if let Some(hands) = &mut hands
            && hands.has_method(&k.on_throw)
        {
            hands.call(&k.on_throw, &[]);
        }
    }
    if was != windup {
        put(body, &k._windup_was, windup);
    }
}

/// Tells the figure of [param body] how it moves, from the state it is drawn from, and steps its clip by [param delta].
pub(crate) fn animate(
    this: &mut Gd<GSSimFcFigures>,
    body: &mut Gd<Object>,
    drawn: &Gd<Object>,
    delta: f64,
    wrap: i64,
) {
    let names = names_of(this);
    let k = &*names;
    let figure = child(body, &k.figure);
    let shown = child(body, &k.body_mesh).is_some_and(|m| yes(&m, &k.visible));
    let Some(mut figure) = figure.clone().filter(|_| shown) else {
        put(body, &k._figure_frozen, figure.is_some());
        put(body, &k._move_dash, -1.0f64);
        return;
    };
    if yes(body, &k._figure_frozen) {
        // Not stepped while hidden: seeded like a first frame, or it eases out of the pose it was hidden in.
        put(body, &k._figure_frozen, false);
        if figure.has_method(&k.resume) {
            figure.call(&k.resume, &[]);
        }
    }
    let Some(block) = field::<PackedFloat64Array>(drawn, &k._f) else {
        return;
    };
    let f = block.as_slice();
    let Some(now) = DrawnRow::read_any(f, field(drawn, &k.pitch).unwrap_or(0.0)) else {
        return;
    };
    let foot = field::<StringName>(body, &k._riding).is_none_or(|r| r.is_empty());
    let at = vec3(f, POSITION);
    let velocity = Vector3::new(now.velocity[0], now.velocity[1], now.velocity[2]);
    let mut v = stride(body, velocity, at, delta, k);
    if !foot {
        v = Vector3::ZERO;
    }
    let alive = stock::alive(body);
    let controller = child(body, &k.controller);
    let mode_id = |name: &StringName| {
        child(body, name)
            .and_then(|m| field::<i64>(&m, &k.mode_id))
            .unwrap_or(-1)
    };
    let (swim, ladder) = (mode_id(&k.swim), mode_id(&k.ladder));

    let Some(mut motion) = field::<VarDictionary>(body, &k._figure_motion) else {
        return;
    };
    motion.set("on_floor", now.on_ground() || !foot);
    motion.set("vertical", f64::from(v.y));
    motion.set("crouched", now.crouch > 0.5 && foot);
    motion.set("crouch", if foot { now.crouch } else { 0.0 });
    motion.set("sliding", foot && now.sliding);
    motion.set("swimming", now.mode == swim && foot);
    motion.set("climbing", now.mode == ladder && foot);
    motion.set("alive", alive);
    motion.set("wall_running", f[WALL_RUN_TIME] >= 0.0 && foot);
    motion.set("velocity", v);

    let made = move_made(
        field(body, &k._move_dash).unwrap_or(-1.0),
        field(body, &k._move_launch).unwrap_or(-1.0),
        field(body, &k._move_walls).unwrap_or(0),
        &now,
    );
    play_move(this, body, &mut figure, made);
    put(body, &k._move_dash, now.dash);
    put(body, &k._move_launch, now.launch);
    put(body, &k._move_walls, now.walls);

    let mirrored = yes(body, &k.mirrored);
    let mut weapons = child(body, &k.weapons);
    let seq = if mirrored {
        field(body, &k.mirror_fire_seq).unwrap_or(0)
    } else {
        weapons
            .as_ref()
            .and_then(|w| field::<i64>(w, &k.fire_seq))
            .map_or(0, |s| s % wrap.max(1))
    };
    let normal: Vector3 = field(drawn, &k.wall_normal).unwrap_or(Vector3::ZERO);
    let wall = if normal == Vector3::ZERO {
        Plane {
            normal: Vector3::ZERO,
            d: 0.0,
        }
    } else {
        let radius = controller
            .and_then(|c| child(&c, &k.tunables))
            .and_then(|t| field::<f64>(&t, &k.radius))
            .unwrap_or(RADIUS);
        let touch = at - normal * radius as f32;
        Plane {
            normal,
            d: normal.dot(touch),
        }
    };
    motion.set("wall", wall);
    // The upper body, the arms and the gun follow the view's pitch, so anybody watching reads the aim.
    // A replicated pitch arrives 0..360: just below level reads 359.9. Your own legs never follow the look
    // (`GSHumanoidOwnView.THIRD` is 0).
    let third = field::<i64>(&figure, &k.first_person).unwrap_or(0) == 0;
    motion.set(
        "aim",
        if third {
            wrap_deg(now.pitch).to_radians()
        } else {
            0.0
        },
    );

    // No gun is drawn on a rider, so its arms hold none.
    let kind = if foot { hold(body, k) } else { HOLD_NONE };
    stock::motion(&mut figure, &motion, kind, k);
    // Another player's sprint is not on the wire: it is read from the buttons that are.
    let sprinting = if mirrored {
        now.sprints()
    } else {
        yes(drawn, &k.sprinting)
    };
    motion.set("sprinting", sprinting);
    let was: i64 = field(body, &k._figure_fire_seq).unwrap_or(seq);
    end_emote(body, &mut figure, was, seq, wrap, k);
    let struck = kind == HOLD_MELEE || (kind == HOLD_GUN && used_kind(body, k) == KIND_SWING);
    if struck && uses_between(was, seq, wrap) > 0 {
        strike(this, body, &mut figure);
    }
    if was != seq {
        put(body, &k._figure_fire_seq, seq);
    }
    wind_up(body, &mut figure, weapons.as_mut(), alive, k);
    step(
        this,
        body,
        &mut figure,
        f64::from((v.x * v.x + v.z * v.z).sqrt()),
        delta,
    );
}

#[godot_api]
impl GSSimFcFigures {
    /// Starts a frame's queue: figure steps wait for [method close], which hands them to [param batch]
    /// (`GSHumanoidFigureBatch`). With null each is stepped as its body asks.
    #[func]
    pub(crate) fn open(&mut self, batch: Variant) {
        crate::calls::hit("GSSimFcFigures.open");
        self.batch = batch.try_to::<Gd<Object>>().ok().map(stock::batch);
    }

    /// Steps the queued figures, in calls of a few until [param budget_usec] is spent; the rest carry to the next frame
    /// with their own times. A budget of 0, or a carry that has lasted [param max_wait] frames (0 for no limit), steps
    /// them all in one call.
    #[func(gd_self)]
    pub(crate) fn close(mut this: Gd<Self>, budget_usec: i64, max_wait: i64) {
        crate::calls::hit("GSSimFcFigures.close");
        let k = names_of(&mut this);
        let (mut batch, mut queue, carried, mut usec) = {
            let mut me = this.bind_mut();
            let Some(batch) = me.batch.take() else {
                return;
            };
            (batch, std::mem::take(&mut me.queue), me.carried, me.usec)
        };
        // A body rebuilt after its present queued the figure it had then, and one removed since is out of the tree
        // until its deferred free: nothing draws it, and asking its global transform logs an error.
        queue.retain(|q| {
            q.figure.is_instance_valid()
                && q.figure
                    .clone()
                    .try_cast::<godot::classes::Node>()
                    .is_ok_and(|node| node.is_inside_tree())
        });
        let all = budget_usec <= 0 || (max_wait > 0 && carried >= max_wait);
        // As many first as the budget holds at the last cost: one call for a crowd is cheaper than one per few.
        let mut take = if all {
            queue.len()
        } else {
            CHUNK.max((budget_usec as f64 / usec.max(1.0)) as usize)
        };
        let clock = Time::singleton();
        let started = clock.get_ticks_usec();
        let mut done = 0;
        while done < queue.len() {
            let stop = (done + take).min(queue.len());
            let before = clock.get_ticks_usec();
            let part = &queue[done..stop];
            let figures: VarArray = part.iter().map(|q| q.figure.to_variant()).collect();
            let speeds: PackedFloat64Array = part.iter().map(|q| q.speed).collect();
            let deltas: PackedFloat64Array = part.iter().map(|q| q.delta).collect();
            stock::draw(&mut batch, figures, speeds, deltas, &k);
            let now = clock.get_ticks_usec();
            usec += ((now - before) as f64 / (stop - done) as f64 - usec) * COST_EASE;
            done = stop;
            take = CHUNK;
            if !all && now - started >= budget_usec as u64 {
                break;
            }
        }
        queue.drain(..done);
        let mut me = this.bind_mut();
        me.usec = usec;
        me.carried = if queue.is_empty() { 0 } else { carried + 1 };
        // A step asked for while the batch ran comes after the ones that waited.
        queue.append(&mut me.queue);
        me.queue = queue;
    }

    /// Whether a step of [param figure] waits for [method close].
    #[func]
    fn queued(&self, figure: Variant) -> bool {
        crate::calls::hit("GSSimFcFigures.queued");
        let id = figure.object_id_unchecked();
        id.is_some()
            && self
                .queue
                .iter()
                .any(|q| Some(q.figure.instance_id_unchecked()) == id)
    }

    /// Tells the figure of [param body] how it moves, from [param drawn], the state it is drawn from, and steps its clip
    /// by [param delta]. [param wrap] is the fire sequence's.
    #[func(gd_self)]
    fn animate(mut this: Gd<Self>, mut body: Gd<Object>, drawn: Gd<Object>, delta: f64, wrap: i64) {
        crate::calls::hit("GSSimFcFigures.animate");
        animate(&mut this, &mut body, &drawn, delta, wrap);
    }

    /// Steps the figure of [param body] alone, by [param delta] at [param speed].
    #[func(gd_self)]
    fn step(mut this: Gd<Self>, body: Gd<Object>, speed: f64, delta: f64) {
        crate::calls::hit("GSSimFcFigures.step");
        let k = names_of(&mut this);
        if let Some(mut figure) = child(&body, &k.figure) {
            step(&mut this, &body, &mut figure, speed, delta);
        }
    }

    /// The stride of [param body] drawn from [param drawn], [param delta] seconds after its last.
    #[func(gd_self)]
    fn stride(mut this: Gd<Self>, mut body: Gd<Object>, drawn: Gd<Object>, delta: f64) -> Vector3 {
        crate::calls::hit("GSSimFcFigures.stride");
        let k = names_of(&mut this);
        let Some(block) = field::<PackedFloat64Array>(&drawn, &k._f) else {
            return Vector3::ZERO;
        };
        let Some(now) = DrawnRow::read_any(block.as_slice(), 0.0) else {
            return Vector3::ZERO;
        };
        let velocity = Vector3::new(now.velocity[0], now.velocity[1], now.velocity[2]);
        stride(
            &mut body,
            velocity,
            vec3(block.as_slice(), POSITION),
            delta,
            &k,
        )
    }

    /// The hold of [param body] for the weapon in its hand (`GSHumanoidFigure.Hold`).
    #[func(gd_self)]
    fn gun_drawn(mut this: Gd<Self>, body: Gd<Object>) -> bool {
        stock::drawn(&body, &names_of(&mut this))
    }

    #[func(gd_self)]
    fn hold(mut this: Gd<Self>, mut body: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimFcFigures.hold");
        let k = names_of(&mut this);
        hold(&mut body, &k)
    }
}
