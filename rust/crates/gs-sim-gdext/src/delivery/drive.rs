//! A delivery truck's engine and automatic box: torque through the gear, capped by power and by what the driven axle
//! can put down, against the tyres, the air and the engine's own drag with the throttle shut.

use std::f64::consts::TAU;

use godot::classes::RigidBody3D;
use godot::prelude::*;

const AIR_DENSITY: f64 = 1.2;
const G: f64 = 9.8;
/// The least time between two shifts, in seconds.
const SETTLE: f64 = 0.8;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeliveryDrive {
    #[var]
    #[init(val = 180_000.0)]
    power_w: f64,
    #[var]
    #[init(val = 900.0)]
    peak_torque: f64,
    #[var]
    #[init(val = PackedFloat32Array::from([6.0, 3.6, 2.3, 1.6, 1.15, 0.85]))]
    gears: PackedFloat32Array,
    #[var]
    #[init(val = 5.5)]
    reverse_ratio: f64,
    #[var]
    #[init(val = 4.1)]
    final_drive: f64,
    #[var]
    #[init(val = 0.5)]
    wheel_radius: f64,
    #[var]
    #[init(val = 650.0)]
    idle_rpm: f64,
    #[var]
    #[init(val = 2500.0)]
    redline_rpm: f64,
    /// The speed the truck is held at on the flat, m/s.
    #[var]
    #[init(val = 25.0)]
    governor: f64,
    #[var]
    #[init(val = 4.5)]
    drag_area: f64,
    #[var]
    #[init(val = 0.009)]
    rolling: f64,
    #[var]
    #[init(val = 0.12)]
    engine_brake: f64,
    #[var]
    #[init(val = 0.15)]
    shift_seconds: f64,
    /// The share of the force that still arrives while a shift is under way.
    #[var]
    #[init(val = 0.65)]
    shift_force: f64,
    /// Kilograms of a trailer that bear down on the drive axle.
    #[var]
    hitch_mass: f64,
    /// The most the driven axle puts down, in g.
    #[var]
    #[init(val = 0.42)]
    traction_g: f64,
    #[var]
    #[init(val = 0.88)]
    efficiency: f64,
    /// 1 is first, -1 reverse, 0 neutral.
    #[var]
    #[init(val = 1)]
    gear: i64,
    #[var]
    #[init(val = 650.0)]
    rpm: f64,
    /// Seconds left of the shift under way.
    #[var]
    shifting: f64,
    #[init(val = 10.0)]
    since_shift: f64,
}

#[godot_api]
impl GSSimDeliveryDrive {
    /// What the HUD and the engine's sound read.
    #[func]
    pub(crate) fn gauge(&self) -> VarDictionary {
        crate::calls::hit("GSSimDeliveryDrive.gauge");
        let mut out = VarDictionary::new();
        out.set("gear", self.gear);
        out.set("rpm", self.rpm);
        out.set("redline", self.redline_rpm);
        out.set("idle", self.idle_rpm);
        out.set("shifting", self.shifting > 0.0);
        out
    }

    /// One tick: shifts, lets the road and the air push back on `body`, and gives the drive force for the wheels.
    #[func]
    pub(crate) fn step(
        &mut self,
        mut body: Gd<RigidBody3D>,
        forward: f64,
        throttle: f64,
        delta: f64,
    ) -> f64 {
        crate::calls::hit("GSSimDeliveryDrive.step");
        self.shifting = (self.shifting - delta).max(0.0);
        self.choose(forward, throttle, delta);
        self.rpm = if self.gear == 0 {
            self.idle_rpm
        } else {
            self.rpm_at(forward, self.gear).max(self.idle_rpm)
        };
        let mass = f64::from(body.get_mass());
        let v = body.get_linear_velocity();
        let speed = f64::from(v.length());
        if speed > 0.05 {
            let resist = self.rolling * mass * G * (speed / 0.5).clamp(0.0, 1.0)
                + 0.5 * AIR_DENSITY * self.drag_area * speed * speed;
            body.apply_central_force(-v / speed as f32 * resist as f32);
        }
        if throttle.abs() < 1.0e-5 && self.gear > 0 && forward > 1.0 {
            let hold = self.torque_at(self.rpm)
                * self.engine_brake
                * self.ratio(self.gear)
                * self.final_drive
                / self.wheel_radius;
            let back = body.get_global_basis().col_c();
            body.apply_central_force(back * hold as f32);
        }
        self.force(throttle, forward, mass)
    }

    /// The force a throttle is worth at `forward` m/s for a truck of `mass` kilograms.
    #[func]
    fn force(&self, throttle: f64, forward: f64, mass: f64) -> f64 {
        let cap = (mass + self.hitch_mass) * G * self.traction_g;
        if throttle > 0.0 {
            if self.gear <= 0 {
                return 0.0;
            }
            let dip = if self.shifting > 0.0 {
                self.shift_force
            } else {
                1.0
            };
            // The last 2 m/s below the governor fade out, so the needle settles.
            let fade = ((self.governor - forward) / 2.0).clamp(0.0, 1.0);
            return self.force_at(forward, self.gear).min(cap) * throttle * dip * fade;
        }
        if throttle < 0.0 {
            let top = self.governor * 0.22;
            let fade = ((top + forward) / 1.5).clamp(0.0, 1.0);
            return self.force_at(-forward, -1).min(cap) * throttle * fade;
        }
        0.0
    }

    /// The automatic box: up at the throttle's shift point, down below its own, never twice in 0.8 s, and into
    /// reverse only from almost stopped.
    #[func]
    fn choose(&mut self, forward: f64, throttle: f64, delta: f64) {
        self.since_shift += delta;
        if throttle < 0.0 {
            if forward < 0.8 && self.gear != -1 {
                self.shift(-1);
            }
            return;
        }
        if self.gear <= 0 {
            if forward > -0.8 {
                self.shift(1);
            }
            return;
        }
        if self.since_shift < SETTLE {
            return;
        }
        let now = self.rpm_at(forward, self.gear);
        if self.gear < self.gears.len() as i64 && now >= self.upshift_rpm(throttle) {
            self.shift(self.gear + 1);
        } else if self.gear > 1 && now < 820.0 + 430.0 * throttle.clamp(0.0, 1.0) {
            self.shift(self.gear - 1);
        }
    }

    /// First gear and an idling engine: a truck put down somewhere stands still.
    #[func]
    pub(crate) fn reset(&mut self) {
        self.gear = 1;
        self.rpm = self.idle_rpm;
        self.shifting = 0.0;
        self.since_shift = 10.0;
    }

    /// How fast the engine turns at `speed` m/s in a gear.
    #[func]
    fn rpm_at(&self, speed: f64, gear: i64) -> f64 {
        speed.abs() / self.wheel_radius * self.ratio(gear) * self.final_drive * 60.0 / TAU
    }

    #[func]
    fn upshift_rpm(&self, throttle: f64) -> f64 {
        1350.0 + (self.redline_rpm - 250.0 - 1350.0) * throttle.clamp(0.0, 1.0)
    }

    #[func]
    fn ratio(&self, gear: i64) -> f64 {
        match gear {
            ..=-1 => self.reverse_ratio,
            0 => 0.0,
            _ => {
                let at = (gear as usize).min(self.gears.len());
                at.checked_sub(1)
                    .and_then(|i| self.gears.get(i))
                    .map_or(0.0, f64::from)
            }
        }
    }
}

impl GSSimDeliveryDrive {
    /// Most of the torque from idle, all of it from 1100 rpm, then what the power gives, and none past the red line.
    fn torque_at(&self, rpm: f64) -> f64 {
        let r = rpm.max(self.idle_rpm);
        let low = (0.72 + 0.28 * (r - self.idle_rpm) / (1100.0 - self.idle_rpm)).clamp(0.72, 1.0);
        let by_power = self.power_w / (r * TAU / 60.0);
        (self.peak_torque * low).min(by_power) * ((self.redline_rpm - r) / 120.0).clamp(0.0, 1.0)
    }

    fn force_at(&self, speed: f64, gear: i64) -> f64 {
        self.torque_at(self.rpm_at(speed, gear)) * self.ratio(gear) * self.final_drive
            / self.wheel_radius
            * self.efficiency
    }

    fn shift(&mut self, to: i64) {
        // In and out of reverse at a standstill is a lever: nothing to wait for.
        self.shifting = if to > 0 && self.gear > 0 {
            self.shift_seconds
        } else {
            0.0
        };
        self.gear = to;
        self.since_shift = 0.0;
    }
}
