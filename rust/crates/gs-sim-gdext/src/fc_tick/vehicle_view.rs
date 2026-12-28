//! The local seat's frame (camera, look, readout, throttle, kick) and its tick (two quiet commands to the bridge).

use godot::classes::{Camera3D, ClassDb, Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

use super::{as_object, float, int, object};

const CANNON_KICK: f64 = 0.035;
const GUN_KICK: f64 = 0.008;
const RING: usize = 256;

fn key(name: &str) -> Variant {
    name.to_variant()
}

fn basis_yaw_deg(node: &Variant) -> f64 {
    node.try_to::<Gd<Node3D>>()
        .map(|node| f64::from(node.get_global_basis().get_euler().y).to_degrees())
        .unwrap_or(0.0)
}

/// The held seat of the local player, empty without one.
fn seat_of(client: &Gd<Object>) -> Option<VarDictionary> {
    let mut player = object(client, "player")?;
    let vehicles = object(&object(client, "game")?, "vehicles")?;
    if !player.call("is_alive", &[]).booleanize() {
        return None;
    }
    let seated = vehicles.get("seated").try_to::<VarDictionary>().ok()?;
    let held = seated
        .get(&player.get("player_id"))?
        .try_to::<VarDictionary>()
        .ok()?;
    (!held.is_empty()).then_some(held)
}

/// Fatal Contact's own view from a vehicle seat.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcVehicleView {}

#[godot_api]
impl GSSimFcVehicleView {
    /// One frame of the seat view. `view` is the FcVehicleClient node, the rest the scripts whose statics it reads.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn frame(
        &self,
        mut view: Gd<Object>,
        delta: f64,
        follow: Gd<Object>,
        mut readout: Gd<Object>,
        mut input: Gd<Object>,
        third: Variant,
        first: Variant,
        zoom_mask: i64,
    ) {
        crate::calls::hit("GSSimFcVehicleView.frame");
        let Some(client) = object(&view, "client") else {
            return;
        };
        let Some(game) = object(&client, "game") else {
            return;
        };
        let Some(mut vehicles) = object(&game, "vehicles") else {
            return;
        };
        watch(&view, &vehicles);
        let Some(mut camera_rig) = object(&view, "_camera") else {
            return;
        };
        if let Some(mut draw) = object(&view, "_draw") {
            let chase = camera_rig.get("mode") == third;
            draw.call(
                "frame",
                &[
                    vehicles.to_variant(),
                    view.get("_known"),
                    game.to_variant(),
                    client.get("player"),
                    chase.to_variant(),
                    follow.get("pedal"),
                    delta.to_variant(),
                ],
            );
        }
        let held_seat = seat_of(&client);
        let vehicle = held_seat
            .as_ref()
            .and_then(|held| held.get("vehicle"))
            .and_then(|instance| as_object(&vehicles.call("find", &[instance])));
        let camera = object(&client, "player").and_then(|player| {
            player
                .get("camera")
                .try_to::<Option<Gd<Camera3D>>>()
                .ok()
                .flatten()
        });
        // The dead look out of their own eyes, seat or no seat.
        let dead = object(&client, "_death_eyes").is_some();
        let (Some(held_seat), Some(vehicle), Some(mut camera)) = (held_seat, vehicle, camera)
        else {
            leave_seat(&mut view);
            return;
        };
        let node = vehicle.get("node");
        if node.is_nil() || dead {
            leave_seat(&mut view);
            return;
        }
        let mut sampler = object(&client, "_sampler");
        let instance = int(&vehicle.get("instance_id"));
        let Some(mut def) = object(&vehicle, "def") else {
            return;
        };
        let seat_name = held_seat.get("seat").unwrap_or_default();
        if int(&view.get("_inside")) != instance {
            leave_seat(&mut view);
            view.set("_inside", &instance.to_variant());
            view.set("_lever", &0.0_f64.to_variant());
            view.set("_fov", &camera.get_fov().to_variant());
            if let Some(sampler) = sampler.as_mut() {
                let faces = as_object(&def.call("get_seat", std::slice::from_ref(&seat_name)))
                    .and_then(|taken| taken.get("meta").try_to::<VarDictionary>().ok())
                    .and_then(|meta| meta.get("facing_deg"))
                    .map_or(0.0, |deg| float(&deg));
                sampler.call(
                    "look_at_angles",
                    &[
                        (basis_yaw_deg(&node) + faces).to_variant(),
                        0.0_f64.to_variant(),
                    ],
                );
            }
        }
        let mark = int(&seat_name.call("hash", &[]))
            ^ int(&vehicle.get("occupants").call("hash", &[]))
            ^ instance;
        let mut held = view
            .get("_held")
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        if held.is_empty() || mark != int(&view.get("_held_mark")) {
            view.set("_held_mark", &mark.to_variant());
            let made = readout.call(
                "seat_state",
                &[game.to_variant(), vehicle.to_variant(), seat_name.clone()],
            );
            view.set("_held", &made);
            view.set("_rounds", &0.to_variant());
            held = made.try_to::<VarDictionary>().unwrap_or_default();
        }
        // A pilot's look is a stick, not a heading: put it back before it reaches the sampler's pitch clamp, past
        // which a pull reports no movement. The jump is over JET_JUMP_DEG, so the authority does not read it as a
        // push. Only the pilot's look is a stick: a gunner in the same craft looks about.
        let sat = as_object(&def.call("get_seat", std::slice::from_ref(&seat_name)));
        let drives = sat
            .as_ref()
            .is_some_and(|sat| sat.get("drives").booleanize());
        let flying = input.call("flies", &[vehicle.to_variant()]).booleanize() && drives;
        if let Some(sampler) = sampler.as_mut() {
            if flying && float(&sampler.get("pitch")).abs() > 60.0 {
                let yaw = sampler.get("yaw");
                sampler.call("look_at_angles", &[yaw, 0.0_f64.to_variant()]);
            }
        }
        let angle = |name: &str| {
            sampler
                .as_ref()
                .map_or(0.0, |s| float(&s.get(name)).to_radians())
        };
        let (yaw, pitch) = (angle("yaw"), angle("pitch"));
        let buttons = object(&client, "_fire").map_or(0, |fire| int(&fire.get("buttons")));
        let guns = held.get("gun_count").map_or(0, |count| int(&count));
        camera_rig.set(
            "zoomed",
            &(buttons & zoom_mask != 0 && guns < 2).to_variant(),
        );
        let seen = camera_rig.call(
            "view",
            &[
                def.to_variant(),
                node.clone(),
                seat_name,
                yaw.to_variant(),
                pitch.to_variant(),
                delta.to_variant(),
                flying.to_variant(),
            ],
        );
        let Ok(seen) = seen.try_to::<VarDictionary>() else {
            return;
        };
        if let Some(at) = seen
            .get("transform")
            .and_then(|t| t.try_to::<Transform3D>().ok())
        {
            camera.set_global_transform(at);
        }
        if let Some(fov) = seen.get("fov") {
            camera.set_fov(float(&fov) as f32);
        }
        let optic = seen.get("mode").is_some_and(|mode| mode == first)
            && sat.as_ref().is_some_and(|sat| {
                sat.get("meta")
                    .try_to::<VarDictionary>()
                    .ok()
                    .and_then(|meta| meta.get("optic"))
                    .is_some_and(|optic| optic.booleanize())
            });
        held.set(&key("optic"), &optic.to_variant());
        if let Some(mut model) = object(&client, "view_model") {
            model.set("visible", &false.to_variant());
        }
        update_hud(&mut view, &vehicles, &vehicle, yaw, &camera, &mut input);
        vehicles.call("watch_sky", &[]);
        if vehicles
            .call("leaving", &[vehicle.to_variant()])
            .booleanize()
        {
            held.set(
                &key("warning"),
                &"LEAVING THE COMBAT AREA - TURN BACK".to_variant(),
            );
        } else {
            held.remove(&key("warning"));
        }
        if held.get("flies").is_some_and(|flies| flies.booleanize()) {
            let height = vehicles.call("height_above", &[vehicle.to_variant()]);
            held.set(&key("altitude"), &height);
        }
        if flying {
            let collective = throttle(&mut view, &client, &follow, &def, &vehicle, delta);
            held.set(&key("collective"), &collective.to_variant());
            if def.get("id").to_string() == "heli" {
                held.set(
                    &key("heading"),
                    &(-basis_yaw_deg(&node)).rem_euclid(360.0).to_variant(),
                );
            }
        }
        if let Some(mut hud) = object(&view, "_hud") {
            hud.call("show_state", &[held.to_variant()]);
        }
    }

    /// Puts the readout, the field of view and the weapon model back.
    #[func]
    fn leave(&self, mut view: Gd<Object>) {
        crate::calls::hit("GSSimFcVehicleView.leave");
        leave_seat(&mut view);
    }

    /// The HUD's values for the seat held, and the kick of a shot.
    #[func]
    fn update(
        &self,
        mut view: Gd<Object>,
        vehicles: Gd<Object>,
        vehicle: Gd<Object>,
        view_yaw: f64,
        camera: Gd<Camera3D>,
        mut input: Gd<Object>,
    ) {
        crate::calls::hit("GSSimFcVehicleView.update");
        update_hud(
            &mut view, &vehicles, &vehicle, view_yaw, &camera, &mut input,
        );
    }

    /// Where the chase camera's ray from `from` to `to` hits, `null` where clear.
    #[func]
    fn blocked(&self, from: Vector3, to: Vector3, client: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcVehicleView.blocked");
        let space = object(&client, "player")
            .and_then(|player| {
                player
                    .get("camera")
                    .try_to::<Option<Gd<Camera3D>>>()
                    .ok()
                    .flatten()
            })
            .and_then(|camera| camera.get_world_3d())
            .and_then(|mut world| world.get_direct_space_state());
        let (Some(mut space), Some(query)) = (space, PhysicsRayQueryParameters3D::create(from, to))
        else {
            return Variant::nil();
        };
        space
            .intersect_ray(&query)
            .get("position")
            .unwrap_or_default()
    }

    /// The bridge's tick from a seat: the move's stick is kept for the view and the bridge gets two quiet commands.
    /// Returns the pedal and the collective, `held` where no seat is taken.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn client_tick(
        &mut self,
        of: Gd<Object>,
        tick: i64,
        movement: Gd<Object>,
        mut move_class: Gd<Object>,
        mut fire_class: Gd<Object>,
        held: Vector2,
        mut ring: Array<Gd<Object>>,
        at: i64,
        mut rider: Variant,
    ) -> VarArray {
        crate::calls::hit("GSSimFcVehicleView.client_tick");
        let out = |held: Vector2, at: i64, rider: Variant| varray![held, at, &rider];
        let Some(mut bridge) = object(&of, "bridge") else {
            return out(held, at, rider);
        };
        let held_fire = of.get("_fire");
        let seated = object(&of, "game")
            .and_then(|game| object(&game, "vehicles"))
            .zip(object(&of, "player"))
            .is_some_and(|(vehicles, player)| {
                vehicles
                    .get("seated")
                    .call("has", &[player.get("player_id")])
                    .booleanize()
            });
        if !seated {
            bridge.call(
                "client_tick",
                &[tick.to_variant(), movement.to_variant(), held_fire],
            );
            return out(held, at, rider);
        }
        let stick = movement
            .get("move")
            .try_to::<Vector2>()
            .unwrap_or(Vector2::ZERO);
        let held = Vector2::new(stick.y.abs(), stick.y.clamp(-1.0, 1.0));
        // The bridge keeps both commands in the input history it replays, so they come from a ring longer than that
        // history: by the time one is rewritten its tick has been dropped.
        let size = object(&bridge, "net")
            .and_then(|net| object(&net, "config"))
            .map_or(RING, |config| {
                RING.max(int(&config.get("input_history_ticks")) as usize * 2)
            });
        while ring.len() < size * 2 {
            let (Some(quiet), Some(fire)) = (
                as_object(&move_class.call("new", &[])),
                as_object(&fire_class.call("new", &[])),
            ) else {
                return out(held, at, rider);
            };
            ring.push(&quiet);
            ring.push(&fire);
        }
        let at = (at + 1) % size as i64;
        let (quiet, fire) = (ring.at(at as usize * 2), ring.at(at as usize * 2 + 1));
        if rider.is_nil() {
            let class = StringName::from("GSSimVehicleRider");
            if ClassDb::singleton().class_exists(&class) {
                rider = ClassDb::singleton().instantiate(&class);
            }
        }
        if let Some(mut rider) = as_object(&rider) {
            rider.call(
                "still",
                &[
                    movement.to_variant(),
                    quiet.to_variant(),
                    held_fire,
                    fire.to_variant(),
                ],
            );
        }
        bridge.call(
            "client_tick",
            &[tick.to_variant(), quiet.to_variant(), fire.to_variant()],
        );
        out(held, at, rider)
    }
}

fn watch(view: &Gd<Object>, vehicles: &Gd<Object>) {
    let Some(mut spawner) = object(vehicles, "spawner") else {
        return;
    };
    let destroyed = Callable::from_object_method(view, "_on_destroyed");
    if !spawner.is_connected("destroyed", &destroyed) {
        spawner.connect("destroyed", &destroyed);
    }
}

fn leave_seat(view: &mut Gd<Object>) {
    let mut held = view
        .get("_held")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    held.clear();
    if let Some(mut hud) = object(view, "_hud") {
        hud.call("show_state", &[held.to_variant()]);
    }
    if int(&view.get("_inside")) == 0 {
        return;
    }
    view.set("_inside", &0.to_variant());
    let Some(client) = object(view, "client") else {
        return;
    };
    if let Some(mut camera) = object(&client, "player").and_then(|player| {
        player
            .get("camera")
            .try_to::<Option<Gd<Camera3D>>>()
            .ok()
            .flatten()
    }) {
        camera.set_fov(float(&view.get("_fov")) as f32);
    }
    if let Some(mut model) = object(&client, "view_model") {
        model.set("visible", &true.to_variant());
    }
}

fn throttle(
    view: &mut Gd<Object>,
    client: &Gd<Object>,
    follow: &Gd<Object>,
    def: &Gd<Object>,
    vehicle: &Gd<Object>,
    delta: f64,
) -> f64 {
    let collective = float(&follow.get("collective"));
    if def.get("id").to_string() == "heli" {
        return (collective + 1.0) * 0.5;
    }
    let mut chassis = object(vehicle, "chassis");
    if client.get("_offline").booleanize() {
        if let Some(chassis) = chassis.as_mut().filter(|c| c.has_method("lever")) {
            return float(&chassis.call("lever", &[]));
        }
    }
    let rate = chassis
        .map(|chassis| chassis.get("lever_rate"))
        .filter(|rate| !rate.is_nil())
        .map_or(0.6, |rate| float(&rate));
    let lever = (float(&view.get("_lever")) + collective * rate * delta).clamp(0.0, 1.0);
    view.set("_lever", &lever.to_variant());
    lever
}

fn update_hud(
    view: &mut Gd<Object>,
    vehicles: &Gd<Object>,
    vehicle: &Gd<Object>,
    view_yaw: f64,
    camera: &Gd<Camera3D>,
    input: &mut Gd<Object>,
) {
    input.call("probe_rider", &[]);
    let Some(mut frame) = object(input, "rider_frame") else {
        return;
    };
    let held = view
        .get("_held")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    let Some(def) = object(vehicle, "def") else {
        return;
    };
    let speed = vehicle
        .get("meta")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|meta| meta.get("speed"))
        .map_or_else(
            || float(&vehicle.clone().call("speed", &[])),
            |speed| float(&speed),
        );
    frame.call(
        "hud",
        &[
            held.to_variant(),
            vehicle.get("node"),
            vehicle.get("health"),
            def.get("max_health"),
            view_yaw.to_variant(),
            speed.to_variant(),
        ],
    );
    let gun = held.get("gun").unwrap_or_default();
    if gun.to_string().is_empty() {
        return;
    }
    let instance = vehicle.get("instance_id");
    let Some(mut mounts) = as_object(&vehicles.get("mounts").call("get", &[instance])) else {
        return;
    };
    let rounds = int(&mounts.call("ammo", std::slice::from_ref(&gun)));
    if view.get("_kicks").booleanize() && rounds < int(&view.get("_rounds")) {
        if let Some(mut rig) = object(view, "_camera") {
            let kick = if gun.to_string() == "cannon" {
                CANNON_KICK
            } else {
                GUN_KICK
            };
            rig.call("kick", &[kick.to_variant()]);
        }
    }
    view.set("_rounds", &rounds.to_variant());
    let muzzle = mounts.call("muzzle_transform", std::slice::from_ref(&gun));
    let aim = mounts.call("aim", std::slice::from_ref(&gun));
    let aim = aim.try_to::<Vector2>().map(|aim| aim.x).unwrap_or(0.0);
    let reloading = mounts.call("is_reloading", &[gun]);
    frame.call(
        "hud_gun",
        &[
            held.to_variant(),
            camera.to_variant(),
            muzzle,
            aim.to_variant(),
            rounds.to_variant(),
            reloading,
        ],
    );
}
