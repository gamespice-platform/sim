//! Fatal Contact's bots walking to a vehicle on the server, and its vehicles' mounts turning: one call a tick each. A
//! script is called for a route search, a boarding and a finished reload.

use std::collections::HashMap;
use std::mem::take;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_math::rad_to_deg;
use gs_sim_vehicle::craft;
use gs_sim_vehicle::people::Walk;

use super::fleet;
use crate::stock::Stock;
use crate::vehicle::turn_mounts;
use crate::vehicle_game::{object, v3};
use crate::vehicle_match::{alive, by_id, dict, vector, whole};
use crate::vehicle_people::reach;

static MOUNTS: Stock = Stock::new("gs_vehicle_mounts.gd", &["step", "_pose", "_refill"]);
const STEP: u32 = 1;
const POSE: u32 = 1 << 1;

/// One bot on its way to a seat.
struct Bound {
    bot: i64,
    vehicle: i64,
    seat: StringName,
    /// The tick it gives up at.
    until: i64,
    walk: Walk,
}

enum Next {
    /// Nothing left to walk to.
    Stop,
    GiveUp,
    Board,
    To(Vector3),
}

/// The bots on their way to a vehicle, by the game's own routes.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcVehicleFoot {
    /// `route(from, to)`: a `PackedVector3Array`, empty for no way there, null when this tick's searches are spent.
    #[var]
    #[init(val = Callable::invalid())]
    route: Callable,
    /// How near the hull a bot boards, metres, and how near the middle of a vehicle that measures no hull.
    #[var]
    hull_reach: f64,
    #[var]
    middle_reach: f64,
    /// Without a route a bot walks straight at a vehicle this near, metres.
    #[var]
    straight: f64,
    /// Ticks a bot leaves vehicles alone after it gave up.
    #[var]
    rest_ticks: i64,
    bound: Vec<Bound>,
    /// Bot id -> the tick it may look for a vehicle again.
    rest: HashMap<i64, i64>,
}

struct Rules {
    route: Callable,
    hull_reach: f64,
    middle_reach: f64,
    straight: f64,
}

impl Rules {
    /// The corner to walk to now, or `None` when there is no way and the vehicle is far.
    fn corner(&self, bound: &mut Bound, from: Vector3, to: Vector3, delta: f64) -> Option<Vector3> {
        if bound.walk.tick(v3(to), delta) && self.route.is_valid() {
            let found = self.route.call(&[from.to_variant(), to.to_variant()]);
            let points = (found.get_type() == VariantType::PACKED_VECTOR3_ARRAY).then(|| {
                let points: PackedVector3Array = found.to();
                points.as_slice().iter().map(|&p| v3(p)).collect::<Vec<_>>()
            });
            let no_way = points.as_ref().is_some_and(Vec::is_empty);
            bound.walk.found(v3(to), points);
            if no_way && f64::from(from.distance_squared_to(to)) > self.straight * self.straight {
                return None;
            }
        }
        let at = bound.walk.ahead(v3(from), v3(to));
        Some(Vector3::new(at.x, at.y, at.z))
    }

    fn next(
        &self,
        bound: &mut Bound,
        player: Option<&Gd<Object>>,
        vehicle: Option<&Gd<Object>>,
        now: i64,
        delta: f64,
    ) -> Next {
        let (Some(player), Some(vehicle)) = (player, vehicle) else {
            return Next::Stop;
        };
        let node = object(vehicle, "node").and_then(|n| n.try_cast::<Node3D>().ok());
        let Some(node) = node.filter(|_| vehicle.get("alive").booleanize() && alive(player)) else {
            return Next::Stop;
        };
        if dict(vehicle, "occupants").contains_key(&bound.seat) {
            return Next::Stop;
        }
        if now >= bound.until {
            return Next::GiveUp;
        }
        let (from, to) = (vector(player, "position"), node.get_global_position());
        let near = match reach(vehicle, &node, from) {
            Some(far) => far <= self.hull_reach,
            None => f64::from(from.distance_to(to)) <= self.middle_reach,
        };
        if near {
            return Next::Board;
        }
        self.corner(bound, from, to, delta)
            .map_or(Next::GiveUp, Next::To)
    }
}

/// Bot `id`'s command turned towards `to`, walking forward. The command is a copy: the given one may be kept elsewhere.
fn walk_to(commands: &mut VarDictionary, id: i64, from: Vector3, to: Vector3) {
    let Some(pair) = commands.get(id).and_then(|p| p.try_to::<AnyArray>().ok()) else {
        return;
    };
    if pair.len() < 2 {
        return;
    }
    let Ok(given) = pair.at(0).try_to::<Gd<Object>>() else {
        return;
    };
    let copy = crate::command_copy::of(&given);
    if let Ok(mut order) = copy.try_to::<Gd<Object>>() {
        let yaw = f64::from(from.x - to.x).atan2(f64::from(from.z - to.z));
        order.set("yaw", &rad_to_deg(yaw).to_variant());
        order.set("pitch", &0.0f64.to_variant());
        order.set("move", &Vector2::new(0.0, 1.0).to_variant());
    }
    commands.set(id, &varray![&copy, &pair.at(1)]);
}

#[godot_api]
impl GSSimFcVehicleFoot {
    /// Sends [param bot] to a seat of a vehicle until tick [param until].
    #[func]
    pub(crate) fn send(&mut self, bot: i64, vehicle: i64, seat: StringName, until: i64) {
        crate::calls::hit("GSSimFcVehicleFoot.send");
        self.bound.retain(|b| b.bot != bot);
        self.bound.push(Bound {
            bot,
            vehicle,
            seat,
            until,
            walk: Walk::default(),
        });
    }

    /// Whether [param bot] is on its way to a vehicle, or still leaves them alone after giving up.
    #[func]
    pub(crate) fn busy(&self, bot: i64, now: i64) -> bool {
        crate::calls::hit("GSSimFcVehicleFoot.busy");
        self.bound.iter().any(|b| b.bot == bot) || self.rest.get(&bot).is_some_and(|&t| now < t)
    }

    /// One tick: every bot on its way has its command turned towards the vehicle, and boards within reach by
    /// `vehicles.board(player, vehicle, seat)`. `players` is id -> player.
    #[func(gd_self)]
    pub(crate) fn walk(
        mut this: Gd<Self>,
        mut vehicles: Gd<Object>,
        players: AnyDictionary,
        mut commands: VarDictionary,
        now: i64,
        delta: f64,
    ) {
        crate::calls::hit("GSSimFcVehicleFoot.walk");
        let (bound, rules, rest_ticks) = {
            let mut me = this.bind_mut();
            if me.bound.is_empty() {
                return;
            }
            let rules = Rules {
                route: me.route.clone(),
                hull_reach: me.hull_reach,
                middle_reach: me.middle_reach,
                straight: me.straight,
            };
            (take(&mut me.bound), rules, me.rest_ticks)
        };
        let cars = by_id(&fleet(&mut vehicles), "instance_id");
        let mut kept = Vec::with_capacity(bound.len());
        let mut tired = Vec::new();
        for mut one in bound {
            let player = players
                .get(one.bot)
                .and_then(|p| p.try_to::<Option<Gd<Object>>>().ok().flatten());
            let car = cars.get(&one.vehicle);
            match rules.next(&mut one, player.as_ref(), car, now, delta) {
                Next::Stop => {}
                Next::GiveUp => tired.push(one.bot),
                Next::Board => {
                    if !player.as_ref().zip(car).is_some_and(|(player, vehicle)| {
                        crate::fc_tick::boarding::board(
                            &mut vehicles,
                            player,
                            &mut vehicle.clone(),
                            &one.seat,
                        )
                    }) {
                        tired.push(one.bot);
                    }
                }
                Next::To(at) => {
                    if let Some(player) = &player {
                        walk_to(&mut commands, one.bot, vector(player, "position"), at);
                    }
                    kept.push(one);
                }
            }
        }
        let mut me = this.bind_mut();
        // What a script sent meanwhile stays, after the ones already walking.
        kept.append(&mut me.bound);
        me.bound = kept;
        for bot in tired {
            me.rest.insert(bot, now + rest_ticks);
        }
    }

    /// One tick of every vehicle's mounts (`gs_vehicle_mounts.gd`, instance id -> mounts): the guns turn at their
    /// speed, their clocks run, their nodes follow. A mounts script with its own step takes it itself.
    #[func]
    pub(crate) fn turn(mounts: AnyDictionary, delta: f64) {
        crate::calls::hit("GSSimFcVehicleFoot.turn");
        for held in mounts.values_shared() {
            let Ok(mut held) = held.try_to::<Gd<Object>>() else {
                continue;
            };
            let own = MOUNTS.own(&held);
            if own & STEP != 0 {
                held.call("step", &[delta.to_variant()]);
                continue;
            }
            let mut rows: Vec<f64> = held
                .get("_rows")
                .try_to::<PackedFloat64Array>()
                .map(|r| r.to_vec())
                .unwrap_or_default();
            if rows.is_empty() {
                continue;
            }
            craft::mounts(&mut rows, delta);
            held.set(
                "_rows",
                &PackedFloat64Array::from(rows.as_slice()).to_variant(),
            );
            if held.get("_reloading").booleanize() {
                held.call("_refill", &[]);
            }
            if own & POSE != 0 {
                held.call("_pose", &[]);
                continue;
            }
            let rests = held.get("_rest").try_to::<PackedVector2Array>();
            let yaws = held.get("_yaw_nodes").try_to::<AnyArray>();
            let pitches = held.get("_pitch_nodes").try_to::<AnyArray>();
            if let (Ok(rests), Ok(yaws), Ok(pitches)) = (rests, yaws, pitches) {
                turn_mounts(&rows, &rests, &yaws, &pitches);
            }
        }
    }

    /// The vehicles a guided launcher can lock onto: `[instance ids, positions]` of every one with nobody of
    /// [param player]'s side aboard, only aircraft with [param flying]. `game` answers `team_of(id)`.
    #[func]
    pub(crate) fn marks(
        mut vehicles: Gd<Object>,
        mut game: Gd<Object>,
        player: i64,
        flying: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimFcVehicleFoot.marks");
        let mut teams: HashMap<i64, i64> = HashMap::new();
        let mut team = |id: i64| {
            *teams.entry(id).or_insert_with(|| {
                #[cfg(feature = "motor")]
                {
                    crate::fc_tick::who::side(&mut game, id)
                }
                #[cfg(not(feature = "motor"))]
                {
                    game.call("team_of", &[id.to_variant()])
                        .try_to_relaxed()
                        .unwrap_or(0)
                }
            })
        };
        let side = team(player);
        let (mut ids, mut points) = (Vec::new(), Vec::new());
        for vehicle in fleet(&mut vehicles).iter_shared() {
            let Ok(vehicle) = vehicle.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(node) = crate::vehicle_match::node_of(&vehicle) else {
                continue;
            };
            let flies =
                || object(&vehicle, "def").is_some_and(|d| crate::vehicle_match::has_wings(&d));
            if flying && !flies() {
                continue;
            }
            let ours = dict(&vehicle, "occupants").values_shared().any(|rider| {
                let id = rider.to_string().parse::<i64>().unwrap_or(0);
                id == player || (side > 0 && team(id) == side)
            });
            if !ours {
                ids.push(whole(&vehicle, "instance_id"));
                points.push(node.get_global_position());
            }
        }
        varray![
            &PackedInt64Array::from(ids.as_slice()),
            &PackedVector3Array::from(points.as_slice())
        ]
    }
}
