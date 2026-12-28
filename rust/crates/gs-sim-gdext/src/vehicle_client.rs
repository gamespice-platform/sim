//! The vehicle client's per-frame work: the engine's voices and the chase camera.

use godot::builtin::EulerOrder;
use godot::classes::{AudioStreamPlayer3D, Node3D};
use godot::prelude::*;

const PITCH_MIN: f64 = -1.1;
const PITCH_MAX: f64 = 0.9;
const CHASE_RATE: f64 = 8.0;
const CAB_DB: f64 = -4.0;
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
        let body = Transform3D::new(body.basis.orthonormalized(), body.origin);
        let mut chase = Basis::IDENTITY;
        if flies {
            let now = body.basis.get_quaternion();
            let from = match self.chase {
                Some((id, held)) if id == vehicle_id => held,
                _ => now,
            };
            let turned = from.slerp(now, (delta * CHASE_RATE).clamp(0.0, 1.0) as real);
            self.chase = Some((vehicle_id, turned));
            chase = Basis::from_quaternion(turned);
        }
        let look = |pitch: f64| {
            Basis::from_euler(
                EulerOrder::YXZ,
                Vector3::new(pitch as real, yaw as real, 0.0),
            )
        };
        if first {
            let eye = mount.map_or(body.origin + body.basis.col_b() * 1.6, |m| {
                m.get_global_position()
            });
            return Transform3D::new(if flies { body.basis } else { look(pitch) }, eye);
        }
        if flies {
            let at =
                body.origin + chase.col_c() * distance as real + chase.col_b() * height as real;
            return Transform3D::new(chase, at);
        }
        let look = look(pitch.clamp(PITCH_MIN, PITCH_MAX));
        let at = body.origin + Vector3::UP * height as real + look.col_c() * distance as real;
        Transform3D::new(look, at)
    }
}
