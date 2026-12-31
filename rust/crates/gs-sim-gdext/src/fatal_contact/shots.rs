//! `GSSimFcShots`: the bookkeeping of Fatal Contact's shots in [`GSSimWorld`](crate::world) (`fc_rust_shots.gd`): what each
//! order claims to have seen, which row of `fired` is which shot, whether the world may resolve the tick's shots at all, and
//! the spans it runs them in between the ones a script resolves. Raising a shot's hits stays GameSpice Combat's (`native`).
//!
//! Every method borrows this object shared: the world asks [`GSSimFcShots::shown`] and [`GSSimFcShots::standing`] from
//! inside a call this object made.

use super::rewind::GSSimFcRewind;
#[cfg(feature = "world")]
pub(crate) mod dispatch;
use crate::gs_combat::shot_rows::GSSimShotRows;
use crate::names::{held, names, read, write};
use crate::roster_guns::GSSimRosterGuns;
use crate::stock::Stock;
use crate::unlag::GSSimUnlagRing;
use godot::builtin::{AnyArray, AnyDictionary, VarDictionary};
use godot::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};

type Obj = Gd<Object>;

/// Floats per row of `GSSimWorld.fired`.
const FIRED: i64 = 44;
/// Where a command names its view lag and the tick it was measured from.
const COMMAND_LAG: usize = 2;
const COMMAND_BASE: usize = 3;
/// Where an order's row takes them.
const ORDER_BASE: usize = 8;
const ORDER_LAG: usize = 9;
/// No later shot of the script's.
const LAST: i64 = 1 << 40;
/// Standings kept: entity ids of the gone would grow the table for good.
const STANDINGS_KEPT: usize = 512;
/// Flags of [`GSSimRosterGuns::row_flags`].
const WRITTEN: i32 = 1;
const NO_ROW: i32 = 2;
const DEAD: i32 = 4;

/// The combat half's own two calls: a class that overrides one is asked.
static NATIVES: Stock = Stock::new("fc_native_combat.gd", &["raise", "run_span"]);
const RAISE: u32 = 1;
const RUN_SPAN: u32 = 2;

names!(Names {
    // The game.
    _players,
    _died_tick,
    _unlag_traded,
    _rewind,
    _unlag_native,
    unlag_rows,
    shot_debug,
    vehicles,
    sky_open,
    match_node,
    state,
    effects,
    manager,
    player_stack,
    spawns,
    protection,
    can_be_harmed,
    // GameSpice Combat's half.
    calm,
    world_passes_guard,
    ready,
    raise,
    resend_vitals,
    run_span,
    spans,
    _rows,
    // The world's.
    fired,
    clear_field,
    // A shot and its damage.
    shots,
    attacker,
    damages,
    context,
    victim,
    // Whose damage passes.
    rules,
    world_damage_ignores_protection,
    damage_dealt_scale,
    damage_taken_scale,
    is_invulnerable,
    remaining,
    // A player's motor row.
    controller,
    motor,
    batch_dirty,
    batch_slot,
    batch_slot_state,
    batch_slot_owner,
    slot_push,
    _f,
    position,
    velocity,
    batch_slot_position,
    batch_slot_velocity,
});

#[derive(Clone, Copy, PartialEq, Default)]
enum Mode {
    /// Offered, not looked at.
    Waiting,
    Native,
    #[default]
    Script,
}

/// Dealt and taken scales, untouchable, and the tick spawn protection ends.
type Standing = [f64; 4];

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcShots {
    k: Names,
    flags: Option<Gd<GSSimRosterGuns>>,
    /// `GSCombatNativeWorld`, and the world it drives.
    native: RefCell<Option<Obj>>,
    world: RefCell<Option<Obj>>,
    game: RefCell<Option<Obj>>,
    /// The script's own `{row: GSShot}`, which `native.ready` declares by type.
    by_row: RefCell<Variant>,
    /// Told a reason the first time it keeps a shot in script.
    say: RefCell<Option<Callable>>,
    warmup: Cell<i64>,
    tick: Cell<i64>,
    mode: Cell<Mode>,
    rows: RefCell<HashMap<InstanceId, i64>>,
    offered: RefCell<Vec<InstanceId>>,
    /// The end of the span each of the world's rows runs in.
    ends: RefCell<HashMap<i64, i64>>,
    /// Rows below this are run; the row the world handed back, or -1.
    until: Cell<i64>,
    #[init(val = Cell::new(-1))]
    stop: Cell<i64>,
    /// A script resolved a shot since the last span: the world has old vitals.
    owed: Cell<bool>,
    ran: Cell<bool>,
    bases: RefCell<HashMap<i64, i64>>,
    #[init(val = Cell::new(f64::INFINITY))]
    oldest_view: Cell<f64>,
    shown_to: RefCell<HashMap<i64, PackedFloat64Array>>,
    dead: RefCell<Vec<i64>>,
    kept: RefCell<BTreeMap<String, i64>>,
    scripted: Cell<i64>,
    rewound: Cell<i64>,
    stands: RefCell<HashMap<i64, Standing>>,
    keeps_stands: Cell<bool>,
    /// Whose standing moved since it was last asked for, and whose may move without a word.
    moved: RefCell<HashSet<i64>>,
    open: RefCell<HashSet<i64>>,
}

fn number(row: &VarArray, at: usize) -> Option<f64> {
    let v = row.get(at)?;
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .ok()
}

fn object(v: Option<Variant>) -> Option<Obj> {
    v?.try_to().ok()
}

fn players(k: &Names, game: &Obj) -> Option<AnyDictionary> {
    game.get(&k._players).try_to().ok()
}

/// Writes the state a script changed into its motor row (`FcRustWeapons._push_state`). The row is the state now, so the
/// mark goes: a state left marked never told of a later write, and after a map change (a new motor, the row kept) the
/// snapshots and the rewind held the old place for good.
fn push_state(k: &Names, player: &Obj) -> Option<()> {
    let ctl: Obj = held(player, &k.controller)?;
    let mut state: Obj = held(&ctl, &k.state)?;
    let mut motor: Obj = held(&ctl, &k.motor)?;
    let slot: i64 = read(&motor, &k.batch_slot);
    let seated = slot >= 0 && held::<Object>(&motor, &k.batch_slot_state)? == state;
    if seated && read::<bool>(&state, &k.batch_dirty) {
        let mut owner: Obj = held(&motor, &k.batch_slot_owner)?;
        owner.call(&k.slot_push, &[slot.to_variant(), state.get(&k._f)]);
        write(&mut state, &k.batch_dirty, false);
        motor.set(&k.batch_slot_position, &state.get(&k.position));
        motor.set(&k.batch_slot_velocity, &state.get(&k.velocity));
    }
    Some(())
}

#[godot_api]
impl GSSimFcShots {
    /// [param by_row] is the caller's `Dictionary[int, GSShot]`, filled here; [param say] is told each new reason a shot
    /// stays in script; [param warmup] is `GSMatch.State.WARMUP`.
    #[func]
    fn setup(&mut self, by_row: Variant, say: Callable, warmup: i64) {
        crate::calls::hit("GSSimFcShots.setup");
        self.flags = Some(GSSimRosterGuns::new_gd());
        self.by_row.replace(by_row);
        self.say.replace(Some(say));
        self.warmup.set(warmup);
    }

    /// The world, and GameSpice Combat's half that raises what it did.
    #[func]
    fn open(&self, world: Obj, native: Obj) {
        crate::calls::hit("GSSimFcShots.open");
        self.world.replace(Some(world));
        self.native.replace(Some(native));
    }

    #[func]
    pub(crate) fn begin(&self, game: Obj, tick: i64) {
        crate::calls::hit("GSSimFcShots.begin");
        self.game.replace(Some(game));
        self.tick.set(tick);
    }

    /// Each order's claim: the tick its client measured from, and how far behind it drew the others. Returns [param rows]
    /// with both written.
    #[func]
    pub(crate) fn claims(
        &self,
        mut rows: PackedFloat64Array,
        stride: i64,
        commands: AnyDictionary,
        tick: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimFcShots.claims");
        let mut bases = self.bases.borrow_mut();
        bases.clear();
        self.shown_to.borrow_mut().clear();
        self.oldest_view.set(f64::INFINITY);
        if self.native.borrow().is_none() {
            return rows;
        }
        if self.ran.replace(false) {
            // The script flies the projectiles; the ones the world launched beside them are dropped.
            let world = self.world.borrow().clone();
            if let Some(mut world) = world {
                world.call(&self.k.clear_field, &[]);
            }
        }
        for row in rows
            .as_mut_slice()
            .chunks_exact_mut(stride.max(ORDER_LAG as i64 + 1) as usize)
        {
            let id = row[0] as i64;
            let pair = commands.get(id).and_then(|p| p.try_to::<VarArray>().ok());
            let Some(pair) = pair else { continue };
            let Some(lag) = number(&pair, COMMAND_LAG).filter(|lag| *lag >= 0.0) else {
                continue;
            };
            let base = match number(&pair, COMMAND_BASE).map(|b| b as i64) {
                Some(b) if b >= 0 => b.min(tick),
                _ => tick,
            };
            row[ORDER_BASE] = base as f64;
            row[ORDER_LAG] = lag;
            bases.insert(id, base);
            self.oldest_view
                .set(self.oldest_view.get().min(base as f64 - lag));
        }
        rows
    }

    /// The turns are taken: [param outcomes] and where in `fired` each came from ([param at]).
    #[func]
    pub(crate) fn fired(
        &self,
        outcomes: AnyDictionary,
        at: AnyDictionary,
        by_script: AnyDictionary,
    ) {
        crate::calls::hit("GSSimFcShots.fired");
        if self.native.borrow().is_none() {
            return;
        }
        let by_row = self.by_row.borrow().clone();
        for (id, start) in at.iter_shared() {
            if by_script.contains_key(&id) {
                continue;
            }
            let first = object(outcomes.get(&id))
                .and_then(|o| o.get(&self.k.shots).try_to::<AnyArray>().ok())
                .filter(|shots| !shots.is_empty())
                .map(|shots| shots.at(0));
            let (Some(first), Ok(start)) = (first, start.try_to::<i64>()) else {
                continue;
            };
            let Ok(shot) = first.try_to::<Obj>() else {
                continue;
            };
            let row = start / FIRED;
            by_row.call("set", &[row.to_variant(), first]);
            self.rows.borrow_mut().insert(shot.instance_id(), row);
        }
    }

    #[func]
    pub(crate) fn forget(&self) {
        crate::calls::hit("GSSimFcShots.forget");
        self.by_row.borrow().call("clear", &[]);
        self.rows.borrow_mut().clear();
        self.mode.set(Mode::Script);
    }

    /// Every outcome is posted: these are the tick's shots.
    #[func]
    pub(crate) fn offer(&self, shots: AnyArray) {
        crate::calls::hit("GSSimFcShots.offer");
        let ids: Vec<_> = shots
            .iter_shared()
            .filter_map(|s| s.try_to::<Obj>().ok())
            .map(|s| s.instance_id())
            .collect();
        self.mode.set(if ids.is_empty() {
            Mode::Script
        } else {
            Mode::Waiting
        });
        self.offered.replace(ids);
    }

    /// Who [param shooter] was shown where, for the world's lag compensation.
    #[func]
    fn shown(&self, shooter: i64, view_tick: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimFcShots.shown");
        let Some(mut game) = self.game.borrow().clone() else {
            return PackedFloat64Array::new();
        };
        let base = self
            .bases
            .borrow()
            .get(&shooter)
            .copied()
            .unwrap_or(self.tick.get());
        let k = &self.k;
        let rewind = held::<GSSimFcRewind>(&game, &k._rewind);
        let ring = held::<GSSimUnlagRing>(&game, &k._unlag_native);
        let rows: PackedFloat64Array = match (rewind, ring) {
            (Some(mut rewind), Some(ring)) => rewind
                .bind_mut()
                .rows_of(&mut game, Some(&ring), shooter, view_tick, base)
                .into(),
            // The first shot of a game: it makes both.
            _ => game
                .call(
                    &k.unlag_rows,
                    &[
                        shooter.to_variant(),
                        view_tick.to_variant(),
                        base.to_variant(),
                    ],
                )
                .try_to()
                .unwrap_or_default(),
        };
        self.shown_to.borrow_mut().insert(shooter, rows.clone());
        rows
    }

    /// What [method shown] last answered [param shooter] this tick, empty for a shot traced unrewound or in script.
    #[func]
    pub(crate) fn shown_to(&self, shooter: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimFcShots.shown_to");
        self.shown_to
            .borrow()
            .get(&shooter)
            .cloned()
            .unwrap_or_default()
    }

    /// Everybody's standing is asked for again; [param keeps] is whether what they are made of says when it moves.
    #[func]
    fn stand_anew(&self, keeps: bool) {
        crate::calls::hit("GSSimFcShots.stand_anew");
        self.stands.borrow_mut().clear();
        self.moved.borrow_mut().clear();
        self.open.borrow_mut().clear();
        self.keeps_stands.set(keeps);
    }

    /// [param id]'s scales, protection or loading changed.
    #[func]
    fn loading_changed(&self, id: i64, _loading: bool) {
        self.stand_moved(id);
    }

    #[func]
    fn guard_granted(&self, key: GString, _until: i64) {
        if let Ok(id) = key.to_string().parse::<i64>() {
            self.stand_moved(id);
        }
    }

    #[func]
    fn stand_moved(&self, id: i64) {
        crate::calls::hit("GSSimFcShots.stand_moved");
        self.stands.borrow_mut().remove(&id);
        self.moved.borrow_mut().insert(id);
    }

    /// GameSpice Combat's `standing_moved`: everybody else's row is the one [method standing] gave last.
    #[func]
    fn standings_moved(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimFcShots.standings_moved");
        let mut out = std::mem::take(&mut *self.moved.borrow_mut());
        out.extend(self.open.borrow_mut().drain());
        out.into_iter().collect()
    }

    /// What GameSpice Combat asks of a target on a tick with a shot: `[dealt scale, taken scale, untouchable, protected
    /// until]`. A row stands until something it is made of moves; one still under spawn protection, or loading, is worked
    /// out each time (protection can be dropped without a word).
    #[func]
    fn standing(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimFcShots.standing");
        let Some(mut game) = self.game.borrow().clone() else {
            return PackedFloat64Array::from(&[1.0, 1.0, 0.0, 0.0][..]);
        };
        let tick = self.tick.get() as f64;
        #[cfg(feature = "motor")]
        let harmable = crate::fc_tick::who::damage::harm(&mut game, id);
        #[cfg(not(feature = "motor"))]
        let harmable = game
            .call(&self.k.can_be_harmed, &[id.to_variant()])
            .booleanize();
        if !harmable {
            self.open.borrow_mut().insert(id);
        }
        if !harmable || !self.keeps_stands.get() {
            return PackedFloat64Array::from(&self.stand(&game, id, harmable)[..]);
        }
        let known = self.stands.borrow().get(&id).copied();
        match known {
            Some(row) if row[3] <= tick => return PackedFloat64Array::from(&row[..]),
            None if self.stands.borrow().len() >= STANDINGS_KEPT => {
                self.stands.borrow_mut().clear()
            }
            _ => {}
        }
        let row = self.stand(&game, id, true);
        if row[3] > tick {
            self.open.borrow_mut().insert(id);
        }
        self.stands.borrow_mut().insert(id, row);
        PackedFloat64Array::from(&row[..])
    }

    /// Shots a script resolved, and shots of the world's traced where their shooter saw the others.
    #[func]
    fn counts(&self) -> Vector2i {
        crate::calls::hit("GSSimFcShots.counts");
        Vector2i::new(self.scripted.get() as i32, self.rewound.get() as i32)
    }

    /// How often each reason kept a shot in script.
    #[func]
    fn kept(&self) -> VarDictionary {
        crate::calls::hit("GSSimFcShots.kept");
        let mut out = VarDictionary::new();
        for (why, n) in self.kept.borrow().iter() {
            out.set(why.as_str(), *n);
        }
        out
    }
}

impl GSSimFcShots {
    /// The game is about to resolve `shot`. True: the world did, and what it did has been raised.
    pub(crate) fn take(&self, shot: &Obj) -> bool {
        if self.mode.get() == Mode::Waiting {
            self.decide();
        }
        let native = self.native.borrow().clone();
        let (Mode::Native, Some(mut native)) = (self.mode.get(), native) else {
            self.scripted.set(self.scripted.get() + 1);
            return false;
        };
        let k = &self.k;
        let row = self.row_of(shot.instance_id());
        let Some(end) = self.ends.borrow().get(&row).copied() else {
            return self.hand_over();
        };
        if row >= self.until.get() && row != self.stop.get() {
            if self.owed.replace(false) {
                #[cfg(feature = "world")]
                dispatch::resend(&mut native);
                #[cfg(not(feature = "world"))]
                native.call(&k.resend_vitals, &[]);
            }
            self.run(&mut native, row, end);
        }
        if row == self.stop.get() {
            self.until.set(row + 1);
            self.stop.set(-1);
            self.keep("the world handed a shot back");
            return self.hand_over();
        }
        match held::<GSSimShotRows>(&native, &k._rows).filter(|_| NATIVES.own(&native) & RAISE == 0)
        {
            Some(rows) => rows.bind().raise(native.clone(), row, shot.clone()),
            None => {
                native.call(&k.raise, &[row.to_variant(), shot.to_variant()]);
            }
        }
        if self.bases.borrow().contains_key(&read(shot, &k.attacker)) {
            self.rewound.set(self.rewound.get() + 1);
        }
        if let (Ok(damages), Some(game)) = (
            shot.get(&k.damages).try_to::<AnyArray>(),
            &*self.game.borrow(),
        ) {
            for damage in damages.iter_shared().filter_map(|d| d.try_to::<Obj>().ok()) {
                let context = damage.get(&k.context).try_to::<AnyDictionary>();
                if context.is_ok_and(|c| c.contains_key("traded")) {
                    read::<VarDictionary>(game, &k._unlag_traded).set(&damage.get(&k.victim), true);
                }
            }
        }
        true
    }

    fn row_of(&self, shot: InstanceId) -> i64 {
        self.rows.borrow().get(&shot).copied().unwrap_or(-1)
    }

    fn hand_over(&self) -> bool {
        self.owed.set(true);
        self.scripted.set(self.scripted.get() + 1);
        false
    }

    fn keep(&self, why: &str) {
        let new = {
            let mut kept = self.kept.borrow_mut();
            let new = !kept.contains_key(why);
            *kept.entry(why.to_owned()).or_default() += 1;
            new
        };
        let say = self.say.borrow().clone();
        if let (true, Some(say)) = (new, say) {
            say.callv(&varray![&why.to_variant()]);
        }
    }

    fn decide(&self) {
        self.mode.set(Mode::Script);
        let native = self.native.borrow().clone();
        let world = self.world.borrow().clone();
        let game = self.game.borrow().clone();
        let (Some(mut native), Some(mut world), Some(game)) = (native, world, game) else {
            return;
        };
        let k = &self.k;
        let sky_open = held::<Object>(&game, &k.vehicles).is_some_and(|v| read(&v, &k.sky_open));
        let why = if read(&game, &k.shot_debug) {
            "sv_shot_debug is on".to_owned()
        } else if sky_open {
            "an aircraft is outside the sky box".to_owned()
        } else if self.rows.borrow().is_empty() {
            "every shot came from a script turn".to_owned()
        } else if !self.rows_current(&game) {
            "a player's motor ran in script: the world has no row to see them by".to_owned()
        } else if self.may_trade(&game) {
            "a rewound shot may trade with a player already dead".to_owned()
        } else {
            let calm = held::<Object>(&game, &k.match_node)
                .is_some_and(|m| read::<i64>(&m, &k.state) == self.warmup.get());
            write(&mut native, &k.calm, calm);
            let passes = self
                .guard(&game)
                .and_then(|g| held::<Object>(&g, &k.rules))
                .is_some_and(|r| read(&r, &k.world_damage_ignores_protection));
            write(&mut native, &k.world_passes_guard, passes);
            #[cfg(feature = "world")]
            let fired = world
                .clone()
                .try_cast::<crate::world::GSSimWorld>()
                .ok()
                .map_or_else(
                    || world.call(&k.fired, &[]),
                    |sim| sim.bind().fired().to_variant(),
                );
            #[cfg(not(feature = "world"))]
            let fired = world.call(&k.fired, &[]);
            let by_row = self.by_row.borrow().clone();
            #[cfg(feature = "world")]
            let refused = dispatch::ready(&mut native, &world, fired, by_row);
            #[cfg(not(feature = "world"))]
            let refused = native
                .call(&k.ready, &[fired, by_row])
                .stringify()
                .to_string();
            if refused.is_empty() {
                self.plan(&native)
            } else {
                refused
            }
        };
        if !why.is_empty() {
            self.keep(&why);
            return;
        }
        self.mode.set(Mode::Native);
        self.ran.set(true);
        self.until.set(0);
        self.stop.set(-1);
        self.owed.set(false);
    }

    /// Cuts the tick's shots into spans, from the last one back: the world runs up to a shot of the script's and waits for
    /// it, so who hurt whom first stays as it was. The reason it cannot, or "".
    fn plan(&self, native: &Obj) -> String {
        let k = &self.k;
        let Some(rows) = held::<GSSimShotRows>(native, &k._rows) else {
            return "gs-combat has no shot rows".to_owned();
        };
        let rows = rows.bind();
        let mut ends = HashMap::new();
        let (mut end, mut after, mut cut) = (LAST, LAST, false);
        for shot in self.offered.borrow().iter().rev() {
            let row = self.row_of(*shot);
            if row >= after {
                return "the shots come in another order than the world's".to_owned();
            }
            if row < 0 {
                self.keep("a script turn's own shot");
                end = after;
            } else if let Some(why) = rows.why(row) {
                self.keep(&why);
                after = row;
                end = row;
            } else {
                ends.insert(row, end);
                after = row;
                if rows.is_fresh(row) {
                    end = row;
                }
            }
            cut |= end != LAST;
        }
        self.ends.replace(ends);
        if cut && !read::<bool>(native, &k.spans) {
            return "this gs-sim cannot run shots in spans".to_owned();
        }
        String::new()
    }

    /// Runs `from` up to `end`, past rows that are no hitscan shot (a launched projectile).
    fn run(&self, native: &mut Obj, from: i64, end: i64) {
        // A span before this one may have written states.
        let game = self.game.borrow().clone();
        if let Some(game) = game {
            self.rows_current(&game);
        }
        let hitscan: HashSet<i64> = self.rows.borrow().values().copied().collect();
        let rows = held::<GSSimShotRows>(native, &self.k._rows)
            .filter(|_| NATIVES.own(native) & RUN_SPAN == 0);
        let world = self.world.borrow().clone();
        let spans: bool = read(native, &self.k.spans);
        let mut span = |from: i64| -> i64 {
            if let (Some(rows), Some(world)) = (&rows, &world) {
                return rows
                    .bind()
                    .run_span(native.clone(), world.clone(), from, end, spans);
            }
            native
                .call(&self.k.run_span, &[from.to_variant(), end.to_variant()])
                .try_to_relaxed()
                .unwrap_or(-1)
        };
        let mut stop = span(from);
        while stop >= 0 && !hitscan.contains(&stop) {
            stop = span(stop + 1);
        }
        self.stop.set(stop);
        self.until.set(if stop < 0 { end } else { stop });
    }

    /// The world traces players by their motor rows and does not see one whose row is behind its state: writes the rows a
    /// script changed. False: a living player has no row to write (a lag-compensated mover, run by the script motor).
    fn rows_current(&self, game: &Obj) -> bool {
        let mut dead = self.dead.borrow_mut();
        dead.clear();
        let (Some(flags), Some(players)) = (&self.flags, players(&self.k, game)) else {
            return false;
        };
        let flags = flags.bind();
        let mut all = true;
        for (id, player) in players.iter_shared() {
            let player = player.try_to::<Obj>().ok();
            let said = player
                .as_ref()
                .and_then(|p| flags.row_flags(p))
                .unwrap_or(WRITTEN | NO_ROW | DEAD);
            if said & NO_ROW != 0 {
                all = false;
            } else if let (true, Some(player)) = (said & WRITTEN != 0, &player) {
                push_state(&self.k, player);
            }
            if said & DEAD != 0 {
                dead.extend(id.try_to::<i64>());
            }
        }
        all
    }

    /// A shot that saw a player before they died still meets them (a trade). The world knows only its own kills, and a
    /// dead player's row is not kept up.
    fn may_trade(&self, game: &Obj) -> bool {
        let oldest = self.oldest_view.get();
        if oldest == f64::INFINITY {
            return false;
        }
        let died: VarDictionary = read(game, &self.k._died_tick);
        self.dead.borrow().iter().any(|id| {
            let tick = died.get(*id).and_then(|t| t.try_to::<i64>().ok());
            tick.unwrap_or(-1) as f64 >= oldest
        })
    }

    fn guard(&self, game: &Obj) -> Option<Obj> {
        let stack: Obj = held(game, &self.k.player_stack)?;
        held(&held::<Object>(&stack, &self.k.spawns)?, &self.k.protection)
    }

    /// `FcEffects.adjust_damage` as numbers.
    fn stand(&self, game: &Obj, id: i64, harmable: bool) -> Standing {
        let k = &self.k;
        let mut out = [1.0, 1.0, f64::from(u8::from(!harmable)), 0.0];
        let manager = held::<Object>(game, &k.effects).and_then(|e| held::<Object>(&e, &k.manager));
        if let Some(mut effects) = manager {
            #[cfg(feature = "motor")]
            {
                let (dealt, taken, invulnerable) =
                    crate::fc_tick::who::damage::scales(&mut effects, id);
                out[0] = dealt;
                out[1] = taken;
                if invulnerable {
                    out[2] = 1.;
                }
            }
            #[cfg(not(feature = "motor"))]
            {
                let id = [id.to_variant()];
                out[0] = effects
                    .call(&k.damage_dealt_scale, &id)
                    .try_to_relaxed()
                    .unwrap_or(1.0);
                out[1] = effects
                    .call(&k.damage_taken_scale, &id)
                    .try_to_relaxed()
                    .unwrap_or(1.0);
                if effects.call(&k.is_invulnerable, &id).booleanize() {
                    out[2] = 1.0;
                }
            }
        }
        if let Some(mut guard) = self.guard(game) {
            let tick = self.tick.get();
            let key = id.to_string();
            static GUARD: Stock = Stock::new("gs_spawn_protection.gd", &["remaining"]);
            let left = if GUARD.extends(&guard) && GUARD.own(&guard) == 0 {
                guard
                    .get("_until")
                    .to::<VarDictionary>()
                    .get(&key.to_variant())
                    .and_then(|v| v.try_to::<i64>().ok())
                    .map_or(0, |until| until - tick)
            } else {
                guard
                    .call(&k.remaining, &[key.to_variant(), tick.to_variant()])
                    .try_to_relaxed()
                    .unwrap_or(0)
            };
            if left > 0 {
                out[3] = (tick + left) as f64;
            }
        }
        out
    }
}
