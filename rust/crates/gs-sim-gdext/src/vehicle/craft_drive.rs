//! The whole tick of a craft chassis (tracked, bike, boat, jet, helicopter, or a game's own): gravity, the command, the
//! steering, its numbers, its rays or water, the solve, the forces and the crash check. A hook a game overrides is
//! called where the stock step would run; everything round it stays here.
use super::chassis::{forward, handling, object, steer};
use super::wheeled::command;
use super::*;
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use crate::vehicle_people::lives;

type Obj = Gd<Object>;

/// The kinds add numbers, not steps, so one stock script serves them all.
static CRAFT: Stock = Stock::new(
    "gs_vehicle_craft.gd",
    &[
        "_params",
        "_rows",
        "_solve",
        "_ray_length",
        "_water",
        "wing_area",
        "engine_force_for",
        "_drive",
        "_advance_steering",
    ],
);
const PARAMS: u32 = 1;
const ROWS: u32 = 1 << 1;
const SOLVE: u32 = 1 << 2;
const RAY: u32 = 1 << 3;
const WATER: u32 = 1 << 4;
const WING: u32 = 1 << 5;
const ENGINE: u32 = 1 << 6;
const DRIVE: u32 = 1 << 7;
const ADVANCE: u32 = 1 << 8;

const JET: i64 = 3;
const HELI: i64 = 4;

pub(super) fn is_craft(chassis: &Obj) -> bool {
    CRAFT.extends(chassis)
}

fn native(chassis: &Obj) -> Option<Gd<GSSimVehicleCraft>> {
    chassis.get("_native").try_to().ok()
}

fn body_of(chassis: &Obj) -> Option<Gd<RigidBody3D>> {
    let vehicle = obj(chassis, "vehicle").filter(lives)?;
    obj(&vehicle, "node")?.try_cast().ok()
}

fn flag(on: bool) -> f64 {
    if on { 1.0 } else { 0.0 }
}

fn state(chassis: &Obj) -> [f64; 4] {
    let held = chassis
        .get("_state")
        .try_to::<PackedFloat64Array>()
        .unwrap_or_default();
    std::array::from_fn(|i| held.get(i).unwrap_or(0.0))
}

fn extent(chassis: &Obj) -> Vector3 {
    chassis.get("_extent").try_to().unwrap_or(Vector3::ONE)
}

/// Springs, tyres, wings, floats and rotors work against what the body really falls at: a game may write another
/// default gravity to the project settings after the space was made. Before the body's first step it feels none, and the
/// setting stands.
fn feel_gravity(chassis: &mut Obj, body: &Gd<RigidBody3D>) {
    let scale = f64::from(body.get_gravity_scale());
    if scale <= 0.0 {
        return;
    }
    let felt = f64::from(body.get_gravity().length());
    if felt > 0.0 && felt / scale != num(chassis, "_gravity") {
        chassis.set("_gravity", &(felt / scale).to_variant());
    }
}

/// The inertia of a solid box the hull's size at the body's mass, again whenever the mass changes.
fn fit_inertia(chassis: &mut Obj, body: &mut Gd<RigidBody3D>) {
    let mass = body.get_mass();
    if f64::from(mass) == num(chassis, "_inertia_mass") {
        return;
    }
    let e = extent(chassis);
    let (x, y, z) = (e.x * e.x, e.y * e.y, e.z * e.z);
    chassis.set("_inertia_mass", &f64::from(mass).to_variant());
    body.set_inertia(Vector3::new(y + z, x + z, x + y) * (mass / 3.0));
}

/// The command's nine numbers. Nobody aboard is zeros, with an aircraft's lever pulled right back.
fn numbers(given: &Variant, kind: i64) -> [f64; 9] {
    let Ok(cmd) = given.try_to::<Obj>() else {
        let mut none = [0.0; 9];
        if matches!(kind, JET | HELI) {
            none[0] = -1.0;
        }
        return none;
    };
    let basic = command(Some(cmd.clone()));
    [
        basic.throttle,
        basic.steer,
        basic.brake,
        flag(basic.handbrake),
        num(&cmd, "pitch"),
        num(&cmd, "roll"),
        num(&cmd, "yaw"),
        flag(cmd.get("boost").booleanize()),
        flag(cmd.get("stunt").booleanize()),
    ]
}

/// The command object a script hook is handed.
fn given_object(chassis: &mut Obj, given: &Variant, kind: i64) -> Variant {
    let made = object(chassis, given);
    if given.try_to::<Obj>().is_err() && matches!(kind, JET | HELI) {
        if let Ok(mut cmd) = made.try_to::<Obj>() {
            cmd.set("throttle", &(-1.0).to_variant());
        }
    }
    made
}

/// How far a wheel ray reaches; a craft with no wheels of ours answers 1.
fn ray(chassis: &Obj, kind: i64) -> f64 {
    let travel = obj(chassis, "tunables").map_or(0.0, |t| num(&t, "suspension_travel"));
    match kind {
        0 | 1 | JET | HELI => f64::from(extent(chassis).y) + travel,
        _ => 1.0,
    }
}

fn ray_of(chassis: &mut Obj, kind: i64) -> f64 {
    if CRAFT.own(chassis) & RAY != 0 {
        float(&chassis.call("_ray_length", &[]))
    } else {
        ray(chassis, kind)
    }
}

/// The wing a jet needs to fly at its stall speed.
fn wing(chassis: &Obj) -> f64 {
    let mass = obj(chassis, "tunables").map_or(0.0, |t| num(&t, "mass"));
    let stall = num(chassis, "stall_speed");
    if stall <= 0.0 {
        return 0.0;
    }
    let cl = 0.15 + 4.5 * deg_to_rad(num(chassis, "stall_angle_deg"));
    mass * num(chassis, "_gravity") / (0.6125 * stall * stall * cl)
}

/// The chassis' own numbers, in `craft::solve`'s order.
fn params(chassis: &mut Obj, kind: i64, throttle: f64) -> Vec<f64> {
    let (Some(vehicle), Some(tunables)) = (obj(chassis, "vehicle"), obj(chassis, "tunables"))
    else {
        return Vec::new();
    };
    let own = CRAFT.own(chassis);
    let h = handling(&tunables);
    let engine = if !matches!(kind, 1 | 2) {
        0.0
    } else if own & ENGINE != 0 {
        float(&chassis.call("engine_force_for", vslice![throttle]))
    } else {
        h.engine(throttle, forward(&vehicle))
    };
    let area = if kind != JET {
        0.0
    } else if own & WING != 0 {
        float(&chassis.call("wing_area", &[]))
    } else {
        wing(chassis)
    };
    let ray = ray_of(chassis, kind);
    let lever = state(chassis)[0];
    let extent = extent(chassis);
    let half = num(&tunables, "suspension_travel") * 0.5;
    let n = |key: &str| num(chassis, key);
    let rad = |key: &str| deg_to_rad(num(chassis, key));
    match kind {
        0 => vec![
            f64::from(extent.x) * 0.85,
            h.top_speed,
            h.reverse_fraction,
            h.engine_force,
            h.brake_force,
            rad("turn_rate_deg"),
            ray,
            half,
            n("grip_along"),
            n("grip_across"),
            lever,
        ],
        1 => vec![
            engine,
            h.brake_force,
            n("steering"),
            f64::from(extent.z) * 1.8,
            ray,
            half,
            n("grip"),
            rad("wheelie_deg"),
            rad("max_lean_deg"),
            rad("air_pitch_rate_deg"),
            f64::from(extent.z) * 0.9,
        ],
        2 => vec![
            engine,
            n("draft"),
            n("side_damping"),
            n("drag_along"),
            n("steering"),
            n("rudder"),
            n("heave_damping"),
            f64::from(extent.z),
            lever,
        ],
        JET => vec![
            lever,
            h.engine_force,
            n("boost_multiple"),
            area,
            rad("pitch_rate_deg"),
            rad("roll_rate_deg"),
            rad("yaw_rate_deg"),
            n("corner_speed"),
            rad("stall_angle_deg"),
            ray,
            half,
            h.brake_force,
            rad("nose_wheel_deg"),
            n("zero_lift_drag"),
            n("lever_rate"),
        ],
        HELI => vec![
            lever,
            h.engine_force,
            n("_crew_on"),
            n("spool_up"),
            n("spool_down"),
            n("climb"),
            n("sink"),
            n("heave_damping"),
            n("forward_drag"),
            ray,
            half,
            rad("pitch_rate_deg"),
            rad("roll_rate_deg"),
            rad("yaw_rate_deg"),
            rad("max_tilt_deg"),
            n("stability"),
        ],
        _ => Vec::new(),
    }
}

/// What a boat floats on: the game's height callback, else its flat level. Nil for a craft on wheels.
fn water(chassis: &Obj, kind: i64) -> Variant {
    if kind != 2 {
        return Variant::nil();
    }
    let surface = chassis.get("water_height");
    match surface.try_to::<Callable>() {
        Ok(call) if call.is_valid() => surface,
        _ => chassis.get("water_level"),
    }
}

/// The rows of wheel rays or hull points.
fn rows(
    chassis: &mut Obj,
    craft: &mut Gd<GSSimVehicleCraft>,
    body: &Gd<RigidBody3D>,
) -> PackedFloat64Array {
    let kind = craft.bind().kind;
    let mounts = chassis.get("_mounts").try_to().unwrap_or_default();
    let sides = chassis.get("_sides").try_to().unwrap_or_default();
    let water = if CRAFT.own(chassis) & WATER != 0 {
        chassis.call("_water", &[])
    } else {
        water(chassis, kind)
    };
    if water.is_nil() {
        let length = ray_of(chassis, kind);
        let mask = num(chassis, "ground_mask") as i64;
        craft
            .bind_mut()
            .probe(body.clone(), mounts, sides, length, mask)
    } else if let Ok(call) = water.try_to::<Callable>() {
        craft.bind_mut().water(body.clone(), mounts, sides, call)
    } else {
        flat(body, &mounts, &sides, height_of(&water))
    }
}

/// Hull points over water that is `height` high everywhere.
pub(super) fn flat(
    body: &Gd<RigidBody3D>,
    mounts: &PackedVector3Array,
    sides: &PackedFloat64Array,
    height: f64,
) -> PackedFloat64Array {
    let at = body.get_global_transform();
    let mut out = vec![0.0; mounts.len() * craft::ROW];
    for ((row, mount), side) in out
        .as_chunks_mut::<{ craft::ROW }>()
        .0
        .iter_mut()
        .zip(mounts.as_slice())
        .zip(sides.as_slice())
    {
        let point = at * *mount;
        row[0] = f64::from(point.x);
        row[1] = f64::from(point.y);
        row[2] = f64::from(point.z);
        row[8] = *side;
        surface(row, height);
    }
    PackedFloat64Array::from(out)
}

/// The body's half of a solve's input and `numbers` (the command's nine, then the chassis' own), up to the rows.
pub(super) fn input(body: &Gd<RigidBody3D>, numbers: &[f64], gravity: f64, delta: f64) -> Vec<f64> {
    let at = body.get_global_transform();
    let com = at * body.get_center_of_mass();
    let mut input = Vec::with_capacity(craft::ROWS + 16 * craft::ROW);
    for v in [
        at.basis.col_a(),
        at.basis.col_b(),
        at.basis.col_c(),
        at.origin,
        body.get_linear_velocity(),
        body.get_angular_velocity(),
    ] {
        input.extend([f64::from(v.x), f64::from(v.y), f64::from(v.z)]);
    }
    let i = body.get_inertia();
    input.extend([f64::from(body.get_mass()), delta]);
    input.extend([f64::from(i.x), f64::from(i.y), f64::from(i.z), gravity]);
    input.extend([f64::from(com.x), f64::from(com.y), f64::from(com.z)]);
    input.extend_from_slice(numbers);
    input.resize(craft::ROWS, 0.0);
    input
}

/// A solve's torque and forces, onto the body.
pub(super) fn apply(body: &mut Gd<RigidBody3D>, out: &[f64]) {
    let at = |i: usize| Vector3::new(out[i] as f32, out[i + 1] as f32, out[i + 2] as f32);
    let torque = at(4);
    if torque != Vector3::ZERO {
        body.apply_torque(torque);
    }
    for f in (craft::HEAD..out.len().saturating_sub(5)).step_by(6) {
        body.apply_force_ex(at(f)).position(at(f + 3)).done();
    }
}

/// One tick. A crash is told last: it can destroy the vehicle, and nothing here may touch it after that.
pub(super) fn drive(chassis: &mut Obj, given: &Variant, delta: f64) {
    if obj(chassis, "tunables").is_none() {
        return;
    }
    let (Some(body), Some(craft)) = (body_of(chassis), native(chassis)) else {
        return;
    };
    let kind = craft.bind().kind;
    feel_gravity(chassis, &body);
    if kind == HELI {
        chassis.set(
            "_crew_on",
            &flag(given.try_to::<Obj>().is_ok()).to_variant(),
        );
    }
    let own = CRAFT.own(chassis);
    let cmd = numbers(given, kind);
    if own & ADVANCE != 0 {
        chassis.call("_advance_steering", vslice![cmd[1], delta]);
    } else {
        steer(chassis, cmd[1], delta);
    }
    if own & DRIVE != 0 {
        let given = given_object(chassis, given, kind);
        chassis.call("_drive", vslice![given, delta]);
    } else {
        work(chassis, craft, body, given, cmd, delta);
    }
}

/// `_drive`: everything after the steering.
fn work(
    chassis: &mut Obj,
    mut craft: Gd<GSSimVehicleCraft>,
    mut body: Gd<RigidBody3D>,
    given: &Variant,
    cmd: [f64; 9],
    delta: f64,
) {
    if !body.is_inside_tree() || delta <= 0.0 {
        return;
    }
    let kind = craft.bind().kind;
    let own = CRAFT.own(chassis);
    let origin = body.get_global_transform().origin;
    let v = body.get_linear_velocity();
    let g = num(chassis, "_gravity") * f64::from(body.get_gravity_scale());
    fit_inertia(chassis, &mut body);

    let mut asked = cmd.to_vec();
    if own & PARAMS != 0 {
        let given = given_object(chassis, given, kind);
        let more = chassis.call("_params", vslice![given, delta]);
        asked.extend_from_slice(
            more.try_to::<PackedFloat64Array>()
                .unwrap_or_default()
                .as_slice(),
        );
    } else {
        asked.extend(params(chassis, kind, cmd[0]));
    }
    let mut input = input(&body, &asked, g, delta);
    let found = if own & ROWS != 0 {
        chassis
            .call("_rows", vslice![body, body.get_global_transform()])
            .try_to()
            .unwrap_or_default()
    } else {
        rows(chassis, &mut craft, &body)
    };
    input.extend_from_slice(found.as_slice());
    let out = if own & SOLVE != 0 {
        chassis
            .call("_solve", vslice![PackedFloat64Array::from(input)])
            .try_to::<PackedFloat64Array>()
            .map(|out| out.to_vec())
            .ok()
    } else {
        craft::solve(kind, &input)
    };
    if let Some(out) = out.filter(|out| out.len() >= craft::HEAD) {
        chassis.set("_state", &PackedFloat64Array::from(&out[..4]).to_variant());
        apply(&mut body, &out);
    }

    let limit = num(chassis, "crash_speed");
    let change = craft.bind_mut().felt(origin, v, limit, g, delta);
    if change > 0.0 {
        let amount = (change - limit) * num(chassis, "crash_damage");
        chassis.emit_signal("impacted", vslice![change, amount]);
    }
}

/// What the script's own hooks answer when a game's override calls `super`, and the setup's inertia.
#[godot_api(secondary)]
impl GSSimVehicleCraft {
    /// `_drive`.
    #[func]
    fn drive(mut chassis: Obj, given: Variant, delta: f64) {
        crate::calls::hit("GSSimVehicleCraft.drive");
        if let (Some(body), Some(craft)) = (body_of(&chassis), native(&chassis)) {
            let cmd = numbers(&given, craft.bind().kind);
            work(&mut chassis, craft, body, &given, cmd, delta);
        }
    }

    /// `_params`.
    #[func]
    fn params(mut chassis: Obj, throttle: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.params");
        let kind = native(&chassis).map_or(-1, |craft| craft.bind().kind);
        PackedFloat64Array::from(params(&mut chassis, kind, throttle))
    }

    /// `_rows`.
    #[func]
    fn rows(mut chassis: Obj, body: Gd<RigidBody3D>) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.rows");
        native(&chassis).map_or_else(PackedFloat64Array::new, |mut craft| {
            rows(&mut chassis, &mut craft, &body)
        })
    }

    /// `_solve`.
    #[func]
    fn solve(chassis: Obj, input: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehicleCraft.solve");
        let kind = native(&chassis).map_or(-1, |craft| craft.bind().kind);
        if input.len() < craft::ROWS {
            return PackedFloat64Array::new();
        }
        craft::solve(kind, input.as_slice())
            .map_or_else(PackedFloat64Array::new, PackedFloat64Array::from)
    }

    /// `_ray_length`.
    #[func]
    fn ray(chassis: Obj) -> f64 {
        crate::calls::hit("GSSimVehicleCraft.ray");
        ray(
            &chassis,
            native(&chassis).map_or(-1, |craft| craft.bind().kind),
        )
    }

    /// `_water`.
    #[func]
    fn surface(chassis: Obj) -> Variant {
        crate::calls::hit("GSSimVehicleCraft.surface");
        water(
            &chassis,
            native(&chassis).map_or(-1, |craft| craft.bind().kind),
        )
    }

    /// `GSVehicleJet.wing_area`.
    #[func]
    fn wing(chassis: Obj) -> f64 {
        crate::calls::hit("GSSimVehicleCraft.wing");
        wing(&chassis)
    }

    /// The inertia for the body's mass, at setup.
    #[func]
    fn fit_inertia(mut chassis: Obj, mut body: Gd<RigidBody3D>) {
        crate::calls::hit("GSSimVehicleCraft.fit_inertia");
        fit_inertia(&mut chassis, &mut body);
    }
}
