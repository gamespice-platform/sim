//! The client's quarter-tick bracket and the authority's post-move history.
use super::m;
use crate::deathrun_port::tick::GSSimDeathrunTick;
use crate::gs_net::hull_samples::{drawn, sent, snap};
use crate::hull_view::GSSimHullView;
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;
static HULLS: Stock = Stock::new("dr_hull_view.gd", &["record", "fill"]);
static VIEW: Stock = Stock::new("gs_player_hull_view.gd", &["record"]);

pub(super) fn record(hulls: &Obj, tick: i64) -> bool {
    if !HULLS.extends(hulls) || HULLS.own(hulls) & 1 != 0 {
        return false;
    }
    let Some(game) = m::held(hulls, "_game") else {
        return true;
    };
    if !m::held(&game, "body_rules").is_some_and(|rules| rules.get("solid").booleanize()) {
        return true;
    }
    let Some(mut view) = m::held(hulls, "view") else {
        return true;
    };
    let duration = m::held(&game, "combat")
        .and_then(|combat| m::held(&combat, "config"))
        .map_or(1., |config| m::float(&config, "max_rewind_ms") / 1000.);
    let capacity = (duration * m::int(&game, "tick_rate") as f64).ceil() as i64 + 4;
    view.set("capacity", &capacity.to_variant());
    let Ok(ticker) = game.get("_movement").try_to::<Gd<GSSimDeathrunTick>>() else {
        return true;
    };
    let feet = ticker.bind().feet(game.get("players").to());
    if VIEW.extends(&view)
        && VIEW.own(&view) == 0
        && let Ok(native) = view.get("_native").try_to::<Gd<GSSimHullView>>()
    {
        if capacity > 0 {
            GSSimHullView::record(
                native,
                tick,
                feet.upcast_any_dictionary(),
                capacity,
                view.get("snap_fn").to(),
            );
        }
    } else {
        view.call("record", vslice![tick, feet]);
    }
    true
}

pub(super) fn fill(hulls: &Obj, packet: &mut Obj, tick: i64, mine: Option<&Obj>) -> bool {
    if !HULLS.extends(hulls) || HULLS.own(hulls) & 2 != 0 {
        return false;
    }
    crate::fc_command::clear_view(packet);
    if m::held(hulls, "_game")
        .and_then(|game| m::held(&game, "body_rules"))
        .is_some_and(|rules| rules.get("solid").booleanize() && rules.get("unlag").booleanize())
        && let Some(net) = m::held(hulls, "_net")
    {
        crate::gs_net::game_io::fill(packet, &net, tick);
    }
    if let Some(mut mine) = mine.cloned() {
        for (from, to) in [
            ("view_lag_q", "last_view_q"),
            ("view_back", "last_view_back"),
            ("view_span", "last_view_span"),
        ] {
            mine.set(to, &packet.get(from));
        }
        mine.set("last_view_tick", &tick.to_variant());
    }
    true
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimDeathrunHullView {}
#[godot_api]
impl GSSimDeathrunHullView {
    #[func(gd_self)]
    fn _snap(this: Gd<Self>, feet: Vector3) -> Vector3 {
        snap(this.upcast(), feet)
    }
    #[func(gd_self)]
    fn _view_of(this: Gd<Self>, mover: Variant) -> Variant {
        sent(&this.upcast(), &mover)
    }
    #[func(gd_self)]
    fn _drawn_feet(this: Gd<Self>, other: Variant, older: i64, span: i64, render: f64) -> Variant {
        drawn(&this.upcast(), &other, older, span, render)
    }
    #[func(gd_self)]
    fn record(this: Gd<Self>, tick: i64) {
        let _entered = crate::stock::entered(&this, "record");
        record(&this.upcast(), tick);
    }
    #[func(gd_self)]
    fn fill(this: Gd<Self>, mut packet: Obj, tick: i64, mine: Option<Obj>) {
        let _entered = crate::stock::entered(&this, "fill");
        fill(&this.upcast(), &mut packet, tick, mine.as_ref());
    }
    #[func(gd_self)]
    fn around(this: Gd<Self>, mover: StringName, tick: i64, work: Callable) -> Variant {
        let Some(game) = m::held(&this.upcast(), "_game") else {
            return work.call(&[]);
        };
        let mut value = Variant::nil();
        crate::hull_step::against(&game, &mover.to_variant(), tick, || value = work.call(&[]));
        value
    }
}
