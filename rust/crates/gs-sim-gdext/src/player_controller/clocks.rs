//! `GSSimMotorClocks`: how `GSFpsMotor` starts a tick it runs itself: the view, the tick count, the clocks and cooldowns,
//! the landing crouch press, the wall reset, the sprint and its stamina, in one call.
//!
//! The rules are `full::advance_timers` and `stamina::tick`, which a batch row runs too.

use godot::prelude::*;
use gs_sim_math::clampf;
use gs_sim_motor::full::{self, BUTTON_CROUCH, BUTTON_SPRINT, FullIn, FullTun, Moves};
use gs_sim_motor::stamina::{self, Rules, Stamina};

use crate::names::read;
use crate::roster_tick::put;

type Obj = Gd<Object>;

/// `GSFpsCommand.BUTTON_WALK`.
const BUTTON_WALK: i64 = 8;
/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;
// `GSFpsStateColumns`.
const MODE: usize = 9;
const YAW: usize = 12;
/// The columns the clocks read and write: the previous buttons, then the timers and wall fields.
const BUTTONS: usize = 13;
const TIMERS: usize = 14;
const CLOCKS_END: usize = 26;
/// Where a whole row (`GSFpsMotorBatch`'s 55 values) holds them.
const ROW_BUTTONS: usize = 19;
const ROW_TIMERS: usize = 39;
const ROW_END: usize = ROW_TIMERS + CLOCKS_END - TIMERS;

crate::names::names!(Keys {
    _f,
    tick,
    pitch,
    ground_ticks,
    sprinting,
    stamina,
    stamina_exhausted,
    stamina_delay_left,
    batch_dirty,
    buttons,
    wish = "move",
    yaw,
    pitch_min,
    pitch_max,
    can_sprint,
    can_crouch,
    can_walk,
    stamina_enabled,
    stamina_drain,
    sprint_load_drain,
    stamina_recover,
    stamina_resume_at,
    stamina_exhaust_delay,
    slide_enabled,
    launch_button,
    dash_button,
    wall_run_enabled,
    wall_jump_enabled,
});

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimMotorClocks {
    k: Keys,
}

#[godot_api]
impl GSSimMotorClocks {
    /// The start of a tick. `deny_move` is the motor's effects', `load` its load fraction. With `wait` the clocks are left
    /// to the batch row or to [`Self::settle`]. True when the tick began on the ground.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin(
        &self,
        mut state: Obj,
        command: Obj,
        tunables: Obj,
        deny_move: bool,
        load: f64,
        delta: f64,
        wait: bool,
    ) -> bool {
        crate::calls::hit("GSSimMotorClocks.begin");
        let k = &self.k;
        let mut cols: PackedFloat64Array = read(&state, &k._f);
        if cols.len() < CLOCKS_END {
            return false;
        }
        let grounded = cols[MODE] as i64 == GROUND;
        cols[YAW] = read(&command, &k.yaw);
        if !wait {
            self.run(cols.as_mut_slice(), &command, &tunables, delta, grounded);
        }
        put(&mut state, &k._f, cols);
        let pitch = clampf(
            read(&command, &k.pitch),
            read(&tunables, &k.pitch_min),
            read(&tunables, &k.pitch_max),
        );
        put(&mut state, &k.pitch, pitch);
        let ticks: i64 = read(&state, &k.tick);
        put(&mut state, &k.tick, ticks + 1);
        let stood: i64 = read(&state, &k.ground_ticks);
        put(
            &mut state,
            &k.ground_ticks,
            if grounded { stood + 1 } else { 0 },
        );
        self.sprint(&mut state, &command, &tunables, deny_move, load, delta);
        if !wait {
            self.touch(&mut state);
        }
        grounded
    }

    /// The clocks a tick begun with `wait` still owes.
    #[func]
    pub(crate) fn settle(
        &self,
        mut state: Obj,
        command: Obj,
        tunables: Obj,
        delta: f64,
        grounded: bool,
    ) {
        crate::calls::hit("GSSimMotorClocks.settle");
        let mut cols: PackedFloat64Array = read(&state, &self.k._f);
        if cols.len() < CLOCKS_END {
            return;
        }
        self.run(cols.as_mut_slice(), &command, &tunables, delta, grounded);
        put(&mut state, &self.k._f, cols);
        self.touch(&mut state);
    }

    /// [`Self::settle`] on the values the whole row at `at` of `rows` was filled with: one the game wrote since stays, as
    /// it would have over clocks run when the row was filled.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn settle_row(
        &self,
        mut state: Obj,
        command: Obj,
        tunables: Obj,
        delta: f64,
        grounded: bool,
        rows: PackedFloat64Array,
        at: i64,
    ) {
        crate::calls::hit("GSSimMotorClocks.settle_row");
        let mut cols: PackedFloat64Array = read(&state, &self.k._f);
        let row = usize::try_from(at)
            .ok()
            .and_then(|at| rows.as_slice().get(at..at + ROW_END));
        let Some(row) = row.filter(|_| cols.len() >= CLOCKS_END) else {
            return;
        };
        let c = cols.as_mut_slice();
        let mut now = [0.0; CLOCKS_END - BUTTONS];
        now.copy_from_slice(&c[BUTTONS..CLOCKS_END]);
        let mut sent = now;
        sent[0] = row[ROW_BUTTONS];
        sent[1..].copy_from_slice(&row[ROW_TIMERS..ROW_END]);
        c[BUTTONS..CLOCKS_END].copy_from_slice(&sent);
        self.run(c, &command, &tunables, delta, grounded);
        for (i, (now, sent)) in now.iter().zip(&sent).enumerate() {
            if now != sent {
                c[BUTTONS + i] = *now;
            }
        }
        put(&mut state, &self.k._f, cols);
        self.touch(&mut state);
    }
}

impl GSSimMotorClocks {
    /// `full::advance_timers` over the state's columns.
    fn run(&self, c: &mut [f64], command: &Obj, t: &Obj, delta: f64, grounded: bool) {
        let k = &self.k;
        let mut moves = Moves {
            time_since_jump: c[TIMERS],
            time_since_grounded: c[TIMERS + 1],
            time_since_jump_pressed: c[TIMERS + 2],
            slide_time: c[TIMERS + 3],
            slide_cooldown_left: c[TIMERS + 4],
            launch_cooldown_left: c[TIMERS + 5],
            dash_cooldown_left: c[TIMERS + 6],
            wall_run_cooldown_left: c[TIMERS + 7],
            wall_run_time: c[TIMERS + 8],
            wall_run_spent: c[TIMERS + 9] != 0.0,
            wall_jump_count: c[TIMERS + 10] as i64,
            wall_jumps_in_air: c[TIMERS + 11] as i64,
            ..Moves::default()
        };
        let mut input = FullIn {
            delta,
            buttons: read(command, &k.buttons),
            previous_buttons: c[BUTTONS] as i64,
            ..FullIn::default()
        };
        let rules = FullTun {
            slide_enabled: read(t, &k.slide_enabled),
            launch_button: read(t, &k.launch_button),
            dash_button: read(t, &k.dash_button),
            wall_run_enabled: read(t, &k.wall_run_enabled),
            wall_jump_enabled: read(t, &k.wall_jump_enabled),
            ..FullTun::default()
        };
        full::advance_timers(&mut moves, &mut input, &rules, grounded);
        c[BUTTONS] = input.previous_buttons as f64;
        c[TIMERS..CLOCKS_END].copy_from_slice(&[
            moves.time_since_jump,
            moves.time_since_grounded,
            moves.time_since_jump_pressed,
            moves.slide_time,
            moves.slide_cooldown_left,
            moves.launch_cooldown_left,
            moves.dash_cooldown_left,
            moves.wall_run_cooldown_left,
            moves.wall_run_time,
            f64::from(u8::from(moves.wall_run_spent)),
            moves.wall_jump_count as f64,
            moves.wall_jumps_in_air as f64,
        ]);
    }

    /// Whether the tick sprints, and the stamina after it. Crouch and walk win over sprint.
    fn sprint(&self, state: &mut Obj, cmd: &Obj, t: &Obj, deny_move: bool, load: f64, delta: f64) {
        let k = &self.k;
        let buttons: i64 = read(cmd, &k.buttons);
        let wish: Vector2 = read(cmd, &k.wish);
        let wants = buttons & BUTTON_SPRINT != 0
            && !deny_move
            && f64::from(wish.length_squared()) > 0.0001
            && read(t, &k.can_sprint)
            && !(buttons & BUTTON_CROUCH != 0 && read(t, &k.can_crouch))
            && !(buttons & BUTTON_WALK != 0 && read(t, &k.can_walk));
        let (sprinting, left) = if read(t, &k.stamina_enabled) {
            let rules = Rules {
                drain: read(t, &k.stamina_drain),
                load_drain: read(t, &k.sprint_load_drain),
                recover: read(t, &k.stamina_recover),
                resume_at: read(t, &k.stamina_resume_at),
                exhaust_delay: read(t, &k.stamina_exhaust_delay),
            };
            let now = Stamina {
                left: read(state, &k.stamina),
                exhausted: read(state, &k.stamina_exhausted),
                delay_left: read(state, &k.stamina_delay_left),
            };
            stamina::tick(&rules, now, wants, load, delta)
        } else {
            (wants, stamina::FULL)
        };
        put(state, &k.sprinting, sprinting);
        put(state, &k.stamina, left.left);
        put(state, &k.stamina_exhausted, left.exhausted);
        put(state, &k.stamina_delay_left, left.delay_left);
    }

    /// Tells a batch slot that holds these columns that they moved.
    fn touch(&self, state: &mut Obj) {
        if !read::<bool>(state, &self.k.batch_dirty) {
            super::step::dirty(state);
        }
    }
}
