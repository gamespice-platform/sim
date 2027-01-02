//! Small stock methods of GameSpice scripts (a body's stance, the eye, the cone on screen, a vehicle's guns), answered
//! from the script's own fields. A class that overrides one, or that does not extend the stock script, is asked in script.

use godot::builtin::AnyArray;
use godot::classes::Node3D;
use godot::prelude::*;

use crate::names::{alive, held, names, read, read_array, read_dict, write};
use crate::stock::Stock;

names!(Keys {
    // a body's state, its motor and its tunables
    _f,
    is_grounded,
    is_crouched,
    horizontal_speed,
    eye_position,
    tunables,
    stand_height,
    crouch_height,
    radius,
    // a sampler
    look_at_angles,
    yaw,
    pitch,
    pitch_min,
    pitch_max,
    _mouse_delta,
    // the teams of a match
    team_of,
    scoreboard,
    _records,
    team,
    // the cone on screen
    arsenal,
    controller,
    state,
    spread_rules,
    enabled,
    spread_degrees,
    spread_now,
    spread_for,
    spread,
    spread_moving,
    spread_airborne,
    spread_crouched,
    spread_speed_ref,
    behaviour,
    crosshair_scale,
    def,
    tuning,
    tags,
    set_spread,
    close_sec,
    _target_degrees,
    _spread_degrees,
    // a vehicle's guns
    ammo,
    aim,
    is_reloading,
    muzzle_transform,
    vehicle,
    node,
    _ids,
    _rows,
    _ammo,
    _muzzles,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

type Obj = Gd<Object>;

/// Whether `of` runs the stock script's own methods.
fn stock(rules: &Stock, of: &Obj) -> bool {
    rules.own(of) == 0 && rules.extends(of)
}

fn number(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|whole| whole as f64))
        .unwrap_or(0.0)
}

static STATE: Stock = Stock::new(
    "gs_fps_state.gd",
    &["is_grounded", "is_crouched", "horizontal_speed"],
);
/// Where `GSFpsState._f` keeps them.
const VELOCITY_X: usize = 3;
const VELOCITY_Z: usize = 5;
const MODE: usize = 9;
const CROUCH: usize = 30;

/// How a body stands: `GSFpsState.is_grounded()`, `is_crouched()` and `horizontal_speed()`.
#[derive(Clone, Copy, Default)]
pub(crate) struct Stance {
    pub(crate) grounded: bool,
    pub(crate) crouched: bool,
    pub(crate) speed: f64,
}

pub(crate) fn stance(state: &Obj) -> Stance {
    KEYS.with(|k| {
        if stock(&STATE, state) {
            let cols: PackedFloat64Array = read(state, &k._f);
            let cols = cols.as_slice();
            if cols.len() > CROUCH {
                let flat = Vector2::new(cols[VELOCITY_X] as f32, cols[VELOCITY_Z] as f32);
                return Stance {
                    grounded: cols[MODE] as i64 == 0,
                    crouched: cols[CROUCH] > 0.001,
                    speed: f64::from(flat.length()),
                };
            }
        }
        let mut state = state.clone();
        Stance {
            grounded: state.call(&k.is_grounded, &[]).booleanize(),
            crouched: state.call(&k.is_crouched, &[]).booleanize(),
            speed: number(&state.call(&k.horizontal_speed, &[])),
        }
    })
}

static MOTOR: Stock = Stock::new("gs_fps_motor.gd", &["eye_position", "_height"]);
static TUNABLES: Stock = Stock::new("gs_fps_tunables.gd", &["height_at"]);

/// `GSFpsMotor.eye_position(state)`; `None` when a script answered something else than a place.
pub(crate) fn eye(motor: &Obj, state: &Obj) -> Option<Vector3> {
    KEYS.with(|k| {
        if stock(&MOTOR, motor)
            && let Some(tunables) = held::<Object>(motor, &k.tunables)
            && stock(&TUNABLES, &tunables)
        {
            let get = |name: &StringName| read::<f64>(&tunables, name);
            let crouch = crate::fps_state::read::<f64>(state, "crouch_fraction").clamp(0.0, 1.0);
            let stand = get(&k.stand_height);
            let height = stand + (get(&k.crouch_height) - stand) * crouch;
            let up = (height - get(&k.radius) * 0.5) as f32;
            return Some(crate::fps_state::read::<Vector3>(state, "position") + Vector3::UP * up);
        }
        let mut motor = motor.clone();
        let at = motor.call(&k.eye_position, &[state.to_variant()]);
        at.try_to().ok()
    })
}

static SAMPLER: Stock = Stock::new("gs_fps_sampler.gd", &["look_at_angles"]);

/// `GSFpsSampler.look_at_angles(yaw, pitch)`, in degrees.
pub(crate) fn look_at(sampler: &mut Obj, yaw: f64, pitch: f64) {
    KEYS.with(|k| {
        let tunables = held::<Object>(sampler, &k.tunables);
        let Some(tunables) = tunables.filter(|_| stock(&SAMPLER, sampler)) else {
            sampler.call(&k.look_at_angles, &[yaw.to_variant(), pitch.to_variant()]);
            return;
        };
        let turned = (yaw + 180.0).rem_euclid(360.0) - 180.0;
        let low: f64 = read(&tunables, &k.pitch_min);
        let high: f64 = read(&tunables, &k.pitch_max);
        write(sampler, &k.yaw, turned);
        write(sampler, &k.pitch, pitch.min(high).max(low));
        write(sampler, &k._mouse_delta, Vector2::ZERO);
    });
}

static TEAMS: Stock = Stock::new("gs_team_manager.gd", &["team_of"]);
static SCOREBOARD: Stock = Stock::new("gs_scoreboard.gd", &["find"]);

/// `GSTeamManager.team_of(key)`: 0 without a scoreboard or a record.
pub(crate) fn team_of(teams: &Obj, key: &str) -> i64 {
    KEYS.with(|k| {
        if stock(&TEAMS, teams) {
            let Some(scores) = held::<Object>(teams, &k.scoreboard) else {
                return 0;
            };
            if stock(&SCOREBOARD, &scores) {
                let record = read_dict(&scores, &k._records).get(key);
                let record = record.and_then(|r| r.try_to::<Option<Obj>>().ok().flatten());
                return record.map_or(0, |record| read(&record, &k.team));
            }
        }
        let side = teams.clone().call(&k.team_of, &[key.to_variant()]);
        side.try_to_relaxed().unwrap_or(0)
    })
}

static PLAYER: Stock = Stock::new("fc_player.gd", &["spread_degrees"]);
static ARSENAL: Stock = Stock::new("gs_weapon_arsenal.gd", &["spread_now", "crosshair_scale"]);
static BALLISTICS: Stock = Stock::new(
    "gs_weapon_ballistics.gd",
    &["spread_for", "crosshair_scale_for", "class_crosshair_scale"],
);
const SPREAD_FOR: u32 = 1;

/// The weapon in hand.
fn slot(arsenal: &Obj) -> Option<Obj> {
    let slot = crate::held_slot::current(arsenal);
    slot.try_to::<Option<Obj>>().ok().flatten()
}

/// `GSWeaponBallistics.spread_for(speed, airborne, crouched)`.
fn spread_for(k: &Keys, tuning: &Obj, at: Stance) -> f64 {
    if BALLISTICS.own(tuning) & SPREAD_FOR != 0 {
        let args = vslice![at.speed, !at.grounded, at.crouched];
        return number(&tuning.clone().call(&k.spread_for, args));
    }
    let get = |name: &StringName| read::<f64>(tuning, name);
    let still = get(&k.spread);
    let widest = still.max(get(&k.spread_moving));
    if !at.grounded {
        return get(&k.spread_airborne).max(widest);
    }
    let moving = (at.speed / get(&k.spread_speed_ref).max(0.001)).clamp(0.0, 1.0);
    let base = still + (widest - still) * moving;
    if at.crouched {
        base * get(&k.spread_crouched).min(1.0)
    } else {
        base
    }
}

/// `FcPlayer.spread_degrees()`: the cone of the weapon in hand.
pub(crate) fn spread_degrees(player: &Obj) -> f64 {
    KEYS.with(|k| {
        let arsenal = held::<Object>(player, &k.arsenal);
        let Some(arsenal) = arsenal.filter(|_| stock(&PLAYER, player)) else {
            return number(&player.clone().call(&k.spread_degrees, &[]));
        };
        if held::<Object>(&arsenal, &k.spread_rules).is_some_and(|r| read(&r, &k.enabled)) {
            return spread_now(&arsenal);
        }
        let def = slot(&arsenal).and_then(|slot| held::<Object>(&slot, &k.def));
        let tuning = def.and_then(|def| held::<Object>(&def, &k.tuning));
        let Some(tuning) = tuning.filter(|t| BALLISTICS.extends(t)) else {
            return 0.0;
        };
        let state = held::<Object>(player, &k.controller);
        let state = state.and_then(|c| held::<Object>(&c, &k.state));
        state.map_or(0.0, |state| spread_for(k, &tuning, stance(&state)))
    })
}

/// `GSWeaponArsenal.spread_now()`: the cone of the weapon in hand, after its bloom.
pub(crate) fn spread_now(arsenal: &Obj) -> f64 {
    KEYS.with(|k| {
        if !ARSENAL.extends(arsenal) || ARSENAL.own(arsenal) & 1 != 0 {
            return number(&arsenal.clone().call(&k.spread_now, &[]));
        }
        slot(arsenal)
            .and_then(|slot| held::<Object>(&slot, &k.behaviour))
            .map_or(0.0, |behaviour| crate::gs_weapon::spread_now(&behaviour))
    })
}

/// `GSWeaponBallistics.class_crosshair_scale(tags)`.
fn class_scale(tags: &AnyArray) -> f64 {
    let has = |wanted: &[&str]| {
        tags.iter_shared()
            .any(|tag| wanted.contains(&tag.to_string().as_str()))
    };
    if has(&["sniper", "scoped"]) {
        1.25
    } else if has(&["smg", "ar", "lmg", "automatic"]) {
        0.85
    } else {
        1.0
    }
}

/// `GSWeaponArsenal.crosshair_scale()`: the weapon's own, its ballistics', else its class's.
pub(crate) fn crosshair_scale(arsenal: &Obj) -> f64 {
    KEYS.with(|k| {
        if ARSENAL.extends(arsenal) && ARSENAL.own(arsenal) & 2 == 0 {
            let def = slot(arsenal).and_then(|slot| held::<Object>(&slot, &k.def));
            let Some(def) = def else {
                return 1.0;
            };
            let own: f64 = read(&def, &k.crosshair_scale);
            if own > 0.0 {
                return own;
            }
            let tuning = held::<Object>(&def, &k.tuning);
            let Some(tuning) = tuning.filter(|t| BALLISTICS.extends(t)) else {
                return 1.0;
            };
            let tuned: f64 = read(&tuning, &k.crosshair_scale);
            if BALLISTICS.own(&tuning) & !SPREAD_FOR == 0 {
                return if tuned > 0.0 {
                    tuned
                } else {
                    class_scale(&read_array(&def, &k.tags))
                };
            }
        }
        number(&arsenal.clone().call(&k.crosshair_scale, &[]))
    })
}

static CROSSHAIR: Stock = Stock::new("gs_crosshair.gd", &["set_spread", "_on_value"]);

/// `GSCrosshair.set_spread(degrees)`.
pub(crate) fn open_crosshair(crosshair: &mut Obj, degrees: f64) {
    KEYS.with(|k| {
        let canvas = crosshair.clone().try_cast::<godot::classes::CanvasItem>();
        let Some(mut canvas) = canvas.ok().filter(|_| stock(&CROSSHAIR, crosshair)) else {
            crosshair.call(&k.set_spread, &[degrees.to_variant()]);
            return;
        };
        write(crosshair, &k._target_degrees, degrees);
        let shown: f64 = read(crosshair, &k._spread_degrees);
        if read::<f64>(crosshair, &k.close_sec) <= 0.0 || degrees >= shown {
            write(crosshair, &k._spread_degrees, degrees);
        }
        canvas.queue_redraw();
    });
}

static MOUNTS: Stock = Stock::new(
    "gs_vehicle_mounts.gd",
    &["ammo", "aim", "is_reloading", "muzzle_transform"],
);
/// `GSVehiclePhysics.MOUNT_ROW`: a mount's yaw and pitch first, its reload left at [`RELOAD`].
const MOUNT_ROW: usize = 11;
const RELOAD: usize = 9;

/// One gun of a vehicle as `GSVehicleMounts` answers for it.
pub(crate) struct Gun {
    pub(crate) rounds: i64,
    pub(crate) aim: Vector2,
    pub(crate) reloading: bool,
}

fn index_of(k: &Keys, mounts: &Obj, id: &StringName) -> Option<usize> {
    let ids = read_array(mounts, &k._ids);
    ids.iter_shared().position(|own| {
        own.try_to_relaxed::<StringName>()
            .is_ok_and(|own| own == *id)
    })
}

/// The aim row of gun `at`: yaw, pitch and the seconds of reload left.
fn row_of(k: &Keys, mounts: &Obj, at: usize) -> Option<[f64; 3]> {
    let rows: PackedFloat64Array = read(mounts, &k._rows);
    let row = rows.as_slice().get(at * MOUNT_ROW..(at + 1) * MOUNT_ROW)?;
    Some([row[0], row[1], row[RELOAD]])
}

/// `ammo(id)`, `aim(id)` and `is_reloading(id)`.
pub(crate) fn gun(mounts: &Obj, id: &StringName) -> Gun {
    KEYS.with(|k| {
        if !stock(&MOUNTS, mounts) {
            let mut mounts = mounts.clone();
            let id = [id.to_variant()];
            return Gun {
                rounds: mounts.call(&k.ammo, &id).try_to_relaxed().unwrap_or(0),
                aim: mounts.call(&k.aim, &id).try_to().unwrap_or_default(),
                reloading: mounts.call(&k.is_reloading, &id).booleanize(),
            };
        }
        let at = index_of(k, mounts, id);
        let row = at.and_then(|at| row_of(k, mounts, at)).unwrap_or_default();
        let ammo: PackedInt32Array = read(mounts, &k._ammo);
        let rounds = at.and_then(|at| ammo.as_slice().get(at).copied());
        Gun {
            rounds: i64::from(rounds.unwrap_or(0)),
            aim: Vector2::new(row[0] as f32, row[1] as f32),
            reloading: row[2] > 0.0,
        }
    })
}

/// `muzzle_transform(id)`: the gun's marker, else the hull turned by the gun's aim.
pub(crate) fn muzzle(mounts: &Obj, id: &StringName) -> Transform3D {
    KEYS.with(|k| {
        if !stock(&MOUNTS, mounts) {
            let at = mounts.clone().call(&k.muzzle_transform, &[id.to_variant()]);
            return at.try_to().unwrap_or(Transform3D::IDENTITY);
        }
        let Some(at) = index_of(k, mounts, id) else {
            return Transform3D::IDENTITY;
        };
        let marker = read_array(mounts, &k._muzzles).get(at);
        let marker = marker.and_then(|m| m.try_to::<Option<Gd<Node3D>>>().ok().flatten());
        if let Some(marker) = marker.filter(|m| m.is_inside_tree()) {
            return marker.get_global_transform();
        }
        let node = held::<Object>(mounts, &k.vehicle).and_then(|v| alive::<Node3D>(&v, &k.node));
        let hull = node
            .filter(|node| node.is_inside_tree())
            .map_or(Transform3D::IDENTITY, |node| node.get_global_transform());
        let [yaw, pitch, _] = row_of(k, mounts, at).unwrap_or_default();
        let turn = Basis::from_axis_angle(Vector3::UP, yaw as f32)
            * Basis::from_axis_angle(Vector3::RIGHT, pitch as f32);
        hull * Transform3D::new(turn, Vector3::ZERO)
    })
}
