//! One armed player's whole weapon tick in `gs_sim_arsenal`: the arsenal's fields are gathered, the turn is computed
//! and what it moved is written back, in shots that are used again once nobody holds them. An arsenal whose class overrides a hook of the
//! turn, or that carries what the kernel has no rules for, is left to its own `simulate_tick`.

use std::cell::RefCell;
use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::GDScript;
use godot::prelude::*;
use gs_sim_arsenal::{Arsenal, CLOCKS, Command, Context, Def, HELD, Kind, Rules, Turn, Use};
use gs_sim_math::Vec3;
use gs_sim_weapon::{Frame, Posture};

use crate::names::{held, names, read, write};
use crate::stock::Stock;
use crate::{world, world_back, world_read};

names!(Keys {
    // An arsenal.
    ammo = "_ammo",
    ammo_types,
    auto_switch_on_empty,
    reload_dry_magazine,
    ballistics_rules,
    buffer_until = "_buffer_until",
    burst_left = "_burst_left",
    caps = "_caps",
    carry,
    charge_announced = "_charge_announced",
    charge_started = "_charge_started",
    crosshair_cone,
    current = "_current",
    disabled,
    fire_buffer_seconds,
    held_ticks = "_held_ticks",
    holstering = "_holstering",
    lent = "_lent",
    max_slots,
    next_use_tick = "_next_use_tick",
    pools_of = "_pools",
    previous = "_previous",
    ready_for_use = "_ready_for_use",
    reload_done_tick = "_reload_done_tick",
    reloading = "_reloading",
    replaying = "_replaying",
    shelf = "_shelf",
    slots = "_slots",
    spread_rules,
    switch_done_tick = "_switch_done_tick",
    switch_to = "_switch_to",
    tick_rate,
    use_index = "_use_index",
    used,
    // A carried weapon.
    behaviour,
    def,
    fire_mode_index,
    magazine,
    state,
    since_use,
    bloom,
    motion,
    spread_factor,
    spread_now,
    recoil_n,
    recoil_tick,
    recoil_ax,
    recoil_ay,
    // gs-weapon's rows of a definition.
    defs,
    new,
    number,
    pools,
    row_of,
    types,
    // What spreads the shots and what may be carried.
    slot_capacity,
    enabled,
    scale,
    mult_hip,
    mult_aim,
    mult_stand,
    mult_walk,
    mult_run,
    mult_air,
    mult_sprint,
    mult_slide,
    mult_crouch,
    walk_speed,
    run_speed,
    recovery,
    max_spread,
    tuning,
    muzzle_velocity,
    // A shot.
    damage,
    damage_type,
    direction,
    fixed_pattern,
    id,
    max_range,
    origin,
    pellet_count,
    pellets,
    splash_damage,
    splash_hurts_owner,
    splash_radius,
    splash_type,
    spread,
    attacker,
    index,
    tick,
    weapon_id,
    deferred,
    replayed,
    damages,
    impacts,
    penetrations,
    ricochets,
    penetration,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

type Obj = Gd<Object>;

const ROWS: &str = "res://addons/gs_weapon/runtime/gs_weapon_native_defs.gd";
const SHOT: &str = "res://addons/gs_combat/core/gs_shot.gd";

static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &[
        "simulate_tick",
        "_apply_slot_request",
        "_run_behaviour_tick",
        "_advance_use",
        "_arm_buffer",
        "_advance_charge",
        "_release_charge",
        "_advance_burst",
        "_try_use",
        "_switch_off_empty",
        "_advance_switch",
        "_advance_reload",
        "begin_reload",
        "cancel_reload",
        "cycle_fire_mode",
        "select",
        "select_next",
        "select_previous",
        "select_last",
        "equip",
        "max_hold_ticks",
        "_can_pay",
        "_spend",
    ],
);

static SPREAD: Stock = Stock::new(
    "gs_weapon_spread_rules.gd",
    &["target_factor", "recovery_per_tick", "apply"],
);

/// The weapon definitions met so far, by the number gs-weapon's own table gave them.
struct Table {
    /// `gs_weapon_native_defs.gd`: it numbers the definitions, the pools and the damage types and holds them alive.
    script: Obj,
    defs: Vec<Def>,
    /// `None`: a definition only the script can run.
    known: HashMap<InstanceId, Option<usize>>,
}

/// What a use asks of the caller.
pub(crate) struct Fired {
    pub shot: Option<Obj>,
}

/// Every player's turn, one after the other.
#[derive(Default)]
pub(crate) struct Turns {
    table: RefCell<Option<Table>>,
    shots: RefCell<Option<Gd<GDScript>>>,
    /// Resolved shots nobody kept, fired again.
    spent: RefCell<Vec<Obj>>,
}

/// Most shots kept for the next ones.
const SPENT: usize = 64;

/// A turn as it was computed, before any of it is written.
struct Done {
    arsenal: Arsenal,
    turn: Turn,
    defs: AnyArray,
    pools: AnyArray,
}

impl Turns {
    /// One tick of `arsenal`: `Some(used)` when it ran here, `None`, with nothing touched, when it is the script's.
    pub fn run(
        &self,
        arsenal: &mut Obj,
        command: Command,
        (entity, eye, facing): (i64, Vector3, Vector3),
        posture: Posture,
    ) -> Option<Option<Fired>> {
        KEYS.with(|k| {
            if !eligible(k, arsenal) {
                return None;
            }
            // A weapon that rested on loan takes its numbers back first.
            if held::<Object>(arsenal, &k.lent).is_some() {
                crate::gs_weapon::loan::back(arsenal);
            }
            let ctx = Context {
                entity,
                origin: vec(eye),
                direction: vec(facing),
                posture,
                sprint_blocks_aim: false,
                sprint_blocks_fire: false,
                posed: None,
            };
            let done = self.turn(k, arsenal, &command, &ctx)?;
            let (rows, clocks) = (done.arsenal.held(), done.arsenal.clocks());
            let pools = done.arsenal.pools.rows();
            if !world_back::write_one(arsenal, &rows, pools, &clocks, &done.defs, &done.pools) {
                return None;
            }
            let events: Vec<[f64; 4]> = done.turn.events.iter().map(world::event_row).collect();
            // Nothing is borrowed from here on: a listener may do anything.
            world_back::raise(arsenal, &events, &done.pools);
            let used = done.turn.used.filter(|u| u.kind != Kind::None);
            Some(used.map(|u| Fired {
                shot: self.shot(k, arsenal, &u, entity, &done),
            }))
        })
    }

    /// The turn on a copy of what the script holds.
    fn turn(&self, k: &Keys, arsenal: &Obj, command: &Command, ctx: &Context) -> Option<Done> {
        let mut open = self.table.borrow_mut();
        if open.is_none() {
            *open = Table::open(k);
        }
        let table = open.as_mut()?;
        let rate: i64 = read(arsenal, &k.tick_rate);
        let mut native = Arsenal::new(Rules {
            rate,
            max_slots: read(arsenal, &k.max_slots),
            slot_capacity: held::<Object>(arsenal, &k.carry)
                .map_or(1, |c| read::<i64>(&c, &k.slot_capacity).max(0) as usize),
            fire_buffer_seconds: read(arsenal, &k.fire_buffer_seconds),
            auto_switch_on_empty: read(arsenal, &k.auto_switch_on_empty),
            reload_dry_magazine: read(arsenal, &k.reload_dry_magazine),
            // What a carrier may lift is asked when a weapon is given, never in a turn.
            carry: None,
        });
        native.disabled = read(arsenal, &k.disabled);
        let rows = table.held(k, arsenal)?;
        let pools: AnyArray = table.script.get(&k.pools).try_to().ok()?;
        native.pools.set_rows(counts(k, arsenal, &pools)?);
        if !native.set_held(&rows, table.defs.len())
            || !native.set_clocks(&clocks(k, arsenal))
            || native.scripted(&table.defs).is_some()
        {
            return None;
        }
        let frame = Frame {
            rules: held::<Object>(arsenal, &k.spread_rules).and_then(|r| spread(k, &r, rate)),
            cone: read(arsenal, &k.crosshair_cone),
            rate,
        };
        let mut turn = Turn::default();
        native.simulate(&table.defs, command, ctx, &frame, &mut turn);
        if turn.used.as_ref().is_some_and(|u| u.kind == Kind::Script) {
            return None;
        }
        Some(Done {
            arsenal: native,
            turn,
            defs: table.script.get(&k.defs).try_to().ok()?,
            pools,
        })
    }

    /// Takes back the shots of a resolved tick. One a listener, a replay or anything else still holds is left alone.
    pub fn reclaim(&self, shots: &VarArray) {
        let Some(class) = self.shots.borrow().clone() else {
            return;
        };
        KEYS.with(|k| {
            for item in shots.iter_shared() {
                if self.spent.borrow().len() >= SPENT {
                    return;
                }
                let Ok(shot) = item.try_to::<Gd<RefCounted>>() else {
                    continue;
                };
                drop(item);
                // The list and this.
                let kept = shot.get_reference_count() != 2;
                if kept
                    || shot
                        .get_script()
                        .is_none_or(|s| s.instance_id() != class.instance_id())
                {
                    continue;
                }
                let mut shot: Obj = shot.upcast();
                blank(k, &mut shot);
                self.spent.borrow_mut().push(shot);
            }
        });
    }

    /// The `GSShot` of a use; `None` for a use that fires none.
    fn shot(&self, k: &Keys, arsenal: &Obj, u: &Use, entity: i64, done: &Done) -> Option<Obj> {
        if !matches!(u.kind, Kind::Shot | Kind::Swing | Kind::Beam) {
            return None;
        }
        let def: Obj = done.defs.get(u.def)?.try_to().ok()?;
        let (types, fixed) = {
            let open = self.table.borrow();
            let table = open.as_ref()?;
            let types: AnyArray = table.script.get(&k.types).try_to().ok()?;
            (types, table.defs.get(u.def)?.ballistics.fixed_pattern)
        };
        let mut class = {
            let mut class = self.shots.borrow_mut();
            if class.is_none() {
                *class = godot::tools::try_load::<GDScript>(SHOT).ok();
            }
            class.clone()?
        };
        let spent = self.spent.borrow_mut().pop();
        let mut shot: Obj = match spent {
            Some(shot) => shot,
            None => class.call(&k.new, &[]).try_to().ok()?,
        };
        write(&mut shot, &k.weapon_id, read::<StringName>(&def, &k.id));
        write(&mut shot, &k.attacker, entity);
        write(&mut shot, &k.tick, u.tick);
        write(&mut shot, &k.index, u.index);
        let kind_of = |number: i32| -> Option<Obj> {
            types.get(usize::try_from(number).ok()?)?.try_to().ok()
        };
        let pellets: Array<Vector3> = done.turn.rays.iter().copied().map(vector).collect();
        write(&mut shot, &k.origin, vector(u.origin));
        write(&mut shot, &k.direction, vector(u.direction));
        write(&mut shot, &k.damage, u.damage);
        write(&mut shot, &k.max_range, u.max_range);
        write(&mut shot, &k.spread, u.spread);
        write(&mut shot, &k.splash_radius, u.splash_radius);
        write(&mut shot, &k.splash_damage, u.splash_damage);
        write(&mut shot, &k.splash_hurts_owner, u.splash_hurts_owner);
        for (key, number) in [
            (&k.damage_type, u.damage_type),
            (&k.splash_type, u.splash_type),
        ] {
            if let Some(kind) = kind_of(number) {
                write(&mut shot, key, kind);
            }
        }
        write(&mut shot, &k.pellet_count, pellets.len() as i64);
        write(&mut shot, &k.pellets, pellets);
        write(&mut shot, &k.fixed_pattern, u.kind == Kind::Swing || fixed);
        // Only `GSWeaponBallistics` has a muzzle velocity; another tuning takes no round.
        if u.kind == Kind::Shot
            && (held::<Object>(arsenal, &k.ammo_types).is_some()
                || held::<Object>(arsenal, &k.ballistics_rules).is_some())
            && let Some(tuning) = held::<Object>(&def, &k.tuning)
            && !tuning.get(&k.muzzle_velocity).is_nil()
        {
            crate::gs_weapon::load_round(&mut shot, arsenal, &read(&def, &k.id), Some(&tuning));
        }
        Some(shot)
    }
}

/// Puts back what [`Turns::shot`] does not always write. The lists are replaced, not emptied: a listener may have kept one.
fn blank(k: &Keys, shot: &mut Obj) {
    for key in [&k.damage_type, &k.splash_type, &k.penetration] {
        write(shot, key, None::<Obj>);
    }
    for key in [&k.deferred, &k.replayed] {
        write(shot, key, false);
    }
    for key in [&k.damages, &k.impacts, &k.penetrations, &k.ricochets] {
        let old = shot.get(key);
        if old.call("is_empty", &[]) != true.to_variant() {
            // Slicing nothing out of a typed array keeps its type.
            shot.set(key, &old.call("slice", &[0.to_variant(), 0.to_variant()]));
        }
    }
    for name in shot.get_meta_list().iter_shared() {
        shot.remove_meta(&name);
    }
}

impl Table {
    fn open(k: &Keys) -> Option<Self> {
        let mut class = godot::tools::try_load::<GDScript>(ROWS).ok()?;
        Some(Self {
            script: class.call(&k.new, &[]).try_to().ok()?,
            defs: Vec::new(),
            known: HashMap::new(),
        })
    }

    /// The number of `def`, read once: a definition is not expected to change after a player carried it.
    fn number(&mut self, k: &Keys, def: &Obj, arsenal: &Obj) -> Option<usize> {
        if let Some(&known) = self.known.get(&def.instance_id()) {
            return known;
        }
        let number = self
            .script
            .call(&k.number, &[def.to_variant()])
            .try_to::<i64>()
            .ok()?;
        let args = [def.to_variant(), arsenal.to_variant()];
        let row = self
            .script
            .call(&k.row_of, &args)
            .try_to::<VarDictionary>()
            .ok()?;
        let at = usize::try_from(number).ok()?;
        let parsed = world_read::weapon(&row, at).map(|(_, def, _)| def);
        let native = parsed.is_some();
        if let Some(parsed) = parsed {
            // A number whose definition did not parse is never asked for, but has to keep its place.
            self.defs.resize(at, parsed.clone());
            self.defs.push(parsed);
        }
        let known = native.then_some(at);
        self.known.insert(def.instance_id(), known);
        known
    }

    /// Every carried weapon as `Arsenal::set_held` takes it, the ones in hand's reach first, then the shelf.
    fn held(&mut self, k: &Keys, arsenal: &Obj) -> Option<Vec<f64>> {
        let slots: AnyDictionary = arsenal.get(&k.slots).try_to().ok()?;
        let shelf: AnyDictionary = arsenal.get(&k.shelf).try_to().ok()?;
        let mut rows = Vec::with_capacity((slots.len() + shelf.len()) * HELD);
        for (number, piece) in slots.iter_shared() {
            self.piece(k, arsenal, (&number, 0.0), &piece, &mut rows)?;
        }
        for (number, list) in shelf.iter_shared() {
            for piece in list.try_to::<AnyArray>().ok()?.iter_shared() {
                self.piece(k, arsenal, (&number, 1.0), &piece, &mut rows)?;
            }
        }
        Some(rows)
    }

    fn piece(
        &mut self,
        k: &Keys,
        arsenal: &Obj,
        (number, stowed): (&Variant, f64),
        piece: &Variant,
        rows: &mut Vec<f64>,
    ) -> Option<()> {
        let piece: Obj = piece.try_to().ok()?;
        let def = held::<Object>(&piece, &k.def)?;
        let def = self.number(k, &def, arsenal)?;
        rows.extend([
            amount(number),
            stowed,
            def as f64,
            amount(&piece.get(&k.magazine)),
            amount(&piece.get(&k.fire_mode_index)),
        ]);
        let state = held::<Object>(&piece, &k.behaviour)
            .and_then(|b| b.get(&k.state).try_to::<AnyDictionary>().ok());
        let keys = [
            &k.since_use,
            &k.bloom,
            &k.motion,
            &k.spread_factor,
            &k.spread_now,
            &k.recoil_n,
            &k.recoil_tick,
            &k.recoil_ax,
            &k.recoil_ay,
        ];
        rows.extend(keys.map(|key| {
            let value = state.as_ref().and_then(|s| s.get(key));
            value.map_or(f64::NAN, |v| amount(&v))
        }));
        Some(())
    }
}

/// Whether the kernel has every rule this arsenal plays by.
fn eligible(k: &Keys, arsenal: &Obj) -> bool {
    ARSENAL.own(arsenal) == 0
        && read(arsenal, &k.ready_for_use)
        && !read::<bool>(arsenal, &k.replaying)
        && held::<Object>(arsenal, &k.spread_rules).is_none_or(|r| SPREAD.own(&r) == 0)
        // `used` carries the script's outcome object.
        && arsenal.get_signal_connection_list(&k.used).is_empty()
}

/// `GSWeaponSpreadRules` as the kernel takes it.
fn spread(k: &Keys, rules: &Obj, rate: i64) -> Option<gs_sim_weapon::Rules> {
    let num = |name: &StringName| read::<f64>(rules, name);
    let recovery = num(&k.recovery);
    let settle = if recovery > 0.0 {
        recovery / rate.max(1) as f64
    } else {
        1000.0
    };
    gs_sim_weapon::Rules::from_row(&[
        f64::from(u8::from(read::<bool>(rules, &k.enabled))),
        num(&k.scale),
        num(&k.mult_hip),
        num(&k.mult_aim),
        num(&k.mult_stand),
        num(&k.mult_walk),
        num(&k.mult_run),
        num(&k.mult_air),
        num(&k.mult_sprint),
        num(&k.mult_slide),
        num(&k.mult_crouch),
        num(&k.walk_speed),
        num(&k.run_speed),
        settle,
        num(&k.max_spread),
    ])
}

fn counts(k: &Keys, arsenal: &Obj, pools: &AnyArray) -> Option<Vec<(i64, i64)>> {
    let ammo = held::<Object>(arsenal, &k.ammo)?;
    let have: AnyDictionary = ammo.get(&k.pools_of).try_to().ok()?;
    let caps: AnyDictionary = ammo.get(&k.caps).try_to().ok()?;
    let of = |from: &AnyDictionary, pool: &Variant| -> i64 {
        from.get(pool)
            .and_then(|v| v.try_to_relaxed().ok())
            .unwrap_or(0)
    };
    let pools = pools.iter_shared();
    Some(
        pools
            .map(|pool| (of(&have, &pool), of(&caps, &pool)))
            .collect(),
    )
}

fn clocks(k: &Keys, arsenal: &Obj) -> [f64; CLOCKS] {
    [
        &k.current,
        &k.previous,
        &k.next_use_tick,
        &k.use_index,
        &k.switch_to,
        &k.switch_done_tick,
        &k.holstering,
        &k.reloading,
        &k.reload_done_tick,
        &k.burst_left,
        &k.charge_started,
        &k.charge_announced,
        &k.held_ticks,
        &k.buffer_until,
    ]
    .map(|name| amount(&arsenal.get(name)))
}

/// A whole number, a flag or a float as the kernel's rows hold them.
fn amount(value: &Variant) -> f64 {
    let whole = || value.try_to::<i64>().map(|v| v as f64);
    let flag = || value.try_to::<bool>().map(|v| f64::from(u8::from(v)));
    let float = value.try_to::<f64>();
    float
        .or_else(|_| whole())
        .or_else(|_| flag())
        .unwrap_or(0.0)
}

fn vec(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn vector(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}
