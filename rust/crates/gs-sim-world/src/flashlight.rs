//! One player's flashlight over a tick: the button's press switches it, a battery drains and comes back.

/// The rules of one map; `enabled` already says whether this map allows the light.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lamp {
    pub enabled: bool,
    pub battery: bool,
    pub battery_seconds: f64,
    pub recharge_seconds: f64,
    pub restart_charge: f64,
}

/// What a player keeps between ticks. The host seeds `on` with the map's start state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Torch {
    pub on: bool,
    pub held: bool,
    pub charge: f64,
}

impl Default for Torch {
    fn default() -> Self {
        Self {
            on: false,
            held: false,
            charge: 1.0,
        }
    }
}

impl Lamp {
    /// Runs one tick of `torch`: `pressed` is the button's state now.
    pub fn step(&self, torch: &mut Torch, pressed: bool, alive: bool, delta: f64) {
        let edge = pressed && !torch.held;
        torch.held = pressed;
        if edge && alive && self.enabled {
            torch.on =
                !torch.on && (!self.battery || torch.charge >= self.restart_charge.max(0.0001));
        }
        if self.battery {
            let rate = if torch.on {
                -1.0 / self.battery_seconds
            } else {
                1.0 / self.recharge_seconds
            };
            torch.charge = (torch.charge + rate * delta).clamp(0.0, 1.0);
            if torch.on && torch.charge <= 0.0 {
                torch.on = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_battery_switches_off() {
        let lamp = Lamp {
            enabled: true,
            battery: true,
            battery_seconds: 1.0,
            recharge_seconds: 1.0,
            restart_charge: 0.5,
        };
        let mut torch = Torch::default();
        lamp.step(&mut torch, true, true, 0.5);
        assert!(torch.on);
        lamp.step(&mut torch, false, true, 0.5);
        assert!(!torch.on);
        lamp.step(&mut torch, true, true, 0.25);
        assert!(!torch.on, "too weak to restart");
    }
}
