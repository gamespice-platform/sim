//! `GSSimFcPosts`: the end of Fatal Contact's weapon turns (`fc_game_idle.gd`). The idle players waiting on one posture
//! call, their rigs' idle step, and what each outcome does to its player: shots, spawn protection, the horde, the rockets.
//!
//! Every method borrows this object shared: ending a protection or launching a rocket runs script that may post again.

pub(crate) mod protection;

use crate::gs_weapon::idle_step;
use crate::names::{held, names, read, write};
use crate::own_tick::clock;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use std::cell::{Cell, RefCell};

type Obj = Gd<Object>;

/// Floats per waiting player: velocity x and z, mode, crouch, slide, wall run, sprinting, posture tick, last damage, tick rate.
const ROW: usize = 10;
/// Where the motor batch's answer holds the first six of those, crouch aside (the state's).
const MOTOR: [(usize, usize); 5] = [(0, 3), (1, 5), (2, 9), (4, 26), (5, 31)];
/// `GSFpsCommand.BUTTON_JUMP`; `spawn_protection_break`'s bits.
const JUMP: i64 = 1;
const BREAK_FIRE: i64 = 1;
const BREAK_MOVE: i64 = 2;
/// `FcGame.FEET_TO_METRES`.
const FEET_TO_METRES: f64 = 0.3048;

/// What a class derived from the game's own script may still replace; the bits of `Ctx::own`.
static GAME: Stock = Stock::new(
    "fc_game_idle.gd",
    &["_note_protected_action", "_post_outcome"],
);
const NOTE: u32 = 1;
const POST: u32 = 2;

names!(Keys {
    _tick, _protect_anchor, _note_protected_action, _post_outcome, _debug_fire, shot_debug,
    config, spawn_protection_break, spawn_protection_move_feet, spawn_protection_bubble, horde, projectiles,
    health, invulnerable, invulnerable_until_tick, last_damage_tick, protected_view, invulnerable_view, global_position,
    controller, state, position, sprinting,
    weapons, arsenal, tick_rate, _command, _posture_tick, _cool_now, _post_moved, tick_idle_row,
    _applied_row, _applied_at, _out, buttons, motion = "move", shots, spawns, run_rows, append_array, erase, set,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

struct Waiting {
    id: i64,
    player: Obj,
    motion: Variant,
}

/// One call's view of the game.
struct Ctx<'a> {
    game: Obj,
    tick: i64,
    fast: bool,
    debug: bool,
    own: u32,
    anchors: Option<AnyDictionary>,
    k: &'a Keys,
}

/// Outcomes posted: with nothing to do, in full, and the shots they carried.
#[derive(Default)]
struct Posted {
    fast: i64,
    full: i64,
    shots: i64,
}

/// The posture step of whichever object the game holds: the native server tick while it runs the players, else a
/// `GSSimPlayerPost` (the same answer either way).
fn posture_rows(native: Obj, input: PackedFloat64Array) -> PackedFloat64Array {
    let native = match native.try_cast::<crate::players::GSSimPlayerPost>() {
        Ok(post) => return post.bind().run_rows(input),
        Err(other) => other,
    };
    #[cfg(all(feature = "motor", feature = "players", feature = "events"))]
    if let Ok(mut tick) = native.try_cast::<crate::server_tick::GSSimServerTick>() {
        return tick.bind_mut().run_rows(input);
    }
    PackedFloat64Array::new()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub(crate) struct GSSimFcPosts {
    /// Off declines every rig, which then ticks itself: the reference a suite plays against.
    #[var]
    #[init(val = true)]
    lane: bool,
    /// Rigs the native step has ended since this object was made.
    stepped: Cell<i64>,
    waiting: RefCell<Vec<Waiting>>,
    input: RefCell<Vec<f64>>,
    declined: RefCell<Vec<Obj>>,
}

#[godot_api]
impl GSSimFcPosts {
    /// Tells [param horde] that player [param id] fired at [param origin].
    #[func]
    fn horde_hears(mut horde: Obj, id: i64, origin: Variant) {
        hear_shot(&mut horde, id, origin);
    }

    #[func]
    fn stepped(&self) -> i64 {
        self.stepped.get()
    }

    /// Players waiting for [`Self::flush`].
    #[func]
    pub(crate) fn waiting(&self) -> i64 {
        self.waiting.borrow().len() as i64
    }

    /// The players whose rigs the last flush could not step natively (the census names why).
    #[func]
    pub(crate) fn turned_down(&self) -> VarArray {
        self.declined
            .borrow()
            .iter()
            .map(|p| p.to_variant())
            .collect()
    }

    /// Queues `player`'s idle weapon tick. `row` is its row of the motor `batch`, or -1 to read its state.
    #[func]
    pub(crate) fn queue(
        &self,
        id: i64,
        player: Obj,
        motion: Variant,
        batch: Option<Obj>,
        row: i64,
    ) {
        crate::calls::hit("GSSimFcPosts.queue");
        KEYS.with(|k| {
            let at = input_row(&player, batch, row, k);
            self.input.borrow_mut().extend_from_slice(&at);
            self.waiting
                .borrow_mut()
                .push(Waiting { id, player, motion });
        });
    }

    /// Runs the queue: postures in one call of `native`, every rig's idle step, then the outcomes in roster order.
    /// Answers fast posts, full posts, shots, rigs, rigs declined, and the microseconds of postures, rigs and posts.
    #[func]
    pub(crate) fn flush(
        &self,
        game: Obj,
        native: Obj,
        shots: AnyArray,
        fast: bool,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFcPosts.flush");
        KEYS.with(|k| {
            let queue = self.waiting.take();
            let input = self.input.take();
            let began = clock();
            let rows = posture_rows(native, PackedFloat64Array::from(input.as_slice()));
            let rows = rows.as_slice();
            if rows.len() < queue.len() * ROW {
                godot_error!(
                    "GSSimFcPosts: {} posture floats for {} players",
                    rows.len(),
                    queue.len()
                );
                return PackedInt64Array::from(&[0; 8]);
            }
            let stepping = clock();
            let outs = self.step(&queue, rows, k);
            let posting = clock();
            let ctx = Ctx::new(game, fast, k);
            let mut posted = Posted::default();
            for (w, out) in queue.iter().zip(&outs) {
                if let Some(out) = out {
                    ctx.route(w.id, &w.player, &w.motion, out, &shots, &mut posted);
                }
            }
            let declined = self.declined.borrow().len() as i64;
            PackedInt64Array::from(&[
                posted.fast,
                posted.full,
                posted.shots,
                queue.len() as i64,
                declined,
                stepping - began,
                posting - stepping,
                clock() - posting,
            ])
        })
    }

    /// The outcomes of the tick's weapon turns, in order. Answers fast posts, full posts and shots.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn post_all(
        &self,
        game: Obj,
        ids: PackedInt64Array,
        players: AnyDictionary,
        moves: AnyArray,
        outcomes: AnyArray,
        shots: AnyArray,
        fast: bool,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFcPosts.post_all");
        KEYS.with(|k| {
            let ctx = Ctx::new(game, fast, k);
            let mut posted = Posted::default();
            for (i, &id) in ids.as_slice().iter().enumerate() {
                let player = players
                    .get(&id.to_variant())
                    .and_then(|p| p.try_to::<Obj>().ok());
                let out = outcomes.get(i).and_then(|o| o.try_to::<Obj>().ok());
                if let (Some(player), Some(out)) = (player, out) {
                    let motion = moves.get(i).unwrap_or_default();
                    ctx.route(id, &player, &motion, &out, &shots, &mut posted);
                }
            }
            posted.row()
        })
    }

    /// One outcome: the body of the game's `_post_outcome`, never the hook itself. Answers as [`Self::post_all`].
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn post(
        &self,
        game: Obj,
        id: i64,
        player: Obj,
        motion: Variant,
        outcome: Obj,
        shots: AnyArray,
        fast: bool,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFcPosts.post");
        KEYS.with(|k| {
            let mut posted = Posted::default();
            Ctx::new(game, fast, k).post(id, &player, &motion, &outcome, &shots, &mut posted);
            posted.row()
        })
    }

    /// The body of the game's `_note_protected_action`: what acting costs a protected player, and what is drawn of it.
    #[func]
    fn note(&self, game: Obj, id: i64, player: Obj, motion: Variant, fired: bool) {
        crate::calls::hit("GSSimFcPosts.note");
        KEYS.with(|k| Ctx::new(game, false, k).note(id, &player, &motion, fired));
    }

    /// An idle player with nothing to post: only its protection record goes.
    #[func]
    fn unprotected(&self, game: Obj, id: i64, player: Obj) {
        crate::calls::hit("GSSimFcPosts.unprotected");
        KEYS.with(|k| Ctx::new(game, true, k).clear(id, &player));
    }
}

impl GSSimFcPosts {
    /// One outcome by the game's `_post_outcome` when its class has its own (which counts for itself), else by
    /// [`Self::post`]'s body: fast posts, full posts and shots.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn routed(
        &self,
        game: &Obj,
        id: i64,
        player: &Obj,
        motion: &Variant,
        outcome: &Obj,
        shots: &AnyArray,
        fast: bool,
    ) -> [i64; 3] {
        KEYS.with(|k| {
            let mut posted = Posted::default();
            Ctx::new(game.clone(), fast, k).route(id, player, motion, outcome, shots, &mut posted);
            [posted.fast, posted.full, posted.shots]
        })
    }

    /// [`Self::unprotected`] for a player nothing protects at the game's tick; whether that was so.
    pub(crate) fn let_go(&self, game: &Obj, id: i64, player: &Obj) -> bool {
        KEYS.with(|k| {
            let ctx = Ctx::new(game.clone(), false, k);
            let free = !ctx.protected(player);
            if free {
                ctx.clear(id, player);
            }
            free
        })
    }

    /// Every rig's idle step, then the declined ones' own tick.
    fn step(&self, queue: &[Waiting], rows: &[f64], k: &Keys) -> Vec<Option<Obj>> {
        let mut outs: Vec<Option<Obj>> = queue
            .iter()
            .zip(rows.as_chunks::<ROW>().0.iter())
            .map(|(w, row)| {
                if !self.lane {
                    return None;
                }
                let rig = held::<Object>(&w.player, &k.weapons)?;
                let command = held::<Object>(&w.player, &k._command)?;
                let tick = read::<i64>(&w.player, &k._posture_tick);
                idle_step(
                    rig,
                    command,
                    tick,
                    read::<bool>(&w.player, &k._cool_now),
                    row,
                    true,
                )
            })
            .collect();
        let mut declined = Vec::new();
        for ((w, row), out) in queue
            .iter()
            .zip(rows.as_chunks::<ROW>().0.iter())
            .zip(&mut outs)
        {
            if out.is_some() {
                continue;
            }
            let args = [
                PackedFloat64Array::from(&row[..]).to_variant(),
                (row[ROW - 1] != 0.0).to_variant(),
            ];
            *out = w.player.clone().call(&k.tick_idle_row, &args).try_to().ok();
            declined.push(w.player.clone());
        }
        self.stepped
            .set(self.stepped.get() + (queue.len() - declined.len()) as i64);
        *self.declined.borrow_mut() = declined;
        outs
    }
}

impl Posted {
    fn row(&self) -> PackedInt64Array {
        PackedInt64Array::from(&[self.fast, self.full, self.shots])
    }
}

impl<'a> Ctx<'a> {
    fn new(game: Obj, fast: bool, k: &'a Keys) -> Self {
        Self {
            tick: read(&game, &k._tick),
            debug: read(&game, &k.shot_debug),
            own: GAME.own(&game),
            anchors: game.get(&k._protect_anchor).try_to().ok(),
            fast,
            game,
            k,
        }
    }

    /// The game's `_post_outcome` when its class has one of its own, else [`Self::post`].
    fn route(
        &self,
        id: i64,
        player: &Obj,
        motion: &Variant,
        out: &Obj,
        shots: &AnyArray,
        posted: &mut Posted,
    ) {
        if self.own & POST == 0 {
            return self.post(id, player, motion, out, shots, posted);
        }
        let args = [
            id.to_variant(),
            player.to_variant(),
            motion.clone(),
            out.to_variant(),
            shots.to_variant(),
        ];
        self.game.clone().call(&self.k._post_outcome, &args);
    }

    fn post(
        &self,
        id: i64,
        player: &Obj,
        motion: &Variant,
        out: &Obj,
        shots: &AnyArray,
        posted: &mut Posted,
    ) {
        let k = self.k;
        let fired = list(out, &k.shots);
        let count = fired.as_ref().map_or(0, |f| f.len());
        let launched = list(out, &k.spawns).is_some_and(|s| !s.is_empty());
        if self.fast && !self.debug && count == 0 && !launched && !self.protected(player) {
            self.clear(id, player);
            posted.fast += 1;
            return;
        }
        posted.full += 1;
        posted.shots += count as i64;
        let mut game = self.game.clone();
        if let Some(fired) = fired.filter(|f| !f.is_empty()) {
            shots
                .to_variant()
                .call(&k.append_array, &[fired.to_variant()]);
        }
        if self.debug {
            game.call(
                &k._debug_fire,
                &[id.to_variant(), player.to_variant(), out.to_variant()],
            );
        }
        if self.own & NOTE == 0 {
            self.note(id, player, motion, count > 0);
        } else {
            let args = [
                id.to_variant(),
                player.to_variant(),
                motion.clone(),
                (count > 0).to_variant(),
            ];
            game.call(&k._note_protected_action, &args);
        }
        if (count > 0 || launched)
            && let (Some(mut horde), Some(state)) =
                (held::<Object>(&game, &k.horde), state(player, k))
        {
            hear_shot(&mut horde, id, state.get(&k.position));
        }
        if launched && let Some(mut projectiles) = held::<Object>(&game, &k.projectiles) {
            crate::fc_tick::gun_turn::launches(&mut projectiles, out);
        }
    }

    fn note(&self, id: i64, player: &Obj, motion: &Variant, fired: bool) {
        let k = self.k;
        let mut p = player.clone();
        if !self.protected(player) {
            self.clear(id, player);
            write(&mut p, &k.invulnerable_view, false);
            return;
        }
        let Some(config) = held::<Object>(&self.game, &k.config) else {
            return;
        };
        let breaks = read::<i64>(&config, &k.spawn_protection_break);
        let feet = read::<f64>(&config, &k.spawn_protection_move_feet);
        let moved = motion.try_to::<Obj>().is_ok_and(|m| {
            read::<Vector2>(&m, &k.motion) != Vector2::ZERO
                || read::<i64>(&m, &k.buttons) & JUMP != 0
        });
        if (fired && breaks & BREAK_FIRE != 0) || (moved && breaks & BREAK_MOVE != 0) {
            self.end(id);
        } else if feet > 0.0 {
            // From where the protection started (the first protected tick), any direction.
            let here = read::<Vector3>(player, &k.global_position);
            let from = self
                .anchors
                .as_ref()
                .and_then(|a| a.get(&id.to_variant()))
                .and_then(|a| a.try_to::<Vector3>().ok());
            match from {
                None => {
                    if let Some(anchors) = &self.anchors {
                        anchors
                            .to_variant()
                            .call(&k.set, &[id.to_variant(), here.to_variant()]);
                    }
                }
                Some(from) if f64::from(from.distance_to(here)) > feet * FEET_TO_METRES => {
                    self.end(id)
                }
                Some(_) => {}
            }
        }
        // The spawn window only: `invulnerable` (the match-end hold, god mode) is no spawn.
        let until = held::<Object>(player, &k.health)
            .map_or(-1, |h| read::<i64>(&h, &k.invulnerable_until_tick));
        let bubble = read::<bool>(&config, &k.spawn_protection_bubble);
        write(&mut p, &k.protected_view, bubble && self.tick <= until);
        write(&mut p, &k.invulnerable_view, self.protected(player));
    }

    fn end(&self, id: i64) {
        protection::end(&self.game, id);
    }

    fn clear(&self, id: i64, player: &Obj) {
        if let Some(anchors) = self.anchors.as_ref().filter(|a| !a.is_empty()) {
            anchors.to_variant().call(&self.k.erase, &[id.to_variant()]);
        }
        write(&mut player.clone(), &self.k.protected_view, false);
    }

    /// `FcHealth.is_protected` at the game's tick.
    fn protected(&self, player: &Obj) -> bool {
        held::<Object>(player, &self.k.health).is_some_and(|h| {
            read::<bool>(&h, &self.k.invulnerable)
                || self.tick <= read::<i64>(&h, &self.k.invulnerable_until_tick)
        })
    }
}

fn list(of: &Obj, name: &StringName) -> Option<AnyArray> {
    of.get(name).try_to().ok()
}

fn state(player: &Obj, k: &Keys) -> Option<Obj> {
    held(&held::<Object>(player, &k.controller)?, &k.state)
}

/// What the posture call takes for one player: the motor batch's own answer unless something moved the state after it.
fn input_row(player: &Obj, batch: Option<Obj>, row: i64, k: &Keys) -> [f64; ROW] {
    let mut at = [0.0; ROW];
    if let Some(state) = state(player, k) {
        at[3] = crate::fps_state::read(&state, "crouch_fraction");
        at[6] = f64::from(read::<bool>(&state, &k.sprinting));
        let batch = batch.filter(|b| {
            row >= 0
                && read::<i64>(b, &k._applied_row) == row
                && !read::<bool>(player, &k._post_moved)
        });
        let answer = batch.and_then(|b| {
            let out = read::<PackedFloat64Array>(&b, &k._out);
            let from = usize::try_from(read::<i64>(&b, &k._applied_at)).ok()?;
            let out = out.as_slice().get(from..)?;
            let mut got = [0.0; MOTOR.len()];
            for (value, (_, col)) in got.iter_mut().zip(MOTOR) {
                *value = *out.get(col)?;
            }
            Some(got)
        });
        if let Some(got) = answer {
            for (value, (to, _)) in got.into_iter().zip(MOTOR) {
                at[to] = value;
            }
        } else {
            let v = crate::fps_state::read::<Vector3>(&state, "velocity");
            at[0] = f64::from(v.x);
            at[1] = f64::from(v.z);
            at[2] = crate::fps_state::read::<i64>(&state, "mode") as f64;
            at[4] = crate::fps_state::read(&state, "slide_time");
            at[5] = crate::fps_state::read(&state, "wall_run_time");
        }
    }
    at[7] = read::<i64>(player, &k._posture_tick) as f64;
    at[8] = held::<Object>(player, &k.health)
        .map_or(-1.0, |h| read::<i64>(&h, &k.last_damage_tick) as f64);
    at[9] =
        held::<Object>(player, &k.arsenal).map_or(0.0, |a| read::<i64>(&a, &k.tick_rate) as f64);
    at
}

fn hear_shot(horde: &mut Obj, id: i64, origin: Variant) {
    static HORDE: Stock = Stock::new("fc_horde.gd", &["note_fire"]);
    if !HORDE.extends(horde) || HORDE.own(horde) != 0 {
        horde.call("note_fire", vslice![id, origin]);
        return;
    }
    let Ok(mut spawner) = horde.get("spawner").try_to::<Obj>() else {
        return;
    };
    let Ok(mut sounds) = horde.get("sounds").try_to::<Obj>() else {
        return;
    };
    static SPAWNER: Stock = Stock::new("gs_npc_spawner.gd", &["now"]);
    let now = if SPAWNER.extends(&spawner) && SPAWNER.own(&spawner) == 0 {
        spawner.get("_now").to::<f64>()
    } else {
        spawner.call("now", &[]).to()
    };
    // `FcHorde.GUNFIRE_RADIUS`, metres.
    const HEARD: f64 = 32.0;
    let radius = HEARD;
    let owner = StringName::from(&id.to_string());
    #[cfg(feature = "npc_ai_world")]
    crate::npc_ai_world::sound(&mut sounds, 2, origin.to(), radius, now, 0.5, owner, -1.0);
    #[cfg(not(feature = "npc_ai_world"))]
    sounds.call("emit", vslice![2i64, origin, radius, now, 0.5, owner]);
}
