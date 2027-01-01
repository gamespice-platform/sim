//! `GSSimRosterTick`: the tick start and tick end gs-player-controller's `GSFpsControllerBatch` runs per player, over its whole
//! roster in one call each, for plain players on a steady tick. Any other row is refused with nothing written and the script
//! runs it: `_begin_filled`, `batch_steady`, `batch_apply_cols` and `_end_plain` there are the specification.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, Script};
use godot::prelude::*;
use gs_sim_motor::stamina::{self, Rules, Stamina};
use gs_sim_motor::state::{
    CONSTS_LEN, ROW_BODY, ROW_CONSTS, ROW_CROUCH, ROW_EVENTS, ROW_FILL, ROW_REUSE, ROW_SCRIPT_OK,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use crate::batch::GSSimMotorBatch;
use crate::motor_state::GSSimMotorState;
use crate::player_controller::bodies;
use crate::roster_tick_effects::{Definition, Rebuilt};

/// Flags of a pass (`GSFpsMotorBatch.ROSTER_*`).
const FLAG_OPENS_BODIES: i64 = 1;
pub(crate) const FLAG_EVENTS: i64 = 2;
pub(crate) const FLAG_BEFORE: i64 = 4;

const ABSENT: i32 = -1;
const NO_MOTOR: i32 = -2;
const REMOTE: i64 = 2;
/// Columns of `GSFpsState._f` ([`gs_sim_motor::state`]'s order).
pub(crate) const COLS: usize = 32;
pub(crate) const MODE: usize = 9;
pub(crate) const YAW: usize = 12;
const BUTTONS: usize = 13;
const CROUCH: usize = 30;
pub(crate) const GROUND: i64 = 0;
pub(crate) const AIR: i64 = 1;
pub(crate) const META: usize = 4;
pub(crate) const EXTRA: usize = 27;
const BUTTON_CROUCH: i64 = 2;
const BUTTON_SPRINT: i64 = 4;
const BUTTON_WALK: i64 = 8;
const BUTTON_NOCLIP: i64 = 16;
/// Values in `_fill_clean`.
pub(crate) const CLEAN: usize = 9;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        #[allow(non_snake_case)]
        pub(crate) struct Names { $(pub(crate) $n: StringName),* }
        impl Names {
            pub(crate) fn new() -> Self { Self { $($n: StringName::from(stringify!($n).trim_start_matches("r#"))),* } }
        }
    };
}

names! {
    // The roster and its batch.
    controllers, rows, deltas, _plain, _count, _motors, _states, _commands, _stage, _deltas, _meta, _extra, _slots,
    _sent_position, _sent_velocity, _out, _out_from, _out_to, _cols_new, _applied_row, _applied_at, steady, opened, reserve,
    // The event table.
    row_count, slot_rows, side,
    // A controller.
    motor, state, tunables, body, current_command, _previous_state, _started, drive, _external_velocity, _replaying,
    _position_two_back, _before_f, _before_surface, _before_launches, _before_dashes, _before_wall_jumps, _tick,
    _body_node, _capsule, _ev_side, event_entity, _last_modifiers, observe_stats, stats, _stats_previous,
    // A state and a command.
    _f, surface, modifiers, airborne_time, tick, pitch, ground_ticks, sprinting, stamina, stamina_exhausted,
    stamina_delay_left, batch_dirty, buttons, r#move, yaw,
    // Tunables and surfaces.
    can_noclip, collision_mask, revision, stamina_enabled, stamina_drain, sprint_load_drain, stamina_recover,
    stamina_resume_at, stamina_exhaust_delay, can_sprint, can_crouch, can_walk, pitch_min, pitch_max,
    step_height, push, jump_scale, max_speed_scale, friction_scale, accelerate_scale, deny_move,
    air_accelerate, gravity, wall_run_gravity_scale,
    // A modifier's definition and what the held ones add up to.
    _modifier_order, modifier_defs, air_accelerate_scale, gravity_scale, deny_jump, deny_crouch, forces_noclip,
    grants_noclip, max_speed, accelerate, friction, jump, force_noclip, grant_noclip,
    // A motor.
    launches, dashes, wall_jumps, batch_events, tick_events, batch_before, batch_events_allowed, batch_slot,
    batch_slot_owner, batch_slot_state, batch_slot_body, batch_slot_tun_for, batch_slot_tun_rev, batch_slot_tun_scale,
    batch_slot_tun_custom, batch_slot_position, batch_slot_velocity, _fill_for, _fill_rev, _fill_scale, _fill_load,
    _fill_buttons, _fill_clean, _fill_speed, load_fraction, _consts_native, _consts_surface, _consts_speed, _consts_c,
    _consts_push, _consts_scales, _mstate, _surface, _effects, _effects_clean, _modes, surfaces, perf_caches,
    reuse_settled_ground, _rest_valid, _rest_native, _rest_in_script, _rest_surface, _rest_ground_node, _rest_ground_xform,
    _ground_node, batch_body, batch_states, batch_crouch, batch_fill, batch_tun_custom, batch_clocks, _crouch_pending, batch_stand_hulls,
    _body_waits, view_turn, ticks_simulated, settled_ground_ticks, reused_ground_ticks,
    depenetrated_ticks, embedded_ticks, lifted_ticks, stuck_ticks, duplicate_plane_ticks, crease_leg_ticks, split_leg_ticks,
    slides, wall_runs,
}

/// Reads `name` of `obj` as `T`; `None` when it holds anything else.
pub(crate) fn field<T: FromGodot>(obj: &Gd<Object>, name: &StringName) -> Option<T> {
    obj.get(name).try_to_relaxed::<T>().ok()
}

pub(crate) fn put<T: ToGodot>(obj: &mut Gd<Object>, name: &StringName, value: T) {
    obj.set(name, &value.to_variant());
}

pub(crate) fn add(obj: &mut Gd<Object>, name: &StringName, by: i64) {
    let now: i64 = field(obj, name).unwrap_or(0);
    put(obj, name, now + by);
}

/// Whether `v` holds the object `id`.
pub(crate) fn is(v: &Variant, id: InstanceId) -> bool {
    v.object_id_unchecked() == Some(id)
}

pub(crate) fn vec3(c: &[f64], at: usize) -> Vector3 {
    Vector3::new(c[at] as f32, c[at + 1] as f32, c[at + 2] as f32)
}

pub(crate) fn packed(c: &[f64]) -> PackedFloat64Array {
    PackedFloat64Array::from(c)
}

/// Values 23..38 of a row as `_fill_full_extra` writes them: `c` is `_fill_clean` or a held modifier's values, `scales` the surface's jump, speed,
/// friction and acceleration.
pub(crate) fn consts_of(
    c: &[f64],
    speed: f64,
    push: Vector3,
    scales: [f64; 4],
) -> [f64; CONSTS_LEN] {
    let [jump, top, friction, accelerate] = scales;
    [
        c[0],
        c[1],
        c[2] * jump * c[1],
        speed,
        c[3],
        top,
        friction,
        c[4],
        accelerate,
        c[5],
        c[6],
        f64::from(push.x),
        f64::from(push.y),
        f64::from(push.z),
        c[7],
        c[8],
    ]
}

/// The objects one roster row runs on, kept while its controller holds the same ones.
pub(crate) struct Enrolled {
    controller: InstanceId,
    pub(crate) motor: Gd<Object>,
    pub(crate) state: Gd<Object>,
    previous: Gd<Object>,
}

/// A tunables resource as this pass read it.
#[derive(Clone, Copy)]
pub(crate) struct Tun {
    can_noclip: bool,
    mask: i64,
    revision: i64,
    /// Its sprint stamina, when it has any.
    stamina: Option<Rules>,
    can_sprint: bool,
    can_crouch: bool,
    can_walk: bool,
    pitch_min: f64,
    pitch_max: f64,
    pub(crate) step_height: f64,
}

/// A surface's push and jump, speed, friction and acceleration scales.
type Surface = (Vector3, [f64; 4]);

/// The speed to fill a row with when the buttons, load or scale are not the last row's.
struct Refill {
    speed: f64,
    buttons: i64,
    load: f64,
    scale: f64,
}

/// The kept values to make again when what they were made from changed (`_consts_keep`).
struct Reconsts {
    state: Gd<GSSimMotorState>,
    vals: [f64; CONSTS_LEN],
    clean: PackedFloat64Array,
    speed: f64,
    surface: Gd<Object>,
    push: Vector3,
    scales: [f64; 4],
}

/// One row's tick start, read and checked, with nothing written yet.
pub(crate) struct Start {
    pub(crate) motor: Gd<Object>,
    pub(crate) state: Gd<Object>,
    /// The controller's; none for a row started without one ([`GSSimRosterTick::start_row`]).
    previous: Option<Gd<Object>>,
    pub(crate) command: Variant,
    body: Gd<Object>,
    f: PackedFloat64Array,
    pub(crate) slot: i64,
    /// A script write changed the state since the resident row was last written ([`GSSimRosterTick::push_dirty`]).
    dirty: bool,
    slot_body: InstanceId,
    pub(crate) position: Vector3,
    pub(crate) velocity: Vector3,
    buttons: i64,
    wish: Vector2,
    yaw: f64,
    pitch: f64,
    grounded: bool,
    sprint: bool,
    stamina: Stamina,
    rest: bool,
    bits: i64,
    refill: Option<Refill>,
    reconsts: Option<Reconsts>,
    /// For a player who holds modifiers or whose aggregate is not all ones.
    rebuilt: Option<Rebuilt>,
}

impl Start {
    /// The row's clocks, last of its meta values.
    pub(crate) fn clocks(&self) -> i64 {
        if self.grounded { 3 } else { 1 }
    }

    /// The row's extra values; the ones left out come from the resident row and its kept values.
    pub(crate) fn extra(&self, delta: f64, e: &mut [f64]) {
        e[0] = 0.0;
        e[1] = self.bits as f64;
        e[5] = delta;
        e[6] = self.buttons as f64;
        e[7] = self.f.as_slice()[BUTTONS].trunc();
        e[8] = f64::from(self.wish.x);
        e[9] = f64::from(self.wish.y);
        e[10] = self.yaw;
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterTick {
    #[init(val = Names::new())]
    pub(crate) k: Names,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    pub(crate) allow_hooks: bool,
    motor_script: Option<InstanceId>,
    state_script: Option<InstanceId>,
    pub(crate) ready: i64,
    plain: HashMap<InstanceId, bool>,
    pub(crate) rows: Vec<Option<Enrolled>>,
    pub(crate) tuns: Vec<(InstanceId, Tun)>,
    /// Whether [`Self::tun`] asks a kept entry's `revision`: `tuns` outlives the pass (a lane's).
    pub(crate) recheck: bool,
    pub(crate) surfaces: Vec<(InstanceId, Surface)>,
    /// The modifier definitions this pass has read.
    pub(crate) definitions: RefCell<Vec<(InstanceId, Definition)>>,
    /// What a row is being asked, and how often a pass stopped at each question ([`WHYS`] in order).
    pub(crate) asked: Cell<Why>,
    #[init(val = [0; WHYS.len()])]
    refused: [i64; WHYS.len()],
}

/// The question a row's tick start is at, in the order they are asked.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Why {
    #[default]
    Script,
    Room,
    Objects,
    Push,
    Limits,
    Unsynced,
    Extras,
    Tunables,
    Mode,
    Moved,
    Rest,
    Refill,
    Body,
}

/// [`Why`]'s names for a report, in order.
const WHYS: [&str; 13] = [
    "script", "room", "objects", "push", "limits", "unsynced", "extras", "tunables", "mode",
    "moved", "rest", "refill", "body",
];

/// 0: custom tick, 1: native tick, 2: native tick with explicit pre/post hooks.
pub(crate) fn controller_mode(script: Gd<Script>) -> i64 {
    static INLINE: crate::stock::Stock = crate::stock::Stock::new(
        "gs_fps_controller.gd",
        &[
            "_on_pre_simulate",
            "_on_post_simulate",
            "begin_tick",
            "end_tick",
            "_accept_command",
            "_gate_abilities",
            "_consume_external_velocity",
            "_repeat_command",
            "_publish",
            "_apply_collider",
            "_report_changes",
            "_record_event_row",
            "has_external_velocity",
        ],
    );
    let bits = INLINE.own_script(script.clone());
    if bits == 0 {
        return 1;
    }
    if bits & !3 != 0 {
        return 0;
    }
    let mut at = Some(script);
    while let Some(s) = at {
        if s.get_script_constant_map()
            .get("WALK_HOOKS")
            .is_some_and(|v| v.booleanize())
        {
            return 2;
        }
        at = s.get_base_script();
    }
    0
}

#[godot_api]
impl GSSimRosterTick {
    #[func]
    fn lane_mode(script: Gd<Script>) -> i64 {
        crate::calls::hit("GSSimRosterTick.lane_mode");
        controller_mode(script)
    }
    #[func]
    fn allow_lane_hooks(&mut self) {
        crate::calls::hit("GSSimRosterTick.allow_lane_hooks");
        self.allow_hooks = true;
        self.plain.clear();
    }

    /// 2: sprint stamina is run here; before, a player with it was left to the script.
    #[constant]
    const API: i64 = 2;

    /// A state a script write changed since the last tick (`batch_dirty`) is written into its resident row and ticked, not refused.
    #[constant]
    const PUSHES_DIRTY: i64 = 1;

    /// What makes a player plain: [param is_plain] answers whether a controller's script is (asked once a script), its motor
    /// and state have exactly [param motor_script] and [param state_script]; [param ready] is the motor's BATCH_READY.
    #[func]
    fn setup(
        &mut self,
        is_plain: Callable,
        motor_script: Gd<Script>,
        state_script: Gd<Script>,
        ready: i64,
    ) {
        crate::calls::hit("GSSimRosterTick.setup");
        self.is_plain = is_plain;
        self.allow_hooks = false;
        self.motor_script = Some(motor_script.instance_id());
        self.state_script = Some(state_script.instance_id());
        self.ready = ready;
        self.plain.clear();
        self.refused = [0; WHYS.len()];
        self.rows.clear();
    }

    /// Lets go of every player's objects; the next pass takes them again.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimRosterTick.clear");
        self.rows.clear();
    }

    /// Starts [param roster]'s rows from [param from] on in [param batch] (room made beforehand, [param native] its motor
    /// batch), up to the first one the script has to start. Answers that row and the motor ticks started.
    #[func]
    pub(crate) fn begin_rows(
        &mut self,
        mut roster: Gd<Object>,
        mut batch: Gd<Object>,
        native: Gd<GSSimMotorBatch>,
        from: i64,
        flags: i64,
    ) -> Vector2i {
        crate::calls::hit("GSSimRosterTick.begin_rows");
        self.tuns.clear();
        self.recheck = false;
        self.surfaces.clear();
        self.definitions.borrow_mut().clear();
        let from = usize::try_from(from).unwrap_or(0);
        self.begin(&mut roster, &mut batch, &native, from, flags)
            .unwrap_or(Vector2i::new(from as i32, 0))
    }

    /// How often a pass of [method begin_rows] left a row to the script since the last [method setup], by what refused it.
    #[func]
    fn refusals(&self) -> VarDictionary {
        crate::calls::hit("GSSimRosterTick.refusals");
        let mut out = VarDictionary::new();
        for (name, &n) in WHYS.iter().zip(&self.refused) {
            out.set(*name, n);
        }
        out
    }

    /// Ends the motor and controller ticks of [param roster]'s rows [param from] up to [param to], whose answers
    /// [param batch] has, up to the first one the script has to end. Answers that row, the motor ticks ended, the scene
    /// nodes looked at and the ones moved.
    #[func]
    pub(crate) fn finish_rows(
        &mut self,
        roster: Gd<Object>,
        mut batch: Gd<Object>,
        mut events: Gd<Object>,
        tick: i64,
        from: i64,
        to: i64,
    ) -> Vector4i {
        crate::calls::hit("GSSimRosterTick.finish_rows");
        self.tuns.clear();
        self.recheck = false;
        let from = usize::try_from(from).unwrap_or(0);
        let to = usize::try_from(to).unwrap_or(0);
        self.finish(&roster, &mut batch, &mut events, tick, from, to)
            .unwrap_or(Vector4i::new(from as i32, 0, 0, 0))
    }
}

impl GSSimRosterTick {
    fn begin(
        &mut self,
        roster: &mut Gd<Object>,
        batch: &mut Gd<Object>,
        native: &Gd<GSSimMotorBatch>,
        from: usize,
        flags: i64,
    ) -> Option<Vector2i> {
        let controllers: AnyArray = field(roster, &self.k.controllers)?;
        let deltas: PackedFloat64Array = field(roster, &self.k.deltas)?;
        let n = controllers.len().min(deltas.len());
        if self.rows.len() != n {
            self.rows.resize_with(n, || None);
        }
        let mut rows: PackedInt32Array = field(roster, &self.k.rows)?;
        let mut plain: PackedByteArray = field(roster, &self.k._plain)?;
        // The body writes its part of the row into the batch's own array, so this one stays the shared Variant until the end.
        let meta = batch.get(&self.k._meta);
        let mut extra: PackedFloat64Array = field(batch, &self.k._extra)?;
        let mut stage: PackedByteArray = field(batch, &self.k._stage)?;
        let mut lens: PackedFloat64Array = field(batch, &self.k._deltas)?;
        let mut slots: PackedInt64Array = field(batch, &self.k._slots)?;
        let mut sent_p: PackedVector3Array = field(batch, &self.k._sent_position)?;
        let mut sent_v: PackedVector3Array = field(batch, &self.k._sent_velocity)?;
        let held = [
            batch.get(&self.k._motors),
            batch.get(&self.k._states),
            batch.get(&self.k._commands),
        ];
        let lists: Vec<AnyArray> = held.iter().filter_map(|v| v.try_to().ok()).collect();
        let first = usize::try_from(field::<i64>(batch, &self.k._count)?).ok()?;
        let room = stage.len();
        if lists.len() != 3 || rows.len() < n || plain.len() < n {
            return None;
        }
        let mut row = first;
        let mut opened = 0;
        let mut clocks: Vec<i64> = Vec::new();
        let mut i = from;
        while i < n {
            let delta = deltas.as_slice()[i];
            let cv = controllers.at(i);
            if cv.is_nil() || delta < 0.0 {
                if cv.is_nil() {
                    self.rows[i] = None;
                }
                rows.as_mut_slice()[i] = ABSENT;
                i += 1;
                continue;
            }
            let Ok(mut c) = cv.try_to::<Gd<Object>>() else {
                break;
            };
            self.asked.set(Why::Script);
            if !self.plain_controller(&c) {
                self.refuse();
                break;
            }
            let remote = delta != 0.0
                && (!field::<bool>(&c, &self.k._started).unwrap_or(false)
                    || field::<i64>(&c, &self.k.drive) == Some(REMOTE));
            if delta == 0.0 || remote {
                rows.as_mut_slice()[i] = NO_MOTOR;
                plain.as_mut_slice()[i] = 1;
                i += 1;
                continue;
            }
            if row >= room {
                self.asked.set(Why::Room);
                self.refuse();
                break;
            }
            let Some(mut s) = self.start(i, &c, native.instance_id(), flags, delta) else {
                self.refuse();
                break;
            };
            let Some(waits) = self.open_body(&mut s, &meta, row, flags) else {
                self.asked.set(Why::Body);
                self.refuse();
                break;
            };
            if !self.push_dirty(&mut s, native) {
                self.asked.set(Why::Unsynced);
                self.refuse();
                break;
            }
            self.write_start(&mut c, &mut s, flags, waits);
            clocks.push(s.clocks());
            opened += i64::from(waits);
            s.extra(delta, &mut extra.as_mut_slice()[row * EXTRA..][..EXTRA]);
            stage.as_mut_slice()[row] = self.ready as u8;
            lens.as_mut_slice()[row] = delta;
            slots.as_mut_slice()[row] = s.slot;
            sent_p.as_mut_slice()[row] = s.position;
            sent_v.as_mut_slice()[row] = s.velocity;
            // Typed arrays of script classes: written through the engine, and only when another object was there.
            let now = [
                s.motor.to_variant(),
                s.state.to_variant(),
                s.command.clone(),
            ];
            for ((list, var), v) in lists.iter().zip(&held).zip(now) {
                if list.at(row).object_id_unchecked() != v.object_id_unchecked() {
                    var.call("set", &[(row as i64).to_variant(), v]);
                }
            }
            rows.as_mut_slice()[i] = row as i32;
            plain.as_mut_slice()[i] = 1;
            row += 1;
            i += 1;
        }
        if i == from {
            return None;
        }
        put(roster, &self.k.rows, rows);
        put(roster, &self.k._plain, plain);
        let begun = row - first;
        if begun > 0 {
            let mut m: PackedInt64Array = meta.try_to().ok()?;
            for (j, clock) in clocks.iter().enumerate() {
                m.as_mut_slice()[(first + j) * META + 3] = *clock;
            }
            put(batch, &self.k._meta, m);
            put(batch, &self.k._extra, extra);
            put(batch, &self.k._stage, stage);
            put(batch, &self.k._deltas, lens);
            put(batch, &self.k._slots, slots);
            put(batch, &self.k._sent_position, sent_p);
            put(batch, &self.k._sent_velocity, sent_v);
            put(batch, &self.k._count, row as i64);
            add(batch, &self.k.steady, begun as i64);
            add(batch, &self.k.opened, opened);
        }
        Some(Vector2i::new(i as i32, begun as i32))
    }

    /// Counts the row being asked against the question it stopped at.
    pub(crate) fn refuse(&mut self) {
        self.refused[self.asked.get() as usize] += 1;
    }

    /// Forgets what the last pass read, before a row of [`Self::start_row`] outside a pass. Tunables are kept while their revision is.
    pub(crate) fn fresh_row(&mut self) {
        if !self.recheck || self.tuns.len() > 8 {
            self.tuns.clear();
        }
        self.recheck = true;
        self.surfaces.clear();
        self.definitions.borrow_mut().clear();
    }

    /// Whether `c`'s script leaves the tick hooks alone; the script side is asked once a script.
    pub(crate) fn plain_controller(&mut self, c: &Gd<Object>) -> bool {
        let Some(script) = c.get_script() else {
            return false;
        };
        let id = script.instance_id();
        if let Some(&known) = self.plain.get(&id) {
            return known;
        }
        let known = if self.is_plain.is_null() {
            let mode = controller_mode(script);
            mode == 1 || (self.allow_hooks && mode == 2)
        } else {
            self.is_plain.call(&[script.to_variant()]).booleanize()
        };
        self.plain.insert(id, known);
        known
    }

    /// Takes the objects row `i` runs on; false when one is missing or has a script of its own.
    fn enrol(&mut self, i: usize, c: &Gd<Object>) -> bool {
        let k = &self.k;
        let motor = c.get(&k.motor);
        let state = c.get(&k.state);
        let previous = c.get(&k._previous_state);
        if let Some(r) = &self.rows[i]
            && r.controller == c.instance_id()
            && is(&motor, r.motor.instance_id_unchecked())
            && is(&state, r.state.instance_id_unchecked())
            && is(&previous, r.previous.instance_id_unchecked())
        {
            return true;
        }
        self.rows[i] = None;
        let taken = (|| {
            let motor = motor.try_to::<Gd<Object>>().ok()?;
            let state = state.try_to::<Gd<Object>>().ok()?;
            let previous = previous.try_to::<Gd<Object>>().ok()?;
            let script = |o: &Gd<Object>| o.get_script().map(|s| s.instance_id());
            (script(&motor) == self.motor_script
                && script(&state) == self.state_script
                && script(&previous) == self.state_script)
                .then(|| Enrolled {
                    controller: c.instance_id(),
                    motor,
                    state,
                    previous,
                })
        })();
        self.rows[i] = taken;
        self.rows[i].is_some()
    }

    /// `t`'s values, read once a pass; in a lane again when its `revision`, which every setter bumps, has moved.
    pub(crate) fn tun(&mut self, t: &Gd<Object>) -> Option<Tun> {
        let id = t.instance_id();
        let k = &self.k;
        if let Some(at) = self.tuns.iter().position(|(of, _)| *of == id) {
            let kept = self.tuns[at].1;
            if !self.recheck || field(t, &k.revision) == Some(kept.revision) {
                return Some(kept);
            }
            self.tuns.swap_remove(at);
        }
        let read = Tun {
            can_noclip: field(t, &k.can_noclip)?,
            mask: field(t, &k.collision_mask)?,
            revision: field(t, &k.revision)?,
            stamina: if field(t, &k.stamina_enabled)? {
                Some(Rules {
                    drain: field(t, &k.stamina_drain)?,
                    load_drain: field(t, &k.sprint_load_drain)?,
                    recover: field(t, &k.stamina_recover)?,
                    resume_at: field(t, &k.stamina_resume_at)?,
                    exhaust_delay: field(t, &k.stamina_exhaust_delay)?,
                })
            } else {
                None
            },
            can_sprint: field(t, &k.can_sprint)?,
            can_crouch: field(t, &k.can_crouch)?,
            can_walk: field(t, &k.can_walk)?,
            pitch_min: field(t, &k.pitch_min)?,
            pitch_max: field(t, &k.pitch_max)?,
            step_height: field(t, &k.step_height)?,
        };
        self.tuns.push((id, read));
        Some(read)
    }

    /// `s`'s values, read once a pass.
    fn surface(&mut self, s: &Gd<Object>) -> Option<Surface> {
        let id = s.instance_id();
        if let Some((_, kept)) = self.surfaces.iter().find(|(of, _)| *of == id) {
            return Some(*kept);
        }
        let k = &self.k;
        let read = (
            field(s, &k.push)?,
            [
                field(s, &k.jump_scale)?,
                field(s, &k.max_speed_scale)?,
                field(s, &k.friction_scale)?,
                field(s, &k.accelerate_scale)?,
            ],
        );
        self.surfaces.push((id, read));
        Some(read)
    }

    /// Row `i`'s tick start when it is a steady one (`batch_steady`'s conditions); reads only.
    pub(crate) fn start(
        &mut self,
        i: usize,
        c: &Gd<Object>,
        native: InstanceId,
        flags: i64,
        delta: f64,
    ) -> Option<Start> {
        self.asked.set(Why::Objects);
        if !self.enrol(i, c) {
            return None;
        }
        let k = &self.k;
        self.asked.set(Why::Push);
        if field::<Vector3>(c, &k._external_velocity)? != Vector3::ZERO {
            return None;
        }
        self.asked.set(Why::Limits);
        let command = c.get(&k.current_command);
        let owned: Gd<Object> = field(c, &k.tunables)?;
        let body: Gd<Object> = field(c, &k.body)?;
        // A host may put new tunables on a running controller: the motor moves on its own until a setup, as in the script.
        let own = self.tun(&owned)?;
        if own.can_noclip || field::<i64>(&body, &self.k.collision_mask)? != own.mask {
            return None;
        }
        let r = self.rows[i].as_ref()?;
        let (motor, state) = (r.motor.clone(), r.state.clone());
        let previous = r.previous.clone();
        let mut s = self.start_row(motor, state, command, body, native, flags, delta)?;
        s.previous = Some(previous);
        Some(s)
    }

    /// The motor's part of a steady row's tick start, for a row with or without a controller; reads only.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_row(
        &mut self,
        motor: Gd<Object>,
        state: Gd<Object>,
        command: Variant,
        body: Gd<Object>,
        native: InstanceId,
        flags: i64,
        delta: f64,
    ) -> Option<Start> {
        self.asked.set(Why::Limits);
        let cmd: Gd<Object> = command.try_to().ok()?;
        let tunables: Gd<Object> = field(&motor, &self.k.tunables)?;
        let t = self.tun(&tunables)?;
        let t_id = tunables.instance_id();
        let k = &self.k;
        let (m, s) = (&motor, &state);
        let slot: i64 = field(m, &k.batch_slot)?;
        self.asked.set(Why::Unsynced);
        if slot < 0
            || !is(&m.get(&k.batch_slot_owner), native)
            || !is(&m.get(&k.batch_slot_state), s.instance_id())
            || !is(&m.get(&k.batch_slot_tun_for), t_id)
            || !is(&m.get(&k._fill_for), t_id)
            || !is(&m.get(&k.body), body.instance_id())
        {
            return None;
        }
        let dirty: bool = field(s, &k.batch_dirty)?;
        self.asked.set(Why::Extras);
        if field::<bool>(m, &k.batch_slot_tun_custom)?
            || !m.get(&k.surfaces).is_nil()
            || !field::<bool>(m, &k.perf_caches)?
            || !field::<bool>(m, &k._consts_native)?
        {
            return None;
        }
        let rebuilt = if field::<bool>(m, &k._effects_clean)?
            && field::<AnyArray>(s, &k.modifiers)?.is_empty()
        {
            None
        } else {
            Some(self.rebuilt(m, s)?)
        };
        self.asked.set(Why::Tunables);
        let scale: f64 = field(m, &k.max_speed_scale)?;
        if field::<i64>(m, &k.batch_slot_tun_rev)? != t.revision
            || field::<i64>(m, &k._fill_rev)? != t.revision
            || field::<f64>(m, &k.batch_slot_tun_scale)? != scale
        {
            return None;
        }
        let mut clean: PackedFloat64Array = field(m, &k._fill_clean)?;
        match &rebuilt {
            Some(r) if !r.clean => clean = self.effect_values(r, clean.as_slice(), &tunables)?,
            _ if clean.len() != CLEAN => return None,
            _ => {}
        }
        let f: PackedFloat64Array = field(s, &k._f)?;
        let cols = f.as_slice();
        if cols.len() != COLS {
            return None;
        }
        self.asked.set(Why::Mode);
        let mode = cols[MODE] as i64;
        let grounded = mode == GROUND;
        if (!grounded && mode != AIR)
            || field::<AnyDictionary>(m, &k._modes)?.contains_key(&mode.to_variant())
        {
            return None;
        }
        let buttons: i64 = field(&cmd, &k.buttons)?;
        if t.can_noclip && buttons & !(cols[BUTTONS] as i64) & BUTTON_NOCLIP != 0 {
            return None;
        }
        let wish: Vector2 = field(&cmd, &k.r#move)?;
        let wants = buttons & BUTTON_SPRINT != 0
            && t.can_sprint
            && f64::from(wish.length_squared()) > 0.0001
            && !(t.can_crouch && buttons & BUTTON_CROUCH != 0)
            && !(t.can_walk && buttons & BUTTON_WALK != 0)
            && !field::<bool>(&field::<Gd<Object>>(m, &k._effects)?, &k.deny_move)?;
        let (sprint, stamina) = match &t.stamina {
            Some(rules) => {
                let now = Stamina {
                    left: field(s, &k.stamina)?,
                    exhausted: field(s, &k.stamina_exhausted)?,
                    delay_left: field(s, &k.stamina_delay_left)?,
                };
                stamina::tick(rules, now, wants, field(m, &k.load_fraction)?, delta)
            }
            None => (wants, stamina::FULL),
        };
        let filled = if sprint {
            buttons
        } else {
            buttons & !BUTTON_SPRINT
        };
        self.asked.set(Why::Moved);
        let position = vec3(cols, 0);
        let velocity = vec3(cols, 3);
        if !dirty
            && (position != field::<Vector3>(m, &k.batch_slot_position)?
                || velocity != field::<Vector3>(m, &k.batch_slot_velocity)?)
        {
            return None;
        }
        self.asked.set(Why::Rest);
        let rest = grounded && field::<bool>(m, &k._rest_valid)?;
        // The addon's own stand-hulls bit (gs-player-controller 89); 0 where it has none.
        let stand = field::<i64>(m, &k.batch_stand_hulls).unwrap_or(0);
        let mut bits = ROW_CONSTS | ROW_CROUCH | ROW_FILL | stand;
        if rest {
            if !field::<bool>(m, &k._rest_native)? {
                return None;
            }
            if field::<StringName>(s, &k.surface)? == field::<StringName>(m, &k._rest_surface)?
                && self.ground_unmoved(m)?
            {
                bits |= ROW_SCRIPT_OK;
            }
        }
        if field::<bool>(m, &k.reuse_settled_ground)? {
            bits |= ROW_REUSE;
        }
        if flags & FLAG_EVENTS != 0 {
            bits |= ROW_EVENTS;
        }
        self.asked.set(Why::Refill);
        let pitch: f64 = field(&cmd, &k.pitch)?;
        let (refill, reconsts) = self.refill(m, &tunables, filled, scale, clean)?;
        let k = &self.k;
        Some(Start {
            slot_body: m.get(&k.batch_slot_body).object_id_unchecked()?,
            previous: None,
            command,
            body,
            slot,
            dirty,
            position,
            velocity,
            buttons,
            wish,
            yaw: field(&cmd, &k.yaw)?,
            pitch: if pitch < t.pitch_min {
                t.pitch_min
            } else if pitch > t.pitch_max {
                t.pitch_max
            } else {
                pitch
            },
            grounded,
            sprint,
            stamina,
            rest,
            bits,
            f,
            refill,
            reconsts,
            rebuilt,
            motor,
            state,
        })
    }

    /// The part of `_fill_full_extra` that a changed button, load, scale or surface makes again: the speed, asked of the
    /// tunables' own `speed_for` so a script's override answers, and the kept values (`_consts_kept`, `_consts_keep`).
    fn refill(
        &mut self,
        m: &Gd<Object>,
        tunables: &Gd<Object>,
        buttons: i64,
        scale: f64,
        clean: PackedFloat64Array,
    ) -> Option<(Option<Refill>, Option<Reconsts>)> {
        let surface: Gd<Object> = field(m, &self.k._surface)?;
        let (push, scales) = self.surface(&surface)?;
        let k = &self.k;
        let load: f64 = field(m, &k.load_fraction)?;
        let mut speed: f64 = field(m, &k._fill_speed)?;
        let mut refill = None;
        if buttons != field::<i64>(m, &k._fill_buttons)?
            || load != field::<f64>(m, &k._fill_load)?
            || scale != field::<f64>(m, &k._fill_scale)?
        {
            speed = crate::fps_rows::speed(tunables, buttons, load, scale);
            refill = Some(Refill {
                speed,
                buttons,
                load,
                scale,
            });
        }
        let kept = is(&m.get(&k._consts_surface), surface.instance_id())
            && speed == field::<f64>(m, &k._consts_speed)?
            && clean.as_slice() == field::<PackedFloat64Array>(m, &k._consts_c)?.as_slice()
            && push == field::<Vector3>(m, &k._consts_push)?
            && field::<PackedFloat64Array>(m, &k._consts_scales)?.as_slice() == &scales[..];
        if kept {
            return Some((refill, None));
        }
        let vals = consts_of(clean.as_slice(), speed, push, scales);
        let reconsts = Reconsts {
            state: field(m, &k._mstate)?,
            vals,
            clean: packed(clean.as_slice()),
            speed,
            surface,
            push,
            scales,
        };
        Some((refill, Some(reconsts)))
    }

    /// `_rest_ground_unmoved`; `None` for a freed ground, which the script judges.
    fn ground_unmoved(&self, m: &Gd<Object>) -> Option<bool> {
        let node = m.get(&self.k._rest_ground_node);
        if node.is_nil() {
            return Some(true);
        }
        let node: Option<Gd<Node3D>> = node.try_to().ok()?;
        let Some(node) = node else {
            return Some(true);
        };
        Some(
            node.is_inside_tree()
                && node.get_global_transform()
                    == field::<Transform3D>(m, &self.k._rest_ground_xform)?,
        )
    }

    /// Opens the row's body, by the batch where it can; whether it did. `None` when it is not the resident row's body: the
    /// script opens it again.
    pub(crate) fn open_body(
        &self,
        s: &mut Start,
        meta: &Variant,
        row: usize,
        flags: i64,
    ) -> Option<bool> {
        let at = (row * META) as i64;
        if flags & FLAG_OPENS_BODIES != 0 {
            let got = bodies::batch_open(&mut s.body, meta, at);
            if !got.is_nil() {
                s.bits |= ROW_BODY;
                return is(&got, s.slot_body).then_some(true);
            }
        }
        bodies::begin(&mut s.body);
        let got = bodies::batch(&mut s.body, meta, at, 0);
        is(&got, s.slot_body).then_some(false)
    }

    /// Writes a changed state into its resident row as the tick starts (`GSFpsMotorBatch._push_before`): a player's own
    /// client has rounded his state to the wire's floats after every tick. False, writing nothing, without the row.
    pub(crate) fn push_dirty(&self, s: &mut Start, native: &Gd<GSSimMotorBatch>) -> bool {
        if !s.dirty {
            return true;
        }
        if !native
            .clone()
            .bind_mut()
            .push_before(s.slot, s.f.as_slice())
        {
            return false;
        }
        put(&mut s.state, &self.k.batch_dirty, false);
        put(&mut s.motor, &self.k.batch_slot_position, s.position);
        put(&mut s.motor, &self.k.batch_slot_velocity, s.velocity);
        s.dirty = false;
        true
    }

    /// Everything a steady row's start leaves in the script's objects.
    pub(crate) fn write_start(&self, c: &mut Gd<Object>, s: &mut Start, flags: i64, waits: bool) {
        let k = &self.k;
        if let Some(previous) = &mut s.previous
            && let Some(mut pf) = field::<PackedFloat64Array>(previous, &k._f)
        {
            put(c, &k._position_two_back, vec3(pf.as_slice(), 0));
            let to = pf.as_mut_slice();
            to[..3].copy_from_slice(&s.f.as_slice()[..3]);
            to[CROUCH] = s.f.as_slice()[CROUCH];
            put(previous, &k._f, pf);
            if field::<bool>(previous, &k.batch_dirty) == Some(false) {
                crate::map_warp::stale(previous);
            }
        }
        put(c, &k._before_f, s.f.clone());
        let (m, st) = (&s.motor, &s.state);
        c.set(&k._before_surface, &st.get(&k.surface));
        c.set(&k._before_launches, &m.get(&k.launches));
        c.set(&k._before_dashes, &m.get(&k.dashes));
        c.set(&k._before_wall_jumps, &m.get(&k.wall_jumps));
        put(&mut s.motor, &k.batch_events, 0i64);
        put(&mut s.motor, &k.tick_events, 0i64);
        put(&mut s.motor, &k.batch_events_allowed, true);
        self.write_row(s, flags & FLAG_BEFORE != 0, waits);
    }

    /// The motor's and state's part of [`Self::write_start`]. `before`: the resident row holds the tick's start.
    pub(crate) fn write_row(&self, s: &mut Start, before: bool, waits: bool) {
        let k = &self.k;
        let clocks = s.clocks();
        let (m, st) = (&mut s.motor, &mut s.state);
        if let Some(r) = s.rebuilt.take() {
            self.write_effects(m, st, r);
        }
        if let Some(r) = s.refill.take() {
            put(m, &k._fill_speed, r.speed);
            put(m, &k._fill_buttons, r.buttons);
            put(m, &k._fill_load, r.load);
            put(m, &k._fill_scale, r.scale);
        }
        if let Some(mut r) = s.reconsts.take() {
            put(m, &k._consts_c, r.clean);
            put(m, &k._consts_speed, r.speed);
            m.set(&k._consts_surface, &r.surface.to_variant());
            put(m, &k._consts_push, r.push);
            put(m, &k._consts_scales, packed(&r.scales));
            r.state.bind_mut().consts = Some(r.vals);
        }
        put(m, &k.batch_before, before);
        let body = m.get(&k.batch_slot_body);
        m.set(&k.batch_body, &body);
        put(m, &k._body_waits, waits);
        put(m, &k.batch_states, true);
        put(m, &k.batch_crouch, true);
        put(m, &k.batch_fill, true);
        put(m, &k.batch_tun_custom, false);
        put(m, &k._crouch_pending, true);
        put(m, &k.view_turn, 0.0);
        add(m, &k.ticks_simulated, 1);
        put(m, &k._rest_valid, s.rest);
        put(m, &k.batch_clocks, clocks);
        add(st, &k.tick, 1);
        if s.f.as_slice()[YAW].to_bits() != s.yaw.to_bits() {
            let mut turned = packed(s.f.as_slice());
            turned.as_mut_slice()[YAW] = s.yaw;
            put(st, &k._f, turned);
        }
        put(st, &k.pitch, s.pitch);
        let ticks: i64 = if s.grounded {
            field(st, &k.ground_ticks).unwrap_or(0) + 1
        } else {
            0
        };
        put(st, &k.ground_ticks, ticks);
        put(st, &k.sprinting, s.sprint);
        put(st, &k.stamina, s.stamina.left);
        put(st, &k.stamina_exhausted, s.stamina.exhausted);
        put(st, &k.stamina_delay_left, s.stamina.delay_left);
    }
}
