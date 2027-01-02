//! The vehicle client's per-frame work: the engine's voices and the chase camera.

mod hud;
use godot::classes::{AudioStreamPlayer3D, Node3D};
use godot::prelude::*;

use crate::game_frame::num;
use crate::vehicle_eye::{self, Lens};

const CAB_DB: f64 = -4.0;
/// `GSVehicleAudio.LOOPS`, in `bind`'s order.
const LOOPS: [&str; 8] = [
    "engine_idle",
    "engine_load",
    "tracks",
    "tyres_road",
    "tyres_dirt",
    "water",
    "afterburner",
    "rotor",
];
/// The animator's rotor rates: a rotor turns up and runs down far slower than its engine.
const ROTOR_UP: f64 = 0.25;
const ROTOR_DOWN: f64 = 0.12;

fn toward(from: f64, to: f64, step: f64) -> f64 {
    if (to - from).abs() <= step {
        to
    } else {
        from + (to - from).signum() * step
    }
}

/// One vehicle's loops and what drives them. The one-shots stay in the script that owns the voices.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleSound {
    loops: Vec<Option<Gd<AudioStreamPlayer3D>>>,
    gains: PackedFloat64Array,
    rev: f64,
    spool: f64,
    rotor: f64,
    was_running: bool,
    seen: bool,
    speed: f64,
    push: f64,
    flyby_wait: f64,
    range: Option<f64>,
    closing: bool,
}

#[godot_api]
impl GSSimVehicleSound {
    /// The loops in the script's order (idle, load, tracks, road, dirt, water, afterburner, rotor), null where a
    /// vehicle has no such sound, and each one's gain in dB.
    #[func]
    fn bind(&mut self, loops: AnyArray, gains: PackedFloat64Array) {
        crate::calls::hit("GSSimVehicleSound.bind");
        self.loops = loops
            .iter_shared()
            .map(|one| {
                one.try_to::<Option<Gd<AudioStreamPlayer3D>>>()
                    .ok()
                    .flatten()
            })
            .collect();
        self.gains = gains;
    }

    /// One frame. Returns bits 0..7 for the loops started now, bit 8 for the starter, bit 9 for the run-down.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn update(
        &mut self,
        speed: f64,
        throttle: f64,
        running: bool,
        delta: f64,
        top_speed: f64,
        ground: StringName,
        interior: bool,
    ) -> i64 {
        crate::calls::hit("GSSimVehicleSound.update");
        let mut out = 0i64;
        let fast = speed.abs();
        let step = delta.max(0.001);
        let gain = ((fast - self.speed) / step / 4.0).clamp(0.0, 1.0);
        self.push += (gain - self.push) * (step * 4.0).clamp(0.0, 1.0);
        self.speed = fast;
        let pedal = throttle.abs().max(self.push);
        if self.seen && running != self.was_running {
            out |= if running { 1 << 8 } else { 1 << 9 };
        } else if !self.seen && running {
            self.spool = 1.0;
            self.rotor = 1.0;
        }
        self.was_running = running;
        self.seen = true;
        let spin = if running { 1.6 } else { 0.5 };
        self.spool = toward(self.spool, f64::from(u8::from(running)), step / spin);
        let want = if running {
            (fast / top_speed).max(pedal * 0.6)
        } else {
            0.0
        };
        self.rev = toward(self.rev, want.clamp(0.0, 1.0), step * 1.5);
        let (rev, spool, on) = (self.rev, self.spool, self.spool > 0.0);
        let loaded = matches!(self.loops.get(1), Some(Some(_)));
        let idle = (1.0 - rev * if loaded { 0.8 } else { 0.0 }) * spool;
        let cab = if interior { CAB_DB } else { 0.0 };
        out |= self.drive(0, on, idle, 0.9 + rev * 0.4, cab);
        out |= self.drive(1, on, rev * spool, 0.75 + rev * 0.75, cab);
        let rolling = if fast > 0.5 {
            (fast / top_speed * 1.6).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pitch = 0.8 + (fast / top_speed).clamp(0.0, 1.0) * 0.5;
        let surface = ground.to_string();
        let wet = surface == "water";
        out |= self.drive(2, !surface.is_empty() && !wet, rolling, pitch, cab);
        out |= self.drive(3, surface == "road", rolling, pitch, cab);
        out |= self.drive(4, surface == "dirt", rolling, pitch, cab);
        out |= self.drive(5, wet, rolling, pitch, cab);
        if matches!(self.loops.get(7), Some(Some(_))) {
            let rate = if running { ROTOR_UP } else { ROTOR_DOWN };
            self.rotor = toward(self.rotor, f64::from(u8::from(running)), step * rate);
            let turn = self.rotor;
            out |= self.drive(7, turn > 0.0, turn, 0.45 + turn * 0.55, cab);
        }
        let burning = running && pedal > 0.5 && fast > top_speed * 0.6;
        out |= self.drive(
            6,
            burning,
            (fast / top_speed).clamp(0.0, 1.0),
            0.9 + rev * 0.2,
            cab,
        );
        out
    }

    /// `GSVehicleAudio.update`: one drawn frame of `host`, the script that owns the one-shots.
    #[func(gd_self)]
    fn frame(
        mut this: Gd<Self>,
        mut host: Gd<Node3D>,
        speed: f64,
        throttle: f64,
        running: bool,
        delta: f64,
    ) {
        let top = num(&host.clone().upcast(), "top_speed");
        let made = this.bind_mut().update(
            speed,
            throttle,
            running,
            delta,
            top,
            host.get("_ground").to(),
            host.get("_interior").booleanize(),
        );
        host.set("_speed", &speed.abs().to_variant());
        host.set("_seen", &true.to_variant());
        if made & 1 << 8 != 0 {
            host.call("_one_shot", vslice![StringName::from("start")]);
        } else if made & 1 << 9 != 0 {
            host.call("_one_shot", vslice![StringName::from("stop")]);
        }
        for (bit, name) in LOOPS.iter().enumerate() {
            if made & 1 << bit != 0 {
                host.call("_count", vslice![StringName::from(*name)]);
            }
        }
        let wait = num(&host.clone().upcast(), "_damage_wait") - delta.max(0.001);
        host.set("_damage_wait", &wait.max(0.0).to_variant());
        if !host
            .get("_paths")
            .to::<VarDictionary>()
            .contains_key("flyby")
        {
            return;
        }
        let camera = host
            .is_inside_tree()
            .then(|| host.get_viewport()?.get_camera_3d())
            .flatten();
        let away = camera.map_or(-1.0, |camera| {
            let eye = camera.get_global_position();
            f64::from(host.get_global_position().distance_to(eye))
        });
        let fast = running && speed.abs() > top * 0.4;
        let passed = this.bind_mut().pass_by(away, fast, delta);
        if passed {
            host.call("_one_shot", vslice![StringName::from("flyby")]);
        }
    }

    /// True on the frame a fast vehicle turns from closing on the listener to leaving. `away` below 0: no listener.
    #[func]
    pub(crate) fn pass_by(&mut self, away: f64, fast_enough: bool, delta: f64) -> bool {
        crate::calls::hit("GSSimVehicleSound.pass_by");
        self.flyby_wait = (self.flyby_wait - delta.max(0.001)).max(0.0);
        if away < 0.0 {
            return false;
        }
        let mut pass = false;
        if let Some(before) = self.range {
            let closing = away < before;
            if self.closing
                && !closing
                && fast_enough
                && away < 150.0
                && away > 8.0
                && self.flyby_wait <= 0.0
            {
                pass = true;
                self.flyby_wait = 4.0;
            }
            self.closing = closing;
        }
        self.range = Some(away);
        pass
    }
}

impl GSSimVehicleSound {
    fn drive(&mut self, index: usize, on: bool, volume: f64, pitch: f64, cab: f64) -> i64 {
        let gain = self.gains.get(index).unwrap_or(0.0);
        let Some(Some(player)) = self.loops.get_mut(index) else {
            return 0;
        };
        if !on || volume <= 0.01 {
            if player.is_playing() {
                player.stop();
            }
            return 0;
        }
        // Godot's linear_to_db.
        player.set_volume_db((volume.ln() * 8.685_889_638_065_037 + gain + cab) as f32);
        player.set_pitch_scale(pitch as f32);
        if player.is_playing() {
            return 0;
        }
        player.play();
        1 << index
    }
}

/// The third and first person vehicle camera, one per view: only the flying chase carries state.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleEye {
    chase: Option<(i64, Quaternion)>,
}

#[godot_api]
impl GSSimVehicleEye {
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn view(
        &mut self,
        body: Transform3D,
        vehicle_id: i64,
        flies: bool,
        first: bool,
        mount: Option<Gd<Node3D>>,
        yaw: f64,
        pitch: f64,
        delta: f64,
        distance: f64,
        height: f64,
    ) -> Transform3D {
        crate::calls::hit("GSSimVehicleEye.view");
        let turned = flies.then(|| {
            let turned = vehicle_eye::chase(self.chase, vehicle_id, body.basis, delta);
            self.chase = Some((vehicle_id, turned));
            turned
        });
        let lens = Lens {
            first,
            yaw,
            pitch,
            distance,
            height,
        };
        vehicle_eye::aim(body, turned, mount.as_ref(), &lens)
    }

    /// `GSVehicleCamera.view`: `{transform, fov, mode}` for the seat's view, `rig` holding its mode, kick and chase.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn seen(
        rig: Gd<Object>,
        def: Option<Gd<Object>>,
        node: Gd<Node3D>,
        seat: StringName,
        yaw: f64,
        pitch: f64,
        delta: f64,
        flies: bool,
    ) -> VarDictionary {
        crate::calls::hit("GSSimVehicleEye.seen");
        let ask = vehicle_eye::Ask {
            def,
            node,
            seat: seat.to_variant(),
            yaw,
            pitch,
            delta,
            flies,
        };
        let seen = vehicle_eye::stock(rig, &ask);
        vdict! { "transform" => seen.transform, "fov" => seen.fov, "mode" => &seen.mode }
    }
}
