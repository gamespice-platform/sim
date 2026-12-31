//! `GSSimFcJailView`: the colours of a combat surf jail's gate and button (`game/fc_jail_view.gd`), once a frame. The
//! script builds the nodes; the jail's own numbers (`maps/fc_jail.gd`) say what is open.

use crate::names::{names, read, write};
use godot::classes::StandardMaterial3D;
use godot::prelude::*;

names!(Keys {
    enabled,
    opened_at,
    open_ticks,
    cooldown_ticks,
    visible,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const SHUT: Color = Color::from_rgba(0.9, 0.15, 0.1, 0.55);
const READY: Color = Color::from_rgba(0.25, 0.8, 1.0, 0.7);
const COOLING: Color = Color::from_rgba(0.35, 0.4, 0.45, 0.5);
const PRESSED: Color = Color::from_rgba(0.2, 0.9, 0.35, 0.7);

/// The gate and the button at one tick: how much of the open time is left (none while shut), and whether a press works.
fn gate(enabled: bool, opened_at: i64, open: i64, cooldown: i64, tick: i64) -> (Option<f64>, bool) {
    let shuts = opened_at + open;
    let is_open = enabled && opened_at >= 0 && tick >= opened_at && tick < shuts;
    (
        is_open.then(|| (shuts - tick) as f64 / open.max(1) as f64),
        enabled && (opened_at < 0 || tick >= shuts + cooldown),
    )
}

/// What a frame draws of the jail: the slabs over its exits and the disc on its button.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(crate) struct GSSimFcJailView {
    jail: Option<Gd<Object>>,
    #[init(val = Callable::invalid())]
    tick: Callable,
    slabs: Vec<Gd<StandardMaterial3D>>,
    disc: Option<Gd<StandardMaterial3D>>,
    // The colours last written: a material write goes to the renderer even when nothing changed.
    #[init(val = SHUT)]
    slab_drawn: Color,
    #[init(val = READY)]
    disc_drawn: Color,
    shown: Option<bool>,
}

#[godot_api]
impl GSSimFcJailView {
    /// The jail, the callable that gives the tick to draw for, and the materials, painted shut and ready.
    #[func]
    fn setup(
        &mut self,
        jail: Gd<Object>,
        tick: Callable,
        slabs: Array<Gd<StandardMaterial3D>>,
        disc: Gd<StandardMaterial3D>,
    ) {
        crate::calls::hit("GSSimFcJailView.setup");
        self.jail = Some(jail);
        self.tick = tick;
        self.slabs = slabs.iter_shared().collect();
        self.disc = Some(disc);
        self.slab_drawn = SHUT;
        self.disc_drawn = READY;
        self.shown = None;
    }

    /// One frame of `view`.
    #[func]
    pub(crate) fn draw(&mut self, mut view: Gd<Node3D>) {
        crate::calls::hit("GSSimFcJailView.draw");
        let Some(jail) = self.jail.as_ref().filter(|j| j.is_instance_valid()) else {
            return;
        };
        if !self.tick.is_valid() {
            return;
        }
        let Ok(tick) = self.tick.call(&[]).try_to::<i64>() else {
            return;
        };
        let (enabled, (left, press)) = KEYS.with(|k| {
            let enabled: bool = read(jail, &k.enabled);
            let at = read(jail, &k.opened_at);
            let open = read(jail, &k.open_ticks);
            let state = gate(enabled, at, open, read(jail, &k.cooldown_ticks), tick);
            if self.shown != Some(enabled) {
                write(&mut view, &k.visible, enabled);
            }
            (enabled, state)
        });
        self.shown = Some(enabled);

        let slab = match left {
            Some(left) => Color::from_rgba(0.2, 0.9, 0.35, (0.06 + 0.12 * left) as f32),
            None => SHUT,
        };
        if slab != self.slab_drawn {
            self.slab_drawn = slab;
            for material in &mut self.slabs {
                material.set_albedo(slab);
            }
        }
        let disc = match (left, press) {
            (Some(_), _) => PRESSED,
            (None, true) => READY,
            (None, false) => COOLING,
        };
        if disc != self.disc_drawn {
            self.disc_drawn = disc;
            if let Some(material) = &mut self.disc {
                material.set_albedo(disc);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::gate;

    #[test]
    fn a_gate_opens_then_cools_down() {
        assert_eq!(gate(true, -1, 640, 1280, 5), (None, true));
        assert_eq!(gate(true, 100, 640, 1280, 100), (Some(1.0), false));
        assert_eq!(gate(true, 100, 640, 1280, 420), (Some(0.5), false));
        assert_eq!(gate(true, 100, 640, 1280, 740), (None, false));
        assert_eq!(gate(true, 100, 640, 1280, 2020), (None, true));
        assert_eq!(gate(false, 100, 640, 1280, 120), (None, false));
    }
}
