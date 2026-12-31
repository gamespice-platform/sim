//! `GSSimRosterTurn`: the rest of a moving or fighting player's tick after its controller, when `GSSimWorld` takes its weapon
//! turn. Fatal Contact's `_finish_batched_player` with `tick_post_head` and `_order_turn` is the specification; a row that is
//! settled, quiet, near a volume, fallen out or not answered by the post-head pass goes back to them untouched; with
//! `take_headed` the last three run the script's head and only the rest here. A `run` told of the map's [`Near`] takes the
//! pushes, gravity and conveyors of a player near a volume itself, and stops only at a ladder, water or a pit; told of the
//! two modes as well (`modes`), only at a pit. Told how
//! resting bodies are fitted (`rests`), it also takes the turns of players whose body sits the tick out, and those of bodies
//! the post-head pass did not answer, from the player's state alone.

use crate::batch::GSSimMotorBatch;
use crate::hulls::GSSimHullWorld;
use crate::motor_places::{Ask, read_places};
use crate::parachute::Chute;
use crate::roster_tick::{AIR, GROUND, GSSimRosterTick, MODE, add, field, is, put};
use crate::roster_tick_end::Ended;
use crate::volumes::GSSimVolumes;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_motor::Vec3;
use gs_sim_motor::ladder::LadderTun;
use gs_sim_motor::places::Places;
use gs_sim_motor::swim::SwimTun;
use gs_sim_motor::tick::State;
use std::collections::HashMap;

/// Bits of `gates`: hulls are fitted by the hull grid, the map has mechanics, those act on their own, the players' rows
/// keep the regeneration, and a body already on its feet is not written.
const HULLS: i64 = 1;
const MECHANICS: i64 = 2;
const ACTS: i64 = 4;
const VITALS: i64 = 8;
const LEAN: i64 = 16;
/// Bits of the answer: the turn is taken, and it may have moved someone (`_post_moved`).
const TAKEN: i64 = 1;
const STIRRED: i64 = 2;
/// Bits of the same answer: the player's protection was let go.
const UNPROTECTED: i64 = 4;
/// Bits of `take_headed`'s answer: the script's own head ran, and the player does not stand where the motor left it.
const HEADED: i64 = 8;
const CARRIED: i64 = 16;
/// Floats per row of the post-head pass.
const HEAD: usize = 6;
/// The motor batch's word for a row whose move gs-sim's hull world was told of (`GSFpsMotorBatch.told`).
const TOLD: i64 = 3;
/// A roster row left out this tick (`GSFpsControllerBatch.ABSENT`).
const ABSENT: i64 = -1;
/// A row whose body sits this tick out: no motor tick, the rest of the turn is due (`GSFpsControllerBatch.NO_MOTOR`).
const NO_MOTOR: i64 = -2;
/// What `run` answers, by place.
const NEXT: usize = 0;
const WAITS: usize = 1;
const ENDED: usize = 2;
const PLACED: usize = 3;
const MOVED: usize = 4;
const TURNS: usize = 5;
const STIRS: usize = 6;
const LET_GO: usize = 7;
const SPENT: usize = 8;
/// The kinds of a map volume (`near_bits`).
const BRUSH: i64 = 1;
const LADDER: i64 = 2;
const WATER: i64 = 4;
const PIT: i64 = 8;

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
    controller, state_row, _command, health, hitboxes, _combat, player_id, rust_turn, aiming, protected_view, _render,
    _settled_tick, _quiet_tick, _head_tick, _head_row, _head_out, _volumes_clear_tick, _tick_start, _post_moved, _fit_k,
    _view_owed, _posture_tick, _late_behind_now, _muzzle, late_fire_aim, late_fire_behind, flag_one_hand, hull_slot,
    ladder, swim, mode_id, float_depth, wish, now, _jumped_off_tick, _fall_out_depth, flashlight_cfg, flashlight_ready, _flashlight_held, rust_lamp, rust_lamp_due, rust_lamp_press,
    rust_lamp_was, rust_lamp_alive, muzzle_position, global_position,
    _post_head,
    // Its row and health.
    regen_at, owns_regen, tick, alive, invulnerable, invulnerable_until_tick,
    // A state, a command and a volume list.
    state, position, sprinting, slot, buttons, yaw, pitch, volumes,
    set_authoritative_origin, erase,
    // A run's controllers and motor batch.
    ctl_usec, _external_velocity, _meta, _meta_len, runs, retakes, _native,
    // A motor near a volume.
    motor, tunables, radius, stand_height, gravity, reach, waist, batch_slot, batch_slot_position,
    batch_slot_velocity, stuck_ticks, _f,
    // A player answered without the post-head pass.
    crouch_fraction, crouch_height, batch_dirty, batch_slot_owner, batch_slot_state, batch_slot_body, batch_body,
    batch_slot_tun_for, batch_slot_tun_rev, batch_slot_tun_scale, batch_slot_tun_custom, batch_tun_custom, revision,
    max_speed_scale, body, collision_mask, pass_out_mask,
}

/// What a player holds from tick to tick, kept while its objects stay the same.
struct Enrolled {
    player: Gd<Object>,
    controller: Gd<Object>,
    state: Gd<Object>,
    row: Gd<Object>,
    health: Gd<Object>,
    command: Gd<Object>,
    plain: bool,
}

/// What stays the same over a tick's turns.
#[derive(Default)]
struct Frame {
    tick: i64,
    delta: f64,
    gates: i64,
    /// Feet further below this than the player's own depth have fallen out of the map.
    floor: f64,
    slack_sq: f64,
    lamp: i64,
}

/// The map's volumes, for a player they may reach.
struct Near {
    volumes: Gd<GSSimVolumes>,
    /// The stock ladder and swim scripts: a player with one of its own is the script's.
    ladder: Option<InstanceId>,
    swim: Option<InstanceId>,
    pit_body: f64,
    /// Added to every reach, and how far over a volume still counts as near it.
    slop: f64,
    top: f64,
}

/// A map's volumes with its ladders and water, and what a player's two modes must be for them to run here.
struct Modes {
    places: Places,
    ladder_id: i64,
    ladder_reach: f64,
    swim_id: i64,
    waist: f64,
    float_depth: f64,
}

/// How a resting body is fitted and found clear of the volumes ([`GSSimRosterTurn::rests`]).
#[derive(Clone, Copy)]
struct Rests {
    lift: f64,
    /// The most a player may reach to the side and up, and how far down a turn may end, for the prefilter's mark to hold.
    side: f64,
    up: f64,
    down: f64,
}

/// What the volumes made of a player, not written yet.
struct Moved {
    native: Gd<GSSimMotorBatch>,
    motor: Gd<Object>,
    slot: i64,
    state: State,
    ran_out: i64,
}

/// The motor batch that holds a player's row, with the player's collision and pass-out masks.
type Moves = (Gd<GSSimMotorBatch>, i64, i64);

/// What a turn reads before anything is written.
struct Turn {
    feet: Vector3,
    scale: Option<f64>,
    fire: (i64, i64),
    view: (f64, f64),
    /// The late fire aim was given, and is used up.
    late_aim: bool,
    late: i64,
    stirred: bool,
    /// The script fitted the hitboxes and ran the map's volumes: only what comes after them is written.
    headed: bool,
    /// The volumes moved the player from where the motor left it.
    carried: bool,
    lamp: Lamp,
    wish: Variant,
}

/// How the flashlight's key is taken: held alone, for gs-sim's lamp, or by the script.
#[derive(Clone, Copy, PartialEq)]
enum Lamp {
    Held,
    Rust,
    Script,
}

/// Whose turn [`GSSimRosterTurn::headed`] takes: a player whose body moved (and whether the motor batch answered that), or
/// one whose body sits the tick out.
#[derive(Clone, Copy)]
enum Body {
    Moved(bool),
    Rests,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterTurn {
    /// The player turn's zone fit: the crouched hitboxes follow the refit scale.
    fitter: crate::fatal_contact::player_turn::Turn,
    #[init(val = Names::new())]
    k: Names,
    chute: Chute,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    aim: i64,
    plain: HashMap<InstanceId, bool>,
    players: HashMap<i64, Enrolled>,
    now: Frame,
    near: Option<Near>,
    modes: Option<Modes>,
    rests: Option<Rests>,
    hulls: Option<Gd<GSSimHullWorld>>,
    anchors: Variant,
    orders: Vec<f64>,
    order_ids: Vec<i64>,
    ordered: VarArray,
    moves: VarArray,
    /// Turns refused by [`Why`]: by `take`, the rows a `run` stopped at, and the heads left to the player's own script.
    refused: [[i64; WHYS.len()]; 3],
}

#[godot_api]
impl GSSimRosterTurn {
    /// [param is_plain] answers whether a player (asked once per script) takes its turn as the stock one does; [param aim]
    /// and [param lamp] are the weapon command's aim and flashlight buttons; [param slack]: how far a turn may end from its
    /// start and still count as clear of the volumes.
    #[func]
    fn setup(&mut self, is_plain: Callable, aim: i64, lamp: i64, slack: f64) {
        crate::calls::hit("GSSimRosterTurn.setup");
        self.is_plain = is_plain;
        self.aim = aim;
        self.now.lamp = lamp;
        self.now.slack_sq = slack * slack;
        self.plain.clear();
        self.players.clear();
    }

    /// Lets go of every player's objects.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimRosterTurn.clear");
        self.players.clear();
        self.hulls = None;
        self.near = None;
        self.modes = None;
        self.anchors = Variant::nil();
        self.drop_orders();
    }

    /// Starts tick [param tick]. [param gates]: 1 while hulls are fitted by the grid, 2 with map mechanics, 4 while those act
    /// on their own, 8 while player rows keep the regeneration, 16 to leave a body that stands on its feet unwritten.
    /// [param floor]: the map's bottom, which feet below by more than the player's fall-out depth have left. [param hulls]: the hull world that files the cells alone.
    /// [param anchors]: the protection anchors by player id.
    #[func]
    pub(crate) fn begin(
        &mut self,
        tick: i64,
        delta: f64,
        gates: i64,
        floor: f64,
        hulls: Gd<GSSimHullWorld>,
        anchors: Variant,
    ) {
        crate::calls::hit("GSSimRosterTurn.begin");
        self.now = Frame {
            tick,
            delta,
            gates,
            floor,
            ..self.now
        };
        self.hulls = Some(hulls);
        self.anchors = anchors;
        self.drop_orders();
    }

    /// Lets [method run] take players near the map's volumes: [param volumes] with a kind bit each (1 pushes, gravity and
    /// conveyors, 2 ladders, 4 water, 8 teleports), the same map's [method GSSimMotorBatch.set_places] being on the motor
    /// batch. [param ladder] and [param swim]: the scripts of a player's two modes that this knows. [param pit_body]: the
    /// body height a teleport is tested with; [param slop]: added to every reach; [param top]: how far over a volume the
    /// feet still touch it. Null [param volumes]: each of them is the script's.
    #[func]
    pub(crate) fn places(
        &mut self,
        volumes: Option<Gd<GSSimVolumes>>,
        ladder: Option<Gd<Object>>,
        swim: Option<Gd<Object>>,
        pit_body: f64,
        slop: f64,
        top: f64,
    ) {
        crate::calls::hit("GSSimRosterTurn.places");
        self.near = volumes.map(|volumes| Near {
            volumes,
            ladder: ladder.map(|s| s.instance_id()),
            swim: swim.map(|s| s.instance_id()),
            pit_body,
            slop,
            top,
        });
    }

    /// Lets a player near a volume climb and swim here too: the map's volumes as [method GSSimMotorBatch.set_places] takes
    /// them, with its ladders and water as the tails of a stock player's two modes. A player whose modes have another id,
    /// reach, waist or float depth is the script's, and so is a teleport. Told once a map; empty tails take it back. False,
    /// with nothing kept, when either tail is empty or a row cannot be read.
    #[func]
    fn modes(
        &mut self,
        rules: PackedFloat64Array,
        pushes: PackedFloat64Array,
        gravities: PackedFloat64Array,
        conveyors: PackedFloat64Array,
        ladder: PackedFloat64Array,
        swim: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimRosterTurn.modes");
        self.modes = None;
        if ladder.is_empty() || swim.is_empty() {
            return false;
        }
        let none = PackedFloat64Array::new();
        let read = read_places(
            &rules, &pushes, &gravities, &conveyors, &none, &ladder, &swim,
        );
        self.modes = read.and_then(Modes::of);
        self.modes.is_some()
    }

    /// Lets [method run] and [method take_rest] take players whose body sits the tick out (no motor tick, no post-head row).
    /// [param lift]: added to the crouched height the hitboxes are fitted to, in metres; [param below] and [param above]: the
    /// reach the prefilter marks players clear of the volumes with.
    #[func]
    pub(crate) fn rests(&mut self, lift: f64, below: Vector3, above: Vector3) {
        crate::calls::hit("GSSimRosterTurn.rests");
        self.rests = Some(Rests {
            lift,
            side: f64::from(below.x.min(below.z).min(above.x.min(above.z))),
            up: below.y.into(),
            down: above.y.into(),
        });
    }

    /// Takes the turn of [param player], whose commands are [param pair]; [param told]: the motor batch answered its move.
    /// 0 changed nothing: the script walks the turn. Else 1, plus 2 when it may have moved someone, plus 4 when its
    /// protection was let go.
    #[func]
    fn take(&mut self, id: i64, player: Gd<Object>, pair: AnyArray, told: bool) -> i64 {
        crate::calls::hit("GSSimRosterTurn.take");
        self.enrol(id, player);
        let turn = match self.players.get(&id) {
            Some(r) if r.plain => due(&self.k, r, &pair, self.now.tick)
                .and_then(|()| clear(&self.k, r, self.now.tick))
                .and_then(|()| read(&self.k, r, &pair, &self.now, false)),
            _ => Err(Why::NotPlain),
        };
        match turn {
            Ok(turn) => self.turn(id, turn, told),
            Err(why) => {
                self.refused[0][why as usize] += 1;
                0
            }
        }
    }

    /// [method take] for a player the map's volumes may reach too: when only that stands in the way, the player's own
    /// `_post_head(tick, delta)` runs (hitboxes, the map's volumes, pits), and the rest of the turn is taken from where it
    /// left the player. Its bits plus 8 when that head ran, plus 16 when it moved the player from the motor's end. 8 or 24
    /// alone: the script owes the turn after its head. 16 without 8: the map's volumes moved it here, without that head. A refusal is counted as [method take]'s only when the turn is the script's.
    #[func(gd_self)]
    pub(crate) fn take_headed(
        this: Gd<Self>,
        id: i64,
        player: Gd<Object>,
        pair: AnyArray,
        told: bool,
    ) -> i64 {
        crate::calls::hit("GSSimRosterTurn.take_headed");
        Self::headed(this, id, player, &pair, Body::Moved(told))
    }

    /// [method take_headed] for a player whose body sits the tick out ([method rests] is told first).
    #[func(gd_self)]
    pub(crate) fn take_rest(this: Gd<Self>, id: i64, player: Gd<Object>, pair: AnyArray) -> i64 {
        crate::calls::hit("GSSimRosterTurn.take_rest");
        Self::headed(this, id, player, &pair, Body::Rests)
    }

    /// Turns left to the script since this object was made, by reason, as three dictionaries: [method take]'s refusals, the rows
    /// [method run] stopped at (each of which [method take] is then asked about), and the turns whose `_post_head` ran.
    #[func]
    fn refusals(&self) -> VarArray {
        crate::calls::hit("GSSimRosterTurn.refusals");
        let mut said = VarArray::new();
        for counts in &self.refused {
            let mut d = VarDictionary::new();
            for (name, n) in WHYS.iter().zip(counts).filter(|(_, n)| **n > 0) {
                d.set(*name, *n);
            }
            said.push(&d.to_variant());
        }
        said
    }

    /// Ends the controllers and takes the turns of the moving and fighting players from row [param from] on, one player
    /// after the other, until a row is the script's: marked in [param spans], without a motor tick (unless [method rests] was
    /// told and the body only sits the tick out), or not one [method take] or [method GSSimRosterTick.finish_rows] would take. [param roster]: the controller batch, whose rows [param ticks]
    /// holds; [param batch]: its motor batch; [param players] by the id in [param ids], [param pairs] their commands.
    /// Answers [the row it stopped at, 1 when that row's controller has ended and only its turn is left (2: and the hull
    /// world was told), controllers ended, nodes placed, nodes moved, turns taken, of those that may have moved someone,
    /// of those that let protection go, the turns' `ctl_usec`]. A first row not taken has nothing written.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run(
        &mut self,
        mut ticks: Gd<GSSimRosterTick>,
        roster: Gd<Object>,
        mut batch: Gd<Object>,
        mut events: Gd<Object>,
        from: i64,
        spans: PackedByteArray,
        players: AnyDictionary,
        ids: AnyArray,
        pairs: AnyArray,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRosterTurn.run");
        let mut said = [0i64; SPENT + 1];
        said[NEXT] = from;
        let ends = ticks.bind().ends(&roster, &batch);
        let meta: Option<PackedInt64Array> = field(&batch, &self.k._meta);
        let width: Option<i64> = field(&batch, &self.k._meta_len);
        let (Some(ends), Some(meta), Some(width)) = (ends, meta, width) else {
            return PackedInt64Array::from(&said[..]);
        };
        // A turn runs script, which may take the motor's answers back: the run ends there.
        let answers = |k: &Names, b: &Gd<Object>| (b.get(&k.runs), b.get(&k.retakes));
        let before = answers(&self.k, &batch);
        {
            let mut held = ticks.bind_mut();
            held.tuns.clear();
            held.recheck = false;
        }
        let tick = self.now.tick;
        let to = ends.len().min(ids.len()).min(pairs.len());
        let mut ended = Ended::default();
        let mut last = -1i64;
        let mut i = usize::try_from(from).unwrap_or(to);
        while i < to {
            let row = ends.row(i);
            if row == ABSENT {
                i += 1;
                continue;
            }
            let rests = row == NO_MOTOR && self.rests.is_some();
            if (row < 0 && !rests) || spans.as_slice().get(i).is_some_and(|&s| s != 0) {
                break;
            }
            let key = ids.at(i);
            let (Ok(id), Some(Ok(player)), Ok(pair)) = (
                key.try_to::<i64>(),
                players.get(&key).map(|p| p.try_to::<Gd<Object>>()),
                pairs.at(i).try_to::<AnyArray>(),
            ) else {
                break;
            };
            self.enrol(id, player);
            let k = &self.k;
            let Some(r) = self.players.get(&id).filter(|r| r.plain) else {
                self.refused[1][Why::NotPlain as usize] += 1;
                break;
            };
            if rests {
                let turn = match self.unasked(r, &pair, || current(k, r)) {
                    Ok(turn) => turn,
                    Err(why) => {
                        self.refused[1][why as usize] += 1;
                        break;
                    }
                };
                // It has no motor row: nothing of the batch is told of it, as `_finish_batched_player` tells nothing.
                said[SPENT] += field::<i64>(&r.player, &k.ctl_usec).unwrap_or(0);
                count(&mut said, self.turn(id, turn, false));
                i += 1;
                if answers(&self.k, &batch) != before {
                    last = -1;
                    break;
                }
                continue;
            }
            let still = field(&r.controller, &k._external_velocity) == Some(Vector3::ZERO);
            let ready = want(still, Why::Pushed)
                .and_then(|()| due(k, r, &pair, tick))
                .and_then(|()| match clear(k, r, tick) {
                    Err(Why::VolumesClear) if self.near.is_some() => Ok(()),
                    other => other,
                })
                .and_then(|()| {
                    let ended = ticks.bind_mut().end_row(i, &ends, tick, &mut ended);
                    want(ended, Why::End)
                });
            if let Err(why) = ready {
                self.refused[1][why as usize] += 1;
                break;
            }
            // The turn reads the node: a muzzle is asked of it.
            ended.place();
            last = row;
            let told = meta.as_slice().get(row as usize * width as usize) == Some(&TOLD);
            let turn = match self.moving(r, &pair, &batch, row, &meta, width) {
                Ok(turn) => turn,
                Err(why) => {
                    self.refused[1][why as usize] += 1;
                    said[WAITS] = 1 + i64::from(told);
                    break;
                }
            };
            said[SPENT] += field::<i64>(&r.player, &k.ctl_usec).unwrap_or(0);
            let carried = turn.carried;
            count(&mut said, self.turn(id, turn, told));
            i += 1;
            if carried {
                // The rows after it were answered against where it no longer stands.
                ticks.bind().applied(&mut batch, &ends, last);
                crate::player_controller::batch_rows::moved_after(&mut batch, row);
                last = -1;
                break;
            }
            if answers(&self.k, &batch) != before {
                last = -1;
                break;
            }
        }
        let ticks = ticks.bind();
        if last >= 0 {
            ticks.applied(&mut batch, &ends, last);
        }
        ticks.record(&mut events, &ended.told);
        said[NEXT] = i as i64;
        said[ENDED] = ended.told.len() as i64;
        said[PLACED] = i64::from(ended.placed);
        said[MOVED] = i64::from(ended.moved);
        PackedInt64Array::from(&said[..])
    }

    /// The weapon turns ordered since the last call, as [rows of ten, ids, players, movement commands]; empty for none.
    #[func]
    fn orders(&mut self) -> VarArray {
        crate::calls::hit("GSSimRosterTurn.orders");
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

impl GSSimRosterTurn {
    fn drop_orders(&mut self) {
        self.orders.clear();
        self.order_ids.clear();
        self.ordered = VarArray::new();
        self.moves = VarArray::new();
    }

    /// [`Self::take_headed`] and [`Self::take_rest`].
    fn headed(mut this: Gd<Self>, id: i64, player: Gd<Object>, pair: &AnyArray, body: Body) -> i64 {
        let told = matches!(body, Body::Moved(true));
        let (mut player, rested, tick, delta, head) = {
            let mut me = this.bind_mut();
            let me = &mut *me;
            me.enrol(id, player.clone());
            let (k, now) = (&me.k, &me.now);
            let asked = match (me.players.get(&id), body) {
                (Some(r), Body::Moved(_)) if r.plain => due(k, r, pair, now.tick).map(|()| r),
                (Some(r), Body::Rests) if r.plain => fit(k, r, pair, now.tick).map(|()| r),
                _ => Err(Why::NotPlain),
            };
            let refused = match asked {
                Ok(r) => {
                    let whole = match body {
                        Body::Moved(_) => {
                            clear(k, r, now.tick).and_then(|()| read(k, r, pair, now, false))
                        }
                        Body::Rests => Err(Why::HeadEnd),
                    };
                    let whole = match whole {
                        Err(why) if why.asks_again() && me.rests.is_some() => {
                            me.unasked(r, pair, || current(k, r))
                        }
                        whole => whole,
                    };
                    match (whole, field::<Vector3>(&r.state, &k.position)) {
                        (Ok(turn), _) => {
                            let carried = turn.carried;
                            return me.turn(id, turn, told) | if carried { CARRIED } else { 0 };
                        }
                        (Err(why), Some(at)) => {
                            me.refused[2][why as usize] += 1;
                            Ok(at)
                        }
                        (Err(why), None) => Err(why),
                    }
                }
                Err(why) => Err(why),
            };
            match refused {
                Ok(at) => (player, at, now.tick, now.delta, k._post_head.clone()),
                Err(why) => {
                    me.refused[0][why as usize] += 1;
                    return 0;
                }
            }
        };
        // Script of the map and the game: nothing of this object is held while it runs.
        player.call(&head, &[tick.to_variant(), delta.to_variant()]);
        let mut me = this.bind_mut();
        let me = &mut *me;
        me.enrol(id, player);
        let turn = match me.players.get(&id) {
            Some(r) => after_head(&me.k, r, pair, &me.now, rested),
            None => Err(Why::Field),
        };
        match turn {
            Ok(turn) => {
                let carried = turn.carried;
                me.turn(id, turn, told) | HEADED | if carried { CARRIED } else { 0 }
            }
            Err(why) => {
                me.refused[0][why as usize] += 1;
                let at = me
                    .players
                    .get(&id)
                    .and_then(|r| field::<Vector3>(&r.state, &me.k.position));
                HEADED | if at == Some(rested) { 0 } else { CARRIED }
            }
        }
    }

    /// Takes the objects of `player`; it has no row when one is missing.
    fn enrol(&mut self, id: i64, player: Gd<Object>) {
        let k = &self.k;
        if let Some(r) = self.players.get(&id)
            && player.instance_id() == r.player.instance_id_unchecked()
            && is(
                &r.player.get(&k.controller),
                r.controller.instance_id_unchecked(),
            )
            && is(&r.controller.get(&k.state), r.state.instance_id_unchecked())
            && is(&r.player.get(&k.state_row), r.row.instance_id_unchecked())
            && is(&r.player.get(&k.health), r.health.instance_id_unchecked())
            && is(
                &r.player.get(&k._command),
                r.command.instance_id_unchecked(),
            )
        {
            return;
        }
        self.players.remove(&id);
        let Some(controller) = field::<Gd<Object>>(&player, &k.controller) else {
            return;
        };
        let (Some(state), Some(row), Some(health), Some(command)) = (
            field(&controller, &k.state),
            field(&player, &k.state_row),
            field(&player, &k.health),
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
        self.players.insert(
            id,
            Enrolled {
                player,
                controller,
                state,
                row,
                health,
                command,
                plain,
            },
        );
    }

    /// The turn of player `r`, whose controller has ended: [`read`], with the map's volumes run on one near them.
    fn moving(
        &self,
        r: &Enrolled,
        pair: &AnyArray,
        batch: &Gd<Object>,
        row: i64,
        meta: &PackedInt64Array,
        width: i64,
    ) -> Result<Turn, Why> {
        let (k, now) = (&self.k, &self.now);
        let whole = clear(k, r, now.tick).and_then(|()| read(k, r, pair, now, false));
        let at = usize::try_from(row * width).map_err(|_| Why::Field)?;
        let masks = meta.as_slice().get(at..at + 3).ok_or(Why::Field)?;
        let moves = || {
            let native = field(batch, &k._native)?;
            (masks[0] == TOLD).then_some((native, masks[1], masks[2]))
        };
        let near = match (whole, &self.near) {
            // The pass has no answer for this end: the motor ran after it (a row ahead held the batch up), or again since.
            (Err(why), _) if why.unanswered() && self.rests.is_some() => {
                return self.unasked(r, pair, moves);
            }
            (Err(Why::VolumesClear | Why::HeadSkip | Why::Far), Some(near)) => near,
            (whole, _) => return whole,
        };
        let turn = match read(k, r, pair, now, true) {
            Err(why) if why.unanswered() && self.rests.is_some() => {
                return self.unasked(r, pair, moves);
            }
            turn => turn?,
        };
        let moved = near.visit(k, r, now, self.modes.as_ref(), moves, turn.feet)?;
        turn.moved(k, r, moved)
    }

    /// The turn of player `r` from its state alone: `_post_head` without a post-head row, for one whose body sits the tick out
    /// or for whom the pass answered something else. `moves` is asked when a push, gravity or conveyor may have it.
    fn unasked(
        &self,
        r: &Enrolled,
        pair: &AnyArray,
        moves: impl FnOnce() -> Option<Moves>,
    ) -> Result<Turn, Why> {
        let (k, now) = (&self.k, &self.now);
        let rests = self.rests.ok_or(Why::HeadTick)?;
        fit(k, r, pair, now.tick)?;
        let part = |o: &Gd<Object>, name| field::<Gd<Object>>(o, name).ok_or(Why::Field);
        let num = |o: &Gd<Object>, name| field::<f64>(o, name).ok_or(Why::Field);
        let feet: Vector3 = field(&r.state, &k.position).ok_or(Why::Field)?;
        let depth = num(&r.player, &k._fall_out_depth)?;
        want(f64::from(feet.y) >= now.floor - depth, Why::FellOut)?;
        let seen = clear(k, r, now.tick).and_then(|()| {
            // `_volumes_skip`: the mark holds for a player of the prefilter's reach who ends its turn near where it began.
            let tunables = part(&part(&r.controller, &k.motor)?, &k.tunables)?;
            let (ladder, swim) = (part(&r.player, &k.ladder)?, part(&r.player, &k.swim)?);
            let slack = now.slack_sq.sqrt();
            let side = num(&tunables, &k.radius)? + num(&ladder, &k.reach)? + slack;
            let up = num(&tunables, &k.stand_height)?.max(num(&swim, &k.waist)?) + slack;
            let start: Vector3 = field(&r.player, &k._tick_start).ok_or(Why::Field)?;
            let far = f64::from(start.distance_squared_to(feet)) > now.slack_sq;
            let within = side <= rests.side && up <= rests.up && slack <= rests.down;
            want(!far && within, Why::Far)
        });
        let near = match (seen, &self.near) {
            (Err(Why::VolumesClear | Why::Far), Some(near)) => Some(near),
            (seen, _) => {
                seen?;
                None
            }
        };
        let tunables = part(&r.controller, &k.tunables)?;
        let crouched = num(&tunables, &k.crouch_height)? + rests.lift;
        let ratio = (crouched / num(&tunables, &k.stand_height)?.max(0.01)).clamp(0.0, 1.0);
        let crouch = num(&r.state, &k.crouch_fraction)?.clamp(0.0, 1.0);
        let scale = 1.0 + (ratio - 1.0) * crouch;
        let turn = turn_of(k, r, pair, now, Some(scale), feet).ok_or(Why::Field)?;
        let moved = match near {
            Some(near) => near.visit(k, r, now, self.modes.as_ref(), moves, feet)?,
            None => None,
        };
        turn.moved(k, r, moved)
    }

    /// Writes player `id`'s turn, in the script's order.
    fn turn(&mut self, id: i64, t: Turn, told: bool) -> i64 {
        let Some(r) = self.players.get_mut(&id) else {
            return 0;
        };
        let (k, now) = (&self.k, &self.now);
        let p = &mut r.player;
        put(p, &k._head_tick, -1_i64);
        if !t.headed {
            put(p, &k._post_moved, t.stirred);
        }
        if let Some(scale) = t.scale {
            self.fitter.fit(p, scale);
        }
        if !t.headed
            && now.gates & MECHANICS != 0
            && (now.gates & LEAN == 0 || field(p, &k.global_position) != Some(t.feet))
        {
            put(p, &k.global_position, t.feet);
        }
        let (slot, buttons) = self.chute.hands(p, &r.controller, t.fire.0, t.fire.1);
        put(&mut r.command, &k.slot, slot);
        put(&mut r.command, &k.buttons, buttons);
        put(&mut r.command, &k.yaw, t.view.0);
        put(&mut r.command, &k.pitch, t.view.1);
        put(p, &k._view_owed, false);
        if t.late_aim {
            put(p, &k.late_fire_aim, Vector2::new(f32::NAN, 0.0));
        }
        put(p, &k._late_behind_now, t.late);
        if t.late != 0 {
            put(p, &k.late_fire_behind, 0_i64);
        }
        put(p, &k.aiming, buttons & self.aim != 0);
        light(k, p, t.lamp, buttons & now.lamp != 0, now.delta);
        if now.gates & VITALS != 0 && field(&r.row, &k.owns_regen) == Some(true) {
            if now.tick >= field::<i64>(&r.row, &k.regen_at).unwrap_or(0) {
                crate::fc_tick::asks::step_regen(&mut r.row, now.tick, now.delta);
            }
        } else {
            let args = [now.tick.to_variant(), now.delta.to_variant()];
            r.health.call(&k.tick, &args);
        }
        let muzzle = p.call(&k.muzzle_position, &[]);
        p.set(&k._muzzle, &muzzle);
        if let Some(mut combat) = field::<Gd<Object>>(p, &k._combat) {
            combat.call(&k.set_authoritative_origin, &[p.get(&k.player_id), muzzle]);
        }
        put(p, &k._posture_tick, now.tick);
        self.orders.extend([
            id as f64,
            buttons as f64,
            slot as f64,
            f64::from(u8::from(field(&r.state, &k.sprinting) == Some(true))),
            1.0,
            t.view.0,
            t.view.1,
            t.late as f64,
            -1.0,
            -1.0,
        ]);
        self.order_ids.push(id);
        self.ordered.push(&p.to_variant());
        self.moves.push(&t.wish);
        let mut said = TAKEN | if t.stirred { STIRRED } else { 0 };
        let protected = field::<bool>(&r.health, &k.invulnerable) == Some(true)
            || field::<i64>(&r.health, &k.invulnerable_until_tick).is_some_and(|t| now.tick <= t);
        if !protected {
            if !self.anchors.is_nil() {
                self.anchors.call(&k.erase, &[id.to_variant()]);
            }
            // The setter tells a drawn body's gate, so it is skipped only where nothing draws.
            if field::<bool>(p, &k.protected_view) != Some(false) || !p.get(&k._render).is_nil() {
                put(p, &k.protected_view, false);
            }
            said |= UNPROTECTED;
        }
        if let Some(hulls) = &mut self.hulls {
            let slot = field::<i64>(p, &k.hull_slot).unwrap_or(-1);
            let (x, y, z) = (t.feet.x, t.feet.y, t.feet.z);
            hulls.bind_mut().turn(
                slot,
                x.into(),
                y.into(),
                z.into(),
                !told || t.carried,
                false,
            );
        }
        said
    }
}

impl Modes {
    /// `None` without both modes on the players.
    fn of(places: Places) -> Option<Self> {
        let (ladder, swim) = (
            LadderTun::read(&places.ladder)?,
            SwimTun::read(&places.swim)?,
        );
        let (ladder_id, ladder_reach) = (ladder.mode_id, ladder.reach);
        let (swim_id, waist, float_depth) = (swim.mode_id, swim.waist, swim.float_depth);
        (ladder_id >= 0 && swim_id >= 0 && ladder_id != swim_id).then_some(Self {
            places,
            ladder_id,
            ladder_reach,
            swim_id,
            waist,
            float_depth,
        })
    }

    /// Whether a player's `ladder` and `swim` are the modes this was told of.
    fn fits(&self, k: &Names, ladder: &Gd<Object>, swim: &Gd<Object>) -> Option<bool> {
        Some(
            field::<i64>(ladder, &k.mode_id)? == self.ladder_id
                && field::<f64>(ladder, &k.reach)? == self.ladder_reach
                && field::<i64>(swim, &k.mode_id)? == self.swim_id
                && field::<f64>(swim, &k.waist)? == self.waist
                && field::<f64>(swim, &k.float_depth)? == self.float_depth,
        )
    }
}

impl Near {
    /// `_map_volumes_act` and the pit lookup on player `r` at `feet`: `None` when they leave it as it is, and a refusal, with
    /// nothing written, when a teleport has it, or without `modes` a ladder or water. `moves` is asked for a player that a
    /// volume may have; when it has none, that player is the script's.
    fn visit(
        &self,
        k: &Names,
        r: &Enrolled,
        now: &Frame,
        modes: Option<&Modes>,
        moves: impl FnOnce() -> Option<Moves>,
        feet: Vector3,
    ) -> Result<Option<Moved>, Why> {
        let f: PackedFloat64Array = field(&r.state, &k._f).ok_or(Why::Field)?;
        let mode = f.as_slice().get(MODE).map(|m| *m as i64);
        let climbs = modes.is_some_and(|m| mode == Some(m.ladder_id));
        let swims = modes.is_some_and(|m| mode == Some(m.swim_id));
        // Any other mode, flying too, has rules of its own at a volume.
        let known = climbs || swims || matches!(mode, Some(GROUND | AIR));
        want(known, Why::Mode)?;
        let part = |o: &Gd<Object>, name| field::<Gd<Object>>(o, name).ok_or(Why::Field);
        let num = |o: &Gd<Object>, name| field::<f64>(o, name).ok_or(Why::Field);
        let motor = part(&r.controller, &k.motor)?;
        let tunables = part(&motor, &k.tunables)?;
        let (ladder, swim) = (part(&r.player, &k.ladder)?, part(&r.player, &k.swim)?);
        let script = |o: &Gd<Object>| o.get_script().map(|s| s.instance_id());
        let stock = script(&ladder) == self.ladder && script(&swim) == self.swim;
        want(stock, Why::NotPlain)?;
        if let Some(m) = modes {
            want(m.fits(k, &ladder, &swim).ok_or(Why::Field)?, Why::NotPlain)?;
        }
        let (reach, waist) = (num(&ladder, &k.reach)?, num(&swim, &k.waist)?);
        let start: Vector3 = field(&r.player, &k._tick_start).ok_or(Why::Field)?;
        let depth = num(&r.player, &k._fall_out_depth)?;
        let side = (num(&tunables, &k.radius)? + reach.max(0.0) + self.slop) as f32;
        let tall = num(&tunables, &k.stand_height)?
            .max(waist)
            .max(self.pit_body);
        let below = Vector3::new(side, (tall + self.slop) as f32, side);
        let above = Vector3::new(side, self.top as f32, side);
        let volumes = self.volumes.bind();
        // The bits near a place, WATER only for a wet waist. Below zero (a place that is no number) has every bit.
        let held = |at: Vector3| {
            let mut bits = volumes.bits(at, below, above);
            want(modes.is_some() || bits & LADDER == 0, Why::Ladder)?;
            if bits & WATER != 0 {
                let middle = at + Vector3::UP * waist as f32;
                let wet = volumes.bits(middle, Vector3::ZERO, Vector3::ZERO) & WATER != 0;
                want(modes.is_some() || !wet, Why::Water)?;
                if !wet {
                    bits &= !WATER;
                }
            }
            if bits & PIT != 0 {
                let body = Vector3::new(0.0, (self.pit_body + self.slop) as f32, 0.0);
                let fell = volumes.bits(at, body, Vector3::ZERO) & PIT != 0;
                want(!fell, Why::Pit)?;
            }
            Ok(bits)
        };
        let bits = held(feet)? | volumes.bits(start, below, above) & BRUSH;
        // A climber is past both modes' `update`, a swimmer past its own.
        let asks = match (climbs, swims) {
            (true, _) => BRUSH,
            (_, true) => BRUSH | LADDER,
            _ => BRUSH | LADDER | WATER,
        };
        if bits & asks == 0 {
            return Ok(None);
        }
        let why = match bits & asks {
            b if b & BRUSH != 0 => Why::Brush,
            b if b & LADDER != 0 => Why::Ladder,
            _ => Why::Water,
        };
        want(now.gates & MECHANICS != 0, why)?;
        let (native, collision, pass_out) = moves().ok_or(why)?;
        let slot: i64 = field(&motor, &k.batch_slot).ok_or(Why::Field)?;
        let (wish, since_ladder) = match modes {
            Some(_) => {
                let at: i64 = field(&ladder, &k.now).ok_or(Why::Field)?;
                let off: i64 = field(&ladder, &k._jumped_off_tick).ok_or(Why::Field)?;
                (field(&ladder, &k.wish).ok_or(Why::Field)?, at - off)
            }
            None => (Vector3::ZERO, 0),
        };
        let ask = Ask {
            hulls: TOLD,
            collision,
            pass_out,
            wish: Vec3::new(wish.x, wish.y, wish.z),
            start: Some(Vec3::new(start.x, start.y, start.z)),
            since_ladder,
            delta: now.delta,
        };
        let gravity = num(&tunables, &k.gravity)?;
        let (out, state) = {
            let batch = native.bind();
            let places = modes.map_or(&batch.places, |m| &m.places);
            want(places.rules.gravity == gravity, why)?;
            batch.visit_of(places, slot, &ask).ok_or(why)?
        };
        if !out.changed && out.ran_out == 0 {
            return Ok(None);
        }
        let to = vector(state.position);
        if to != feet {
            held(to)?;
            want(f64::from(to.y) >= now.floor - depth, Why::FellOut)?;
        }
        Ok(Some(Moved {
            native,
            motor,
            slot,
            state,
            ran_out: out.ran_out,
        }))
    }
}

impl Turn {
    /// This turn once the volumes made `moved` of player `r`, which is written.
    fn moved(mut self, k: &Names, r: &Enrolled, moved: Option<Moved>) -> Result<Turn, Why> {
        let Some(moved) = moved else {
            return Ok(self);
        };
        let feet = vector(moved.state.position);
        moved.keep(k, r).ok_or(Why::Field)?;
        self.carried = feet != self.feet;
        self.feet = feet;
        Ok(self)
    }
}

/// The motor batch of player `r`, when its row there still holds the player's state, body and tunables (`batch_steady`, and
/// `_slot_for` of the batch's script); `None` leaves the player to the script.
fn current(k: &Names, r: &Enrolled) -> Option<Moves> {
    let motor: Gd<Object> = field(&r.controller, &k.motor)?;
    let tunables: Gd<Object> = field(&motor, &k.tunables)?;
    let same = |a: &StringName, b: &StringName| motor.get(a) == motor.get(b);
    let off = |o: &Gd<Object>, name| field::<bool>(o, name) == Some(false);
    let f: PackedFloat64Array = field(&r.state, &k._f)?;
    let c = f.as_slice().get(..6)?;
    let at = |i: usize| Vector3::new(c[i] as f32, c[i + 1] as f32, c[i + 2] as f32);
    let holds = field::<i64>(&motor, &k.batch_slot)? >= 0
        && off(&r.state, &k.batch_dirty)
        && off(&motor, &k.batch_slot_tun_custom)
        && off(&motor, &k.batch_tun_custom)
        && is(
            &motor.get(&k.batch_slot_state),
            r.state.instance_id_unchecked(),
        )
        && is(
            &motor.get(&k.batch_slot_tun_for),
            tunables.instance_id_unchecked(),
        )
        && motor.get(&k.batch_slot_tun_rev) == tunables.get(&k.revision)
        && same(&k.batch_slot_tun_scale, &k.max_speed_scale)
        && same(&k.batch_slot_body, &k.batch_body)
        && field::<Vector3>(&motor, &k.batch_slot_position)? == at(0)
        && field::<Vector3>(&motor, &k.batch_slot_velocity)? == at(3);
    if !holds {
        return None;
    }
    let body: Gd<Object> = field(&motor, &k.body)?;
    Some((
        field(&motor, &k.batch_slot_owner)?,
        field(&body, &k.collision_mask)?,
        field(&body, &k.pass_out_mask)?,
    ))
}

impl Moved {
    /// Writes it to the motor batch's row, and to the state and motor of player `r` as sent and answered.
    fn keep(mut self, k: &Names, r: &Enrolled) -> Option<()> {
        let mut state = r.state.clone();
        let mut f: PackedFloat64Array = field(&state, &k._f)?;
        let (position, velocity) = (vector(self.state.position), vector(self.state.velocity));
        let c = f.as_mut_slice();
        let now = [position, velocity].map(|v| [v.x, v.y, v.z]);
        for (c, v) in c.iter_mut().zip(now.as_flattened()) {
            *c = f64::from(*v);
        }
        c[MODE] = self.state.mode as f64;
        self.native.bind_mut().visit_keep(self.slot, &self.state);
        put(&mut state, &k._f, f);
        put(&mut self.motor, &k.batch_slot_position, position);
        put(&mut self.motor, &k.batch_slot_velocity, velocity);
        if self.ran_out != 0 {
            add(&mut self.motor, &k.stuck_ticks, self.ran_out);
        }
        Some(())
    }
}

fn vector(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// The flashlight switch for the key `pressed`.
fn light(k: &Names, p: &mut Gd<Object>, lamp: Lamp, pressed: bool, delta: f64) {
    if lamp == Lamp::Script {
        crate::fc_lamp::hands(p, pressed, delta);
        return;
    }
    let was = field::<bool>(p, &k._flashlight_held).unwrap_or(false);
    if was != pressed {
        put(p, &k._flashlight_held, pressed);
    }
    if lamp == Lamp::Rust {
        put(p, &k.rust_lamp_due, true);
        put(p, &k.rust_lamp_press, pressed);
        put(p, &k.rust_lamp_was, was);
        put(p, &k.rust_lamp_alive, true);
    }
}

/// Whether `owner` (a ladder or swim object) knows no volume.
fn dry(k: &Names, player: &Gd<Object>, owner: &StringName) -> Option<bool> {
    let owner: Gd<Object> = field(player, owner)?;
    let volumes: AnyArray = field(&owner, &k.volumes)?;
    Some(volumes.is_empty())
}

/// Why a turn was left to the script ([`GSSimRosterTurn::refusals`]).
#[derive(Clone, Copy)]
#[repr(usize)]
enum Why {
    NotPlain,
    Unarmed,
    HeadTick,
    VolumesClear,
    Settled,
    Quiet,
    OneHand,
    Dead,
    Pair,
    HeadRow,
    HeadRan,
    HeadSkip,
    HeadEnd,
    Far,
    FellOut,
    Field,
    Pushed,
    End,
    Mode,
    Ladder,
    Water,
    Pit,
    Brush,
}

const WHYS: [&str; 23] = [
    "not_plain",
    "unarmed",
    "head_tick",
    "volumes_clear",
    "settled",
    "quiet",
    "one_hand",
    "dead",
    "pair",
    "head_row",
    "head_ran",
    "head_skip",
    "head_end",
    "far",
    "fell_out",
    "field",
    "pushed",
    "end",
    "mode",
    "ladder",
    "water",
    "pit",
    "brush",
];

impl Why {
    /// Whether [`GSSimRosterTurn::unasked`] may still take the turn: only the post-head pass or the prefilter stood in the way.
    fn asks_again(self) -> bool {
        self.unanswered() || matches!(self, Why::VolumesClear | Why::HeadSkip | Why::Far)
    }

    /// Whether the post-head pass says nothing of where the motor left the player.
    fn unanswered(self) -> bool {
        matches!(self, Why::HeadRow | Why::HeadRan | Why::HeadEnd)
    }
}

/// Adds a taken turn's bits to what `run` answers.
fn count(said: &mut [i64; SPENT + 1], took: i64) {
    said[TURNS] += 1;
    said[STIRS] += i64::from(took & STIRRED != 0);
    said[LET_GO] += i64::from(took & UNPROTECTED != 0);
}

fn want(ok: bool, why: Why) -> Result<(), Why> {
    if ok { Ok(()) } else { Err(why) }
}

/// Whether the prefilter marked player `r` clear of the map's volumes for `tick`.
fn clear(k: &Names, r: &Enrolled, tick: i64) -> Result<(), Why> {
    let at = field::<i64>(&r.player, &k._volumes_clear_tick).ok_or(Why::Field)?;
    want(at == tick, Why::VolumesClear)
}

/// Whether player `r` is one of the moving and fighting players of `tick`, before its feet are looked at.
fn due(k: &Names, r: &Enrolled, pair: &AnyArray, tick: i64) -> Result<(), Why> {
    let head = field::<i64>(&r.player, &k._head_tick).ok_or(Why::Field)?;
    want(head == tick, Why::HeadTick)?;
    fit(k, r, pair, tick)
}

/// [`due`] for a player whose body may sit the tick out: it has no post-head row then.
fn fit(k: &Names, r: &Enrolled, pair: &AnyArray, tick: i64) -> Result<(), Why> {
    let p = &r.player;
    let at = |name| field::<i64>(p, name).ok_or(Why::Field);
    let is = |o, name| field::<bool>(o, name).ok_or(Why::Field);
    want(is(p, &k.rust_turn)?, Why::Unarmed)?;
    want(at(&k._settled_tick)? != tick, Why::Settled)?;
    want(at(&k._quiet_tick)? != tick, Why::Quiet)?;
    want(!is(p, &k.flag_one_hand)?, Why::OneHand)?;
    want(is(&r.health, &k.alive)?, Why::Dead)?;
    want(pair.len() >= 2, Why::Pair)
}

/// What the turn of player `r`, who is [`due`] and [`clear`], reads; why not when the script has to take it.
/// `near`: its volumes are looked at apart, so it need not be clear of them.
fn read(k: &Names, r: &Enrolled, pair: &AnyArray, now: &Frame, near: bool) -> Result<Turn, Why> {
    let p = &r.player;
    let out: PackedFloat64Array = field(p, &k._head_out).ok_or(Why::Field)?;
    let row = field::<i64>(p, &k._head_row).ok_or(Why::Field)?;
    let head = usize::try_from(row)
        .ok()
        .and_then(|b| out.as_slice().get(b * HEAD..(b + 1) * HEAD))
        .ok_or(Why::HeadRow)?;
    let feet: Vector3 = field(&r.state, &k.position).ok_or(Why::Field)?;
    let end = Vector3::new(head[3] as f32, head[4] as f32, head[5] as f32);
    let start: Vector3 = field(p, &k._tick_start).ok_or(Why::Field)?;
    let depth: f64 = field(p, &k._fall_out_depth).ok_or(Why::Field)?;
    want(head[0] == 1.0, Why::HeadRan)?;
    want(near || head[1] == 1.0, Why::HeadSkip)?;
    want(end == feet, Why::HeadEnd)?;
    let far = f64::from(start.distance_squared_to(feet)) > now.slack_sq;
    want(near || !far, Why::Far)?;
    want(f64::from(feet.y) >= now.floor - depth, Why::FellOut)?;
    let turn = turn_of(k, r, pair, now, Some(head[2]), feet);
    turn.ok_or(Why::Field)
}

/// [`read`] for a player whose own `_post_head` just ran, `rested` being where the motor left it.
fn after_head(
    k: &Names,
    r: &Enrolled,
    pair: &AnyArray,
    now: &Frame,
    rested: Vector3,
) -> Result<Turn, Why> {
    let is = |o, name| field::<bool>(o, name).ok_or(Why::Field);
    want(is(&r.player, &k.rust_turn)?, Why::Unarmed)?;
    want(!is(&r.player, &k.flag_one_hand)?, Why::OneHand)?;
    want(is(&r.health, &k.alive)?, Why::Dead)?;
    let feet: Vector3 = field(&r.state, &k.position).ok_or(Why::Field)?;
    let mut turn = turn_of(k, r, pair, now, None, feet).ok_or(Why::Field)?;
    turn.carried = feet != rested;
    Ok(turn)
}

/// The turn of a player at `feet`: clear of the volumes with its hitboxes at height scale `scale`, or `None` after its own
/// head. No turn when a field is missing.
fn turn_of(
    k: &Names,
    r: &Enrolled,
    pair: &AnyArray,
    now: &Frame,
    scale: Option<f64>,
    feet: Vector3,
) -> Option<Turn> {
    let p = &r.player;
    let headed = scale.is_none();
    let scale = match scale {
        Some(k_now)
            if !p.get(&k.hitboxes).is_nil()
                && (now.gates & HULLS == 0 || field::<f64>(p, &k._fit_k)? != k_now) =>
        {
            Some(k_now)
        }
        _ => None,
    };
    let stirred = if headed {
        field::<bool>(p, &k._post_moved)?
    } else {
        now.gates & MECHANICS != 0
            && (now.gates & ACTS != 0 || !dry(k, p, &k.ladder)? || !dry(k, p, &k.swim)?)
    };
    let fire: Gd<Object> = pair.at(1).try_to().ok()?;
    let late: Vector2 = field(p, &k.late_fire_aim)?;
    let late_aim = !late.x.is_nan();
    let view = if late_aim {
        (f64::from(late.x), f64::from(late.y))
    } else {
        (field(&r.state, &k.yaw)?, field(&r.state, &k.pitch)?)
    };
    let lamp = if p.get(&k.flashlight_cfg).is_nil() {
        Lamp::Held
    } else if field::<bool>(p, &k.flashlight_ready)? && field::<bool>(p, &k.rust_lamp)? {
        Lamp::Rust
    } else {
        Lamp::Script
    };
    Some(Turn {
        feet,
        scale,
        fire: (field(&fire, &k.slot)?, field(&fire, &k.buttons)?),
        view,
        late_aim,
        late: field(p, &k.late_fire_behind)?,
        stirred,
        headed,
        carried: false,
        lamp,
        wish: pair.at(0),
    })
}
