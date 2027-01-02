//! Cab, chase and on-foot cameras. The two probes retain their own
//! eased distances and are reset when a truck teleports.
use super::*;
use crate::camera_probe::GSSimCameraProbe;
use godot::classes::Script;

static BASE: Stock = Stock::new("dd_client_camera.gd", &["_widen_fov", "_clear_of_mountain"]);
static PROBE: Stock = Stock::new("gs_camera_probe.gd", &["resolve", "reset"]);

pub(super) fn first(client: &Obj) -> bool {
    let force = int(client, "force_view");
    force == 1 || force == 0 && client.get("foot_first_person").booleanize()
}

fn probe(
    client: &mut Obj,
    camera: &Gd<Camera3D>,
    pivot: Vector3,
    wanted: Vector3,
    delta: f64,
    foot: bool,
) -> Vector3 {
    let key = if foot { "_foot_probe" } else { "_probe" };
    let mut value = obj(client, key);
    if value.is_none()
        && let Ok(mut script) = client.get("_probe_type").try_to::<Gd<Script>>()
    {
        let layer = (1_i64 << 19) | i64::from(foot);
        value = script
            .call("new", vslice![camera.get_world_3d(), layer])
            .try_to()
            .ok();
        if let Some(probe) = value.as_mut() {
            probe.set("radius", &(if foot { 0.25 } else { 0.3 }).to_variant());
            client.set(key, &probe.to_variant());
        }
    }
    let Some(mut value) = value else {
        return wanted;
    };
    if PROBE.extends(&value)
        && PROBE.own(&value) & 1 == 0
        && let Ok(mut native) = value.get("_native").try_to::<Gd<GSSimCameraProbe>>()
        && let Ok(probe) = value.clone().try_cast::<RefCounted>()
    {
        return native.bind_mut().resolve(probe, pivot, wanted, delta);
    }
    value.call("resolve", vslice![pivot, wanted, delta]).to()
}

fn reset(client: &Obj) {
    let Some(mut probe) = obj(client, "_probe") else {
        return;
    };
    if PROBE.extends(&probe)
        && PROBE.own(&probe) & 2 == 0
        && let Ok(mut native) = probe.get("_native").try_to::<Gd<GSSimCameraProbe>>()
    {
        native.bind_mut().reset();
    } else {
        probe.call("reset", &[]);
    }
}

pub(super) fn walk(client: &mut Obj, camera: &mut Gd<Camera3D>, walker: &Gd<Node3D>, delta: f64) {
    if CLIENT.own(client) & 256 != 0 {
        client.call("_follow_walker", vslice![delta]);
        return;
    }
    client.set("_orbit", &Vector2::ZERO.to_variant());
    client.set("_orbit_held", &false.to_variant());
    let Some(state) =
        obj(&walker.clone().upcast(), "controller").and_then(|ctl| obj(&ctl, "state"))
    else {
        return;
    };
    let yaw = crate::fps_state::value::<f64>(&state, "yaw") as f32;
    let pitch = num(&state, "pitch") as f32;
    let eyes = walker.get_global_position() + Vector3::UP * 1.62;
    let look = Basis::from_euler(EulerOrder::YXZ, Vector3::new(pitch, yaw, 0.)) * Vector3::FORWARD;
    let first = first(client);
    if let Some(mut figure) = obj(&walker.clone().upcast(), "figure") {
        figure.set("visible", &(!first).to_variant());
    }
    if first {
        camera.set_global_position(eyes);
        camera.look_at(eyes + look);
        client.set("_last_truck_at", &Vector3::INF.to_variant());
        return;
    }
    let wanted = eyes - look * 4.2 + Vector3::UP * 0.6;
    let global_position = probe(client, camera, eyes, wanted, delta, true);
    camera.set_global_position(global_position);
    camera.look_at(eyes + look * 6.);
    client.set("_was_cab", &true.to_variant());
}

fn widen(client: &mut Obj, camera: &mut Gd<Camera3D>, speed: f64, delta: f64, cab: bool) {
    if BASE.own(client) & 1 != 0 {
        client.call("_widen_fov", vslice![speed, delta]);
        return;
    }
    let base = obj(client, "settings")
        .and_then(|settings| obj(&settings, "settings"))
        .map_or(70., |settings| {
            float(&crate::settings::read(
                &settings,
                &StringName::from("field_of_view"),
                70_i64.to_variant(),
                "get_int",
            ))
        });
    let t = ((speed - 8.) / 30.).clamp(0., 1.);
    let amount = if cab { 0.5 } else { 1.0 };
    let target = base + 10. * t * t * (3. - 2. * t) * amount;
    let fov = f64::from(camera.get_fov());
    camera.set_fov((fov + (target - fov) * (1. - (-delta * 2.5).exp())) as f32);
}

pub(super) fn follow(
    client: &mut Obj,
    camera: &mut Gd<Camera3D>,
    truck: &Obj,
    me: &Obj,
    delta: f64,
) {
    if CLIENT.own(client) & 128 != 0 {
        client.call("_follow", vslice![*truck, delta]);
        return;
    }
    let Ok(node) = truck.clone().try_cast::<Node3D>() else {
        return;
    };
    let force = int(client, "force_view");
    let mut mode = int(client, "camera_mode");
    if (force == 1 && mode != 1) || (force == 2 && mode == 1) {
        mode = i64::from(force == 1);
        client.set("camera_mode", &mode.to_variant());
    }
    let speed = input::speed(client, me).abs();
    widen(client, camera, speed, delta, mode == 1);
    let glass = mode == 1;
    if client.get("_glass_truck") != truck.to_variant()
        || client.get("_glass_hidden").booleanize() != glass
    {
        truck.clone().call("set_glass_hidden", vslice![glass]);
        client.set("_glass_truck", &truck.to_variant());
        client.set("_glass_hidden", &glass.to_variant());
    }
    let at = node.get_global_position();
    let basis = node.get_global_basis();
    let back = basis.col_c();
    let mut flat = Vector3::new(back.x, 0., back.z).normalized_or_zero();
    if flat == Vector3::ZERO {
        flat = Vector3::BACK;
    }
    let previous = client.get("_last_truck_at").to::<Vector3>();
    client.set("_last_truck_at", &at.to_variant());
    if glass {
        let eye = if client.get("_cab_truck") == truck.to_variant() {
            client.get("_cab_eye").to::<Vector3>()
        } else {
            let Some(mut script) = client.get("_truck_type").try_to::<Gd<Script>>().ok() else {
                return;
            };
            let eye = script
                .call("cab_eye", vslice![truck.get("truck_id")])
                .to::<Vector3>();
            client.set("_cab_truck", &truck.to_variant());
            client.set("_cab_eye", &eye.to_variant());
            eye
        };
        let target = node.get_global_transform() * eye;
        camera.set_global_position(target);
        camera.look_at(target - back * 20.);
        client.set("_was_cab", &true.to_variant());
        return;
    }
    let (mut target, look) = if mode == 2 {
        (at + flat * 22. + Vector3::UP * 16., at - flat * 8.)
    } else {
        (
            at + flat * (num(truck, "half_length") as f32 + 9.) + Vector3::UP * 5.5,
            at - flat * 6. + Vector3::UP * 1.5,
        )
    };
    let mut orbit = client.get("_orbit").to::<Vector2>();
    if !client.get("_orbit_held").booleanize() {
        orbit = orbit.lerp(Vector2::ZERO, (1. - (-delta * 3.).exp()) as f32);
        client.set("_orbit", &orbit.to_variant());
    }
    let pivot = at + Vector3::UP * 3.2;
    if orbit.length() > 0.001 {
        let mut off = (target - pivot).rotated(Vector3::UP, orbit.x);
        let axis = off.cross(Vector3::UP);
        if axis.length() > 0.001 {
            off = off.rotated(axis.normalized(), orbit.y);
        }
        target = pivot + off;
    }
    let mut chase = client.get("_chase_at").to::<Vector3>();
    let mut old_look = client.get("_look").to::<Vector3>();
    if previous.distance_to(at) > 20. {
        chase = target;
        old_look = look;
        reset(client);
    } else if client.get("_was_cab").booleanize() || chase == Vector3::ZERO {
        chase = camera.get_global_position();
        reset(client);
    }
    client.set("_was_cab", &false.to_variant());
    let k = (1. - (-delta * 5.).exp()) as f32;
    chase = chase.lerp(target, k);
    client.set("_chase_at", &chase.to_variant());
    let clear = if BASE.own(client) & 2 != 0 {
        client
            .call("_clear_of_mountain", vslice![*truck, chase, delta])
            .to()
    } else {
        probe(client, camera, pivot, chase, delta, false)
    };
    camera.set_global_position(clear);
    let next = if old_look != Vector3::ZERO {
        old_look.lerp(look, k)
    } else {
        look
    };
    client.set("_look", &next.to_variant());
    camera.look_at(next);
}
