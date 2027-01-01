//! `GSSimTps`: gs-player-controller's third-person tick (`GSTpsMotor`, `GSTpsController`) and camera frame
//! (`GSTpsCameraRig`). The scripts keep the state, the tunables, the nodes and the signals.

use crate::names::{held, names, read, write};
use crate::stock::Stock;

static CONTROLLER: Stock = Stock::new(
    "gs_tps_controller.gd",
    &["_read_transform", "character_body"],
);
static RIG: Stock = Stock::new("gs_tps_camera_rig.gd", &["follow"]);

/// A walker driven by the game's frame, with the same button edges as
/// GSPlayerController.simulate, including a released intent while frozen.
pub(crate) fn simulate(
    controller: &mut Gd<Object>,
    body: &Gd<Object>,
    mut intent: Gd<Object>,
    delta: f64,
) {
    use crate::stock::Stock;
    static BASE: Stock = Stock::new("gs_player_controller.gd", &["simulate"]);
    static TPS: Stock = Stock::new("gs_tps_controller.gd", &["_apply_intent", "character_body"]);
    static INTENT: Stock = Stock::new("gs_player_intent.gd", &["diff_from"]);
    if !BASE.extends(controller)
        || BASE.own(controller) != 0
        || !TPS.extends(controller)
        || TPS.own(controller) != 0
        || !INTENT.extends(&intent)
        || INTENT.own(&intent) != 0
    {
        controller.call("simulate", vslice![intent, delta]);
        return;
    }
    if !controller.get("active").booleanize() {
        return;
    }
    let previous = controller.get("_last_buttons").to::<i64>();
    let buttons = intent.get("buttons").to::<i64>();
    intent.set("pressed", &(buttons & !previous).to_variant());
    intent.set("released", &(previous & !buttons).to_variant());
    controller.set("_last_buttons", &buttons.to_variant());
    controller.set("_last_intent", &intent.to_variant());
    let input = controller
        .get("input_enabled")
        .booleanize()
        .then_some(intent);
    let body = body.clone().try_cast::<CharacterBody3D>().ok();
    GSSimTps {}.apply(controller.clone(), body, input, delta);
}

pub(super) fn draw(mut controller: Gd<Object>, delta: f64) {
    if !controller.get("active").booleanize() {
        return;
    }
    let Some(mut rig) = held::<Node3D>(&controller, &StringName::from("rig")) else {
        return;
    };
    let feet = if CONTROLLER.own(&controller) != 0 || !CONTROLLER.extends(&controller) {
        controller
            .call("_read_transform", &[])
            .try_to::<Transform3D>()
            .unwrap_or_default()
            .origin
    } else {
        let body = controller
            .get("_body")
            .try_to::<Gd<CharacterBody3D>>()
            .ok()
            .filter(|body| body.is_instance_valid())
            .or_else(|| controller.call("character_body", &[]).try_to().ok());
        body.map_or(Vector3::ZERO, |body| body.get_global_position())
    };
    let state = controller.get("state");
    if RIG.own(&rig) != 0 || !RIG.extends(&rig) {
        rig.call("follow", &[state, feet.to_variant(), delta.to_variant()]);
    } else {
        GSSimTps {}.follow(rig, state.try_to().ok(), feet, delta);
    }
}
use godot::classes::{Camera3D, CharacterBody3D, Node3D};
use godot::global::wrapf;
use godot::prelude::*;
use std::f64::consts::PI;

const JUMP: i64 = 1;
const CROUCH: i64 = 2;
const SPRINT: i64 = 4;
const ZOOM: i64 = 1 << 8;

/// Keeps a standing body pressed onto slopes, so walking down a ramp never leaves the ground.
const FLOOR_BIAS: f32 = -2.0;

names!(Keys {
    state,
    rig,
    rotate_body,
    was_on_floor = "_was_on_floor",
    velocity,
    facing,
    target_facing,
    on_floor,
    air_time,
    jump_buffered,
    air_jumps_used,
    crouched,
    running,
    aiming,
    shoulder,
    yaw,
    pitch,
    walk_speed,
    run_speed,
    crouch_speed,
    acceleration,
    deceleration,
    gravity,
    jump_height,
    air_control,
    coyote_time,
    jump_buffer,
    air_jumps,
    turn_mode,
    turn_speed,
    camera_distance,
    aim_distance,
    camera_height,
    shoulder_offset,
    aim_shoulder_offset,
    pitch_min,
    pitch_max,
    camera_lag,
    aim_blend,
    aim_fov_scale,
    move_ = "move",
    look,
    buttons,
    pressed,
    tunables,
    arm,
    camera,
    aim = "_aim",
    base_fov = "_base_fov",
    spring_length,
    side_offset,
    place,
});

thread_local! { static KEYS: Keys = Keys::default(); }

type Obj = Gd<Object>;

/// One player's moving numbers, read from a `GSTpsState` and written back after the step.
/// `GSPlayerIntent.Btn.ABILITY_3`, the shoulder swap.
const SWAP_SHOULDER: i64 = 1 << 11;

struct Mover {
    velocity: Vector3,
    facing: f64,
    target_facing: f64,
    on_floor: bool,
    air_time: f64,
    jump_buffered: f64,
    air_jumps_used: i64,
    crouched: bool,
    running: bool,
    aiming: bool,
    yaw: f64,
}

impl Mover {
    fn read(of: &Obj, k: &Keys) -> Self {
        Self {
            velocity: read(of, &k.velocity),
            facing: read(of, &k.facing),
            target_facing: read(of, &k.target_facing),
            on_floor: read(of, &k.on_floor),
            air_time: read(of, &k.air_time),
            jump_buffered: read(of, &k.jump_buffered),
            air_jumps_used: read(of, &k.air_jumps_used),
            crouched: false,
            running: false,
            aiming: false,
            yaw: read(of, &k.yaw),
        }
    }

    fn write(&self, to: &mut Obj, k: &Keys) {
        write(to, &k.velocity, self.velocity);
        write(to, &k.facing, self.facing);
        write(to, &k.target_facing, self.target_facing);
        write(to, &k.on_floor, self.on_floor);
        write(to, &k.air_time, self.air_time);
        write(to, &k.jump_buffered, self.jump_buffered);
        write(to, &k.air_jumps_used, self.air_jumps_used);
        write(to, &k.crouched, self.crouched);
        write(to, &k.running, self.running);
        write(to, &k.aiming, self.aiming);
    }

    fn ground(&mut self, on_floor: bool, coyote: f64, delta: f64) {
        if on_floor {
            self.on_floor = true;
            self.air_time = 0.0;
            self.air_jumps_used = 0;
            return;
        }
        self.air_time += delta;
        // Coyote window: still "on the floor" for jumping a moment after walking off a ledge.
        self.on_floor = self.air_time <= coyote;
    }

    fn buffer_jump(&mut self, pressed: bool, window: f64, delta: f64) {
        if pressed {
            self.jump_buffered = 0.0;
        } else if self.jump_buffered >= 0.0 {
            self.jump_buffered += delta;
            if self.jump_buffered > window {
                self.jump_buffered = -1.0;
            }
        }
    }

    fn wish(&self, along: Vector2) -> Vector3 {
        if along.is_zero_approx() {
            return Vector3::ZERO;
        }
        let along = along.limit_length(Some(1.0));
        let forward = Vector3::new(-self.yaw.sin() as f32, 0.0, -self.yaw.cos() as f32);
        let right = Vector3::new(self.yaw.cos() as f32, 0.0, -self.yaw.sin() as f32);
        forward * along.y + right * along.x
    }

    fn accelerate(&mut self, direction: Vector3, speed: f64, rate: f64, delta: f64) {
        let mut planar = Vector3::new(self.velocity.x, 0.0, self.velocity.z);
        let target = direction * speed as f32;
        let change = target - planar;
        let most = rate * delta;
        if f64::from(change.length()) <= most {
            planar = target;
        } else {
            planar += change.normalized_or_zero() * most as f32;
        }
        self.velocity.x = planar.x;
        self.velocity.z = planar.z;
    }

    fn jump(&mut self, speed: f64, air_jumps: i64, coyote: f64) {
        if self.jump_buffered < 0.0 {
            return;
        }
        if self.on_floor {
            self.velocity.y = speed as f32;
            self.jump_buffered = -1.0;
            self.on_floor = false;
            // Past the coyote window at once, or the same press jumps again next tick.
            self.air_time = coyote + 1.0;
        } else if self.air_jumps_used < air_jumps {
            self.air_jumps_used += 1;
            self.velocity.y = speed as f32;
            self.jump_buffered = -1.0;
        }
    }

    fn turn(&mut self, wish: Vector3, to_camera: bool, turn_speed: f64, delta: f64) {
        // Aiming always faces the camera, or the crosshair and the muzzle point different ways.
        if to_camera || self.aiming {
            self.target_facing = self.yaw;
        } else if !wish.is_zero_approx() {
            self.target_facing = f64::from(-wish.x).atan2(f64::from(-wish.z));
        }
        let off = wrapf(self.target_facing - self.facing, -PI, PI);
        let most = turn_speed * delta;
        self.facing = if off.abs() <= most {
            wrapf(self.target_facing, -PI, PI)
        } else {
            // `off` is past `most` here, so its sign is never the zero case.
            wrapf(self.facing + off.signum() * most, -PI, PI)
        };
    }
}

/// The new velocity; the state is written.
fn step(
    state: &mut Obj,
    intent: Option<&Obj>,
    of: &Obj,
    delta: f64,
    on_floor: bool,
    k: &Keys,
) -> Vector3 {
    let num = |name: &StringName| read::<f64>(of, name);
    let (along, buttons, pressed) = intent.map_or((Vector2::ZERO, 0, 0), |i| {
        (
            read::<Vector2>(i, &k.move_),
            read::<i64>(i, &k.buttons),
            read::<i64>(i, &k.pressed),
        )
    });
    let mut m = Mover::read(state, k);
    m.running = buttons & SPRINT != 0;
    m.crouched = buttons & CROUCH != 0;
    m.aiming = buttons & ZOOM != 0;
    let coyote = num(&k.coyote_time);
    let gravity = num(&k.gravity);
    m.ground(on_floor, coyote, delta);
    m.buffer_jump(pressed & JUMP != 0, num(&k.jump_buffer), delta);

    let wish = m.wish(along);
    let pace = if m.crouched {
        &k.crouch_speed
    } else if m.running {
        &k.run_speed
    } else {
        &k.walk_speed
    };
    let speed = num(pace) * f64::from(wish.length());
    let mut rate = num(if speed > 0.0 {
        &k.acceleration
    } else {
        &k.deceleration
    });
    if !m.on_floor {
        rate *= num(&k.air_control);
    }
    m.accelerate(wish.normalized_or_zero(), speed, rate, delta);

    let jump_speed = (2.0 * gravity.max(0.0001) * num(&k.jump_height).max(0.0)).sqrt();
    m.jump(jump_speed, read(of, &k.air_jumps), coyote);
    if !m.on_floor {
        m.velocity.y = (f64::from(m.velocity.y) - gravity * delta) as f32;
    } else if m.velocity.y <= 0.0 {
        m.velocity.y = FLOOR_BIAS;
    }
    let to_camera = read::<i64>(of, &k.turn_mode) == 1;
    m.turn(wish, to_camera, num(&k.turn_speed), delta);
    m.write(state, k);
    m.velocity
}

fn look(state: &mut Obj, by: Vector2, of: &Obj, sensitivity: f64, k: &Keys) {
    let yaw = crate::fps_state::read::<f64>(state, "yaw") - f64::from(by.x) * sensitivity;
    let pitch = read::<f64>(state, &k.pitch) - f64::from(by.y) * sensitivity;
    let low = read::<f64>(of, &k.pitch_min).to_radians();
    let high = read::<f64>(of, &k.pitch_max).to_radians();
    write(state, &k.yaw, wrapf(yaw, -PI, PI));
    // Not `clamp`, which panics when a game sets the limits the wrong way round.
    let pitch = if pitch < low {
        low
    } else if pitch > high {
        high
    } else {
        pitch
    };
    write(state, &k.pitch, pitch);
}

/// How far to ease this frame at `rate` a second; a rate of 0 or less arrives at once.
fn smoothing(rate: f64, delta: f64) -> f64 {
    if rate <= 0.0 {
        1.0
    } else {
        1.0 - (-rate * delta).exp()
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(crate) struct GSSimTps {}

#[godot_api]
impl GSSimTps {
    /// `GSTpsMotor.step`: the state moved on by one tick, and its velocity. Moves no body.
    #[func]
    fn step(
        &self,
        state: Option<Gd<Object>>,
        intent: Option<Gd<Object>>,
        tunables: Option<Gd<Object>>,
        delta: f64,
        on_floor: bool,
    ) -> Vector3 {
        crate::calls::hit("GSSimTps.step");
        let (Some(mut state), Some(tunables)) = (state, tunables) else {
            return Vector3::ZERO;
        };
        KEYS.with(|k| step(&mut state, intent.as_ref(), &tunables, delta, on_floor, k))
    }

    /// `GSTpsMotor.look`.
    #[func]
    fn look(
        &self,
        state: Option<Gd<Object>>,
        by: Vector2,
        tunables: Option<Gd<Object>>,
        sensitivity: f64,
    ) {
        crate::calls::hit("GSSimTps.look");
        if let (Some(mut state), Some(tunables)) = (state, tunables) {
            KEYS.with(|k| look(&mut state, by, &tunables, sensitivity, k));
        }
    }

    /// One controller tick: look, step, move the body, read back what it hit, face it. Whether it stands on
    /// the floor afterwards.
    #[func]
    fn tick(
        &self,
        body: Gd<CharacterBody3D>,
        state: Gd<Object>,
        intent: Option<Gd<Object>>,
        tunables: Gd<Object>,
        delta: f64,
        rotate_body: bool,
    ) -> bool {
        crate::calls::hit("GSSimTps.tick");
        let (mut body, mut state) = (body, state);
        KEYS.with(|k| {
            if let Some(intent) = &intent {
                look(&mut state, read(intent, &k.look), &tunables, 1.0, k);
            }
            let on_floor = body.is_on_floor();
            let velocity = step(&mut state, intent.as_ref(), &tunables, delta, on_floor, k);
            body.set_velocity(velocity);
            body.move_and_slide();
            write(&mut state, &k.velocity, body.get_velocity());
            if rotate_body {
                let mut turned = body.get_rotation();
                turned.y = read::<f64>(&state, &k.facing) as f32;
                body.set_rotation(turned);
            }
            body.is_on_floor()
        })
    }

    /// `GSTpsController._apply_intent`: the shoulder, the tick, and `grounded_changed` on an edge.
    #[func]
    pub(crate) fn apply(
        &self,
        mut controller: Gd<Object>,
        body: Option<Gd<CharacterBody3D>>,
        intent: Option<Gd<Object>>,
        delta: f64,
    ) {
        crate::calls::hit("GSSimTps.apply");
        let Some(body) = body else {
            return;
        };
        let read_all = KEYS.with(|k| {
            let mut state = held::<Object>(&controller, &k.state)?;
            let tunables = held::<Object>(&controller, &k.tunables)?;
            // The look is applied in the tick, so a replayed command turns the camera as the live one did.
            let swaps = intent
                .as_ref()
                .is_some_and(|i| read::<i64>(i, &k.pressed) & SWAP_SHOULDER != 0);
            if swaps && held::<Object>(&controller, &k.rig).is_some() {
                let side: i64 = read(&state, &k.shoulder);
                write(&mut state, &k.shoulder, -side);
            }
            Some((state, tunables, read::<bool>(&controller, &k.rotate_body)))
        });
        let Some((state, tunables, rotate_body)) = read_all else {
            return;
        };
        let grounded = self.tick(body, state, intent, tunables, delta, rotate_body);
        let changed = KEYS.with(|k| {
            let changed = grounded != read::<bool>(&controller, &k.was_on_floor);
            if changed {
                write(&mut controller, &k.was_on_floor, grounded);
            }
            changed
        });
        if changed {
            controller.emit_signal("grounded_changed", &[grounded.to_variant()]);
        }
    }

    /// `GSTpsCameraRig.follow`: the rig, its arm and its camera placed for this frame.
    #[func]
    fn follow(&self, rig: Gd<Node3D>, state: Option<Gd<Object>>, feet: Vector3, delta: f64) {
        crate::calls::hit("GSSimTps.follow");
        KEYS.with(|k| {
            let mut rig = rig;
            let (Some(state), Some(mut arm), Some(tunables)) = (
                state,
                held::<Node3D>(&rig, &k.arm),
                held::<Object>(&rig, &k.tunables),
            ) else {
                return;
            };
            let num = |name: &StringName| read::<f64>(&tunables, name);

            let wanted = feet + Vector3::UP * num(&k.camera_height) as f32;
            let lag = num(&k.camera_lag);
            let at = if lag > 0.0 {
                rig.get_global_position()
                    .lerp(wanted, smoothing(lag, delta) as f32)
            } else {
                wanted
            };
            rig.set_global_position(at);
            // The angles are not smoothed: a camera that lags the mouse feels broken.
            let mut turned = rig.get_rotation();
            turned.y = crate::fps_state::read::<f64>(&state, "yaw") as f32;
            rig.set_rotation(turned);
            let mut tipped = arm.get_rotation();
            tipped.x = read::<f64>(&state, &k.pitch) as f32;
            arm.set_rotation(tipped);

            let target = if read::<bool>(&state, &k.aiming) {
                1.0
            } else {
                0.0
            };
            let aim = lerp(
                read(&rig, &k.aim),
                target,
                smoothing(num(&k.aim_blend), delta),
            );
            write(&mut rig, &k.aim, aim);
            let length = lerp(num(&k.camera_distance), num(&k.aim_distance), aim);
            // The boom's setter is a script's: only while the length is moving.
            if (read::<f64>(&arm, &k.spring_length) - length).abs() > 1e-6 {
                write(&mut arm, &k.spring_length, length);
            }
            let side = if read::<i64>(&state, &k.shoulder) < 0 {
                -1.0
            } else {
                1.0
            };
            let offset = lerp(num(&k.shoulder_offset), num(&k.aim_shoulder_offset), aim) * side;
            write(&mut arm, &k.side_offset, offset);
            // gs-camera's boom, whose sweep and easing are already gs-sim's.
            arm.call(&k.place, &[delta.to_variant()]);
            if let Some(mut camera) = held::<Camera3D>(&rig, &k.camera) {
                let base: f64 = read(&rig, &k.base_fov);
                camera.set_fov(lerp(base, base * num(&k.aim_fov_scale), aim) as f32);
            }
        });
    }
}
