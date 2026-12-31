//! A piece adopts the authoritative snapshot or an interpolated pose.
//! The match clock stays live when the world has no players.
use super::{BRIDGE, Obj, flag, obj};
use crate::gs_2d::piece::GSSimHungryPieceSeat;
use crate::stock::Stock;
use godot::prelude::*;
static PIECE: Stock = Stock::new(
    "hungry_piece_net.gd",
    &["_net_state_applied", "_net_interpolated", "pull"],
);
static MATCH: Stock = Stock::new(
    "hungry_match_net.gd",
    &["_net_state_applied", "_net_simulate"],
);

pub(crate) fn listens(behaviour: &Obj) -> bool {
    PIECE.extends(behaviour) || MATCH.extends(behaviour)
}
pub(crate) fn update(behaviour: &mut Obj, tick: i64, interpolated: bool) -> bool {
    if !interpolated && MATCH.extends(behaviour) && MATCH.own(behaviour) & 1 == 0 {
        behaviour.set("last_state_tick", &tick.to_variant());
        return true;
    }
    let hook = if interpolated { 2 } else { 1 };
    if !PIECE.extends(behaviour) || PIECE.own(behaviour) & hook != 0 {
        return false;
    }
    let Ok(seat) = behaviour.get("_seat").try_to::<Gd<GSSimHungryPieceSeat>>() else {
        return false;
    };
    if interpolated {
        seat.bind().interpolated(behaviour.clone());
    } else {
        seat.bind().applied(behaviour.clone(), tick);
    }
    true
}

pub(crate) fn match_tick(behaviour: &Obj, tick: i64) -> bool {
    if !MATCH.extends(behaviour) || MATCH.own(behaviour) & 2 != 0 {
        return false;
    }
    if !obj(behaviour, "identity").is_some_and(|i| flag(&i, "is_authoritative")) {
        return true;
    }
    if let Some(mut bridge) = obj(behaviour, "bridge") {
        if BRIDGE.extends(&bridge) && BRIDGE.own(&bridge) & 128 == 0 {
            super::ensure(&mut bridge, tick);
        } else {
            bridge.call("ensure_world_ticked", &[tick.to_variant()]);
        }
    }
    #[cfg(feature = "rank")]
    if let Some(game) = obj(behaviour, "world").and_then(|world| obj(&world, "match_node")) {
        crate::match_tick::GSSimMatchTick::net_pull(game, behaviour.clone(), tick);
    }
    true
}
pub(crate) fn pull_piece(behaviour: &Obj) -> bool {
    if !PIECE.extends(behaviour) || PIECE.own(behaviour) & 4 != 0 {
        return false;
    }
    if let Ok(seat) = behaviour.get("_seat").try_to::<Gd<GSSimHungryPieceSeat>>() {
        seat.bind().pull(behaviour.clone(), Variant::nil());
    }
    true
}
use crate::gs_net::codec_state::GSSimNetBehaviourNode;
#[godot_api(secondary)]
impl GSSimNetBehaviourNode {
    #[func(gd_self)]
    fn seconds_remaining(this: Gd<Self>, current_tick: i64, tick_rate: i64) -> f64 {
        let end = super::whole(&this.upcast(), "net_ends_at");
        if end <= 0 {
            -1.
        } else {
            (end - current_tick).max(0) as f64 / tick_rate.max(1) as f64
        }
    }
    #[func(gd_self)]
    fn state_name(this: Gd<Self>) -> GString {
        GString::from(match super::whole(&this.upcast(), "net_state") {
            0 => "IDLE",
            1 => "WARMUP",
            2 => "COUNTDOWN",
            3 => "LIVE",
            4 => "INTERMISSION",
            5 => "MATCH_END",
            _ => "?",
        })
    }
}
