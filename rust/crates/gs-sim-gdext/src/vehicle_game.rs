//! A vehicle game's per-tick and per-frame bridge: a rider's command, shots at hulls, who is on foot, and the
//! replication pull and draw.

use godot::builtin::{AnyArray, AnyDictionary, EulerOrder};
use godot::classes::{Camera3D, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_vehicle::ride;
use std::f64::consts::{PI, TAU};

#[cfg(feature = "net_core")]
#[path = "vehicle_game/wire.rs"]
pub(crate) mod wire;

pub(crate) fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// A GDScript number: `try_to::<f64>` alone refuses an int.
pub(crate) fn num(value: &Variant) -> Option<f64> {
    value
        .try_to::<f64>()
        .ok()
        .or_else(|| value.try_to::<i64>().ok().map(|i| i as f64))
}

pub(crate) fn float(of: &Gd<Object>, name: &str) -> f64 {
    num(&of.get(name)).unwrap_or(0.0)
}

pub(crate) fn object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to::<Option<Gd<Object>>>().ok().flatten()
}

/// A property's object, or `None` for null and for one that was freed.
fn alive_object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    object(of, name).filter(|held| held.is_instance_valid())
}

fn wrap(value: f64, low: f64, high: f64) -> f64 {
    let range = high - low;
    value - range * ((value - low) / range).floor()
}

/// `FcVehicleInput.ride`'s command: the look in the hull's frame and the keys written onto a reused command.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleRider {}

#[godot_api]
impl GSSimVehicleRider {
    /// Yaw (positive left) and pitch (positive up) of a world look in degrees as the hull at `basis` sees it.
    #[func]
    fn hull_aim(basis: Basis, yaw_deg: f64, pitch_deg: f64) -> Vector2 {
        crate::calls::hit("GSSimVehicleRider.hull_aim");
        aim(basis, yaw_deg, pitch_deg)
    }

    /// Writes one tick's keys onto `command` and answers the hull aim of the look in degrees. `keys` is (handbrake, crouch, sprint) as bits 1, 2 and 4.
    #[func]
    fn drive(
        command: Gd<Object>,
        basis: Basis,
        yaw_deg: f64,
        pitch_deg: f64,
        stick: Vector2,
        keys: i64,
    ) -> Vector2 {
        crate::calls::hit("GSSimVehicleRider.drive");
        Self::put_keys(command, basis, yaw_deg, pitch_deg, stick, keys)
    }

    /// The flying seat's keys after [method drive]: the rudder is the steer, the mouse rolls and pitches. `held`'s
    /// `yaw`, `pitch`, `roll` and `stick` are read and written; `gain`, `hold` and `jump`
    /// (degrees) are the script's constants.
    #[func]
    fn jet(
        command: Gd<Object>,
        held: VarDictionary,
        yaw_deg: f64,
        pitch_deg: f64,
        gain: f64,
        hold: f64,
        jump: f64,
    ) {
        crate::calls::hit("GSSimVehicleRider.jet");
        Self::put_stick(command, held, yaw_deg, pitch_deg, gain, hold, jump);
    }

    /// A rider's own body does nothing: `quiet` takes `move`'s look with no stick and no keys, `fire` the held
    /// command's slot and aim with no buttons. Both are written whole, so a holder can reuse them.
    #[func]
    fn still(look: Gd<Object>, quiet: Gd<Object>, held: Option<Gd<Object>>, fire: Gd<Object>) {
        crate::calls::hit("GSSimVehicleRider.still");
        Self::put_still(look, quiet, held, fire);
    }

    /// Where a seat is in the world: its offset from its attach node, else from the vehicle.
    #[func]
    fn seat_position(vehicle: Gd<Node3D>, attach: NodePath, offset: Vector3) -> Vector3 {
        crate::calls::hit("GSSimVehicleRider.seat_position");
        seat_at(&vehicle, &attach, offset)
    }

    /// A seen rider's body on its seat: upright with the hull, turned `facing_deg` about it, sunk by `drop` along it.
    #[func]
    pub(crate) fn seated(
        mut body: Gd<Node3D>,
        vehicle: Gd<Node3D>,
        attach: NodePath,
        offset: Vector3,
        drop: f64,
        facing_deg: f64,
    ) {
        crate::calls::hit("GSSimVehicleRider.seated");
        let hull = vehicle.get_global_basis().orthonormalized();
        let at = seat_at(&vehicle, &attach, offset);
        let facing = Basis::from_axis_angle(Vector3::UP, (facing_deg as real).to_radians());
        body.set_global_basis(hull * facing);
        body.set_global_position(at - hull.col_b() * drop as real);
    }

    /// The vehicle HUD's numbers for one frame, written into `held`.
    #[func]
    pub(crate) fn hud(
        mut held: VarDictionary,
        vehicle: Gd<Node3D>,
        health: f64,
        max_health: f64,
        view_yaw: f64,
        speed: f64,
    ) {
        crate::calls::hit("GSSimVehicleRider.hud");
        let turn = vehicle.get_global_basis().get_euler_with(EulerOrder::YXZ);
        held.set("health", health / max_health.max(1.0));
        held.set("hull_yaw", f64::from(turn.y));
        held.set("turret_yaw", f64::from(turn.y));
        held.set("view_yaw", view_yaw);
        held.set("speed", speed);
        held.set("altitude", f64::from(vehicle.get_global_position().y));
        held.set("pitch", f64::from(turn.x));
        held.set("roll", f64::from(turn.z));
        held.remove("gun_mark");
    }

    /// The HUD's gun numbers, and where the barrel points on screen when that is ahead of the camera.
    #[func]
    pub(crate) fn hud_gun(
        mut held: VarDictionary,
        camera: Gd<Camera3D>,
        muzzle: Transform3D,
        aim_yaw: f64,
        ammo: i64,
        reloading: bool,
    ) {
        crate::calls::hit("GSSimVehicleRider.hud_gun");
        let hull = held.get("hull_yaw").and_then(|v| num(&v)).unwrap_or(0.0);
        held.set("ammo", ammo);
        held.set("reload", if reloading { 1.0f64 } else { 0.0f64 });
        held.set("turret_yaw", hull + aim_yaw);
        let far = muzzle.origin - muzzle.basis.col_c() * 200.0;
        if !camera.is_position_behind(far) {
            held.set("gun_mark", camera.unproject_position(far));
        }
    }
}

impl GSSimVehicleRider {
    pub(crate) fn put_keys(
        mut command: Gd<Object>,
        basis: Basis,
        yaw_deg: f64,
        pitch_deg: f64,
        stick: Vector2,
        keys: i64,
    ) -> Vector2 {
        let at = aim(basis, yaw_deg, pitch_deg);
        let handbrake = keys & 1 != 0;
        command.set(
            "throttle",
            &f64::from(stick.y).clamp(-1.0, 1.0).to_variant(),
        );
        command.set("steer", &f64::from(stick.x).clamp(-1.0, 1.0).to_variant());
        command.set("handbrake", &handbrake.to_variant());
        command.set("brake", &f64::from(u8::from(handbrake)).to_variant());
        command.set("stunt", &(keys & 2 != 0).to_variant());
        command.set("boost", &(keys & 4 != 0).to_variant());
        command.set("exit_requested", &false.to_variant());
        command.set("aim_yaw", &f64::from(at.x).to_variant());
        command.set("aim_pitch", &f64::from(at.y).to_variant());
        for axis in ["yaw", "roll", "pitch"] {
            command.set(axis, &0.0f64.to_variant());
        }
        at
    }

    pub(crate) fn put_stick(
        mut command: Gd<Object>,
        mut held: VarDictionary,
        yaw_deg: f64,
        pitch_deg: f64,
        gain: f64,
        hold: f64,
        jump: f64,
    ) {
        let number =
            |held: &VarDictionary, key: &str| held.get(key).and_then(|v| num(&v)).unwrap_or(0.0);
        let yawed = wrap(yaw_deg - number(&held, "yaw"), -180.0, 180.0);
        let pitched = pitch_deg - number(&held, "pitch");
        let (roll, pitch) = ride::jet_stick(
            (number(&held, "roll"), number(&held, "stick")),
            yawed,
            pitched,
            gain,
            hold,
            jump,
        );
        held.set("yaw", yaw_deg);
        held.set("pitch", pitch_deg);
        held.set("roll", roll);
        held.set("stick", pitch);
        let rudder = command.get("steer");
        command.set("yaw", &rudder);
        command.set("steer", &0.0f64.to_variant());
        command.set("roll", &roll.to_variant());
        command.set("pitch", &pitch.to_variant());
    }

    pub(crate) fn put_still(
        look: Gd<Object>,
        mut quiet: Gd<Object>,
        held: Option<Gd<Object>>,
        mut fire: Gd<Object>,
    ) {
        quiet.set("move", &Vector2::ZERO.to_variant());
        quiet.set("yaw", &look.get("yaw"));
        quiet.set("pitch", &look.get("pitch"));
        quiet.set("buttons", &0i64.to_variant());
        fire.set("buttons", &0i64.to_variant());
        for name in ["slot", "yaw", "pitch"] {
            if let Some(from) = &held {
                fire.set(name, &from.get(name));
            } else if name == "slot" {
                fire.set(name, &0i64.to_variant());
            } else {
                fire.set(name, &0.0f64.to_variant());
            }
        }
    }
}

pub(crate) fn seat_at(vehicle: &Gd<Node3D>, attach: &NodePath, offset: Vector3) -> Vector3 {
    let found = (!attach.to_string().is_empty())
        .then(|| vehicle.try_get_node_as::<Node3D>(attach))
        .flatten();
    found.as_ref().unwrap_or(vehicle).get_global_transform() * offset
}

pub(crate) fn aim(basis: Basis, yaw_deg: f64, pitch_deg: f64) -> Vector2 {
    let angles = Vector3::new(
        pitch_deg.to_radians() as real,
        yaw_deg.to_radians() as real,
        0.0,
    );
    let world = Basis::from_euler(EulerOrder::YXZ, angles) * Vector3::FORWARD;
    let local = basis.orthonormalized().inverse() * world;
    Vector2::new(
        f64::from(-local.x).atan2(f64::from(-local.z)) as real,
        f64::from(local.y).clamp(-1.0, 1.0).asin() as real,
    )
}

/// `FcVehicles._shoot_vehicles`' casts: only the pellets that pass near a vehicle are cast.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleShots {
    at: PackedVector3Array,
    reach: PackedFloat64Array,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
}

#[godot_api]
impl GSSimVehicleShots {
    /// This tick's vehicles: where each node is and how far from it its hull may be struck.
    #[func]
    fn hulls(&mut self, at: PackedVector3Array, reach: PackedFloat64Array) {
        crate::calls::hit("GSSimVehicleShots.hulls");
        self.at = at;
        self.reach = reach;
    }

    /// Walls the next casts pass through (an aircraft's sky box); an invalid RID for none.
    #[func]
    fn through(&mut self, walls: Rid) {
        crate::calls::hit("GSSimVehicleShots.through");
        let mut exclude: Array<Rid> = Array::new();
        if walls.is_valid() {
            exclude.push(walls);
        }
        self.query
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd)
            .set_exclude(&exclude);
    }

    /// The first pellet at or after `start` whose ray strikes something near a vehicle, as `[index, collider]`;
    /// empty when none does.
    #[func]
    fn next(
        &mut self,
        mut space: Gd<PhysicsDirectSpaceState3D>,
        origin: Vector3,
        directions: AnyArray,
        length: f64,
        start: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimVehicleShots.next");
        let mut out = VarArray::new();
        for i in start.max(0) as usize..directions.len() {
            let Some(direction) = directions.get(i).and_then(|v| v.try_to::<Vector3>().ok()) else {
                continue;
            };
            let unit = v3(direction.normalized());
            let span = length * f64::from(direction.length());
            let near = self
                .at
                .as_slice()
                .iter()
                .zip(self.reach.as_slice())
                .any(|(&at, &r)| ride::segment_near(v3(origin), unit, span, v3(at), r));
            if !near {
                continue;
            }
            let query = self
                .query
                .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
            query.set_from(origin);
            query.set_to(origin + direction * length as real);
            let hit = space.intersect_ray(&*query);
            if let Some(collider) = hit.get("collider") {
                out.push(&(i as i64).to_variant());
                out.push(&collider);
                return out;
            }
        }
        out
    }
}

/// The scans over the players a vehicle game makes each tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleCrowd {}

#[godot_api]
impl GSSimVehicleCrowd {
    /// `[ids, feet]` of the players alive and in no seat of `seated`, in order.
    #[func]
    pub(crate) fn on_foot(players: AnyArray, seated: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimVehicleCrowd.on_foot");
        let mut ids = PackedInt64Array::new();
        let mut feet = PackedVector3Array::new();
        for player in players.iter_shared() {
            let Ok(player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            if !crate::who_lives::lives(&player) {
                continue;
            }
            let id = player.get("player_id");
            if seated.contains_key(&id) {
                continue;
            }
            ids.push(id.try_to_relaxed::<i64>().unwrap_or(0));
            feet.push(
                player
                    .get("position")
                    .try_to::<Vector3>()
                    .unwrap_or_default(),
            );
        }
        let mut out = VarArray::new();
        out.push(&ids.to_variant());
        out.push(&feet.to_variant());
        out
    }

    /// The living player nearest `from` who is not `me` and, when `me` has a team above 0, not on it, else null.
    /// `team_of(player_id)` is only asked about a player nearer than the best so far.
    #[func]
    fn nearest_enemy(
        players: AnyArray,
        me: Gd<Object>,
        from: Vector3,
        team_of: Callable,
    ) -> Variant {
        crate::calls::hit("GSSimVehicleCrowd.nearest_enemy");
        let team = |player: &Gd<Object>| {
            team_of
                .call(&[player.get("player_id")])
                .try_to_relaxed::<i64>()
                .unwrap_or(0)
        };
        let mine = team(&me);
        let mut best = Variant::nil();
        let mut range = f64::INFINITY;
        for entry in players.iter_shared() {
            let Ok(player) = entry.try_to::<Gd<Object>>() else {
                continue;
            };
            if player == me || !crate::who_lives::lives(&player) {
                continue;
            }
            let at = player
                .get("position")
                .try_to::<Vector3>()
                .unwrap_or_default();
            let away = f64::from(from.distance_squared_to(at));
            if away >= range || (mine > 0 && team(&player) == mine) {
                continue;
            }
            range = away;
            best = entry;
        }
        best
    }
}

/// The replication pull and draw of a vehicle whose behaviour keeps its wire in a `values` dictionary.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleWire {}

static PADS: crate::stock::Stock =
    crate::stock::Stock::new("gs_vehicle_pads.gd", &["vehicle_of", "_vehicle"]);
static SPAWNER: crate::stock::Stock =
    crate::stock::Stock::new("gs_vehicle_lookup.gd", &["get_vehicle"]);
static MOUNTS: crate::stock::Stock =
    crate::stock::Stock::new("gs_vehicle_mounts.gd", &["pull", "apply", "_pose"]);

fn pad_vehicle(mut pads: Gd<Object>, pad: Variant, hooks: bool) -> Option<Gd<Object>> {
    if hooks && (!PADS.extends(&pads) || PADS.own(&pads) & 1 != 0) {
        return pads.call("vehicle_of", &[pad]).try_to().ok();
    }
    let state = pads.get("_pads").call("get", std::slice::from_ref(&pad));
    let id = if !state.is_nil() {
        if PADS.own(&pads) & 2 != 0 {
            return pads.call("_vehicle", &[state]).try_to().ok();
        }
        state
            .call("get", &["vehicle".to_variant()])
            .try_to::<i64>()
            .ok()?
    } else {
        let text = pad.stringify().to_string();
        let id = text.strip_prefix("stray:")?.parse::<i64>().ok()?;
        if !pads
            .get("_strays")
            .call("has", &[id.to_variant()])
            .booleanize()
        {
            return None;
        }
        id
    };
    if id == 0 {
        return None;
    }
    let mut spawner = object(&pads, "spawner")?;
    if SPAWNER.extends(&spawner) && SPAWNER.own(&spawner) == 0 {
        spawner
            .get("_vehicles")
            .call("get", &[id.to_variant()])
            .try_to()
            .ok()
    } else {
        spawner
            .call("get_vehicle", &[id.to_variant()])
            .try_to()
            .ok()
    }
}

fn mount_data(
    mounts: &Gd<Object>,
) -> Option<(PackedFloat64Array, PackedInt32Array, Array<StringName>)> {
    Some((
        mounts.get("_rows").try_to().ok()?,
        mounts.get("_ammo").try_to().ok()?,
        mounts.get("_wire").try_to().ok()?,
    ))
}

fn read_wire(net: &Gd<Object>, key: &StringName) -> Variant {
    if let Some(values) = crate::gs_net::vehicle::read(net) {
        return values.get(key).unwrap_or_default();
    }
    net.get(key)
}

fn write_wire(net: &mut Gd<Object>, key: &StringName, value: Variant) {
    if !crate::gs_net::vehicle::write(net, key, &value) {
        net.set(key, &value)
    }
}

fn mount_state(mut mounts: Gd<Object>, net: &Gd<Object>, pull: bool, hooks: bool) {
    let hook = if pull { 1 } else { 2 };
    if hooks && (!MOUNTS.extends(&mounts) || MOUNTS.own(&mounts) & hook != 0) {
        mounts.call(if pull { "pull" } else { "apply" }, &[net.to_variant()]);
        return;
    }
    let Some((rows, ammo, names)) = mount_data(&mounts) else {
        return;
    };
    if pull {
        GSSimVehicleWire::mounts_pull(net.clone(), rows, ammo, names);
        return;
    }
    let made = GSSimVehicleWire::mounts_apply(net.clone(), rows, ammo, names);
    mounts.set("_rows", &made.at(0));
    mounts.set("_ammo", &made.at(1));
    if MOUNTS.own(&mounts) & 4 != 0 {
        mounts.call("_pose", &[]);
    } else if object(&mounts, "_native").is_some()
        && let (Ok(rows), Ok(rest), Ok(yaws), Ok(pitches)) = (
            made.at(0).try_to::<PackedFloat64Array>(),
            mounts.get("_rest").try_to::<PackedVector2Array>(),
            mounts.get("_yaw_nodes").try_to::<AnyArray>(),
            mounts.get("_pitch_nodes").try_to::<AnyArray>(),
        )
    {
        crate::vehicle::turn_mounts(rows.as_slice(), &rest, &yaws, &pitches);
    }
}

fn seat(net: &mut Gd<Object>, vehicle: &Gd<Object>, vehicles: &Gd<Object>, present: bool) {
    let Some(def) = object(vehicle, "def") else {
        return;
    };
    let (Ok(seats), Ok(riders), Ok(mut seen), Ok(values), Ok(mut seated), Ok(mut occupants)) = (
        def.get("seats").try_to::<AnyArray>(),
        net.get("riders").try_to::<AnyArray>(),
        net.get("seen").try_to::<PackedInt64Array>(),
        net.get("values").try_to::<AnyDictionary>(),
        vehicles.get("seated").try_to::<VarDictionary>(),
        vehicle.get("occupants").try_to::<AnyDictionary>(),
    ) else {
        return;
    };
    let id = vehicle
        .get("instance_id")
        .try_to_relaxed::<i64>()
        .unwrap_or_default();
    if !GSSimVehicleWire::stale(
        id,
        seats.clone(),
        riders.clone(),
        seen.clone(),
        values.clone(),
        seated.clone().upcast_any_dictionary(),
        present,
    ) {
        return;
    }
    for key in seated.keys_array().iter_shared() {
        if seated.get(&key).is_some_and(|entry| {
            entry
                .call("get", &["vehicle".to_variant()])
                .try_to::<i64>()
                .ok()
                == Some(id)
        }) {
            seated.remove(&key);
        }
    }
    occupants.clear();
    let enclosed = def.get("meta").call("get", &["enclosed".to_variant()]);
    let closed = if enclosed.is_nil() {
        matches!(
            def.get("id").stringify().to_string().as_str(),
            "tank" | "jet"
        )
    } else {
        enclosed.booleanize()
    };
    for (i, name) in riders.iter_shared().enumerate() {
        let rider = if present {
            values
                .get(&name)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or_default()
        } else {
            0
        };
        if i < seen.len() {
            seen[i] = rider
        }
        if rider == 0 {
            continue;
        }
        let Some(place) = seats
            .get(i)
            .and_then(|seat| seat.try_to::<Gd<Object>>().ok())
        else {
            continue;
        };
        let name = place.get("id");
        occupants.to_variant().call(
            "set",
            &[
                name.clone(),
                StringName::from(rider.to_string().as_str()).to_variant(),
            ],
        );
        let mut member = VarDictionary::new();
        member.set("vehicle", id);
        member.set("seat", &name);
        member.set("yaw", 0.0);
        member.set("pitch", 0.0);
        member.set("closed", closed);
        seated.set(rider, &member);
    }
    net.set("seen", &seen.to_variant());
}

#[godot_api]
impl GSSimVehicleWire {
    #[func]
    fn vehicle_for(pads: Gd<Object>, pad_id: GString) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimVehicleWire.vehicle_for");
        let _entered = crate::stock::entered(&pads, "vehicle_of");
        pad_vehicle(pads, pad_id.to_variant(), false)
    }

    #[func]
    fn mount_rows(mounts: Gd<Object>, net: Gd<Object>, pull: bool) {
        crate::calls::hit("GSSimVehicleWire.mount_rows");
        mount_state(mounts, &net, pull, false);
    }

    /// The mounts' rows into their net properties (`net_aim_yaw_i`, `net_aim_pitch_i`, `net_ammo_i`).
    #[func]
    fn mounts_pull(
        mut into: Gd<Object>,
        rows: PackedFloat64Array,
        ammo: PackedInt32Array,
        names: Array<StringName>,
    ) {
        crate::calls::hit("GSSimVehicleWire.mounts_pull");
        let row = rows.len() / ammo.len().max(1);
        for i in 0..ammo.len() {
            let yaw = wrap(rows[i * row], 0.0, TAU) / TAU * 4096.0;
            let pitch = (rows[i * row + 1] / PI + 0.5) * 4095.0;
            write_wire(
                &mut into,
                &names.at(i * 3),
                (yaw.round() as i64 % 4096).to_variant(),
            );
            write_wire(
                &mut into,
                &names.at(i * 3 + 1),
                (pitch.round() as i64).clamp(0, 4095).to_variant(),
            );
            write_wire(
                &mut into,
                &names.at(i * 3 + 2),
                (i64::from(ammo[i]) + 1).clamp(0, 65535).to_variant(),
            );
        }
    }

    /// [`Self::mounts_pull`] the other way; returns `[rows, ammo]`. A mount the sender does not have is left alone.
    #[func]
    fn mounts_apply(
        from: Gd<Object>,
        mut rows: PackedFloat64Array,
        mut ammo: PackedInt32Array,
        names: Array<StringName>,
    ) -> VarArray {
        crate::calls::hit("GSSimVehicleWire.mounts_apply");
        let row = rows.len() / ammo.len().max(1);
        for i in 0..ammo.len() {
            let Some(yaw) = num(&read_wire(&from, &names.at(i * 3))) else {
                continue;
            };
            let pitch = num(&read_wire(&from, &names.at(i * 3 + 1))).unwrap_or(0.0);
            rows[i * row] = wrap(yaw / 4096.0 * TAU, -PI, PI);
            rows[i * row + 1] = (pitch / 4095.0 - 0.5) * PI;
            ammo[i] =
                (num(&read_wire(&from, &names.at(i * 3 + 2))).unwrap_or(0.0) as i64 - 1) as i32;
        }
        varray![&rows, &ammo]
    }

    /// One pad's vehicle into the `values` of its behaviour `net`, its mounts with it. An empty pad says so; after a wreck
    /// it says 0 health too, because clients blow that one up and not one its pad took back.
    #[func]
    pub(crate) fn pull_pad(mut net: Gd<Object>) {
        crate::calls::hit("GSSimVehicleWire.pull_pad");
        let Ok(mut values) = net.get("values").try_to::<VarDictionary>() else {
            return;
        };
        let live =
            alive_object(&net, "pads").and_then(|pads| pad_vehicle(pads, net.get("pad_id"), true));
        let live = live.filter(|live| {
            crate::vehicle_people::lives(live)
                && alive_object(live, "node")
                    .and_then(|node| node.try_cast::<Node>().ok())
                    .is_some_and(|node| node.is_inside_tree())
        });
        values.set(&StringName::from("net_present"), live.is_some());
        let Some(live) = live else {
            if object(&net, "_last").is_some_and(|last| float(&last, "health") <= 0.0) {
                values.set(&StringName::from("net_health"), 0);
            }
            net.set("_last", &Variant::nil());
            return;
        };
        net.set("_last", &live.to_variant());
        let mounts = object(&net, "owner_node")
            .and_then(|owner| owner.get("mounts").try_to::<AnyDictionary>().ok())
            .and_then(|all| all.get(&live.get("instance_id")))
            .and_then(|held| held.try_to::<Option<Gd<Object>>>().ok().flatten());
        if let Some(mounts) = mounts {
            mount_state(mounts, &net, true, true);
        }
        if let Ok(riders) = net.get("riders").try_to::<AnyArray>() {
            Self::pull(live, values, riders);
        }
    }

    /// `GSVehicleNetSync.pull` plus the riders (`riders[i]` names seat `i`) and the horn, for a living vehicle.
    #[func]
    fn pull(vehicle: Gd<Object>, mut values: VarDictionary, riders: AnyArray) {
        crate::calls::hit("GSSimVehicleWire.pull");
        let (Some(node), Some(def)) = (object(&vehicle, "node"), object(&vehicle, "def")) else {
            return;
        };
        let Ok(node) = node.try_cast::<Node3D>() else {
            return;
        };
        let speed = crate::vehicle_people::speed(&vehicle);
        let put = |values: &mut VarDictionary, key: &str, value: Variant| {
            values.set(&StringName::from(key), &value);
        };
        let at = node.get_global_transform();
        put(&mut values, "net_position", at.origin.to_variant());
        put(
            &mut values,
            "net_orientation",
            at.basis.get_quaternion().to_variant(),
        );
        put(
            &mut values,
            "net_speed",
            ((speed * 3.6).round() as i64).clamp(0, 4095).to_variant(),
        );
        let health = float(&vehicle, "health");
        let max = float(&def, "max_health");
        let destructible = max > 0.0;
        let quantised = if !destructible {
            100
        } else if health <= 0.0 {
            0
        } else {
            ((health / max * 100.0).ceil() as i64).clamp(1, 100)
        };
        put(&mut values, "net_health", quantised.to_variant());
        let steering = object(&vehicle, "chassis").map_or(0.0, |c| float(&c, "steering"));
        put(
            &mut values,
            "net_steering",
            ((steering.to_degrees() / 90.0 * 127.0).round() as i64)
                .clamp(-127, 127)
                .to_variant(),
        );
        let Ok(seats) = def.get("seats").try_to::<AnyArray>() else {
            return;
        };
        let occupants = vehicle.get("occupants").try_to::<AnyDictionary>().ok();
        let mut mask = 0i64;
        for (i, seat) in seats.iter_shared().enumerate() {
            let rider = seat
                .try_to::<Gd<Object>>()
                .ok()
                .zip(occupants.as_ref())
                .and_then(|(seat, taken)| taken.get(&seat.get("id")));
            if rider.is_some() && i < 16 {
                mask |= 1 << i;
            }
            if let Some(name) = riders.get(i) {
                let id = rider.map_or(0, |r| r.stringify().to_int());
                values.set(&name, &id.to_variant());
            }
        }
        put(&mut values, "net_occupancy", mask.to_variant());
        let horn = vehicle
            .get("meta")
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|m| m.get("horn"))
            .unwrap_or_else(|| 0.to_variant());
        put(&mut values, "net_horn", horn);
    }

    /// Presents the last vehicle snapshot and keeps the client's seat and mount tables in step.
    #[func]
    pub(crate) fn mirror(mut net: Gd<Object>, owner: Gd<Object>) {
        crate::calls::hit("GSSimVehicleWire.mirror");
        let Some(vehicles) = object(&owner, "bridge")
            .and_then(|bridge| object(&bridge, "game"))
            .and_then(|game| object(&game, "vehicles"))
        else {
            return;
        };
        let Some(vehicle) = object(&net, "vehicle") else {
            return;
        };
        if alive_object(&vehicle, "node").is_none() {
            return;
        }
        let Ok(values) = net.get("values").try_to::<AnyDictionary>() else {
            return;
        };
        let field = |name: &str| values.get(&StringName::from(name));
        if vehicle.get("alive").booleanize()
            && !field("net_present").is_some_and(|v| v.booleanize())
            && let Ok(mut meta) = vehicle.get("meta").try_to::<VarDictionary>()
        {
            let health = field("net_health")
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or_default();
            meta.set("wrecked", health == 0);
        }
        let present = Self::draw(vehicle.clone(), values);
        seat(&mut net, &vehicle, &vehicles, present);
        if present && let Some(mounts) = object(&net, "mounts") {
            mount_state(mounts, &net, false, true);
        }
    }

    /// The mirror written from the wire: shown or hidden, and when present placed, with health, speed and horn.
    #[func]
    fn draw(mut vehicle: Gd<Object>, values: AnyDictionary) -> bool {
        crate::calls::hit("GSSimVehicleWire.draw");
        let Some(Ok(mut node)) = object(&vehicle, "node").map(|n| n.try_cast::<Node3D>()) else {
            return false;
        };
        let read = |key: &str| values.get(&StringName::from(key));
        let present = read("net_present").is_some_and(|v| v.booleanize());
        node.set_visible(present);
        vehicle.set("alive", &present.to_variant());
        if !present {
            return false;
        }
        let number = |key: &str| read(key).and_then(|v| num(&v)).unwrap_or(0.0);
        let mut turn = read("net_orientation")
            .and_then(|v| v.try_to::<Quaternion>().ok())
            .unwrap_or(Quaternion::default());
        turn = if turn.length_squared() < 0.000001 {
            Quaternion::default()
        } else {
            turn.normalized()
        };
        let origin = read("net_position")
            .and_then(|v| v.try_to::<Vector3>().ok())
            .unwrap_or_default();
        node.set_global_transform(Transform3D::new(Basis::from_quaternion(turn), origin));
        if let Some(def) = object(&vehicle, "def") {
            let health = number("net_health") / 100.0 * float(&def, "max_health");
            vehicle.set("health", &health.to_variant());
        }
        if let Ok(meta) = vehicle.get("meta").try_to::<VarDictionary>() {
            let mut meta = meta.clone();
            meta.set("speed", number("net_speed") / 3.6);
            meta.set("horn", &read("net_horn").unwrap_or_else(|| 0.to_variant()));
        }
        true
    }

    /// Whether the seats of `vehicle_id` must be filled again: a rider changed from `seen`, or `seated` no longer
    /// holds a rider in their seat.
    #[func]
    fn stale(
        vehicle_id: i64,
        seats: AnyArray,
        riders: AnyArray,
        seen: PackedInt64Array,
        values: AnyDictionary,
        seated: AnyDictionary,
        present: bool,
    ) -> bool {
        crate::calls::hit("GSSimVehicleWire.stale");
        riders.iter_shared().enumerate().any(|(i, name)| {
            let rider = if present {
                values
                    .get(&name)
                    .and_then(|v| v.try_to_relaxed::<i64>().ok())
                    .unwrap_or(0)
            } else {
                0
            };
            if rider != seen.get(i).unwrap_or(0) {
                return true;
            }
            if rider == 0 {
                return false;
            }
            let Some(held) = seated
                .get(rider)
                .and_then(|h| h.try_to::<AnyDictionary>().ok())
            else {
                return true;
            };
            let seat = seats
                .get(i)
                .and_then(|s| s.try_to::<Gd<Object>>().ok())
                .map(|s| s.get("id"));
            held.get("vehicle").and_then(|v| v.try_to::<i64>().ok()) != Some(vehicle_id)
                || held.get("seat").map(|s| s.stringify()) != seat.map(|s| s.stringify())
        })
    }
}
