//! A vehicle match's server tick in whole passes: every rider's command, every rider's seat, every shot's cast at
//! the hulls, the water under them and the sky watch. The game keeps the rules: what a round does, who gets out,
//! what a hit costs.

use crate::vehicle_game::{GSSimVehicleRider, aim, float, num, object, seat_at, v3};
use godot::builtin::{AnyArray, AnyDictionary, EulerOrder};
use godot::classes::{Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_vehicle::ride;
use std::cell::RefCell;
use std::collections::HashMap;

/// Metres a hull may be struck past its own box: what a ray may pass a vehicle by and still be cast.
const HULL_MARGIN: f64 = 3.0;

/// Each row's cells as one call of the game's rule. Called with nothing of the class borrowed: a rule may shoot again.
fn hand(rule: &Callable, rows: &VarArray) {
    for row in rows.iter_shared() {
        if let Ok(row) = row.try_to::<VarArray>() {
            rule.callv(&row);
        }
    }
}

/// The skeleton and height a figure was asked with, and its answer.
type Seated = (Option<InstanceId>, f64, f64);

thread_local! {
    static SEATED: RefCell<HashMap<InstanceId, Seated>> = RefCell::default();
}

/// How far a figure sinks into a seat; the figure is asked once for each skeleton and height it has.
fn sinks(mut figure: Gd<Object>) -> f64 {
    let id = figure.instance_id();
    let skeleton = object(&figure, "_skeleton").map(|s| s.instance_id());
    let height = num(&figure.get("height")).unwrap_or(0.0);
    let known = SEATED.with_borrow(|seated| seated.get(&id).copied());
    if let Some((of, at, drop)) = known
        && of == skeleton
        && at == height
    {
        return drop;
    }
    let drop = num(&figure.call("seat_height", &[])).unwrap_or(0.0);
    SEATED.with_borrow_mut(|seated| {
        if seated.len() > 256 {
            seated.clear();
        }
        seated.insert(id, (skeleton, height, drop));
    });
    drop
}

pub(crate) fn text(of: &Gd<Object>, name: &str) -> String {
    of.get(name).to_string()
}

pub(crate) fn whole(of: &Gd<Object>, name: &str) -> i64 {
    of.get(name).try_to::<i64>().unwrap_or(0)
}

pub(crate) fn vector(of: &Gd<Object>, name: &str) -> Vector3 {
    of.get(name).try_to::<Vector3>().unwrap_or_default()
}

pub(crate) fn dict(of: &Gd<Object>, name: &str) -> AnyDictionary {
    of.get(name)
        .try_to::<AnyDictionary>()
        .unwrap_or_else(|_| VarDictionary::new().upcast_any_dictionary())
}

pub(crate) fn node_of(vehicle: &Gd<Object>) -> Option<Gd<Node3D>> {
    object(vehicle, "node").and_then(|n| n.try_cast::<Node3D>().ok())
}

pub(crate) fn seat_of(def: &Gd<Object>, id: &str) -> Option<Gd<Object>> {
    let seats = def.get("seats").try_to::<AnyArray>().ok()?;
    seats
        .iter_shared()
        .filter_map(|s| s.try_to::<Gd<Object>>().ok())
        .find(|s| text(s, "id") == id)
}

fn flies(def: &Gd<Object>) -> bool {
    text(def, "id") == "jet" || text(def, "category") == "air"
}

/// `FcVehicles._flies`: by the chassis the def names, which a client's mirror has too.
pub(crate) fn has_wings(def: &Gd<Object>) -> bool {
    let script = text(def, "chassis_script_path");
    script.ends_with("gs_vehicle_jet.gd") || script.ends_with("gs_vehicle_heli.gd")
}

pub(crate) fn alive(player: &Gd<Object>) -> bool {
    object(player, "health").is_some_and(|h| h.get("alive").booleanize())
}

pub(crate) fn by_id(list: &AnyArray, key: &str) -> HashMap<i64, Gd<Object>> {
    list.iter_shared()
        .filter_map(|v| v.try_to::<Gd<Object>>().ok())
        .map(|o| (whole(&o, key), o))
        .collect()
}

fn made(script: &Option<Gd<Object>>) -> Option<Gd<Object>> {
    script
        .clone()
        .and_then(|mut s| s.call("new", &[]).try_to::<Gd<Object>>().ok())
}

/// The masks of the keys a rider holds.
#[derive(Default)]
struct Keys {
    jump: i64,
    crouch: i64,
    sprint: i64,
    attack: i64,
    alternate: i64,
}

/// One match's vehicles, for the calls `FcVehicles` makes a tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleMatch {
    keys: Keys,
    /// Mouse to stick, what is left of the stick a tick later, and the travel (degrees) that is a recentre.
    jet: (f64, f64, f64),
    command: Option<Gd<Object>>,
    look: Option<Gd<Object>>,
    fire: Option<Gd<Object>>,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
}

impl GSSimVehicleMatch {
    #[allow(clippy::too_many_arguments)]
    fn ride_all(
        &mut self,
        mut spawner: Gd<Object>,
        seated: AnyDictionary,
        mut commands: VarDictionary,
        mounts: AnyDictionary,
        players: AnyArray,
        vehicles: AnyArray,
        bot_base: i64,
        rounds: &mut VarArray,
    ) -> VarArray {
        let players = by_id(&players, "player_id");
        let vehicles = by_id(&vehicles, "instance_id");
        let mut gone = PackedInt64Array::new();
        let mut bots = PackedInt64Array::new();
        let riders: Vec<(Variant, Variant)> = seated.iter_shared().collect();
        for (key, held) in riders {
            let (Ok(id), Ok(mut held)) = (key.try_to::<i64>(), held.try_to::<VarDictionary>())
            else {
                continue;
            };
            let player = players.get(&id).filter(|p| alive(p));
            let vehicle = held
                .get("vehicle")
                .and_then(|v| v.try_to::<i64>().ok())
                .and_then(|v| vehicles.get(&v));
            let name = id.to_string();
            let (Some(player), Some(vehicle)) = (player, vehicle) else {
                gone.push(id);
                continue;
            };
            let aboard = dict(vehicle, "occupants")
                .iter_shared()
                .any(|(_, rider)| rider.to_string() == name);
            if !aboard {
                gone.push(id);
                continue;
            }
            if id >= bot_base || player.has_meta("bot") || player.has_meta("offline_bot") {
                bots.push(id);
                continue;
            }
            let Some((look, trigger)) = pair_of(&commands, id) else {
                // A dropped packet: the vehicle and the gun keep what they were last told.
                continue;
            };
            let (Some(node), Some(def)) = (node_of(vehicle), object(vehicle, "def")) else {
                continue;
            };
            let seat_id = held.get("seat").unwrap_or_default().to_string();
            let drives =
                seat_of(&def, &seat_id).is_some_and(|seat| seat.get("drives").booleanize());
            let basis = node.get_global_basis();
            let (yaw, pitch) = (float(&look, "yaw"), float(&look, "pitch"));
            let at = if drives {
                self.steer(&mut spawner, vehicle, &def, &mut held, &look, basis, &name)
            } else {
                aim(basis, yaw, pitch)
            };
            let buttons = whole(&trigger, "buttons");
            let pulls = [
                buttons & self.keys.attack != 0,
                buttons & self.keys.alternate != 0,
            ];
            fire_seat(&mounts, vehicle, &def, &seat_id, id, at, pulls, rounds);
            self.quiet(&mut commands, id, &look, &mut held);
        }
        let mut out = VarArray::new();
        out.push(&gone.to_variant());
        out.push(&bots.to_variant());
        out
    }

    fn crew_all(
        &mut self,
        rows: AnyArray,
        mut commands: VarDictionary,
        mounts: AnyDictionary,
        rounds: &mut VarArray,
    ) {
        for row in rows.iter_shared() {
            let Ok(row) = row.try_to::<AnyArray>() else {
                continue;
            };
            let cell = |i: usize| row.get(i).unwrap_or_default();
            let (Ok(id), Ok(mut held)) =
                (cell(0).try_to::<i64>(), cell(1).try_to::<VarDictionary>())
            else {
                continue;
            };
            if let (Ok(vehicle), Ok(look)) =
                (cell(2).try_to::<Gd<Object>>(), cell(3).try_to::<Vector2>())
                && let (Some(node), Some(def)) = (node_of(&vehicle), object(&vehicle, "def"))
            {
                let at = seen(node.get_global_basis(), look);
                let seat_id = held.get("seat").unwrap_or_default().to_string();
                let pulls = [cell(4).booleanize(), false];
                fire_seat(&mounts, &vehicle, &def, &seat_id, id, at, pulls, rounds);
            }
            let look = commands
                .get(id)
                .and_then(|v| v.try_to::<AnyArray>().ok())
                .and_then(|pair| pair.get(0))
                .and_then(|v| v.try_to::<Gd<Object>>().ok())
                .or_else(|| made(&self.look));
            if let Some(look) = look {
                self.quiet(&mut commands, id, &look, &mut held);
            }
        }
    }

    pub(crate) fn cast_all(
        &mut self,
        mut space: Gd<PhysicsDirectSpaceState3D>,
        shots: AnyArray,
        vehicles: AnyArray,
        walls: Rid,
    ) -> VarArray {
        let mut out = VarArray::new();
        let hulls: Vec<(Vector3, f64)> = vehicles
            .iter_shared()
            .filter_map(|v| v.try_to::<Gd<Object>>().ok())
            .filter_map(|vehicle| {
                let at = node_of(&vehicle)?.get_global_position();
                let hull = crate::vehicle_people::hull(&vehicle);
                let reach = f64::from(hull.center().length()) + f64::from(hull.size.length()) * 0.5;
                Some((at, reach + HULL_MARGIN))
            })
            .collect();
        if hulls.is_empty() {
            return out;
        }
        let mut exclude: Array<Rid> = Array::new();
        if walls.is_valid() {
            exclude.push(walls);
        }
        let query = self
            .query
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
        query.set_exclude(&exclude);
        for shot in shots.iter_shared() {
            let Ok(shot) = shot.try_to::<Gd<Object>>() else {
                continue;
            };
            let origin = vector(&shot, "origin");
            let length = float(&shot, "max_range");
            let mut ways: Vec<Vector3> = shot
                .get("pellets")
                .try_to::<AnyArray>()
                .map(|pellets| {
                    pellets
                        .iter_shared()
                        .filter_map(|p| p.try_to::<Vector3>().ok())
                        .collect()
                })
                .unwrap_or_default();
            if ways.is_empty() {
                ways.push(vector(&shot, "direction"));
            }
            for way in ways {
                let unit = v3(way.normalized());
                let span = length * f64::from(way.length());
                if !hulls
                    .iter()
                    .any(|&(at, reach)| ride::segment_near(v3(origin), unit, span, v3(at), reach))
                {
                    continue;
                }
                query.set_from(origin);
                query.set_to(origin + way * length as real);
                if let Some(collider) = space.intersect_ray(&*query).get("collider") {
                    let mut met = VarArray::new();
                    met.push(&shot.to_variant());
                    met.push(&collider);
                    out.push(&met.to_variant());
                }
            }
        }
        out
    }
}

#[godot_api]
impl GSSimVehicleMatch {
    /// `scripts` is (vehicle command, FPS command, weapon command); `keys` the masks of (jump, crouch, sprint, attack,
    /// alternate); `jet` is (gain, hold, jump degrees) of the flying seat's stick.
    #[func]
    fn setup(&mut self, scripts: AnyArray, keys: PackedInt64Array, jet: PackedFloat64Array) {
        crate::calls::hit("GSSimVehicleMatch.setup");
        let script = |i: usize| scripts.get(i).and_then(|v| v.try_to::<Gd<Object>>().ok());
        self.command = script(0);
        self.look = script(1);
        self.fire = script(2);
        let key = |i: usize| keys.get(i).unwrap_or(0);
        self.keys = Keys {
            jump: key(0),
            crouch: key(1),
            sprint: key(2),
            attack: key(3),
            alternate: key(4),
        };
        let number = |i: usize| jet.get(i).unwrap_or(0.0);
        self.jet = (number(0), number(1), number(2));
    }

    /// Every rider's tick before the players move. A human's command drives the vehicle, aims and fires the seat's
    /// mounts, and is replaced in `commands` by a still one. Answers `[gone, bots]`: the ids whose player or
    /// seat is no more, and the riding bots (ids from `bot_base`, or marked `bot` or `offline_bot`). Each round fired
    /// is then handed to `launch` as (vehicle, id, round).
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ride(
        mut this: Gd<Self>,
        spawner: Gd<Object>,
        seated: AnyDictionary,
        commands: VarDictionary,
        mounts: AnyDictionary,
        players: AnyArray,
        vehicles: AnyArray,
        bot_base: i64,
        launch: Callable,
    ) -> VarArray {
        crate::calls::hit("GSSimVehicleMatch.ride");
        let mut rounds = VarArray::new();
        let out = this.bind_mut().ride_all(
            spawner,
            seated,
            commands,
            mounts,
            players,
            vehicles,
            bot_base,
            &mut rounds,
        );
        hand(&launch, &rounds);
        out
    }

    /// The riding bots' tick after their minds thought. A row is `[id, held, vehicle, look, fire]`: `look` a Vector2 in
    /// radians (yaw, pitch) or null for a gun left alone. Every row's body is stilled in `commands`. The rounds
    /// fired go to `launch`, as [method ride]'s.
    #[func(gd_self)]
    pub(crate) fn crew(
        mut this: Gd<Self>,
        rows: AnyArray,
        commands: VarDictionary,
        mounts: AnyDictionary,
        launch: Callable,
    ) {
        crate::calls::hit("GSSimVehicleMatch.crew");
        let mut rounds = VarArray::new();
        this.bind_mut()
            .crew_all(rows, commands, mounts, &mut rounds);
        hand(&launch, &rounds);
    }

    /// Every rider onto its seat after the players moved: the body stands where the seat is, a sitter in an open seat
    /// has its feet under it and is folded as a crouch, so a shot at the drawn body lands.
    #[func]
    pub(crate) fn seat(seated: AnyDictionary, players: AnyArray, vehicles: AnyArray) {
        crate::calls::hit("GSSimVehicleMatch.seat");
        let players = by_id(&players, "player_id");
        let vehicles = by_id(&vehicles, "instance_id");
        for (key, held) in seated.iter_shared() {
            let (Ok(id), Ok(held)) = (key.try_to::<i64>(), held.try_to::<AnyDictionary>()) else {
                continue;
            };
            let vehicle = held
                .get("vehicle")
                .and_then(|v| v.try_to::<i64>().ok())
                .and_then(|v| vehicles.get(&v));
            let (Some(player), Some(vehicle)) = (players.get(&id), vehicle) else {
                continue;
            };
            let (Some(node), Some(def)) = (node_of(vehicle), object(vehicle, "def")) else {
                continue;
            };
            let seat = seat_of(&def, &held.get("seat").unwrap_or_default().to_string());
            let mut at = seat
                .as_ref()
                .map_or_else(|| node.get_global_position(), |seat| place(&node, seat));
            let sits = seat.is_some_and(|seat| !stands(&seat)) && !closed(&def);
            let mut player = player.clone();
            if sits {
                let drop = object(&player, "figure").map_or(0.45, sinks);
                at -= node.get_global_basis().orthonormalized().col_b() * drop as real;
            }
            let Some(mut state) = object(&player, "controller").and_then(|c| object(&c, "state"))
            else {
                continue;
            };
            state.set("position", &at.to_variant());
            state.set("velocity", &Vector3::ZERO.to_variant());
            player.set("position", &at.to_variant());
            if sits {
                state.set("crouch_fraction", &1.0f64.to_variant());
                #[cfg(all(feature = "motor", feature = "players", feature = "present"))]
                crate::fatal_contact::player_turn::fit_present(&mut player);
            }
        }
    }

    /// Every pellet of `shots` that passes near a hull, cast: `struck` gets (shot, collider) for each that met something,
    /// in order and after the last cast. `walls` is a body the casts pass through (an open sky box), an invalid RID
    /// for none.
    #[func(gd_self)]
    pub(crate) fn shoot(
        mut this: Gd<Self>,
        space: Gd<PhysicsDirectSpaceState3D>,
        shots: AnyArray,
        vehicles: AnyArray,
        walls: Rid,
        struck: Callable,
    ) {
        crate::calls::hit("GSSimVehicleMatch.shoot");
        let met = this.bind_mut().cast_all(space, shots, vehicles, walls);
        hand(&struck, &met);
    }

    /// The highest water surface over (x, z) of a map's water boxes, NAN where there is none.
    #[func]
    pub(crate) fn water_surface(boxes: AnyArray, x: f64, z: f64) -> f64 {
        crate::calls::hit("GSSimVehicleMatch.water_surface");
        let mut best = f64::NAN;
        for water in boxes.iter_shared() {
            let Ok(water) = water.try_to::<Aabb>() else {
                continue;
            };
            let (low, high) = (water.position, water.end());
            let over = x >= f64::from(low.x)
                && x <= f64::from(high.x)
                && z >= f64::from(low.z)
                && z <= f64::from(high.z);
            let top = f64::from(high.y);
            if over && (best.is_nan() || top > best) {
                best = top;
            }
        }
        best
    }

    /// Whether any aircraft of `vehicles` is out of the sky box: over its ceiling or past a side, both `edge` metres in.
    /// An aircraft's ground rays look at `outside_mask` out there and at the world (1) inside.
    #[func]
    pub(crate) fn watch_sky(vehicles: AnyArray, sky: Aabb, edge: f64, outside_mask: i64) -> bool {
        crate::calls::hit("GSSimVehicleMatch.watch_sky");
        let (low, high) = (sky.position, sky.end());
        let mut open = false;
        for vehicle in vehicles.iter_shared() {
            let Ok(vehicle) = vehicle.try_to::<Gd<Object>>() else {
                continue;
            };
            let (Some(node), Some(def)) = (node_of(&vehicle), object(&vehicle, "def")) else {
                continue;
            };
            if !has_wings(&def) {
                continue;
            }
            let at = node.get_global_position();
            let past = |v: real, low: real, high: real| {
                f64::from(v) < f64::from(low) + edge || f64::from(v) > f64::from(high) - edge
            };
            let out = f64::from(at.y) > f64::from(high.y) - edge
                || past(at.x, low.x, high.x)
                || past(at.z, low.z, high.z);
            open |= out;
            if let Some(mut chassis) = object(&vehicle, "chassis") {
                let mask = if out { outside_mask } else { 1 };
                // A chassis without a ground mask keeps none: setting an unknown name does nothing.
                chassis.set("ground_mask", &mask.to_variant());
            }
        }
        open
    }

    /// Who is past the combat `area`: `[vehicle instance ids, player ids]`, aircraft and living players on foot. Nobody
    /// where the area is empty.
    #[func]
    pub(crate) fn strays(
        vehicles: AnyArray,
        players: AnyArray,
        seated: AnyDictionary,
        area: Aabb,
    ) -> VarArray {
        crate::calls::hit("GSSimVehicleMatch.strays");
        let (low, high) = (area.position, area.end());
        let lost = |at: Vector3| {
            at.x < low.x
                || at.x > high.x
                || at.y < low.y
                || at.y > high.y
                || at.z < low.z
                || at.z > high.z
        };
        let mut craft = PackedInt64Array::new();
        let mut people = PackedInt64Array::new();
        if area.size == Vector3::ZERO {
            return varray![&craft, &people];
        }
        for vehicle in vehicles.iter_shared() {
            if let Ok(vehicle) = vehicle.try_to::<Gd<Object>>()
                && object(&vehicle, "def").is_some_and(|def| has_wings(&def))
                && lost(node_of(&vehicle).map_or(Vector3::ZERO, |n| n.get_global_position()))
            {
                craft.push(whole(&vehicle, "instance_id"));
            }
        }
        for player in players.iter_shared() {
            if let Ok(player) = player.try_to::<Gd<Object>>()
                && alive(&player)
                && !seated.contains_key(&player.get("player_id"))
                && lost(vector(&player, "position"))
            {
                people.push(whole(&player, "player_id"));
            }
        }
        let mut out = VarArray::new();
        out.push(&craft.to_variant());
        out.push(&people.to_variant());
        out
    }
}

impl GSSimVehicleMatch {
    /// The driver's keys onto the vehicle's one reused command; answers the hull aim of the look.
    #[allow(clippy::too_many_arguments)]
    fn steer(
        &self,
        spawner: &mut Gd<Object>,
        vehicle: &Gd<Object>,
        def: &Gd<Object>,
        held: &mut VarDictionary,
        look: &Gd<Object>,
        basis: Basis,
        name: &str,
    ) -> Vector2 {
        let (yaw, pitch) = (float(look, "yaw"), float(look, "pitch"));
        let buttons = whole(look, "buttons");
        let bit = |mask: i64, to: i64| if buttons & mask != 0 { to } else { 0 };
        let keys = bit(self.keys.jump, 1) | bit(self.keys.crouch, 2) | bit(self.keys.sprint, 4);
        let stick = look.get("move").try_to::<Vector2>().unwrap_or_default();
        let mut meta = vehicle
            .get("meta")
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        let command = meta
            .get("ride_command")
            .and_then(|v| v.try_to::<Gd<Object>>().ok())
            .or_else(|| made(&self.command));
        let Some(command) = command else {
            return aim(basis, yaw, pitch);
        };
        meta.set("ride_command", &command);
        let at = GSSimVehicleRider::put_keys(command.clone(), basis, yaw, pitch, stick, keys);
        if flies(def) {
            let (gain, hold, jump) = self.jet;
            GSSimVehicleRider::put_stick(
                command.clone(),
                held.clone(),
                yaw,
                pitch,
                gain,
                hold,
                jump,
            );
        }
        // The spawner's own call: a game may override what a command does there.
        spawner.call(
            "set_command",
            &[
                vehicle.get("instance_id"),
                StringName::from(name).to_variant(),
                command.to_variant(),
            ],
        );
        at
    }

    /// The rider's own body does nothing. The command pair is `held`'s own, two taken in turn: the last tick's stays
    /// whole for one tick.
    fn quiet(
        &self,
        commands: &mut VarDictionary,
        id: i64,
        look: &Gd<Object>,
        held: &mut VarDictionary,
    ) {
        let pairs = held.get("quiet").and_then(|v| v.try_to::<VarArray>().ok());
        let pairs = match pairs {
            Some(pairs) if pairs.len() == 2 => pairs,
            _ => {
                let mut pairs = VarArray::new();
                for _ in 0..2 {
                    let (Some(look), Some(fire)) = (made(&self.look), made(&self.fire)) else {
                        return;
                    };
                    let mut pair = VarArray::new();
                    pair.push(&look.to_variant());
                    pair.push(&fire.to_variant());
                    pairs.push(&pair.to_variant());
                }
                held.set("quiet", &pairs);
                pairs
            }
        };
        let last = held
            .get("turn")
            .and_then(|v| v.try_to::<i64>().ok())
            .unwrap_or(0);
        let turn = if last == 0 { 1 } else { 0 };
        held.set("turn", turn);
        let Ok(out) = pairs.at(turn as usize).try_to::<VarArray>() else {
            return;
        };
        let (Ok(quiet), Ok(fire)) = (
            out.at(0).try_to::<Gd<Object>>(),
            out.at(1).try_to::<Gd<Object>>(),
        ) else {
            return;
        };
        let trigger = commands
            .get(id)
            .and_then(|v| v.try_to::<AnyArray>().ok())
            .and_then(|pair| pair.get(1))
            .and_then(|v| v.try_to::<Gd<Object>>().ok());
        GSSimVehicleRider::put_still(look.clone(), quiet, trigger, fire);
        commands.set(id, &out);
    }
}

fn pair_of(commands: &VarDictionary, id: i64) -> Option<(Gd<Object>, Gd<Object>)> {
    let pair = commands.get(id)?.try_to::<AnyArray>().ok()?;
    Some((
        pair.get(0)?.try_to::<Gd<Object>>().ok()?,
        pair.get(1)?.try_to::<Gd<Object>>().ok()?,
    ))
}

/// The seat's guns: the trigger fires its first mount, the alternate every one after it.
#[allow(clippy::too_many_arguments)]
fn fire_seat(
    mounts: &AnyDictionary,
    vehicle: &Gd<Object>,
    def: &Gd<Object>,
    seat_id: &str,
    id: i64,
    at: Vector2,
    pulls: [bool; 2],
    rounds: &mut VarArray,
) {
    let Some(mut held) = mounts
        .get(&vehicle.get("instance_id"))
        .and_then(|v| v.try_to::<Gd<Object>>().ok())
    else {
        return;
    };
    held.call(
        "set_aim",
        &[
            StringName::from(seat_id).to_variant(),
            f64::from(at.x).to_variant(),
            f64::from(at.y).to_variant(),
        ],
    );
    if pulls == [false, false] {
        return;
    }
    let Some(guns) = dict(def, "meta")
        .get("mounts")
        .and_then(|v| v.try_to::<AnyArray>().ok())
    else {
        return;
    };
    let mut nth = 0;
    for gun in guns.iter_shared() {
        let Ok(gun) = gun.try_to::<AnyDictionary>() else {
            continue;
        };
        if gun.get("seat").unwrap_or_default().to_string() != seat_id {
            continue;
        }
        if pulls[nth.min(1)] {
            let name = gun.get("id").unwrap_or_default().to_string();
            let round = held.call("try_fire", &[StringName::from(&name).to_variant()]);
            if round.booleanize() {
                let mut fired = VarArray::new();
                fired.push(&vehicle.to_variant());
                fired.push(&id.to_variant());
                fired.push(&round);
                rounds.push(&fired.to_variant());
            }
        }
        nth += 1;
    }
}

/// `FcVehicleInput.seat_pose`: the def's own word, else what the seat is for.
fn stands(seat: &Gd<Object>) -> bool {
    match dict(seat, "meta").get("pose") {
        Some(pose) => pose.to_string() == "stand",
        None => !seat.get("drives").booleanize() && seat.get("may_fire").booleanize(),
    }
}

/// `FcVehicles.closed_of`: a hull that hides its riders.
pub(crate) fn closed(def: &Gd<Object>) -> bool {
    match dict(def, "meta").get("enclosed") {
        Some(shut) => shut.booleanize(),
        None => matches!(text(def, "id").as_str(), "tank" | "jet"),
    }
}

pub(crate) fn place(node: &Gd<Node3D>, seat: &Gd<Object>) -> Vector3 {
    let path = seat.get("attach_path");
    let path = path
        .try_to::<NodePath>()
        .unwrap_or_else(|_| NodePath::from(&path.to_string()));
    seat_at(node, &path, vector(seat, "seat_offset"))
}

/// A world look in radians (yaw, pitch) as the hull at `basis` sees it.
fn seen(basis: Basis, look: Vector2) -> Vector2 {
    let world =
        Basis::from_euler(EulerOrder::YXZ, Vector3::new(look.y, look.x, 0.0)) * Vector3::FORWARD;
    let local = basis.orthonormalized().inverse() * world;
    Vector2::new(
        f64::from(-local.x).atan2(f64::from(-local.z)) as real,
        f64::from(local.y).clamp(-1.0, 1.0).asin() as real,
    )
}
