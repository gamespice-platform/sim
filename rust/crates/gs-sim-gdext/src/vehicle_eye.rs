//! A rider's view (`GSVehicleCamera.view`): third person behind the vehicle or first person at its camera node, the kick of
//! a gun, the chase after an airframe and the wall in the way, off the rig's own fields.

use godot::builtin::{AnyArray, AnyDictionary, EulerOrder};
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use crate::names::{names, read, read_dict, write};
use crate::stock::Stock;

const PITCH_MIN: f64 = -1.1;
const PITCH_MAX: f64 = 0.9;
const CHASE_RATE: f64 = 8.0;
const DISTANCE: f64 = 7.0;
const HEIGHT: f64 = 2.4;
const FOV: f64 = 80.0;
const ZOOM_FOV: f64 = 35.0;
const KICK_FADE: f64 = 9.0;

names! {
    Keys {
        mode, zoomed, obstruction, kick = "_kick", chase = "_chase", chasing = "_chasing", first, third, cameras, path,
        distance, height, meta, seats, id, view, orbit
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

const VIEW: u32 = 1;
const ORBIT: u32 = 1 << 1;
static RIG: Stock = Stock::new("gs_vehicle_camera.gd", &["view", "orbit", "kick", "toggle"]);

/// Whose view, and the look.
pub(crate) struct Ask {
    pub def: Option<Gd<Object>>,
    pub node: Gd<Node3D>,
    pub seat: Variant,
    pub yaw: f64,
    pub pitch: f64,
    pub delta: f64,
    pub flies: bool,
}

pub(crate) struct Seen {
    pub transform: Transform3D,
    pub fov: f64,
    pub mode: StringName,
}

/// Where the camera sits against the body.
pub(crate) struct Lens {
    pub first: bool,
    pub yaw: f64,
    pub pitch: f64,
    pub distance: f64,
    pub height: f64,
}

/// The view a frame draws, the rig's own when its class has another.
pub(crate) fn view(rig: &Gd<Object>, ask: &Ask) -> Option<Seen> {
    if RIG.own(rig) & VIEW == 0 {
        return Some(stock(rig.clone(), ask));
    }
    let name = KEYS.with(|k| k.view.clone());
    let seen = rig
        .clone()
        .call(
            &name,
            &[
                ask.def.to_variant(),
                ask.node.to_variant(),
                ask.seat.clone(),
                ask.yaw.to_variant(),
                ask.pitch.to_variant(),
                ask.delta.to_variant(),
                ask.flies.to_variant(),
            ],
        )
        .try_to::<AnyDictionary>()
        .ok()?;
    Some(Seen {
        transform: seen.get("transform")?.try_to().ok()?,
        fov: number(seen.get("fov"), FOV),
        mode: seen.get("mode")?.try_to_relaxed().ok()?,
    })
}

pub(crate) fn stock(mut rig: Gd<Object>, ask: &Ask) -> Seen {
    KEYS.with(|k| {
        let mode = read::<StringName>(&rig, &k.mode);
        let fov = if read::<bool>(&rig, &k.zoomed) {
            ZOOM_FOV
        } else {
            FOV
        };
        let kick = read::<f64>(&rig, &k.kick) * (-ask.delta * KICK_FADE).exp();
        write(&mut rig, &k.kick, kick);
        let jolt = Basis::from_axis_angle(Vector3::RIGHT, kick as real);
        let cameras = cameras_of(k, ask);
        let entry = |name: &StringName| {
            cameras
                .as_ref()
                .and_then(|all| all.get(&name.to_variant()))
                .and_then(|one| one.try_to::<AnyDictionary>().ok())
        };
        let mut lens = Lens {
            first: mode == k.first,
            yaw: ask.yaw,
            pitch: ask.pitch,
            distance: DISTANCE,
            height: HEIGHT,
        };
        let mut mount = None;
        if lens.first {
            mount = entry(&k.first)
                .and_then(|first| first.get(&k.path.to_variant()))
                .map(|path| path.stringify().to_string())
                .filter(|path| !path.is_empty())
                .and_then(|path| {
                    ask.node
                        .upcast_ref::<Node>()
                        .get_node_or_null(path.as_str())
                })
                .and_then(|found| found.try_cast::<Node3D>().ok());
        } else if let Some(third) = entry(&k.third) {
            lens.distance = number(third.get(&k.distance.to_variant()), DISTANCE);
            lens.height = number(third.get(&k.height.to_variant()), HEIGHT);
        }
        let body = ask.node.get_global_transform();
        let turned = ask.flies.then(|| {
            let id = ask.node.instance_id().to_i64();
            let held = (read::<i64>(&rig, &k.chasing), read(&rig, &k.chase));
            let turned = chase(Some(held), id, body.basis, ask.delta);
            write(&mut rig, &k.chasing, id);
            write(&mut rig, &k.chase, turned);
            turned
        });
        let mut out = if !lens.first && !ask.flies && RIG.own(&rig) & ORBIT != 0 {
            rig.call(
                &k.orbit,
                &[
                    body.origin.to_variant(),
                    lens.yaw.to_variant(),
                    lens.pitch.to_variant(),
                    lens.distance.to_variant(),
                    lens.height.to_variant(),
                ],
            )
            .try_to()
            .unwrap_or(body)
        } else {
            aim(body, turned, mount.as_ref(), &lens)
        };
        if !lens.first {
            let blocked = rig.get(&k.obstruction).try_to::<Callable>();
            if let Ok(blocked) = blocked
                && blocked.is_valid()
            {
                let pivot = body.origin + Vector3::UP * lens.height.min(1.5) as real;
                let hit = blocked.call(&[pivot.to_variant(), out.origin.to_variant()]);
                if let Ok(hit) = hit.try_to::<Vector3>() {
                    out.origin = hit.lerp(pivot, 0.1);
                }
            }
        }
        out.basis = out.basis * jolt;
        Seen {
            transform: out,
            fov,
            mode,
        }
    })
}

fn number(value: Option<Variant>, or: f64) -> f64 {
    value.map_or(or, |v| {
        v.try_to::<f64>()
            .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
            .unwrap_or(or)
    })
}

/// `GSVehicleDef.get_seat`.
pub(crate) fn seat_of(def: &Gd<Object>, id: &Variant) -> Option<Gd<Object>> {
    KEYS.with(|k| find_seat(k, def, id))
}

fn find_seat(k: &Keys, def: &Gd<Object>, id: &Variant) -> Option<Gd<Object>> {
    let id = id.stringify();
    let seats = def.get(&k.seats).try_to::<AnyArray>().ok()?;
    seats
        .iter_shared()
        .filter_map(|seat| seat.try_to::<Option<Gd<Object>>>().ok().flatten())
        .find(|seat| seat.get(&k.id).stringify() == id)
}

/// The seat's own cameras entry, else the vehicle's.
fn cameras_of(k: &Keys, ask: &Ask) -> Option<AnyDictionary> {
    let def = ask.def.as_ref()?;
    let of = |held: &Gd<Object>| {
        read_dict(held, &k.meta)
            .get(&k.cameras.to_variant())
            .and_then(|all| all.try_to::<AnyDictionary>().ok())
    };
    find_seat(k, def, &ask.seat)
        .and_then(|seat| of(&seat))
        .or_else(|| of(def))
}

/// The chase of an airframe's turn, from where the camera held it when it is the same vehicle.
pub(crate) fn chase(
    held: Option<(i64, Quaternion)>,
    vehicle: i64,
    body: Basis,
    delta: f64,
) -> Quaternion {
    let now = body.orthonormalized().get_quaternion();
    let from = match held {
        Some((id, held)) if id == vehicle => held,
        _ => now,
    };
    from.slerp(now, (delta * CHASE_RATE).clamp(0.0, 1.0) as real)
}

/// The camera before kick and walls. `turned` is the chase of a vehicle that flies.
pub(crate) fn aim(
    body: Transform3D,
    turned: Option<Quaternion>,
    mount: Option<&Gd<Node3D>>,
    lens: &Lens,
) -> Transform3D {
    let body = Transform3D::new(body.basis.orthonormalized(), body.origin);
    let look = |pitch: f64| {
        Basis::from_euler(
            EulerOrder::YXZ,
            Vector3::new(pitch as real, lens.yaw as real, 0.0),
        )
    };
    let (distance, height) = (lens.distance as real, lens.height as real);
    if lens.first {
        let eye = mount.map_or(body.origin + body.basis.col_b() * 1.6, |m| {
            m.get_global_position()
        });
        let basis = if turned.is_some() {
            body.basis
        } else {
            look(lens.pitch)
        };
        return Transform3D::new(basis, eye);
    }
    if let Some(turned) = turned {
        let chase = Basis::from_quaternion(turned);
        let at = body.origin + chase.col_c() * distance + chase.col_b() * height;
        return Transform3D::new(chase, at);
    }
    let look = look(lens.pitch.clamp(PITCH_MIN, PITCH_MAX));
    let at = body.origin + Vector3::UP * height + look.col_c() * distance;
    Transform3D::new(look, at)
}

pub(crate) fn kick(rig: &mut Gd<Object>, amount: f64) {
    if !RIG.extends(rig) || RIG.own(rig) & 4 != 0 {
        rig.call("kick", &[amount.to_variant()]);
        return;
    }
    let before = rig.get("_kick").try_to_relaxed::<f64>().unwrap_or_default();
    rig.set("_kick", &(before + amount).min(0.07).to_variant());
}

pub(crate) fn toggle(rig: &mut Gd<Object>, first: &Variant, third: &Variant) {
    if !RIG.extends(rig) || RIG.own(rig) & 8 != 0 {
        rig.call("toggle", &[]);
        return;
    }
    let mode = if rig.get("mode") == *third {
        first
    } else {
        third
    };
    rig.set("mode", mode);
}
