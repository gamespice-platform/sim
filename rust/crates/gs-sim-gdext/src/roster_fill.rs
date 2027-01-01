//! `GSSimRosterFill`: the start of a server's players tick over its whole roster: which rows run their input in script, each
//! player's tick start, its command cleaned and taken, the body gate and the ladder wish. Fatal Contact's `_pc_fill`,
//! `_keys_idle`, `pre_head` and `pre_apply` are the specification; a player with a script of its own still runs those two.

use crate::roster_tick::{field, is, put};
use crate::stock::Stock;
use crate::volumes::GSSimVolumes;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Script;
use godot::prelude::*;
use gs_sim_motor::full::wrapf;
use gs_sim_players::pre;
use std::collections::HashMap;
use std::time::Instant;

/// Answers of the input callable: the row ticks, and the rows after it may still count as idle.
const TICKS: i64 = 1;
const IDLE_OK: i64 = 2;
/// `GSFpsController.Drive.REMOTE`, a command's button bits, and the state column of the yaw.
const REMOTE: i64 = 2;
const BUTTONS: i64 = 0xFF;
const YAW: i64 = 12;
const WIDE: usize = pre::OUT + 1;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self { Self { $($n: StringName::from(stringify!($n).trim_start_matches("r#"))),* } }
        }
    };
}

names! {
    // A player.
    controller, health, alive, ladder, input_idle, input_held, _tick_start, _yaw_before_tick, _position_two_back, _hull_tick,
    body_last_tick, body_every, body_d, ctl_usec, _volumes_asked_tick, _volumes_clear_tick, pre_head, pre_apply,
    // A ladder mode.
    now, wish,
    // A controller, a state, a command and tunables.
    state, _previous_state, drive, tick_rate, tunables, style, _external_velocity, current_command,
    _f, pitch, tick, r#move, yaw, buttons, sanitise, pitch_min, pitch_max,
    set,
}

/// What a player holds for its whole life, kept while its object stays the same.
struct Enrolled {
    player: Gd<Object>,
    plain: bool,
    controller: Gd<Object>,
    health: Gd<Object>,
    ladder: Gd<Object>,
}

/// A gathered row: its roster row and the short row of [`pre::from_state`].
struct Head {
    row: usize,
    own: bool,
    state: Gd<Object>,
    command: Gd<Object>,
    head: [f64; pre::HEAD],
}

/// A plain row's tick start, read whole before anything is written.
struct Start {
    state: Gd<Object>,
    position: Vector3,
    yaw: f64,
    back: Vector3,
    tunables: Gd<Object>,
    style: Option<Gd<Object>>,
    head: [f64; pre::HEAD],
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterFill {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    command_script: Option<InstanceId>,
    ground: i64,
    keys: i64,
    plain: HashMap<(InstanceId, InstanceId), bool>,
    rows: Vec<Option<Enrolled>>,
    limits: Vec<(InstanceId, (f64, f64))>,
    heads: Vec<Head>,
    marks: Vec<i32>,
    tally: [i64; 4],
}

#[godot_api]
impl GSSimRosterFill {
    /// [param is_plain] answers whether a player (asked once per pair of player and controller scripts) runs the stock tick
    /// start; [param command_script] is the stock movement command, [param ground] its walking mode, [param keys] the buttons
    /// that always run the input.
    #[func]
    pub(crate) fn setup(
        &mut self,
        is_plain: Callable,
        command_script: Gd<Script>,
        ground: i64,
        keys: i64,
    ) {
        crate::calls::hit("GSSimRosterFill.setup");
        self.is_plain = is_plain;
        self.command_script = Some(command_script.instance_id());
        self.ground = ground;
        self.keys = keys;
        self.plain.clear();
        self.rows.clear();
    }

    /// Each of [param ids]' waiting commands in [param commands] into [param out], in order; [param none] for a player
    /// without any. [param out] already has a place for every id.
    #[func]
    fn pairs(&self, commands: AnyDictionary, ids: AnyArray, none: Variant, out: AnyArray) {
        crate::calls::hit("GSSimRosterFill.pairs");
        // `AnyArray` has no `set`; the engine's own, on the Variant, writes to the same array.
        let target = out.to_variant();
        for (i, id) in ids.iter_shared().enumerate() {
            let pair = commands.get(&id).unwrap_or_else(|| none.clone());
            target.call("set", &[(i as i64).to_variant(), pair]);
        }
    }

    /// Lets go of every player's objects; the next pass takes them again.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimRosterFill.clear");
        self.rows.clear();
        self.heads.clear();
    }

    /// Puts each of [param ids]' controllers in its row of [param controllers], which already has that many.
    #[func]
    pub(crate) fn roster(&mut self, players: AnyDictionary, ids: AnyArray, controllers: AnyArray) {
        crate::calls::hit("GSSimRosterFill.roster");
        self.heads.clear();
        self.limits.clear();
        self.tally = [0; 4];
        self.rows.resize_with(ids.len(), || None);
        let held = controllers.to_variant();
        for i in 0..ids.len() {
            self.enrol(i, players.get(&ids.at(i)));
            let Some(r) = &self.rows[i] else {
                continue;
            };
            if !is(&controllers.at(i), r.controller.instance_id_unchecked()) {
                held.call(
                    &self.k.set,
                    &[(i as i64).to_variant(), r.controller.to_variant()],
                );
            }
        }
    }

    /// Every living row's input and tick start, in order, after [method roster]. [param input] runs row i's input in script
    /// and answers 1 when it ticks plus 2 while later rows may count as idle, as [param idle_ok] says for the first; an idle
    /// row skips it. [param falls] gets each vertical speed by id, unless null. The rows gathered.
    #[func]
    pub(crate) fn heads(
        &mut self,
        ids: AnyArray,
        pairs: AnyArray,
        falls: Variant,
        input: Callable,
        idle_ok: bool,
        tick: i64,
    ) -> i64 {
        crate::calls::hit("GSSimRosterFill.heads");
        let n = self.rows.len().min(ids.len()).min(pairs.len());
        self.marks.clear();
        self.marks.resize(ids.len(), -1);
        let mut idle_ok = idle_ok;
        for i in 0..n {
            let Some(r) = &self.rows[i] else {
                continue;
            };
            if !field::<bool>(&r.health, &self.k.alive).unwrap_or(false) {
                continue;
            }
            if !falls.is_nil()
                && let Some(state) = field::<Gd<Object>>(&r.controller, &self.k.state)
                && let Some(f) = field::<PackedFloat64Array>(&state, &self.k._f)
            {
                let speed = f64::from(f.as_slice()[4] as f32);
                falls.call(&self.k.set, &[ids.at(i), speed.to_variant()]);
            }
            let mut command = None;
            if idle_ok {
                command = self.idle_command(&r.player, &pairs.at(i));
            }
            if command.is_some() {
                self.tally[0] += 1;
            } else {
                let told = input
                    .call(&[(i as i64).to_variant()])
                    .try_to_relaxed::<i64>()
                    .unwrap_or(0);
                idle_ok = told & IDLE_OK != 0;
                if told & TICKS == 0 {
                    continue;
                }
                command = pairs
                    .at(i)
                    .try_to::<AnyArray>()
                    .ok()
                    .and_then(|p| object(&p, 0));
            }
            let Some(command) = command else {
                continue;
            };
            self.marks[i] = 0;
            self.head(i, command, tick);
        }
        self.heads.len() as i64
    }

    /// The roster row gathered first by [method heads]; -1 for none.
    #[func]
    pub(crate) fn first(&self) -> i64 {
        crate::calls::hit("GSSimRosterFill.first");
        self.heads.first().map_or(-1, |h| h.row as i64)
    }

    /// The roster's rows, 0 where [method heads] gathered one and -1 elsewhere.
    #[func]
    pub(crate) fn rows(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterFill.rows");
        PackedInt32Array::from(&self.marks[..])
    }

    /// The gate and the wish of every gathered row, written to its player. The answer is each roster row's body delta, -1
    /// where none was gathered. [param marks]: each is also noted as asked of [param volumes], and as clear of them where it
    /// is or [param all_clear] says so.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply(
        &mut self,
        tick: i64,
        delta: f64,
        max_gap: i64,
        volumes: Option<Gd<GSSimVolumes>>,
        below: Vector3,
        above: Vector3,
        marks: bool,
        all_clear: bool,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimRosterFill.apply");
        let mut deltas = vec![-1.0; self.marks.len()];
        // Every answer first, as the script's one call over the gathered rows does.
        let outs: Vec<Option<[f64; WIDE]>> = {
            let volumes = volumes.as_ref().map(|v| v.bind());
            let ask = |h: &Head| {
                let cols = field::<PackedFloat64Array>(&h.state, &self.k._f)?;
                let c = cols.as_slice();
                let r = pre::from_state(&h.head, c, tick, delta)?;
                let mut o = [0.0; WIDE];
                pre::row(&r, max_gap, self.ground, &mut o[..pre::OUT]);
                let start = [c[0] as f32, c[1] as f32, c[2] as f32];
                let clear = volumes
                    .as_ref()
                    .is_some_and(|v| v.is_clear(start, below, above));
                o[pre::OUT] = f64::from(u8::from(clear));
                Some(o)
            };
            self.heads.iter().map(ask).collect()
        };
        for (h, o) in self.heads.drain(..).zip(outs) {
            let (Some(r), Some(o)) = (&mut self.rows[h.row], o) else {
                continue;
            };
            let from = Instant::now();
            let skip = o[0] == pre::SKIP;
            self.tally[2] += i64::from(skip);
            self.tally[3] += 1;
            let d = if h.own {
                let out = PackedFloat64Array::from(&o[..]).to_variant();
                let args = [tick.to_variant(), out, 0_i64.to_variant()];
                r.player
                    .call(&self.k.pre_apply, &args)
                    .try_to_relaxed::<f64>()
                    .unwrap_or(-1.0)
            } else {
                self.tally[1] += i64::from(skip);
                answer(&self.k, r, &h, &o, tick)
            };
            deltas[h.row] = if d > 0.0 { d } else { 0.0 };
            put(
                &mut r.player,
                &self.k.ctl_usec,
                from.elapsed().as_micros() as i64,
            );
            if marks {
                put(&mut r.player, &self.k._volumes_asked_tick, tick);
                if all_clear || o[pre::OUT] == 1.0 {
                    put(&mut r.player, &self.k._volumes_clear_tick, tick);
                }
            }
        }
        PackedFloat64Array::from(&deltas[..])
    }

    /// Since [method roster]: idle rows, plain rows whose body sat the tick out, all such rows, and rows answered.
    #[func]
    fn tallies(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimRosterFill.tallies");
        PackedInt64Array::from(&self.tally[..])
    }
}

/// The object at `at` of a pair.
fn object(pair: &AnyArray, at: usize) -> Option<Gd<Object>> {
    (at < pair.len())
        .then(|| pair.at(at).try_to().ok())
        .flatten()
}

/// `pre_apply`: the wish, then either the body's clock or, for a body sitting the tick out, the view and the state's tick.
fn answer(k: &Names, r: &mut Enrolled, h: &Head, o: &[f64; WIDE], tick: i64) -> f64 {
    put(
        &mut r.ladder,
        &k.wish,
        Vector3::new(o[2] as f32, 0.0, o[3] as f32),
    );
    if o[0] != pre::SKIP {
        put(&mut r.player, &k.body_last_tick, tick);
        put(&mut r.player, &k.body_d, o[1]);
        return o[1];
    }
    let mut state = h.state.clone();
    // Written through the Variant: the columns are shared by reference with whoever else holds them.
    let yaw = h.command.get(&k.yaw);
    state.get(&k._f).call(&k.set, &[YAW.to_variant(), yaw]);
    state.set(&k.pitch, &h.command.get(&k.pitch));
    let ticks: i64 = field(&state, &k.tick).unwrap_or(0);
    put(&mut state, &k.tick, ticks + 1);
    put(&mut r.player, &k.body_d, 0.0);
    0.0
}

impl GSSimRosterFill {
    /// Takes the objects of the player in row `i`; the row is empty when it is no player.
    fn enrol(&mut self, i: usize, player: Option<Variant>) {
        let k = &self.k;
        let Some(player) = player else {
            self.rows[i] = None;
            return;
        };
        if let Some(r) = &self.rows[i]
            && is(&player, r.player.instance_id_unchecked())
            && is(
                &r.player.get(&k.controller),
                r.controller.instance_id_unchecked(),
            )
            && is(&r.player.get(&k.health), r.health.instance_id_unchecked())
            && is(&r.player.get(&k.ladder), r.ladder.instance_id_unchecked())
        {
            return;
        }
        self.rows[i] = None;
        let Ok(player) = player.try_to::<Gd<Object>>() else {
            return;
        };
        let (Some(controller), Some(health), Some(ladder)) = (
            field::<Gd<Object>>(&player, &k.controller),
            field(&player, &k.health),
            field(&player, &k.ladder),
        ) else {
            return;
        };
        let plain = match (player.get_script(), controller.get_script()) {
            (Some(a), Some(b)) => *self
                .plain
                .entry((a.instance_id(), b.instance_id()))
                .or_insert_with(|| {
                    crate::roster_hooks::accepts(&self.is_plain, &player, crate::roster_hooks::fill)
                }),
            _ => false,
        };
        self.rows[i] = Some(Enrolled {
            player,
            plain,
            controller,
            health,
            ladder,
        });
    }

    /// The movement command of a player whose keys are idle (`_keys_idle`); `None` when its input has to run.
    fn idle_command(&self, player: &Gd<Object>, pair: &Variant) -> Option<Gd<Object>> {
        let pair = pair.try_to::<AnyArray>().ok()?;
        // A netted row carries its view lag and base after the two commands.
        if pair.len() < 2 {
            return None;
        }
        let fire = object(&pair, 1)?;
        let held = field::<i64>(&fire, &self.k.buttons)? & self.keys;
        let rests = if held == 0 {
            field::<bool>(player, &self.k.input_idle)?
        } else {
            field::<i64>(player, &self.k.input_held)? == held
        };
        if !rests {
            return None;
        }
        object(&pair, 0)
    }

    /// `pre_head` of row `i`, native for a plain player and in its script for any other.
    fn head(&mut self, i: usize, mut command: Gd<Object>, tick: i64) {
        let Some(r) = &mut self.rows[i] else {
            return;
        };
        let k = &self.k;
        let start = if r.plain {
            read_start(k, r, &command)
        } else {
            None
        };
        let Some(s) = start else {
            let short = PackedFloat64Array::from(&[0.0; pre::HEAD][..]).to_variant();
            let args = [
                tick.to_variant(),
                command.to_variant(),
                short.clone(),
                0_i64.to_variant(),
            ];
            r.player.call(&k.pre_head, &args);
            let (Ok(short), Some(state), Some(command)) = (
                short.try_to::<PackedFloat64Array>(),
                field(&r.controller, &k.state),
                field(&r.controller, &k.current_command),
            ) else {
                return;
            };
            let mut head = [0.0; pre::HEAD];
            head.copy_from_slice(&short.as_slice()[..pre::HEAD]);
            self.heads.push(Head {
                row: i,
                own: true,
                state,
                command,
                head,
            });
            return;
        };
        let p = &mut r.player;
        put(p, &k._tick_start, s.position);
        put(p, &k._yaw_before_tick, s.yaw);
        put(p, &k._position_two_back, s.back);
        put(&mut r.ladder, &k.now, tick);
        put(p, &k._hull_tick, tick);
        let id = s.tunables.instance_id();
        let known = self.limits.iter().find(|(t, _)| *t == id).map(|(_, l)| *l);
        let limits = known.unwrap_or_else(|| {
            let of = |name| field(&s.tunables, name).unwrap_or(0.0);
            let l = (of(&k.pitch_min), of(&k.pitch_max));
            self.limits.push((id, l));
            l
        });
        let stock = command.get_script().map(|c| c.instance_id()) == self.command_script;
        if !stock || !clean(k, &mut command, limits) {
            command.call(&k.sanitise, &[limits.0.to_variant(), limits.1.to_variant()]);
        }
        if let Some(mut style) = s.style {
            crate::fps_style::apply(&mut style, &mut command);
        }
        put(&mut r.controller, &k.current_command, command.clone());
        let mut head = s.head;
        head[pre::HEAD_BUTTONS] = field::<i64>(&command, &k.buttons).unwrap_or(0) as f64;
        self.heads.push(Head {
            row: i,
            own: false,
            state: s.state,
            command,
            head,
        });
    }
}

/// Everything a plain row's tick start reads; `None`, with nothing written, when a value is not what the stock scripts hold.
fn read_start(k: &Names, r: &Enrolled, command: &Gd<Object>) -> Option<Start> {
    let (p, c) = (&r.player, &r.controller);
    let state: Gd<Object> = field(c, &k.state)?;
    let place = |s: &Gd<Object>| {
        let f = field::<PackedFloat64Array>(s, &k._f)?;
        let f = f.as_slice();
        (f.len() > YAW as usize).then(|| {
            (
                Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32),
                f[YAW as usize],
            )
        })
    };
    let (position, yaw) = place(&state)?;
    let still = field::<i64>(c, &k.drive)? == REMOTE || field::<i64>(c, &k.tick_rate)? <= 0;
    let back = if still {
        position
    } else {
        place(&field(c, &k._previous_state)?)?.0
    };
    let wish: Vector2 = field(command, &k.r#move)?;
    // Compared as GDScript does: a NaN push counts as one, a negative zero does not.
    let v: Vector3 = field(c, &k._external_velocity)?;
    let pushed = v.x != 0.0 || v.y != 0.0 || v.z != 0.0;
    let mut head = [0.0; pre::HEAD];
    head[pre::HEAD_LAST] = field::<i64>(p, &k.body_last_tick)? as f64;
    head[pre::HEAD_EVERY] = field::<i64>(p, &k.body_every)? as f64;
    head[pre::HEAD_EXT_VEL] = f64::from(u8::from(pushed));
    head[pre::HEAD_MOVE_X] = f64::from(wish.x);
    head[pre::HEAD_MOVE_Y] = f64::from(wish.y);
    Some(Start {
        state,
        position,
        yaw,
        back,
        tunables: field(c, &k.tunables)?,
        style: c.get(&k.style).try_to().ok(),
        head,
    })
}

static COMMAND: Stock = Stock::new("gs_fps_command.gd", &["sanitise"]);

thread_local! {
    static NAMES: Names = Names::new();
}

/// [param command]'s own `sanitise` when its class has one, else the stock one without a script call.
#[cfg_attr(not(feature = "killview"), allow(dead_code))]
pub(crate) fn sanitise(command: &mut Gd<Object>, limits: (f64, f64)) {
    let stock = COMMAND.own(command) == 0;
    if !stock || !NAMES.with(|k| clean(k, command, limits)) {
        let args = [limits.0.to_variant(), limits.1.to_variant()];
        command.call("sanitise", &args);
    }
}

/// `GSFpsCommand.sanitise`, writing only what it changes; false, with nothing written, when a value has another type.
fn clean(k: &Names, c: &mut Gd<Object>, limits: (f64, f64)) -> bool {
    let (Some(m), Some(yaw), Some(pitch), Some(buttons)) = (
        field::<Vector2>(c, &k.r#move),
        field::<f64>(c, &k.yaw),
        field::<f64>(c, &k.pitch),
        field::<i64>(c, &k.buttons),
    ) else {
        return false;
    };
    let mut to = if m.x.is_finite() && m.y.is_finite() {
        m
    } else {
        Vector2::ZERO
    };
    let l = (to.x * to.x + to.y * to.y).sqrt();
    if 1.0 < l {
        to = Vector2::new(to.x / l, to.y / l);
    }
    if to.x.to_bits() != m.x.to_bits() || to.y.to_bits() != m.y.to_bits() {
        put(c, &k.r#move, to);
    }
    let turned = if yaw.is_finite() {
        wrapf(yaw, -180.0, 180.0)
    } else {
        0.0
    };
    if turned.to_bits() != yaw.to_bits() {
        put(c, &k.yaw, turned);
    }
    let tilt = match pitch {
        p if !p.is_finite() => 0.0,
        p if p < limits.0 => limits.0,
        p if p > limits.1 => limits.1,
        p => p,
    };
    if tilt.to_bits() != pitch.to_bits() {
        put(c, &k.pitch, tilt);
    }
    if buttons & BUTTONS != buttons {
        put(c, &k.buttons, buttons & BUTTONS);
    }
    true
}
