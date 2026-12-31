//! `GSSimFcWholeTurn`: the second half of a player's tick that `GSSimRosterTurn` and `GSSimRosterLeave` handed back
//! (`fc_game_players_call.gd`): the head, the weapon turn ordered, waited for or taken, the hull filed, what came of it.
//!
//! Every method borrows this object shared and holds nothing of the game across a call: a map volume, a meddling
//! statistic or an overriding hook may finish another player from inside one.

use super::demo_stats;
use super::gun_orders::GSSimFcGunOrders;
use super::posts::GSSimFcPosts;
use super::ride_watch::GSSimFcRideWatch;
use crate::fc_tick::probe::Probe;
use crate::hulls::GSSimHullWorld;
use crate::names::{held, names, read, write};
use crate::own_tick::{GSSimOwnTick, clock};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;

names!(Keys {
    // The game's.
    _tick,
    _players,
    _pc_ids,
    _head_ids,
    _batch_pairs,
    _pc_delta,
    _pc_fine,
    _pc_hull_world,
    _pc_shots,
    _pc_post_from,
    _motor_batch,
    _surf_after,
    surf_rides,
    watch,
    _native_tick,
    state_row,
    slot,
    forget_leave,
    demo_stats,
    _demo_gated,
    _posts,
    _rust_tick,
    guns,
    orders,
    // A player's.
    controller,
    state,
    position,
    health,
    alive,
    hull_slot,
    ctl_usec,
    rust_turn,
    _quiet_tick,
    tick_post_head,
    _post_tail,
    tick_weapons,
    // Theirs.
    after,
    after_reads,
    active,
    p_controller,
    pb_head,
    pb_postin,
    pl_sim,
    po_surf,
    po_hullw,
    po_out,
    pl_post,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Posts with nothing to do, posts in full and the shots they carried.
type Counts = [i64; 3];

/// One player's turn, as the game's loop holds it.
struct Turn<'a> {
    k: &'a Keys,
    game: Obj,
    own: Gd<GSSimOwnTick>,
    tick: i64,
    delta: f64,
    id: i64,
    player: Obj,
    state: Obj,
    motion: Variant,
    fire: Obj,
    row: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub(crate) struct GSSimFcWholeTurn;

#[godot_api]
impl GSSimFcWholeTurn {
    /// The rest of row [param at]'s tick after its controller. [param row] is its motor row or -1, [param told] the motor
    /// batch's answer, [param since] when the turn began, [param census] the weapon census while it counts. [param fast]:
    /// an empty outcome of an unprotected player only clears its record. Answers posts with nothing to do, in full, shots.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish(
        &self,
        game: Obj,
        own: Gd<GSSimOwnTick>,
        at: i64,
        row: i64,
        told: bool,
        since: i64,
        census: Option<Obj>,
        fast: bool,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFcWholeTurn.finish");
        KEYS.with(|k| {
            let done = Turn::new(k, game, own, at, row)
                .and_then(|mut t| t.finish(told, since, census, fast));
            answer(done)
        })
    }

    /// [method finish] from the tail on, for a player whose head ran in gs-sim and was then handed back.
    /// [param carried]: the head moved it.
    #[func]
    pub(crate) fn finish_headed(
        &self,
        game: Obj,
        own: Gd<GSSimOwnTick>,
        at: i64,
        row: i64,
        told: bool,
        carried: bool,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFcWholeTurn.finish_headed");
        KEYS.with(|k| {
            let done =
                Turn::new(k, game, own, at, row).and_then(|mut t| t.finish_headed(told, carried));
            answer(done)
        })
    }

    /// The rows whose players the play statistics read this tick.
    #[func]
    pub(crate) fn demo_readers(&self, game: Obj) -> PackedInt32Array {
        crate::calls::hit("GSSimFcWholeTurn.demo_readers");
        KEYS.with(|k| {
            let Some(mut stats) = held::<Object>(&game, &k.demo_stats) else {
                return PackedInt32Array::new();
            };
            let players = roster(&game, &k._pc_ids, k);
            let reads = players
                .iter()
                .enumerate()
                .filter(|(_, p)| p.as_ref().is_some_and(|p| reads(&mut stats, p, k)));
            reads.map(|(i, _)| i as i32).collect()
        })
    }

    /// The players the play statistics read this tick, or [param all], walk their whole turn.
    #[func]
    pub(crate) fn keep_whole(&self, game: Obj, all: bool) {
        crate::calls::hit("GSSimFcWholeTurn.keep_whole");
        KEYS.with(|k| {
            let mut stats = held::<Object>(&game, &k.demo_stats);
            for mut player in roster(&game, &k._head_ids, k).into_iter().flatten() {
                if all || stats.as_mut().is_some_and(|s| reads(s, &player, k)) {
                    write(&mut player, &k._quiet_tick, -1_i64);
                }
            }
        });
    }
}

fn answer(done: Option<Counts>) -> PackedInt64Array {
    let Some(counts) = done else {
        godot_error!(
            "GSSimFcWholeTurn: a player's tick lacks its commands, its state or its health"
        );
        return PackedInt64Array::from(&[0; 3]);
    };
    PackedInt64Array::from(&counts)
}

/// The players of the game's id list [param ids], in its order.
fn roster(game: &Obj, ids: &StringName, k: &Keys) -> Vec<Option<Obj>> {
    let (Ok(ids), Ok(players)) = (
        game.get(ids).try_to::<AnyArray>(),
        game.get(&k._players).try_to::<AnyDictionary>(),
    ) else {
        return Vec::new();
    };
    ids.iter_shared()
        .map(|id| players.get(&id).and_then(|p| p.try_to().ok()))
        .collect()
}

/// The statistics' own answer: a class derived from theirs may read bots too.
fn reads(stats: &mut Obj, player: &Obj, k: &Keys) -> bool {
    if demo_stats::stock(stats).is_some() {
        return demo_stats::reads(stats, player);
    }
    stats
        .call(&k.after_reads, &[player.to_variant()])
        .try_to_relaxed()
        .unwrap_or(true)
}

impl<'a> Turn<'a> {
    fn new(k: &'a Keys, game: Obj, own: Gd<GSSimOwnTick>, at: i64, row: i64) -> Option<Self> {
        let index = usize::try_from(at).ok()?;
        let id = game.get(&k._pc_ids).try_to::<AnyArray>().ok()?.get(index)?;
        let players = game.get(&k._players).try_to::<AnyDictionary>().ok()?;
        let player: Obj = players.get(&id)?.try_to().ok()?;
        let pairs = game.get(&k._batch_pairs).try_to::<AnyArray>().ok()?;
        let pair = pairs.get(index)?.try_to::<AnyArray>().ok()?;
        Some(Self {
            tick: read(&game, &k._tick),
            delta: read(&game, &k._pc_delta),
            id: id.try_to().ok()?,
            state: held(&held::<Object>(&player, &k.controller)?, &k.state)?,
            motion: pair.get(0)?,
            fire: pair.get(1)?.try_to().ok()?,
            k,
            game,
            own,
            player,
            row,
        })
    }

    fn finish(
        &mut self,
        told: bool,
        since: i64,
        census: Option<Obj>,
        fast: bool,
    ) -> Option<Counts> {
        let k = self.k;
        let fine = read::<bool>(&self.game, &k._pc_fine);
        let rested: Vector3 = read(&self.state, &k.position);
        self.own.bind().charge(
            &k.p_controller,
            since - read::<i64>(&self.player, &k.ctl_usec),
        );
        let head_from = clock();
        if read::<i64>(&self.player, &k._quiet_tick) == self.tick {
            // Answered as a quiet turn and walked whole after all.
            write(&mut self.player, &k._quiet_tick, -1_i64);
            self.forget_leave();
        }
        let waits = self.head();
        let head_to = self.lap(fine, &k.pb_head, head_from);
        let mut counts = [0; 3];
        let mut outcome = None;
        if read(&self.player, &k.rust_turn) {
            counts[0] += self.order()?;
        } else if !waits {
            if let Some(mut census) = census {
                census.call(&k.active, &[self.player.to_variant()]);
            }
            // A weapon tick that does more than idle can reach other players: the waiting idle ones tick first, in order.
            self.flush();
            outcome = self.weapon().try_to::<Obj>().ok();
        } else {
            let batch = held::<Object>(&self.game, &k._pc_post_from);
            self.posts()?.bind().queue(
                self.id,
                self.player.clone(),
                self.motion.clone(),
                batch,
                self.row,
            );
            self.lap(fine, &k.pb_postin, head_to);
            if census.is_some()
                && let Some(mut probe) = self.probe()
            {
                probe.count("wc_posted", 1.to_variant());
            }
        }
        let post_from = clock();
        if fine {
            self.own.bind().charge(&k.pl_sim, since);
        }
        if read(&self.game, &k._surf_after)
            && let Some(mut rides) = held::<Object>(&self.game, &k.surf_rides)
        {
            if let Some(watch) = held::<GSSimFcRideWatch>(&rides, &k.watch) {
                watch
                    .bind()
                    .turn(&mut rides, self.id, &self.player, &self.motion, self.tick);
            } else {
                // A ride source of its own, with nothing native to watch for it.
                let args = [
                    self.id.to_variant(),
                    self.player.to_variant(),
                    self.motion.clone(),
                    self.tick.to_variant(),
                ];
                rides.call(&k.after, &args);
            }
        }
        let part = self.lap(fine, &k.po_surf, post_from);
        let moved = read::<Vector3>(&self.state, &k.position) != rested;
        self.file(!told || moved, moved)?;
        let part = self.lap(fine, &k.po_hullw, part);
        self.demo();
        if let Some(outcome) = outcome {
            let posted = self.post(&outcome, fast)?;
            for (sum, n) in counts.iter_mut().zip(posted) {
                *sum += n;
            }
        }
        self.lap(fine, &k.po_out, part);
        if fine {
            self.own.bind().charge(&k.pl_post, post_from);
        }
        Some(counts)
    }

    fn finish_headed(&mut self, told: bool, carried: bool) -> Option<Counts> {
        let k = self.k;
        self.tail();
        let fast = if read(&self.player, &k.rust_turn) {
            self.order()?
        } else {
            0
        };
        self.file(!told || carried, carried)?;
        self.demo();
        Some([fast, 0, 0])
    }

    /// The player's quiet turn was walked whole after all, so his next is written whole.
    fn forget_leave(&self) {
        let k = self.k;
        let Some(tick) = held::<Object>(&self.game, &k._native_tick) else {
            return;
        };
        if let Some(mut state) = held::<Object>(&tick, &k.state)
            && let Some(row) = held::<Object>(&self.player, &k.state_row)
        {
            state.call(&k.forget_leave, &[row.get(&k.slot)]);
        }
    }

    /// The hit zones, the map's volumes and the tail; whether the weapon's tick may wait for the others'. A player
    /// whose script overrides a part of its tick has its own called.
    fn head(&mut self) -> bool {
        if !self.own.bind().stock(&self.player) {
            let args = [
                self.tick.to_variant(),
                self.delta.to_variant(),
                self.fire.to_variant(),
            ];
            return self
                .player
                .call(&self.k.tick_post_head, &args)
                .try_to_relaxed()
                .unwrap_or(false);
        }
        self.own
            .bind()
            .headed(&mut self.player, self.tick, self.delta);
        self.own
            .bind()
            .after(&mut self.player, self.tick, self.delta, &self.fire)
            .unwrap_or(false)
    }

    fn tail(&mut self) {
        if self.own.bind().stock(&self.player) {
            self.own
                .bind()
                .after(&mut self.player, self.tick, self.delta, &self.fire);
        } else {
            let args = [
                self.tick.to_variant(),
                self.delta.to_variant(),
                self.fire.to_variant(),
            ];
            self.player.call(&self.k._post_tail, &args);
        }
    }

    fn weapon(&mut self) -> Variant {
        if self.own.bind().stock(&self.player) {
            self.own
                .bind()
                .weapon_turn(&mut self.player, self.tick)
                .unwrap_or_default()
        } else {
            self.player
                .call(&self.k.tick_weapons, &[self.tick.to_variant()])
        }
    }

    /// GSSimWorld takes the weapon turn after the loop; 1 when an unprotected player's record went, 0 when it stays.
    fn order(&self) -> Option<i64> {
        let k = self.k;
        let guns = held::<Object>(&held::<Object>(&self.game, &k._rust_tick)?, &k.guns)?;
        held::<GSSimFcGunOrders>(&guns, &k.orders)?.bind().ordered(
            self.id,
            &self.player,
            &self.motion,
        );
        let free = self
            .posts()?
            .bind()
            .let_go(&self.game, self.id, &self.player);
        Some(i64::from(free))
    }

    /// The hulls of where the player ended, and the motor rows after it again when that is not where its motor left it.
    fn file(&mut self, place: bool, moved: bool) -> Option<()> {
        let k = self.k;
        let feet: Vector3 = read(&self.state, &k.position);
        let alive = read::<bool>(&held::<Object>(&self.player, &k.health)?, &k.alive);
        let slot: i64 = read(&self.player, &k.hull_slot);
        let (x, y, z) = (f64::from(feet.x), f64::from(feet.y), f64::from(feet.z));
        held::<GSSimHullWorld>(&self.game, &k._pc_hull_world)?
            .bind_mut()
            .turn(slot, x, y, z, place, !alive);
        if self.row >= 0 && (moved || !alive) {
            let mut batch = held::<Object>(&self.game, &k._motor_batch)?;
            crate::player_controller::batch_rows::moved_after(&mut batch, self.row);
        }
        Some(())
    }

    /// The play statistics' part. A meddler may hurt or move anyone: the waiting weapon ticks come first, as one by one.
    fn demo(&self) {
        let k = self.k;
        let Some(mut stats) = held::<Object>(&self.game, &k.demo_stats) else {
            return;
        };
        if !read::<bool>(&self.game, &k._demo_gated) || reads(&mut stats, &self.player, k) {
            self.flush();
        }
        if let Some(plays) = demo_stats::stock(&stats) {
            let (motion, fire) = (self.motion.clone(), self.fire.to_variant());
            plays
                .bind()
                .after(stats, self.id, self.player.clone(), motion, fire, self.tick);
            return;
        }
        let args = [
            self.id.to_variant(),
            self.player.to_variant(),
            self.motion.clone(),
            self.fire.to_variant(),
            self.tick.to_variant(),
        ];
        stats.call(&k.after, &args);
    }

    fn post(&self, outcome: &Obj, fast: bool) -> Option<Counts> {
        let shots = self.game.get(&self.k._pc_shots).try_to::<AnyArray>().ok()?;
        let posts = self.posts()?;
        let posted = posts.bind().routed(
            &self.game,
            self.id,
            &self.player,
            &self.motion,
            outcome,
            &shots,
            fast,
        );
        Some(posted)
    }

    fn posts(&self) -> Option<Gd<GSSimFcPosts>> {
        held(&self.game, &self.k._posts)
    }

    fn flush(&self) {
        // Counted before the call: the game's flush asks the same object.
        let waiting = self.posts().map_or(0, |p| p.bind().waiting());
        if waiting > 0 {
            let shots = self.game.get(&self.k._pc_shots);
            crate::fc_tick::driver::flush_posts(&self.game, shots);
        }
    }

    /// Charges [param section] since [param since] while the fine probe records; the clock now.
    fn lap(&self, fine: bool, section: &StringName, since: i64) -> i64 {
        if !fine {
            return 0;
        }
        self.probe()
            .map_or(0, |mut p| p.lap(&section.to_string(), since))
    }

    fn probe(&self) -> Option<Probe> {
        self.own.bind().probe.clone().map(Probe::new)
    }
}
