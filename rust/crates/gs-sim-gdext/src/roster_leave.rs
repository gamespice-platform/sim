//! `GSSimRosterLeave`: what a run of settled and quiet turns leaves on its players, for one word per row (`leave_turns`).
//! Fatal Contact's `_span_left` and `settled_again` are the specification; a row it does not know goes back to them untouched.

use crate::parachute::Chute;
use crate::roster_tick::{field, is, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_players::leave::{COMMAND, COOL, FRESH, MOVED, QUIET, SPRINT, VIEW};
use std::collections::HashMap;

/// Bits of `gates`: hulls are fitted by the hull grid, and the map has mechanics that watch the bodies.
const HULLS: i64 = 1;
const MECHANICS: i64 = 2;
/// The state column of the yaw.
const YAW: usize = 12;
const LEAN: usize = 0;
const COOLED: usize = 1;
const QUIETS: usize = 2;
const UNPROTECTED: usize = 3;
const SPENT: usize = 4;
const FIRSTS: usize = 5;
const SPRINTS: usize = 6;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    // A player.
    controller, state_row, weapons, _command, health, hitboxes, _combat, player_id, rust_turn, ctl_usec, aiming,
    protected_view, _render, _settled_tick, _settled_at, _quiet_tick, _post_moved, _fit_k, _view_owed, _posture_tick,
    _cool_now, _idle_now, _late_behind_now, _muzzle, muzzle_position,
    _volumes_clear_tick, _tick_start, _aim_tick, global_position,
    // Its row, weapons and health.
    regen_at, owns_regen, hands_rev, _idle_rev, _idle_tick, _last_tick, invulnerable, invulnerable_until_tick,
    // A state and a command.
    state, _f, sprinting, slot, buttons, yaw, pitch,
    set_authoritative_origin, erase,
}

/// What a player holds from tick to tick, kept while its objects stay the same.
struct Enrolled {
    player: Gd<Object>,
    plain: bool,
    controller: Gd<Object>,
    row: Gd<Object>,
    weapons: Gd<Object>,
    command: Gd<Object>,
}

/// Everything a taken row reads, before anything is written.
struct Turn {
    word: i32,
    spent: i64,
    fire: Option<(i64, i64)>,
    view: Option<(f64, f64)>,
    /// A quiet row's: whether it sprints, whether it is protected, and the movement command.
    quiet: Option<(bool, bool, Variant)>,
    hands_rev: i64,
    /// The scale its hitboxes have to be fitted to.
    refit: Option<f64>,
    /// Whether its regeneration steps this tick.
    regen: bool,
    /// Where its body moves to, on a map whose mechanics watch the bodies.
    body: Option<Vector3>,
}

/// What a run's rows are read against.
struct Asks<'a> {
    tick: i64,
    fits: &'a [f64],
    gates: i64,
    /// Squared reach of [method GSSimRosterLeave.follow]; `None` leaves the rarer rows to script.
    reach: Option<f64>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterLeave {
    /// The player turn's zone fit: the crouched hitboxes follow the refit scale.
    fitter: crate::fatal_contact::player_turn::Turn,
    #[init(val = Names::new())]
    k: Names,
    chute: Chute,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    aim: i64,
    plain: HashMap<InstanceId, bool>,
    rows: Vec<Option<Enrolled>>,
    tally: [i64; 7],
    /// The tick length and squared reach of [method follow].
    follow: Option<(f64, f64)>,
    sprinters: VarArray,
    orders: Vec<f64>,
    order_ids: Vec<i64>,
    ordered: VarArray,
    moves: VarArray,
}

#[godot_api]
impl GSSimRosterLeave {
    /// [param is_plain] answers whether a player (asked once per script) leaves its settled turns as the stock one does;
    /// [param aim] is the weapon command's aim button.
    #[func]
    fn setup(&mut self, is_plain: Callable, aim: i64) {
        crate::calls::hit("GSSimRosterLeave.setup");
        self.is_plain = is_plain;
        self.aim = aim;
        self.plain.clear();
        self.rows.clear();
    }

    /// Also takes a first quiet turn, a due regeneration, a refit, a body mechanics watch and a settled sprint
    /// ([method sprinters]). [param delta]: the tick's length; [param slack]: how far a first turn may start from its feet.
    #[func]
    pub(crate) fn follow(&mut self, delta: f64, slack: f64) {
        crate::calls::hit("GSSimRosterLeave.follow");
        self.follow = Some((delta, slack * slack));
    }

    /// The players of the settled sprints left since the last call, whose spread the script still queues.
    #[func]
    fn sprinters(&mut self) -> VarArray {
        crate::calls::hit("GSSimRosterLeave.sprinters");
        std::mem::take(&mut self.sprinters)
    }

    /// Lets go of every player's objects.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimRosterLeave.clear");
        self.rows.clear();
        self.sprinters = VarArray::new();
        self.drop_orders();
    }

    /// Leaves the turns of roster rows [param from] + [param at] on, one of [param words] each, up to the first the script
    /// has to: that word's index, or -1 after the last. [param fits]: the settled pass's answers. [param gates]: 1 while
    /// hulls are fitted by the grid, 2 with map mechanics. [param at] 0 starts a run.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn take(
        &mut self,
        players: AnyDictionary,
        ids: AnyArray,
        pairs: AnyArray,
        words: PackedInt32Array,
        from: i64,
        at: i64,
        tick: i64,
        fits: PackedFloat64Array,
        gates: i64,
        anchors: Variant,
    ) -> i64 {
        crate::calls::hit("GSSimRosterLeave.take");
        if at == 0 {
            self.tally = [0; 7];
            self.sprinters = VarArray::new();
            self.drop_orders();
        }
        let from = from.max(0) as usize;
        if self.rows.len() < ids.len() {
            self.rows.resize_with(ids.len(), || None);
        }
        let asks = Asks {
            tick,
            fits: fits.as_slice(),
            gates,
            reach: self.follow.map(|f| f.1),
        };
        for (k, &word) in words.as_slice().iter().enumerate().skip(at.max(0) as usize) {
            let i = from + k;
            if i >= ids.len() || i >= pairs.len() {
                return k as i64;
            }
            let id = ids.at(i);
            self.enrol(i, players.get(&id));
            let turn = match &self.rows[i] {
                Some(r) if r.plain => read(&self.k, r, &pairs.at(i), word, &asks),
                _ => None,
            };
            let Some(turn) = turn else {
                return k as i64;
            };
            self.leave(i, &id, turn, tick, &anchors);
        }
        -1
    }

    /// Of the run so far: settled rows, those whose weapon cools, quiet rows, quiet rows without protection, the
    /// microseconds their controllers took, first quiet turns, and settled sprints.
    #[func]
    pub(crate) fn tallies(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimRosterLeave.tallies");
        PackedInt64Array::from(&self.tally[..])
    }

    /// The weapon turns ordered since the last call, as [rows of ten, ids, players, movement commands]; empty for none.
    #[func]
    pub(crate) fn orders(&mut self) -> VarArray {
        crate::calls::hit("GSSimRosterLeave.orders");
        if self.order_ids.is_empty() {
            return VarArray::new();
        }
        let out = varray![
            &PackedFloat64Array::from(&self.orders[..]),
            &PackedInt64Array::from(&self.order_ids[..]),
            &self.ordered,
            &self.moves,
        ];
        self.drop_orders();
        out
    }
}

impl GSSimRosterLeave {
    fn drop_orders(&mut self) {
        self.orders.clear();
        self.order_ids.clear();
        self.ordered = VarArray::new();
        self.moves = VarArray::new();
    }

    /// Takes the objects of the player in row `i`; the row is empty when it is no player.
    fn enrol(&mut self, i: usize, player: Option<Variant>) {
        let k = &self.k;
        if let (Some(p), Some(r)) = (&player, &self.rows[i])
            && is(p, r.player.instance_id_unchecked())
            && is(
                &r.player.get(&k.controller),
                r.controller.instance_id_unchecked(),
            )
            && is(&r.player.get(&k.state_row), r.row.instance_id_unchecked())
            && is(&r.player.get(&k.weapons), r.weapons.instance_id_unchecked())
            && is(
                &r.player.get(&k._command),
                r.command.instance_id_unchecked(),
            )
        {
            return;
        }
        self.rows[i] = None;
        let Some(player) = player.and_then(|p| p.try_to::<Gd<Object>>().ok()) else {
            return;
        };
        let (Some(controller), Some(row), Some(weapons), Some(command)) = (
            field(&player, &k.controller),
            field(&player, &k.state_row),
            field(&player, &k.weapons),
            field(&player, &k._command),
        ) else {
            return;
        };
        let plain = player.get_script().is_some_and(|s| {
            *self.plain.entry(s.instance_id()).or_insert_with(|| {
                self.is_plain
                    .call(&[player.to_variant()])
                    .try_to()
                    .unwrap_or(false)
            })
        });
        self.rows[i] = Some(Enrolled {
            player,
            plain,
            controller,
            row,
            weapons,
            command,
        });
    }

    /// Writes row `i`'s turn, in the script's order.
    fn leave(&mut self, i: usize, id: &Variant, t: Turn, tick: i64, anchors: &Variant) {
        let Some(r) = &mut self.rows[i] else {
            return;
        };
        let k = &self.k;
        let p = &mut r.player;
        let first = t.word & FRESH != 0;
        self.tally[SPENT] += t.spent;
        // A first turn is `quiet_turn`, which leaves the settled marks alone.
        if !first {
            put(p, &k._settled_tick, -1_i64);
        }
        put(p, &k._post_moved, false);
        if let Some(scale) = t.refit {
            self.fitter.fit(p, scale);
        }
        if let Some(at) = t.body {
            put(p, &k.global_position, at);
        }
        if let Some((slot, buttons)) = t.fire {
            let (slot, buttons) = self.chute.hands(p, &r.controller, slot, buttons);
            put(&mut r.command, &k.slot, slot);
            put(&mut r.command, &k.buttons, buttons);
            put(p, &k.aiming, buttons & self.aim != 0);
        }
        put(p, &k._view_owed, t.view.is_none());
        if let Some((yaw, pitch)) = t.view {
            put(&mut r.command, &k.yaw, yaw);
            put(&mut r.command, &k.pitch, pitch);
        }
        if t.regen {
            let delta = self.follow.map_or(0.0, |f| f.0);
            crate::fc_tick::asks::step_regen(&mut r.row, tick, delta);
        }
        put(p, &k._posture_tick, tick);
        let Some((sprints, protected, wish)) = t.quiet else {
            let cools = t.word & COOL != 0;
            put(p, &k._cool_now, cools);
            put(p, &k._idle_now, !cools);
            unprotect(k, p, id, anchors);
            if t.word & SPRINT != 0 {
                self.sprinters.push(&p.to_variant());
                self.tally[SPRINTS] += 1;
            } else {
                put(&mut r.weapons, &k._last_tick, tick);
                put(&mut r.row, &k._idle_rev, t.hands_rev);
                put(&mut r.row, &k._idle_tick, tick);
            }
            self.tally[LEAN] += 1;
            self.tally[COOLED] += i64::from(cools);
            return;
        };
        put(p, &k._quiet_tick, -1_i64);
        if first {
            self.tally[FIRSTS] += 1;
        } else {
            put(p, &k._idle_now, false);
            put(p, &k._cool_now, false);
        }
        put(p, &k._late_behind_now, 0_i64);
        let muzzle = p.call(&k.muzzle_position, &[]);
        p.set(&k._muzzle, &muzzle);
        if let Some(mut combat) = field::<Gd<Object>>(p, &k._combat) {
            combat.call(&k.set_authoritative_origin, &[p.get(&k.player_id), muzzle]);
        }
        let id_now = id.try_to::<i64>().unwrap_or(0);
        let held = |name| field::<i64>(&r.command, name).unwrap_or(0) as f64;
        let seen = |name| field::<f64>(&r.command, name).unwrap_or(0.0);
        self.orders.extend([
            id_now as f64,
            held(&k.buttons),
            held(&k.slot),
            f64::from(u8::from(sprints)),
            1.0,
            seen(&k.yaw),
            seen(&k.pitch),
            0.0,
            -1.0,
            -1.0,
        ]);
        self.order_ids.push(id_now);
        self.ordered.push(&p.to_variant());
        self.moves.push(&wish);
        if !protected {
            unprotect(k, p, id, anchors);
            self.tally[UNPROTECTED] += 1;
        }
        self.tally[QUIETS] += 1;
    }
}

/// `_post_unprotected` without its count. The setter tells a drawn body's gate, so it is skipped only where nothing draws.
fn unprotect(k: &Names, p: &mut Gd<Object>, id: &Variant, anchors: &Variant) {
    if !anchors.is_nil() {
        anchors.call(&k.erase, std::slice::from_ref(id));
    }
    if field::<bool>(p, &k.protected_view) != Some(false) || !p.get(&k._render).is_nil() {
        put(p, &k.protected_view, false);
    }
}

/// Whether a first quiet turn still stands on the feet it was answered for: `FcSettledPass.quiet`'s asks.
fn stands(
    k: &Names,
    r: &Enrolled,
    feet: Vector3,
    at: usize,
    asks: &Asks,
    reach: f64,
) -> Option<bool> {
    let p = &r.player;
    let told = asks.fits.get(at + 2..at + 5)?;
    let told = Vector3::new(told[0] as f32, told[1] as f32, told[2] as f32);
    let start: Vector3 = field(p, &k._tick_start)?;
    Some(
        told == feet
            && field::<i64>(p, &k._volumes_clear_tick)? == asks.tick
            && field::<i64>(p, &k._aim_tick)? != asks.tick
            && field::<bool>(&r.row, &k.owns_regen)?
            && f64::from(start.distance_squared_to(feet)) <= reach,
    )
}

/// What row `r`'s turn reads; `None` when the script has to leave it.
fn read(k: &Names, r: &Enrolled, pair: &Variant, word: i32, asks: &Asks) -> Option<Turn> {
    let (tick, gates) = (asks.tick, asks.gates);
    let quiet = word & QUIET != 0;
    let first = word & FRESH != 0;
    let regen = tick >= field::<i64>(&r.row, &k.regen_at)?;
    let watched = gates & MECHANICS != 0 && (first || word & MOVED != 0);
    if word < 0
        || (first && !quiet)
        || (asks.reach.is_none() && (first || regen || watched || word & SPRINT != 0))
    {
        return None;
    }
    let p = &r.player;
    let turns: bool = field(p, &k.rust_turn)?;
    if quiet && (!turns || field::<i64>(p, &k._quiet_tick)? != tick) {
        return None;
    }
    let at = usize::try_from(field::<i64>(p, &k._settled_at)?);
    let mut refit = None;
    if !p.get(&k.hitboxes).is_nil() {
        let scale = *asks.fits.get(at.ok()? + 1)?;
        if gates & HULLS == 0 || scale != field::<f64>(p, &k._fit_k)? {
            asks.reach?;
            refit = Some(scale);
        }
    }
    let told = word & COMMAND != 0 || turns;
    let pair = if told {
        Some(pair.try_to::<AnyArray>().ok().filter(|a| a.len() >= 2)?)
    } else {
        None
    };
    let fire = match &pair {
        Some(pair) => {
            let fire: Gd<Object> = pair.at(1).try_to().ok()?;
            Some((field(&fire, &k.slot)?, field(&fire, &k.buttons)?))
        }
        None => None,
    };
    let state: Option<Gd<Object>> = if quiet || watched || word & VIEW == 0 {
        Some(field(&r.controller, &k.state)?)
    } else {
        None
    };
    let mut body = None;
    if first || watched {
        let f: PackedFloat64Array = field(state.as_ref()?, &k._f)?;
        let f = f.as_slice().get(..3)?;
        let feet = Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32);
        if first && !stands(k, r, feet, at.ok()?, asks, asks.reach?)? {
            return None;
        }
        if watched && field::<Vector3>(p, &k.global_position)? != feet {
            body = Some(feet);
        }
    }
    let view = match &state {
        Some(s) if word & VIEW == 0 => {
            let f: PackedFloat64Array = field(s, &k._f)?;
            Some((*f.as_slice().get(YAW)?, field(s, &k.pitch)?))
        }
        _ => None,
    };
    let quiet = match (quiet, &state, &pair) {
        (true, Some(s), Some(pair)) => {
            let health: Gd<Object> = field(p, &k.health)?;
            let guarded = field::<bool>(&health, &k.invulnerable)?
                || tick <= field::<i64>(&health, &k.invulnerable_until_tick)?;
            Some((field(s, &k.sprinting)?, guarded, pair.at(0)))
        }
        _ => None,
    };
    Some(Turn {
        word,
        spent: field(p, &k.ctl_usec)?,
        fire,
        view,
        quiet,
        hands_rev: field(&r.row, &k.hands_rev)?,
        refit,
        regen,
        body,
    })
}
