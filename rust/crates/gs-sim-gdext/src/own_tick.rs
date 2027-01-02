//! `GSSimOwnTick`: Fatal Contact's own-player tick (`FcPlayerNet._predict` and `FcPlayerSim.simulate_tick`), new and
//! replayed, as one call from gs-net's predictor: the weapon clocks a replay starts from, the tick's start and view, the
//! body tier, the movement command, the controller, the map's volumes, and everything up to the weapon in hand. What a
//! game may override (the volumes, the hands, the muzzle, the rig) is called by name, once a tick each. The server's
//! batched loop uses its parts.

use crate::fc_tick::probe::Probe;
use crate::hulls::GSSimHullWorld;
use crate::parachute::{Chute, GSSimParachute};
use crate::roster_tick::{add, field, put};
use crate::roster_walk;
use godot::classes::Time;
use godot::prelude::*;
use gs_sim_players::own_tick::{
    AIM, ATTACK, Body, CROUCH, LAMP, Ring, body, cook, hangs_in, head_room, restrict,
};
use gs_sim_players::pre::wish;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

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
    // The net behaviour.
    player, last_move, last_fire, net_replaying, _newest_simulated, _weapon_rollback,
    // The player.
    simulate_tick, tick_pre, body_delta, tick_post_head, tick_idle_row, tick_weapons,
    health, alive, controller, chute, chute_worn, update, weapons, arsenal, ladder, now, wish,
    _tick_start, _yaw_before_tick, _position_two_back, _hull_tick, solid_hulls_fn, player_id,
    body_last_tick, body_d, body_every, body_skipped,
    _command, _view_owed, late_fire_aim, _late_behind_now, late_fire_behind, rust_turn, flag_one_hand, nade_latch,
    aiming, state_row, owns_regen, regen_at, _muzzle, _combat,
    _posture_tick, _idle_now, _cool_now, idle_row_lane,
    fire_weapon, fire_settle_slack_ticks, _switch_seen_tick, _switch_seen_from,
    weapon_cooling_row, cooling_lane, lane_verify, lane_told, lane_misses,
    // The controller, its state and its commands.
    state, motor, body, hulls_fn, hull_world, set_hull_world, tunables, current_command, has_external_velocity,
    begin_replay, end_replay, _f, position, yaw, pitch, tick, mode, crouch_fraction,
    stand_height, crouch_height, radius, buttons, slot, sprinting, sprint_can_shoot,
    // The arsenal.
    def, id, deploy_ticks, holster_ticks, settle_in_hand,
    disabled, holds_fire, _charge_started, _slots, _current,
    _next_use_tick, _use_index, _held_ticks, _burst_left, _buffer_until, behaviour,
    charge_ticks, fire_mode, params, fuse_ticks,
    // The scripts.
    fine, enabled, thrown_slot,
    p_pre, p_controller, pt_command, pt_health, pt_muzzle, pt_lanes, ph_tail,
}

/// `FcPlayerRow.LANE_IDLE` and `LANE_COOL`, also `lane_for`'s answers.
const LANE_IDLE: i64 = 1;
const LANE_COOL: i64 = 2;
/// `GSWeaponDef.Fire.CHARGE`.
const FIRE_CHARGE: i64 = 3;
/// `GSFpsState.Mode.GROUND`, and the state columns [method GSSimOwnTick.body] reads (`GSFpsStateColumns`).
const GROUND: i64 = 0;
const COL_MODE: usize = 9;
const COL_BUTTONS: usize = 13;
const COL_SLIDE: usize = 17;
const COL_WALL_RUN: usize = 22;

/// An arsenal's clocks (cadence, use count, held trigger, burst, buffered press, charge) and its behaviour's state.
#[derive(Clone)]
struct Clocks {
    arsenal: InstanceId,
    current: Variant,
    clocks: [Variant; 6],
    behaviour: Option<VarDictionary>,
}

/// The weapon clocks one predicting player keeps, a tick each, for its replays. [method GSSimOwnTick.predict] makes it.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponRollback {
    ring: Ring<Clocks>,
}

/// One player's own tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimOwnTick {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = roster_walk::LaneNames::new())]
    lane_k: roster_walk::LaneNames,
    /// `move`, a keyword here.
    #[init(val = StringName::from("move"))]
    pub(crate) stick: StringName,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    /// `GSWeaponOutcome`, which a dead player's tick answers with.
    outcome: Option<Gd<Object>>,
    /// The game's weapon roles (`FcWeaponRoles`): a shot fired into a switch names its weapon by wire index.
    roles: Option<Gd<Object>>,
    pub(crate) probe: Option<Gd<Object>>,
    vitals: Option<Gd<Object>>,
    ids: Option<Gd<Object>>,
    /// The sidearm's and the melee slot, which a flag's one free hand may hold with the thrown one.
    sidearm: i64,
    melee: i64,
    chute: Chute,
    /// Opens the player's canopy.
    #[init(val = GSSimParachute::new_gd())]
    canopy: Gd<GSSimParachute>,
    pub(crate) turn: crate::fatal_contact::player_turn::Turn,
    plain: RefCell<HashMap<InstanceId, bool>>,
    rewound: Cell<i64>,
    /// Set while [method GSSimOwnTick.predict] ticks: its player has no hull world from a players' loop.
    predicting: Cell<bool>,
    /// The hull world that holds a predicted tick's boxes for the movement body.
    seen: RefCell<Option<Gd<GSSimHullWorld>>>,
}

#[godot_api]
impl GSSimOwnTick {
    /// [param is_plain] is asked once per script whether a player ticks as the stock one does (else its own functions
    /// are called); [param dead] is asked once, here, for the class of a dead player's outcome; [param roles] is the
    /// weapon roles script; [param probe], [param vitals] and [param ids] are the
    /// game's frame probe, native vitals and weapon id scripts.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn setup(
        &mut self,
        is_plain: Callable,
        dead: Callable,
        roles: Gd<Object>,
        probe: Gd<Object>,
        vitals: Gd<Object>,
        ids: Gd<Object>,
        one_hand: Vector2i,
    ) {
        crate::calls::hit("GSSimOwnTick.setup");
        self.is_plain = is_plain;
        self.outcome = dead
            .call(&[])
            .try_to::<Gd<Object>>()
            .ok()
            .and_then(|made| made.get_script())
            .map(|script| script.upcast());
        self.roles = Some(roles);
        self.probe = Some(probe);
        self.vitals = Some(vitals);
        self.ids = Some(ids);
        (self.sidearm, self.melee) = (i64::from(one_hand.x), i64::from(one_hand.y));
        self.plain.borrow_mut().clear();
    }

    /// `FcPlayerNet._predict`: one predicted tick of [param net]'s player, or one replayed. A replay's first tick puts
    /// the weapon's clocks back as they were before that tick, and fires no presentation.
    #[func]
    pub(crate) fn predict(&self, mut net: Gd<Object>, tick: i64, delta: f64) {
        crate::calls::hit("GSSimOwnTick.predict");
        let k = &self.k;
        let Some(player) = field::<Gd<Object>>(&net, &k.player) else {
            return;
        };
        let newest = field(&net, &k._newest_simulated).unwrap_or(-1_i64);
        let replaying = field(&net, &k.net_replaying).unwrap_or(tick <= newest);
        self.rewind(&mut net, &player, tick, replaying);
        let mut quiet: Vec<Gd<Object>> = Vec::new();
        if replaying {
            quiet.extend(field::<Gd<Object>>(&player, &k.weapons));
            quiet.extend(field::<Gd<Object>>(&player, &k.controller));
        }
        for q in &mut quiet {
            q.call(&k.begin_replay, &[]);
        }
        let (moves, fire) = (net.get(&k.last_move), net.get(&k.last_fire));
        let was = self.predicting.replace(true);
        self.ticked(player, tick, delta, &moves, &fire);
        self.predicting.set(was);
        for q in &mut quiet {
            q.call(&k.end_replay, &[]);
        }
        put(&mut net, &k._newest_simulated, newest.max(tick));
    }

    /// How many replays started from kept weapon clocks.
    #[func]
    fn rewound(&self) -> i64 {
        crate::calls::hit("GSSimOwnTick.rewound");
        self.rewound.get()
    }

    /// `FcPlayerSim.simulate_tick`; returns the weapon's outcome.
    #[func]
    fn simulate(
        &self,
        player: Gd<Object>,
        tick: i64,
        delta: f64,
        movement: Gd<Object>,
        fire: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimOwnTick.simulate");
        self.whole(player, tick, delta, movement, fire)
            .unwrap_or_default()
    }

    /// `FcPlayerSim.tick_pre`: where the tick starts, the ladder's wish and the movement command.
    #[func]
    fn pre(&self, mut player: Gd<Object>, tick: i64, movement: Gd<Object>) {
        crate::calls::hit("GSSimOwnTick.pre");
        self.before(&mut player, tick, &movement);
    }

    /// `FcPlayerSim.body_delta`: the motor's delta this tick, 0 when the body sits it out.
    #[func]
    fn body(&self, mut player: Gd<Object>, tick: i64, delta: f64, movement: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimOwnTick.body");
        self.motor_delta(&mut player, tick, delta, &movement)
            .unwrap_or(delta)
    }

    /// The controller's command for this tick; crouch stays held under another player's hull ([param hulls]).
    #[func]
    fn apply_movement(
        &self,
        mut controller: Gd<Object>,
        movement: Gd<Object>,
        hulls: Callable,
        id: i64,
        tick: i64,
    ) {
        crate::calls::hit("GSSimOwnTick.apply_movement");
        self.command(&mut controller, &movement, &hulls, id, tick);
    }

    /// Whether one of [param hulls] hangs over a head at [param height] with its feet at [param feet], under
    /// [param stand].
    #[func]
    fn covered(
        &self,
        hulls: AnyArray,
        feet: Vector3,
        height: f64,
        stand: f64,
        radius: f64,
    ) -> bool {
        crate::calls::hit("GSSimOwnTick.covered");
        covered(&hulls, feet, height, stand, radius)
    }

    /// `FcPlayerSim._settle_turn`: the switch this turn may have seen, and the weapon the client fired.
    #[func]
    fn settle(&self, mut player: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimOwnTick.settle");
        self.settled(&mut player, tick);
    }

    /// The tick a switch was first seen under way, and the slot then in hand.
    #[func]
    fn note_switch(&self, mut player: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimOwnTick.note_switch");
        self.noted(&mut player, tick);
    }

    /// What a quiet turn does before its weapon: notes the switch under way and takes this tick's weapon lane.
    #[func]
    fn note_lane(&self, mut player: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimOwnTick.note_lane");
        self.noted(&mut player, tick);
        if let Some(command) = field::<Gd<Object>>(&player, &self.k._command) {
            self.lane(&mut player, tick, &command);
        }
    }

    /// `FcPlayerSim._post_tail`: the weapon command, health, muzzle and weapon lane. True for the idle row's lane.
    #[func]
    fn tail(&self, mut player: Gd<Object>, tick: i64, delta: f64, fire: Gd<Object>) -> bool {
        crate::calls::hit("GSSimOwnTick.tail");
        self.after(&mut player, tick, delta, &fire).unwrap_or(false)
    }
}

impl GSSimOwnTick {
    pub(crate) fn stock(&self, player: &Gd<Object>) -> bool {
        let Some(id) = player.get_script().map(|s| s.instance_id()) else {
            return false;
        };
        if let Some(known) = self.plain.borrow().get(&id) {
            return *known;
        }
        // Asked with no borrow held: the answer is a script's.
        let plain = self.is_plain.is_valid()
            && self
                .is_plain
                .call(&[player.to_variant()])
                .try_to_relaxed()
                .unwrap_or(false);
        self.plain.borrow_mut().insert(id, plain);
        plain
    }

    fn ticked(
        &self,
        mut player: Gd<Object>,
        tick: i64,
        delta: f64,
        movement: &Variant,
        fire: &Variant,
    ) {
        if !self.stock(&player) {
            let args = [
                tick.to_variant(),
                delta.to_variant(),
                movement.clone(),
                fire.clone(),
            ];
            player.call(&self.k.simulate_tick, &args);
            return;
        }
        if let (Ok(m), Ok(f)) = (movement.try_to(), fire.try_to()) {
            self.whole(player, tick, delta, m, f);
        }
    }

    fn whole(
        &self,
        mut p: Gd<Object>,
        tick: i64,
        delta: f64,
        movement: Gd<Object>,
        fire: Gd<Object>,
    ) -> Option<Variant> {
        let k = &self.k;
        if !field::<bool>(&field::<Gd<Object>>(&p, &k.health)?, &k.alive)? {
            let class = self.outcome.as_ref()?;
            return crate::gs_weapon::outcome::nothing(class, "Dead.").map(|out| out.to_variant());
        }
        let controller: Gd<Object> = field(&p, &k.controller)?;
        if field(&p, &k.chute_worn) == Some(true) {
            let mut chute: Gd<Object> = field(&p, &k.chute)?;
            let mut motor: Gd<Object> = field(&controller, &k.motor)?;
            let state: Gd<Object> = field(&controller, &k.state)?;
            let opened = self
                .canopy
                .bind()
                .open_worn(&mut motor, &state, &movement, &chute);
            if !opened {
                let args = [
                    motor.to_variant(),
                    state.to_variant(),
                    movement.to_variant(),
                ];
                chute.call(&k.update, &args);
            }
        }
        let stock = self.stock(&p);
        if stock {
            self.before(&mut p, tick, &movement);
        } else {
            p.call(&k.tick_pre, &[tick.to_variant(), movement.to_variant()]);
        }
        let since = clock();
        let d = if stock {
            self.motor_delta(&mut p, tick, delta, &movement)?
        } else {
            let args = [tick.to_variant(), delta.to_variant(), movement.to_variant()];
            p.call(&k.body_delta, &args).try_to().ok()?
        };
        if d > 0.0 {
            let held = self
                .predicting
                .get()
                .then(|| self.hold_seen(&controller))
                .flatten();
            crate::controller_turn::tick(&controller, tick, d);
            if let Some(mut world) = held {
                world.bind_mut().release();
            }
        }
        self.charge(&k.p_controller, since);
        let idle = if stock {
            self.headed(&mut p, tick, delta);
            self.after(&mut p, tick, delta, &fire)?
        } else {
            let args = [tick.to_variant(), delta.to_variant(), fire.to_variant()];
            p.call(&k.tick_post_head, &args).try_to().ok()?
        };
        if idle {
            let (row, still) = crate::fc_tick::posture::row(&p)?;
            let (row, still) = (
                PackedFloat64Array::from(row.as_slice()).to_variant(),
                still.to_variant(),
            );
            if stock {
                return self.idle_turn(&mut p, &row, &still);
            }
            return Some(p.call(&k.tick_idle_row, &[row, still]));
        }
        if stock {
            return self.weapon_turn(&mut p, tick);
        }
        Some(p.call(&k.tick_weapons, &[tick.to_variant()]))
    }

    /// A predicting client's movement body gets the hulls it stops at this tick from the body's own source (the
    /// lagged, drawn ones, with the game's overrides) held in a hull world, so the motor batch can open the tick.
    /// None, and the body as before, where it has no hulls or already has another hull world.
    fn hold_seen(&self, controller: &Gd<Object>) -> Option<Gd<GSSimHullWorld>> {
        let k = &self.k;
        let motor: Gd<Object> = field(controller, &k.motor)?;
        let mut body: Gd<Object> = field(&motor, &k.body)?;
        let hulls: Callable = field(&body, &k.hulls_fn)?;
        if !hulls.is_valid() || !body.has_method(&k.set_hull_world) {
            return None;
        }
        let mut world = self
            .seen
            .borrow_mut()
            .get_or_insert_with(GSSimHullWorld::new_gd)
            .clone();
        match field::<Gd<Object>>(&body, &k.hull_world) {
            Some(given) if given.instance_id() != world.instance_id() => return None,
            Some(_) => {}
            None => {
                let args = [world.to_variant(), 0_i64.to_variant()];
                if !body.call(&k.set_hull_world, &args).booleanize() {
                    return None;
                }
            }
        }
        // Asked with no bind held: the answer is the game's script.
        let boxes: VarArray = hulls.call(&[]).try_to().ok()?;
        world.bind_mut().hold(0, &boxes);
        crate::calls::hit("GSSimOwnTick.hold_seen");
        Some(world)
    }

    fn before(&self, p: &mut Gd<Object>, tick: i64, movement: &Gd<Object>) -> Option<()> {
        let k = &self.k;
        let since = self.fine().then(clock);
        let mut controller: Gd<Object> = field(p, &k.controller)?;
        let state: Gd<Object> = field(&controller, &k.state)?;
        let yaw: f64 = crate::fps_state::field(&state, "yaw")?;
        put(
            p,
            &k._tick_start,
            crate::fps_state::field::<Vector3>(&state, "position")?,
        );
        put(p, &k._yaw_before_tick, yaw);
        put(
            p,
            &k._position_two_back,
            crate::fps_state::previous_position(&controller)?,
        );
        let mut ladder: Gd<Object> = field(p, &k.ladder)?;
        put(&mut ladder, &k.now, tick);
        let stick: Vector2 = field(movement, &self.stick)?;
        let (x, z) = wish(yaw, f64::from(stick.x), f64::from(stick.y));
        put(&mut ladder, &k.wish, Vector3::new(x, 0.0, z));
        put(p, &k._hull_tick, tick);
        let hulls: Callable = field(p, &k.solid_hulls_fn)?;
        let id = field(p, &k.player_id)?;
        self.command(&mut controller, movement, &hulls, id, tick);
        if let Some(since) = since {
            self.charge(&k.p_pre, since);
        }
        Some(())
    }

    pub(crate) fn command(
        &self,
        controller: &mut Gd<Object>,
        movement: &Gd<Object>,
        hulls: &Callable,
        id: i64,
        tick: i64,
    ) -> Option<()> {
        let k = &self.k;
        crate::controller_turn::give(controller, &movement.to_variant());
        let state: Gd<Object> = field(controller, &k.state)?;
        let crouch: f64 = crate::fps_state::field(&state, "crouch_fraction")?;
        if crouch <= 0.0
            || crate::fps_state::field::<i64>(&state, "mode")? != GROUND
            || !hulls.is_valid()
        {
            return None;
        }
        let buttons: i64 = field(movement, &k.buttons)?;
        if buttons & CROUCH != 0 {
            return None;
        }
        let found: AnyArray = hulls
            .call(&[id.to_variant(), tick.to_variant()])
            .try_to()
            .ok()?;
        let t: Gd<Object> = field(controller, &k.tunables)?;
        let stand: f64 = field(&t, &k.stand_height)?;
        let low: f64 = field(&t, &k.crouch_height)?;
        let height = stand + (low - stand) * crouch;
        let feet = crate::fps_state::field(&state, "position")?;
        if covered(&found, feet, height, stand, field(&t, &k.radius)?) {
            // The caller's command is left as it was.
            let mut held: Gd<Object> = crate::command_copy::of(movement).try_to().ok()?;
            put(&mut held, &k.buttons, buttons | CROUCH);
            put(controller, &k.current_command, held);
        }
        Some(())
    }

    fn motor_delta(
        &self,
        p: &mut Gd<Object>,
        tick: i64,
        delta: f64,
        movement: &Gd<Object>,
    ) -> Option<f64> {
        let k = &self.k;
        let mut controller: Gd<Object> = field(p, &k.controller)?;
        let mut state: Gd<Object> = field(&controller, &k.state)?;
        let buttons: i64 = field(movement, &k.buttons)?;
        let edge = || {
            let Some(f) = field::<PackedFloat64Array>(&state, &k._f) else {
                return true;
            };
            let f = f.as_slice();
            f.len() <= COL_WALL_RUN
                || buttons != f[COL_BUTTONS] as i64
                || f[COL_MODE] as i64 != GROUND
                || f[COL_SLIDE] >= 0.0
                || f[COL_WALL_RUN] >= 0.0
                || controller
                    .call(&k.has_external_velocity, &[])
                    .try_to_relaxed()
                    .unwrap_or(true)
        };
        let last = field(p, &k.body_last_tick)?;
        match body(tick, last, field(p, &k.body_every)?, delta, edge) {
            Body::Ticks(d) => {
                put(p, &k.body_last_tick, tick);
                put(p, &k.body_d, d);
                Some(d)
            }
            Body::Rests => {
                state.set(&k.yaw, &movement.get(&k.yaw));
                state.set(&k.pitch, &movement.get(&k.pitch));
                add(&mut state, &k.tick, 1);
                add(p, &k.body_skipped, 1);
                put(p, &k.body_d, 0.0_f64);
                Some(0.0)
            }
        }
    }

    pub(crate) fn after(
        &self,
        p: &mut Gd<Object>,
        tick: i64,
        delta: f64,
        fire: &Gd<Object>,
    ) -> Option<bool> {
        let k = &self.k;
        let fine = self.fine();
        let start = if fine { clock() } else { 0 };
        let lap = |name: &StringName, since: i64| -> i64 {
            if !fine {
                return 0;
            }
            self.charge(name, since);
            clock()
        };
        let controller: Gd<Object> = field(p, &k.controller)?;
        let state: Gd<Object> = field(&controller, &k.state)?;
        let mut command: Gd<Object> = field(p, &k._command)?;

        // The aim is the movement command's, not a second sample: a shot would leave at another angle than the view's.
        let late: Vector2 = field(p, &k.late_fire_aim)?;
        if late.x.is_nan() {
            command.set(&k.yaw, &crate::fps_state::get(&state, "yaw"));
            command.set(&k.pitch, &state.get(&k.pitch));
        } else {
            put(&mut command, &k.yaw, f64::from(late.x));
            put(&mut command, &k.pitch, f64::from(late.y));
            put(p, &k.late_fire_aim, Vector2::new(f32::NAN, 0.0));
        }
        put(p, &k._view_owed, false);
        let behind = p.get(&k.late_fire_behind);
        p.set(&k._late_behind_now, &behind);
        put(p, &k.late_fire_behind, 0_i64);
        let rust_turn = field(p, &k.rust_turn) == Some(true);
        if !rust_turn {
            self.settled(p, tick);
        }
        let hand = (field(fire, &k.slot)?, field(fire, &k.buttons)?);
        let hand = self.one_hand(p, hand);
        let hand = self.chute.hands(p, &controller, hand.0, hand.1);
        let (slot, buttons) = self.cooked(p, tick, hand);
        put(&mut command, &k.slot, slot);
        put(&mut command, &k.buttons, buttons);
        put(p, &k.aiming, buttons & AIM != 0);
        crate::fc_lamp::hands(p, buttons & LAMP != 0, delta);
        let part = lap(&k.pt_command, start);

        let mut row: Gd<Object> = field(p, &k.state_row)?;
        let native = |v: &Gd<Object>| field(v, &k.enabled) == Some(true);
        let now = [tick.to_variant(), delta.to_variant()];
        if self.vitals.as_ref().is_some_and(native) && field(&row, &k.owns_regen) == Some(true) {
            if tick >= field::<i64>(&row, &k.regen_at)? {
                crate::fc_tick::asks::step_regen(&mut row, tick, delta);
            }
        } else {
            field::<Gd<Object>>(p, &k.health)?.call(&k.tick, &now);
        }
        let part = lap(&k.pt_health, part);

        let muzzle = crate::fc_tick::who::muzzle(p);
        p.set(&k._muzzle, &muzzle.to_variant());
        if let Some(mut combat) = field::<Gd<Object>>(p, &k._combat) {
            let id = field::<i64>(p, &k.player_id).unwrap_or(0);
            crate::gs_combat::set_origin(&mut combat, id, muzzle);
        }
        let part = lap(&k.pt_muzzle, part);

        put(p, &k._posture_tick, tick);
        if !rust_turn {
            self.lane(p, tick, &command);
        }
        lap(&k.pt_lanes, part);
        lap(&k.ph_tail, start);
        let on = |name: &StringName| field(p, name) == Some(true);
        Some((on(&k._idle_now) || on(&k._cool_now)) && on(&k.idle_row_lane))
    }

    pub(crate) fn settled(&self, p: &mut Gd<Object>, tick: i64) {
        let k = &self.k;
        self.noted(p, tick);
        let fired: i64 = field(p, &k.fire_weapon).unwrap_or(0);
        if fired > 0 {
            self.settle_fired(p, fired, tick);
            put(p, &k.fire_weapon, 0_i64);
        }
    }

    /// The client fired [param index] while this server still switches to it: the weapon goes in the hand now when the
    /// switch, by when it was first seen, was all but done.
    fn settle_fired(&self, p: &mut Gd<Object>, index: i64, tick: i64) -> Option<()> {
        let k = &self.k;
        let mut arsenal: Gd<Object> = field(p, &k.arsenal)?;
        let command: Gd<Object> = field(p, &k._command)?;
        let seen: i64 = field(p, &k._switch_seen_tick)?;
        if field::<i64>(&command, &k.buttons)? & ATTACK == 0
            || seen < 0
            || !crate::held_slot::is_switching(&arsenal)
        {
            return None;
        }
        let at = usize::try_from(index).ok()?.checked_sub(1)?;
        let id = crate::fc_tick::weapon_wire_ids(&mut self.roles.clone()?).get(at)?;
        if id.is_empty() {
            return None;
        }
        let now: i64 = crate::held_slot::current_slot(&arsenal).try_to().ok()?;
        for s in crate::held_slot::slots(&arsenal) {
            let Some(def) = self.def_in(&mut arsenal, s) else {
                continue;
            };
            if field::<StringName>(&def, &k.id).as_ref() != Some(&id) {
                continue;
            }
            if s != now && field::<i64>(&command, &k.slot)? != s {
                return None;
            }
            let slack: i64 = field(p, &k.fire_settle_slack_ticks)?;
            let left = if now == s {
                field(p, &k._switch_seen_from)?
            } else {
                now
            };
            if tick - seen + slack >= self.switch_owed(&mut arsenal, s, &def, left)? {
                if arsenal.has_method(&k.settle_in_hand) {
                    arsenal.call(&k.settle_in_hand, &[s.to_variant()]);
                } else {
                    crate::gs_weapon::carry::settle_in_hand(&mut arsenal, s);
                }
            }
            return None;
        }
        None
    }

    fn def_in(&self, arsenal: &mut Gd<Object>, slot: i64) -> Option<Gd<Object>> {
        let held = crate::held_slot::slot_at(arsenal, slot);
        field(&held.try_to::<Gd<Object>>().ok()?, &self.k.def)
    }

    /// The ticks a switch to [param slot] takes: its deploy, and the holster of the weapon it left from.
    fn switch_owed(
        &self,
        arsenal: &mut Gd<Object>,
        slot: i64,
        def: &Gd<Object>,
        from: i64,
    ) -> Option<i64> {
        let k = &self.k;
        let ticks = |arsenal: &mut Gd<Object>, def: &Gd<Object>, span: &StringName| {
            let authored: i64 = field(def, span)?;
            Some(crate::gs_weapon::carry::ticks_for(arsenal, def, authored))
        };
        let owed = ticks(arsenal, def, &k.deploy_ticks)?;
        if from == slot || from < 0 {
            return Some(owed);
        }
        match self.def_in(arsenal, from) {
            Some(left) => Some(owed + ticks(arsenal, &left, &k.holster_ticks)?),
            None => Some(owed),
        }
    }

    /// This tick's weapon lane, into `_idle_now` and `_cool_now`: the row's answer while it holds, else the rig's.
    fn lane(&self, p: &mut Gd<Object>, tick: i64, command: &Gd<Object>) -> Option<()> {
        let k = &self.k;
        let mut row: Gd<Object> = field(p, &k.state_row)?;
        let mut weapons: Gd<Object> = field(p, &k.weapons)?;
        let told = roster_walk::lane_for(&self.lane_k, &mut row, tick, command)?;
        // The row does not know the sprint: a carrier who sprints and may not shoot takes the full tick.
        let (sprinting, no_shot) = match field::<Gd<Object>>(p, &k.controller) {
            Some(c) => (
                field::<Gd<Object>>(&c, &k.state).and_then(|s| field(&s, &k.sprinting))
                    == Some(true),
                field::<Gd<Object>>(&c, &k.tunables).and_then(|t| field(&t, &k.sprint_can_shoot))
                    == Some(false),
            ),
            None => (true, true),
        };
        let on = |name: &StringName| field(p, name) == Some(true);
        let cool_ok = on(&k.weapon_cooling_row)
            && on(&k.cooling_lane)
            && field::<Gd<Object>>(p, &k.controller).is_some();
        let mut ask = || -> Option<(bool, bool)> {
            let lane = crate::gs_weapon::lanes::rig_lane(
                &mut weapons,
                command,
                tick,
                cool_ok && sprinting,
                cool_ok && no_shot,
                cool_ok,
            );
            Some((lane == LANE_IDLE, lane == LANE_COOL))
        };
        let mut lane = if told < 0 {
            ask()?
        } else {
            (
                told == LANE_IDLE,
                told == LANE_COOL && !(sprinting && no_shot),
            )
        };
        if told >= 0 && on(&k.lane_verify) {
            // A waiting reload or switch has a due tick only the row knows.
            let arsenal: Gd<Object> = field(p, &k.arsenal)?;
            if !crate::held_slot::is_reloading(&arsenal)
                && !crate::held_slot::is_switching(&arsenal)
            {
                let script = ask()?;
                let count = |p: &mut Gd<Object>, name: &StringName| {
                    let n: i64 = field(p, name).unwrap_or(0);
                    put(p, name, n + 1);
                };
                count(p, &k.lane_told);
                if script != lane {
                    count(p, &k.lane_misses);
                }
                lane = script;
            }
        }
        put(p, &k._idle_now, lane.0);
        put(p, &k._cool_now, lane.1);
        Some(())
    }

    fn noted(&self, p: &mut Gd<Object>, tick: i64) {
        let k = &self.k;
        let arsenal = field::<Gd<Object>>(p, &k.arsenal);
        let seen = field(p, &k._switch_seen_tick).unwrap_or(-1_i64);
        match arsenal {
            Some(a) if crate::held_slot::is_switching(&a) => {
                if seen < 0 {
                    let from = crate::held_slot::current_slot(&a);
                    put(p, &k._switch_seen_tick, tick);
                    p.set(&k._switch_seen_from, &from);
                }
            }
            _ => {
                put(p, &k._switch_seen_tick, -1_i64);
                put(p, &k._switch_seen_from, -1_i64);
            }
        }
    }

    /// `FcFlagCarry.filter_command`: one hand carries the flag, so only a sidearm, a melee or a thrown weapon is held.
    fn one_hand(&self, p: &Gd<Object>, hand: (i64, i64)) -> (i64, i64) {
        let k = &self.k;
        if field(p, &k.flag_one_hand) != Some(true) {
            return hand;
        }
        let Some(arsenal) = field::<Gd<Object>>(p, &k.arsenal) else {
            return hand;
        };
        let mut owned = vec![self.sidearm, self.melee];
        owned.extend(self.thrown());
        owned.retain(|s| crate::held_slot::has_slot(&arsenal, *s));
        let current = crate::held_slot::current_slot(&arsenal)
            .try_to_relaxed()
            .unwrap_or(-1);
        restrict(hand.0, hand.1, current, &owned)
    }

    /// `FcGrenadeCook.filter_command`: a pinned grenade stays in the hand, and goes when its pin has been out long
    /// enough; the trigger is then ignored until it is let go.
    fn cooked(&self, p: &mut Gd<Object>, tick: i64, hand: (i64, i64)) -> (i64, i64) {
        let k = &self.k;
        let (slot, buttons) = hand;
        let attack = buttons & ATTACK != 0;
        if field(p, &k.nade_latch) == Some(true) {
            if !attack {
                put(p, &k.nade_latch, false);
            }
            return (slot, buttons & !ATTACK);
        }
        let Some(mut arsenal) = field::<Gd<Object>>(p, &k.arsenal) else {
            return hand;
        };
        let since: i64 = field(&arsenal, &k._charge_started).unwrap_or(-1);
        let early = || attack && Some(tick) < field(&arsenal, &k._next_use_tick);
        if since < 0 && !early() {
            return hand;
        }
        let Some(def) = self.pinned(&mut arsenal) else {
            return hand;
        };
        if since < 0 {
            return (slot, buttons & !ATTACK);
        }
        if field(&arsenal, &k.disabled) == Some(true)
            || field(&arsenal, &k.holds_fire) == Some(true)
        {
            put(&mut arsenal, &k._charge_started, -1_i64);
            return hand;
        }
        let charge = field(&def, &k.charge_ticks).map_or(0, |authored: i64| {
            crate::gs_weapon::carry::ticks_for(&arsenal, &def, authored)
        });
        let (slot, buttons, latch) = cook(buttons, tick - since, charge);
        if let Some(latch) = latch {
            put(p, &k.nade_latch, latch);
        }
        (slot, buttons)
    }

    /// The weapon in hand while it is a grenade with a pin (`FcGrenadeCook.is_pinned`).
    fn pinned(&self, arsenal: &mut Gd<Object>) -> Option<Gd<Object>> {
        let k = &self.k;
        let def: Gd<Object> = crate::held_slot::current_def(&arsenal).try_to().ok()?;
        let charged = field::<i64>(&def, &k.fire_mode)? == FIRE_CHARGE;
        let fused = || {
            field::<VarDictionary>(&def, &k.params).is_some_and(|d| d.contains_key(&k.fuse_ticks))
        };
        (charged && fused() && field(&def, &k.slot) == self.thrown()).then_some(def)
    }

    fn thrown(&self) -> Option<i64> {
        let mut ids = self.ids.clone()?;
        ids.call(&self.k.thrown_slot, &[]).try_to().ok()
    }

    fn rewind(&self, net: &mut Gd<Object>, player: &Gd<Object>, tick: i64, replaying: bool) {
        let k = &self.k;
        let mut kept =
            field::<Gd<GSSimWeaponRollback>>(net, &k._weapon_rollback).unwrap_or_else(|| {
                let made = GSSimWeaponRollback::new_gd();
                put(net, &k._weapon_rollback, made.clone());
                made
            });
        let arsenal = field::<Gd<Object>>(player, &k.arsenal);
        let saved = kept.bind().ring.rewind(tick, replaying).cloned();
        if let (Some(saved), Some(a)) = (saved, &arsenal)
            && self.put_back(&mut a.clone(), &saved)
        {
            self.rewound.set(self.rewound.get() + 1);
        }
        let state = arsenal.as_ref().map(|a| self.clocks_of(a));
        kept.bind_mut().ring.keep(tick, replaying, state);
    }

    fn clock_names(&self) -> [&StringName; 6] {
        let k = &self.k;
        [
            &k._next_use_tick,
            &k._use_index,
            &k._held_ticks,
            &k._burst_left,
            &k._buffer_until,
            &k._charge_started,
        ]
    }

    /// The behaviour of the slot in hand, whose state is part of the clocks.
    fn behaviour(&self, arsenal: &Gd<Object>) -> Option<Gd<Object>> {
        let slots: VarDictionary = field(arsenal, &self.k._slots)?;
        let slot: Gd<Object> = slots.get(&arsenal.get(&self.k._current))?.try_to().ok()?;
        field(&slot, &self.k.behaviour)
    }

    fn clocks_of(&self, arsenal: &Gd<Object>) -> Clocks {
        Clocks {
            arsenal: arsenal.instance_id(),
            current: arsenal.get(&self.k._current),
            clocks: self.clock_names().map(|n| arsenal.get(n)),
            behaviour: self
                .behaviour(arsenal)
                .and_then(|b| field::<VarDictionary>(&b, &self.k.state))
                .map(|d| d.duplicate_deep()),
        }
    }

    /// False, with nothing written, for another arsenal or another weapon in hand than the clocks were kept from.
    fn put_back(&self, arsenal: &mut Gd<Object>, saved: &Clocks) -> bool {
        if arsenal.instance_id() != saved.arsenal || arsenal.get(&self.k._current) != saved.current
        {
            return false;
        }
        for (name, value) in self.clock_names().into_iter().zip(&saved.clocks) {
            arsenal.set(name, value);
        }
        if let (Some(mut b), Some(state)) = (self.behaviour(arsenal), &saved.behaviour) {
            put(&mut b, &self.k.state, state.duplicate_deep());
        }
        true
    }

    pub(crate) fn fine(&self) -> bool {
        let on = |p: &Gd<Object>| field(p, &self.k.fine) == Some(true);
        self.probe.as_ref().is_some_and(on)
    }

    pub(crate) fn charge(&self, section: &StringName, since: i64) {
        if let Some(probe) = self.probe.clone() {
            let spent = clock() - since;
            Probe::new(probe).add_spent(section, spent);
        }
    }
}

pub(crate) fn clock() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

pub(crate) fn asks(obj: &Gd<Object>, question: &StringName) -> bool {
    obj.clone()
        .call(question, &[])
        .try_to_relaxed()
        .unwrap_or(false)
}

fn covered(hulls: &AnyArray, feet: Vector3, height: f64, stand: f64, radius: f64) -> bool {
    let room = head_room([feet.x, feet.y, feet.z], height, stand, radius);
    hulls
        .iter_shared()
        .filter_map(|b| b.try_to::<Aabb>().ok())
        .any(|b| {
            let (at, size) = (b.position, b.size);
            hangs_in(&room, [at.x, at.y, at.z], [size.x, size.y, size.z])
        })
}
