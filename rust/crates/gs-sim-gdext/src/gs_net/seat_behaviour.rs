//! Who copies a ticked player onto its behaviour: the game's native wire, or the behaviour's own `pull` where a class
//! overrides it.

use godot::prelude::*;

use crate::stock::Stock;

type Obj = Gd<Object>;

/// The wire of one game's players: a native with `pull(behaviour, timer_scale)`.
#[derive(Default)]
pub(crate) struct Seats {
    wire: Option<Obj>,
}

impl Seats {
    pub(crate) fn set(&mut self, wire: Obj) {
        self.wire = Some(wire);
    }

    /// `stock` names the game's behaviour script and its `pull`. A class that overrides it is called instead.
    pub(crate) fn pull(&self, stock: &Stock, mut behaviour: Obj, timer_scale: &Variant) {
        if !behaviour.is_instance_valid() {
            return;
        }
        match &self.wire {
            Some(wire) if stock.own(&behaviour) == 0 => {
                #[cfg(all(feature = "grid2d", feature = "motor2d"))]
                if let Ok(native) = wire
                    .clone()
                    .try_cast::<crate::gs_2d::piece::GSSimHungryPieceSeat>()
                {
                    native.bind().pull(behaviour, Variant::nil());
                    return;
                }
                #[cfg(all(
                    feature = "playlot",
                    feature = "motor",
                    feature = "net_pack",
                    feature = "weapon_net"
                ))]
                if let Ok(native) = wire
                    .clone()
                    .try_cast::<crate::playlot_port::seat::GSSimPlaylotSeatWire>()
                {
                    native
                        .bind()
                        .pull(behaviour, timer_scale.try_to().unwrap_or(1.0));
                    return;
                }
                #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
                if let Ok(native) = wire.clone().try_cast::<crate::seat::GSSimSeatWire>() {
                    native
                        .bind()
                        .pull(behaviour, timer_scale.try_to().unwrap_or(1.0));
                    return;
                }
                wire.clone()
                    .call("pull", &[behaviour.to_variant(), timer_scale.clone()]);
            }
            _ => {
                behaviour.call("pull", &[]);
            }
        }
    }
}
