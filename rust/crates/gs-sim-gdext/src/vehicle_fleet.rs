//! `GSSimVehicleFleet`: whose command drives each vehicle this tick, and the drive itself, in one call for the stock
//! ones. `GSSimVehiclePads`: a look at every spawn pad. `GSSimVehicleWreckClock`: a crash's clock and its smoke.
//!
//! A vehicle whose attach answers no rig, one with an autopilot and one with a command of another class go through
//! `vehicle::chassis` instead, which calls what a game's own script overrides and does the rest.

use std::collections::HashMap;

use godot::builtin::AnyDictionary;
use godot::classes::{Engine, INode, PhysicsServer3D, RigidBody3D, Script};
use godot::prelude::*;
use gs_sim_vehicle::fleet::{
    AXES, Crash, Out, PadAct, PadRules, PadState, PadTimes, distress, sanitise,
};

use crate::any_dict::{edit, element, read as dictionary};
use crate::names::{held, names, read, read_array, read_dict, write};
use crate::stock::Stock;
use crate::vehicle::{GSSimVehicleRig, Names, STRIDE, motion, number};

/// A spawner of a game's own may tick its vehicles itself.
static SPAWNER: Stock = Stock::new("gs_vehicle_spawner.gd", &["tick", "damage"]);

names!(SpawnerKeys {
    authoritative,
    now = "_now",
    stepping = "_stepping",
    deferred = "_deferred",
    run_deferred = "_run_deferred",
    vehicles = "_vehicles",
    fleet = "_fleet",
    chassis,
    command,
    autopilot,
    node,
});

thread_local! {
    static SPAWNER_KEYS: SpawnerKeys = SpawnerKeys::default();
}

/// `GSVehicleSpawner.tick` for gs-sim's own game ticks.
pub(crate) fn spawner_tick(spawner: &mut Gd<Object>, delta: f64) {
    if SPAWNER.own(spawner) & 1 != 0 {
        spawner.call("tick", &[delta.to_variant()]);
        return;
    }
    turn(spawner, delta);
}

/// The vehicles the fleet has no rig for (a craft, an autopilot, an overridden step): each one's command, then its
/// chassis' tick. Looked up again one by one, since a step may destroy a vehicle. `fleet`: which of them the brake
/// holds, and below what speed.
fn drive_own(
    k: &SpawnerKeys,
    spawner: &Gd<Object>,
    fleet: Option<&Gd<GSSimVehicleFleet>>,
    ids: &PackedInt64Array,
    delta: f64,
) {
    for &id in ids.as_slice() {
        let found = read_dict(spawner, &k.vehicles).get(id);
        let Some(Ok(vehicle)) = found.map(|v| v.try_to::<Gd<Object>>()) else {
            continue;
        };
        if !crate::vehicle_people::lives(&vehicle) {
            continue;
        }
        let Some(mut chassis) = held::<Object>(&vehicle, &k.chassis) else {
            continue;
        };
        // Bound for the answer alone: a chassis' own script may ask the spawner anything.
        let park = fleet.and_then(|fleet| fleet.bind().parks(id));
        let command = command_of(k, &vehicle, park, delta);
        crate::vehicle::chassis::ask(&mut chassis, &command, delta);
    }
}

/// The command a vehicle is driven by this tick; nil for nobody's, which still ticks: it coasts, and rolls down hills.
/// A person in the seat beats the autopilot, and with neither the foot brake holds a vehicle that is all but still, or
/// a motorcycle left on a slope rolls until it finds the sea.
fn command_of(
    k: &SpawnerKeys,
    vehicle: &Gd<Object>,
    park: Option<(f64, Gd<Object>)>,
    delta: f64,
) -> Variant {
    if !crate::vehicle_ride::driver(vehicle).is_empty() {
        return vehicle.get(&k.command);
    }
    if let Some(mut pilot) = held::<Object>(vehicle, &k.autopilot) {
        return crate::vehicle_people::autopilot(&mut pilot, vehicle, delta);
    }
    let still = |limit: f64| {
        let speed =
            held::<RigidBody3D>(vehicle, &k.node).map_or(0.0, |body| motion(&body).forward_speed());
        speed.abs() < limit
    };
    match park {
        Some((limit, brake)) if still(limit) => brake.to_variant(),
        _ => Variant::nil(),
    }
}

/// One tick: what was asked between ticks, then every vehicle's drive. The script hears of the queue only when it holds
/// something, and of a vehicle only through what a game's own script overrides.
fn turn(spawner: &mut Gd<Object>, delta: f64) {
    SPAWNER_KEYS.with(|k| {
        if !read::<bool>(spawner, &k.authoritative) {
            return;
        }
        let now = read::<f64>(spawner, &k.now) + delta;
        write(spawner, &k.now, now);
        write(spawner, &k.stepping, true);
        if !read_array(spawner, &k.deferred).is_empty() {
            crate::vehicle_ride::deferred(spawner);
        }
        let vehicles = read_dict(spawner, &k.vehicles);
        let fleet = held::<RefCounted>(spawner, &k.fleet)
            .and_then(|fleet| fleet.try_cast::<GSSimVehicleFleet>().ok());
        let left = match &fleet {
            Some(fleet) => fleet.clone().bind_mut().tick(vehicles, delta),
            None => vehicles
                .iter_shared()
                .filter_map(|(id, _)| id.try_to::<i64>().ok())
                .collect(),
        };
        if !left.is_empty() {
            drive_own(k, spawner, fleet.as_ref(), &left, delta);
        }
        write(spawner, &k.stepping, false);
    });
}

names!(Keys {
    alive,
    chassis,
    node,
    tunables,
    def,
    occupants,
    seats,
    drives,
    id,
    command,
    autopilot,
    handbrake,
    steering,
    ride_height,
    lateral_damping,
    ground_mask,
    _rear_grip_held,
    handbrake_grip_fraction,
    parks_on_brake,
});

/// A command's numbers, in the order [`sanitise`] takes them.
struct Axes([StringName; AXES]);

impl Default for Axes {
    fn default() -> Self {
        Self(
            [
                "throttle",
                "steer",
                "brake",
                "aim_yaw",
                "aim_pitch",
                "pitch",
                "roll",
                "yaw",
            ]
            .map(StringName::from),
        )
    }
}

/// What a vehicle is made of; anything else and it is looked at again.
#[derive(PartialEq)]
struct Parts {
    chassis: Gd<RefCounted>,
    node: InstanceId,
    tunables: Option<InstanceId>,
    def: Option<InstanceId>,
}

struct Attached {
    vehicle: Gd<RefCounted>,
    parts: Parts,
    def: Option<Gd<Object>>,
    /// None: `drive_own` drives it.
    rig: Option<Gd<GSSimVehicleRig>>,
    /// Nobody aboard and all but still, its brake holds it.
    parks: bool,
}

/// Every vehicle's command and drive.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleFleet {
    stock: Option<Gd<Script>>,
    ask: Option<Callable>,
    park_speed: f64,
    /// A command with the foot brake down.
    brake: Option<Gd<Object>>,
    attached: HashMap<i64, Attached>,
    keys: Keys,
    axes: Axes,
    names: Names,
}

#[godot_api]
impl GSSimVehicleFleet {
    /// `command` is `GSVehicleCommand`'s script; an empty vehicle slower than `park_speed` is held by its brake.
    /// `attach` answers the rig of a vehicle not seen before, or null to leave it to the script; it is asked again
    /// when the vehicle's body, chassis, tunables or definition is another one.
    #[func]
    fn configure(&mut self, command: Gd<Script>, park_speed: f64, attach: Callable) {
        crate::calls::hit("GSSimVehicleFleet.configure");
        self.brake = command.clone().call("new", &[]).try_to::<Gd<Object>>().ok();
        if let Some(brake) = &mut self.brake {
            brake.set("brake", &1.0.to_variant());
        }
        self.stock = Some(command);
        self.park_speed = park_speed;
        self.ask = Some(attach);
    }

    /// `GSVehicleSpawner.tick`: one tick of [param spawner] and its vehicles.
    #[func]
    fn run(mut spawner: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimVehicleFleet.run");
        turn(&mut spawner, delta);
    }

    /// Picks each vehicle's command (`vehicles`: instance id to `GSVehicleInstance`) and drives it; returns the ids
    /// the script drives, in order.
    #[func]
    fn tick(&mut self, vehicles: AnyDictionary, delta: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimVehicleFleet.tick");
        let vehicles = dictionary(vehicles);
        if self.attached.len() > vehicles.len() {
            self.attached.retain(|id, _| vehicles.contains_key(*id));
        }
        let step = 1.0 / f64::from(Engine::singleton().get_physics_ticks_per_second().max(1));
        let mut left = PackedInt64Array::new();
        for (id, vehicle) in vehicles.iter_shared() {
            let (Ok(id), Ok(vehicle)) = (id.try_to::<i64>(), vehicle.try_to::<Gd<RefCounted>>())
            else {
                continue;
            };
            let Some(parts) = self.parts(&vehicle) else {
                continue;
            };
            if self.attached.get(&id).is_none_or(|at| at.parts != parts) {
                self.attach(id, &vehicle, parts);
            }
            match self.command_for(id) {
                Some(row) => self.drive(id, row, step, delta),
                None => left.push(id),
            }
        }
        left
    }
}

impl GSSimVehicleFleet {
    /// The speed under which an empty vehicle's brake holds it, and the command that does; None for one that rolls.
    fn parks(&self, id: i64) -> Option<(f64, Gd<Object>)> {
        let parks = self.attached.get(&id).is_some_and(|at| at.parks);
        parks.then_some(self.park_speed).zip(self.brake.clone())
    }

    /// None for a vehicle there is nothing to drive of.
    fn parts(&self, vehicle: &Gd<RefCounted>) -> Option<Parts> {
        let k = &self.keys;
        if !read::<bool>(vehicle, &k.alive) {
            return None;
        }
        let node = held::<Node3D>(vehicle, &k.node)?;
        let chassis = held::<RefCounted>(vehicle, &k.chassis)?;
        Some(Parts {
            node: node.instance_id(),
            tunables: held::<Object>(&chassis, &k.tunables).map(|t| t.instance_id()),
            def: held::<Object>(vehicle, &k.def).map(|d| d.instance_id()),
            chassis,
        })
    }

    /// `row`: throttle, steer, brake and handbrake.
    fn drive(&mut self, id: i64, row: [f64; 4], step: f64, delta: f64) {
        let k = &self.keys;
        let Some(at) = self.attached.get_mut(&id) else {
            return;
        };
        let Some(rig) = &mut at.rig else {
            return;
        };
        let mut rig = rig.bind_mut();
        let chassis = &mut at.parts.chassis;
        let steering: f64 = read(chassis, &k.steering);
        let mut inputs = [0.0; STRIDE];
        inputs[..4].copy_from_slice(&row);
        inputs[4] = steering;
        if rig.floats() {
            inputs[5] = read(chassis, &k.ride_height);
            inputs[6] = read(chassis, &k.lateral_damping);
            inputs[7] = read::<i64>(chassis, &k.ground_mask) as f64;
        } else {
            let on = row[3] != 0.0;
            let was: bool = read(chassis, &k._rear_grip_held);
            let loose = on
                && held::<Object>(chassis, &k.tunables)
                    .is_some_and(|t| number(&t, &k.handbrake_grip_fraction) < 1.0);
            if loose != was {
                if let Some(tunables) = held::<Object>(chassis, &k.tunables) {
                    crate::vehicle::wheeled::rear(&mut chassis.clone().upcast(), &tunables, loose);
                }
            }
        }
        let turned = rig.drive(&self.names, &inputs, step, delta);
        if turned.to_bits() != steering.to_bits() {
            write(chassis, &k.steering, turned);
        }
    }

    fn attach(&mut self, id: i64, vehicle: &Gd<RefCounted>, mut parts: Parts) {
        let rig = self
            .ask
            .as_ref()
            .and_then(|ask| ask.call(&[vehicle.to_variant()]).try_to().ok());
        let parks = parts
            .chassis
            .call(&self.keys.parks_on_brake, &[])
            .booleanize();
        self.attached.insert(
            id,
            Attached {
                vehicle: vehicle.clone(),
                def: held::<Object>(vehicle, &self.keys.def),
                parts,
                rig,
                parks,
            },
        );
    }

    /// Throttle, steer, brake and handbrake of an attached vehicle; None when it is the script's.
    fn command_for(&self, id: i64) -> Option<[f64; 4]> {
        let k = &self.keys;
        let at = self.attached.get(&id).filter(|at| at.rig.is_some())?;
        if self.driven(&at.vehicle, at.def.as_ref()) {
            return match held::<RefCounted>(&at.vehicle, &k.command) {
                None => Some([0.0; 4]),
                Some(command) => self.command(command),
            };
        }
        if held::<Object>(&at.vehicle, &k.autopilot).is_some() {
            return None;
        }
        let still = || {
            let speed = held::<RigidBody3D>(&at.vehicle, &k.node)
                .map_or(0.0, |body| motion(&body).forward_speed());
            speed.abs() < self.park_speed
        };
        let brake = if at.parks && still() { 1.0 } else { 0.0 };
        Some([0.0, 0.0, brake, 0.0])
    }

    /// Whether somebody is in the first taken seat that drives.
    fn driven(&self, vehicle: &Gd<RefCounted>, def: Option<&Gd<Object>>) -> bool {
        let k = &self.keys;
        let occupants = element(&vehicle.get(&k.occupants));
        let Some(def) = def.filter(|_| !occupants.is_empty()) else {
            return false;
        };
        let Ok(seats) = def.get(&k.seats).try_to::<godot::builtin::AnyArray>() else {
            return false;
        };
        seats
            .iter_shared()
            .filter_map(|seat| seat.try_to::<Gd<Object>>().ok())
            .filter(|seat| read(seat, &k.drives))
            .find_map(|seat| occupants.get(&seat.get(&k.id)))
            .is_some_and(|rider| !rider.stringify().is_empty())
    }

    /// A stock command made safe in place, as the chassis takes it; None for one of another class.
    fn command(&self, mut command: Gd<RefCounted>) -> Option<[f64; 4]> {
        let script = command.get_script();
        if self.stock.is_none() || script != self.stock {
            return None;
        }
        let raw: [f64; AXES] = std::array::from_fn(|i| read(&command, &self.axes.0[i]));
        let safe = sanitise(raw);
        for (i, name) in self.axes.0.iter().enumerate() {
            if safe[i].to_bits() != raw[i].to_bits() {
                write(&mut command, name, safe[i]);
            }
        }
        let hand = f64::from(u8::from(read::<bool>(&command, &self.keys.handbrake)));
        Some([safe[0], safe[1], safe[2], hand])
    }
}

names!(PadKeys {
    pad,
    vehicle,
    wait,
    away,
    on,
    turn,
    limit,
    enabled,
    min_players,
    max_players,
    abandon_sec,
    pos,
    alive,
    node,
    occupants,
});

/// A look at the spawn pads and at the vehicles whose pad went while somebody was in them.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehiclePads {
    hold: f64,
    away: f32,
    abandon: f64,
    keys: PadKeys,
}

#[godot_api]
impl GSSimVehiclePads {
    /// `hold`: how long a player count has to last. `away`: metres that are off the pad. `abandon`: an abandoned
    /// vehicle's seconds where the pad names none.
    #[func]
    fn configure(&mut self, hold: f64, away: f64, abandon: f64) {
        crate::calls::hit("GSSimVehiclePads.configure");
        self.hold = hold;
        self.away = away as f32;
        self.abandon = abandon;
    }

    /// Updates each of `states` in place, `players` in the match (-1: not counted), and answers one number for each:
    /// 1 fill it once it is clear, 2 its vehicle is gone, 3 let its vehicle go, 0 nothing.
    #[func]
    fn step(
        &self,
        states: VarArray,
        vehicles: AnyDictionary,
        players: i64,
        delta: f64,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimVehiclePads.step");
        let vehicles = dictionary(vehicles);
        let players = (players >= 0).then_some(players);
        states
            .iter_shared()
            .map(|state| match state.try_to::<VarDictionary>() {
                Ok(mut state) => match self.look(&mut state, &vehicles, players, delta) {
                    PadAct::Nothing => 0,
                    PadAct::Fill => 1,
                    PadAct::Gone => 2,
                    PadAct::LetGo => 3,
                },
                Err(_) => 0,
            })
            .collect()
    }

    /// Ages `strays` (instance id to away and limit): one that is gone or whose time is up leaves the list, and those
    /// whose time is up are returned, to be removed.
    #[func]
    fn strays(
        &self,
        strays: AnyDictionary,
        vehicles: AnyDictionary,
        delta: f64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimVehiclePads.strays");
        let k = &self.keys;
        let vehicles = dictionary(vehicles);
        let mut out = PackedInt64Array::new();
        edit(strays, |strays| {
            for id in strays.keys_array().iter_shared() {
                let mut stray = element(&strays.get(&id).unwrap_or_default());
                let Some(vehicle) = vehicles
                    .get(&id)
                    .and_then(|v| v.try_to::<Gd<Object>>().ok())
                else {
                    strays.remove(&id);
                    continue;
                };
                let empty = element(&vehicle.get(&k.occupants)).is_empty();
                let away = if empty {
                    num(&stray, &k.away) + delta
                } else {
                    0.0
                };
                stray.set(&k.away, away);
                if empty && away >= num(&stray, &k.limit) {
                    strays.remove(&id);
                    out.push(id.try_to_relaxed::<i64>().unwrap_or_default());
                }
            }
        });
        out
    }
}

/// A number of a pad, whole or not.
fn num(d: &VarDictionary, key: &StringName) -> f64 {
    d.get(key).map_or(0.0, |v| {
        v.try_to::<f64>()
            .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
            .unwrap_or(0.0)
    })
}

impl GSSimVehiclePads {
    fn look(
        &self,
        state: &mut VarDictionary,
        vehicles: &VarDictionary,
        players: Option<i64>,
        delta: f64,
    ) -> PadAct {
        let k = &self.keys;
        let pad = element(&state.get(&k.pad).unwrap_or_default());
        if !pad.get(&k.enabled).is_some_and(|on| on.booleanize()) {
            return PadAct::Nothing;
        }
        let rules = PadRules {
            low: num(&pad, &k.min_players) as i64,
            high: num(&pad, &k.max_players) as i64,
            abandon_sec: num(&pad, &k.abandon_sec),
        };
        let was = PadState {
            wait: num(state, &k.wait),
            away: num(state, &k.away),
            on: state.get(&k.on).and_then(|on| on.try_to().ok()),
            turn: num(state, &k.turn),
        };
        let mut now = was;
        let times = PadTimes {
            hold: self.hold,
            abandon: self.abandon,
        };
        let act = now.step(
            &rules,
            self.out(state, &pad, vehicles),
            players,
            &times,
            delta,
        );
        if now.wait != was.wait {
            state.set(&k.wait, now.wait);
        }
        if now.away != was.away {
            state.set(&k.away, now.away);
        }
        if now.turn != was.turn {
            state.set(&k.turn, now.turn);
        }
        if let Some(on) = now.on.filter(|_| now.on != was.on) {
            state.set(&k.on, on);
        }
        act
    }

    fn out(&self, state: &VarDictionary, pad: &VarDictionary, vehicles: &VarDictionary) -> Out {
        let k = &self.keys;
        let id = num(state, &k.vehicle) as i64;
        if id == 0 {
            return Out::None;
        }
        let live = vehicles
            .get(id)
            .and_then(|v| v.try_to::<Gd<Object>>().ok())
            .filter(|v| read(v, &k.alive));
        let Some((vehicle, node)) =
            live.and_then(|v| held::<Node3D>(&v, &k.node).map(|node| (v, node)))
        else {
            return Out::Gone;
        };
        let at = node.get_global_transform();
        let pos = pad
            .get(&k.pos)
            .and_then(|p| p.try_to::<Vector3>().ok())
            .unwrap_or_default();
        Out::There {
            empty: element(&vehicle.get(&k.occupants)).is_empty(),
            home: at.origin.distance_to(pos) <= self.away
                && at.basis.col_b().dot(Vector3::UP) >= 0.0,
        }
    }
}

const TUMBLING: i64 = 1;
const BURNING: i64 = 2;
/// How much more broken it has to look before the smoke changes.
const VISIBLE: f64 = 0.02;

names!(WreckKeys {
    body,
    breakage,
    damage,
    phase,
    simulate,
    impacts,
    fuse,
    min_tumble,
    rest_speed,
    impact_dv,
    impact_gap,
    _time,
    _since_impact,
    _shown,
    _update_plumes,
    explode,
    hit,
    parts,
    wheels,
    kind,
    health,
    lost,
    state,
    wear,
});

/// Times the crash of the `GSVehicleWreck` it is a child of and keeps its smoke in step with the damage; the blast,
/// the plumes and what an impact tears off stay the script's.
#[derive(GodotClass)]
#[class(base = Node)]
pub struct GSSimVehicleWreckClock {
    keys: WreckKeys,
    cargo: StringName,
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimVehicleWreckClock {
    fn init(base: Base<Node>) -> Self {
        Self {
            keys: WreckKeys::default(),
            cargo: "cargo".into(),
            base,
        }
    }

    fn physics_process(&mut self, delta: f64) {
        let k = &self.keys;
        let Some(mut wreck) = self.base().get_parent() else {
            return;
        };
        if read::<i64>(&wreck, &k.phase) != TUMBLING {
            return;
        }
        let (Some(body), Some(breakage)) = (
            held::<RigidBody3D>(&wreck, &k.body),
            held::<Object>(&wreck, &k.breakage),
        ) else {
            return;
        };
        if !read::<bool>(&breakage, &k.simulate) {
            return;
        }
        let time = number(&wreck.clone().upcast(), &k._time) + delta;
        let since = number(&wreck.clone().upcast(), &k._since_impact) + delta;
        write(&mut wreck, &k._time, time);
        write(&mut wreck, &k._since_impact, since);
        if since >= read(&wreck, &k.impact_gap) {
            self.scrape(&wreck, &body, breakage);
        }
        let crash = Crash {
            fuse: read(&wreck, &k.fuse),
            min_tumble: read(&wreck, &k.min_tumble),
            rest_speed: read(&wreck, &k.rest_speed),
        };
        let speed = f64::from(body.get_linear_velocity().length());
        if crash.over(time, read(&wreck, &k.impacts), speed) {
            wreck.call(&k.explode, &[]);
        }
    }

    fn process(&mut self, _delta: f64) {
        let k = &self.keys;
        let Some(mut wreck) = self.base().get_parent() else {
            return;
        };
        let damage = held::<Object>(&wreck, &k.breakage)
            .filter(|_| held::<RigidBody3D>(&wreck, &k.body).is_some())
            .and_then(|b| held::<Object>(&b, &k.damage));
        let Some(damage) = damage else {
            return;
        };
        let level = if read::<i64>(&wreck, &k.phase) == BURNING {
            1.0
        } else {
            self.broken(&damage)
        };
        if (level - read::<f64>(&wreck, &k._shown)).abs() > VISIBLE {
            write(&mut wreck, &k._shown, level);
            wreck.call(&k._update_plumes, &[level.to_variant()]);
        }
    }
}

#[godot_api]
impl GSSimVehicleWreckClock {}

impl GSSimVehicleWreckClock {
    /// A wreck lying against something keeps breaking there.
    fn scrape(&self, wreck: &Gd<Node>, body: &Gd<RigidBody3D>, mut breakage: Gd<Object>) {
        let Some(state) = PhysicsServer3D::singleton()
            .body_get_direct_state(body.get_rid())
            .filter(|s| s.get_contact_count() > 0)
        else {
            return;
        };
        let at = body.to_local(state.get_contact_local_position(0));
        let dv = read::<f64>(wreck, &self.keys.impact_dv).max(1.0) * 3.0;
        breakage.call(&self.keys.hit, &[at.to_variant(), dv.to_variant()]);
    }

    fn broken(&self, damage: &Gd<Object>) -> f64 {
        let k = &self.keys;
        let parts = element(&damage.get(&k.parts));
        let wheels = damage
            .get(&k.wheels)
            .try_to::<godot::builtin::AnyArray>()
            .ok();
        let off = parts
            .iter_shared()
            .filter_map(|(_, part)| part.try_to::<Gd<Object>>().ok())
            .filter(|part| read::<StringName>(part, &k.kind) != self.cargo)
            .map(|part| {
                if read(&part, &k.lost) {
                    1.0
                } else {
                    1.0 - read::<f64>(&part, &k.health)
                }
            });
        let worn = wheels
            .iter()
            .flat_map(|w| w.iter_shared())
            .filter_map(|wheel| wheel.try_to::<Gd<Object>>().ok())
            .map(|wheel| {
                if read::<i64>(&wheel, &k.state) != 0 {
                    1.0
                } else {
                    read(&wheel, &k.wear)
                }
            });
        distress(off.chain(worn))
    }
}

/// Apply a hit to a live hull. Destruction is a lifecycle transition and may remove the vehicle.
pub(crate) fn damage(spawner: &mut Gd<Object>, id: i64, amount: f64, by: StringName) {
    crate::vehicle_ride::damage(spawner, id, amount, &by);
}
