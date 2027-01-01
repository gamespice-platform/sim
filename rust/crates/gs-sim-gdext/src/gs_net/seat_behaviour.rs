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
                        .pull(behaviour, timer_scale.try_to_relaxed().unwrap_or(1.0));
                    return;
                }
                #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
                if let Ok(native) = wire.clone().try_cast::<crate::seat::GSSimSeatWire>() {
                    native
                        .bind()
                        .pull(behaviour, timer_scale.try_to_relaxed().unwrap_or(1.0));
                    return;
                }
                wire.clone()
                    .call("pull", &[behaviour.to_variant(), timer_scale.clone()]);
            }
            _ if stock.own(&behaviour) != 0 => {
                behaviour.call("pull", &[]);
            }
            // No wire, so no library to pull with, and the stock class has no `pull` of its own.
            _ => {}
        }
    }
}

#[cfg(all(
    feature = "net_bits",
    feature = "motor",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) fn arena(behaviour: &Obj, tick: i64, hook: u32) -> bool {
    static DR: Stock = Stock::new(
        "dr_player_net.gd",
        &["pull", "_net_state_applied", "_net_interpolated"],
    );
    static MM: Stock = Stock::new(
        "mm_player_net.gd",
        &["pull", "_net_state_applied", "_net_interpolated"],
    );
    static HS: Stock = Stock::new(
        "hs_player_net.gd",
        &["pull", "_net_state_applied", "_net_interpolated"],
    );
    static LM: Stock = Stock::new(
        "lm_player_net.gd",
        &["pull", "_net_state_applied", "_net_interpolated"],
    );
    static PH: Stock = Stock::new(
        "ph_player_net.gd",
        &["pull", "_net_state_applied", "_net_interpolated"],
    );
    let Some((_, script)) = [
        (&DR, "DrSeatWire"),
        (&MM, "MmSeatWire"),
        (&HS, "HsSeatWire"),
        (&LM, "LmSeatWire"),
        (&PH, "PhSeatWire"),
    ]
    .into_iter()
    .find(|(stock, _)| stock.extends(behaviour) && stock.own(behaviour) & (1 << hook) == 0) else {
        return false;
    };
    if crate::game_frame::obj(behaviour, "player").is_none() {
        return true;
    }
    let Some(bridge) = crate::game_frame::obj(behaviour, "bridge") else {
        return false;
    };
    let Some(wire) = crate::game_frame::obj(behaviour, script)
        .or_else(|| crate::game_frame::obj(&bridge, script))
    else {
        return false;
    };
    let Ok(seat) = wire.get("seat").try_to::<Gd<crate::seat::GSSimSeatWire>>() else {
        return false;
    };
    let scale = crate::game_frame::obj(&bridge, "Movement")
        .map_or(1., |s| crate::game_frame::num(&s, "timer_scale"));
    let seat = seat.bind();
    match hook {
        0 => seat.pull(behaviour.clone(), scale),
        1 => seat.applied(behaviour.clone(), tick, scale, false),
        _ => seat.interpolated(behaviour.clone(), scale),
    }
    true
}
#[cfg(all(
    feature = "net_bits",
    feature = "motor",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) fn arena_listens(behaviour: &Obj) -> bool {
    static DR: Stock = Stock::new("dr_player_net.gd", &[]);
    DR.extends(behaviour)
}
