//! The Playlot mover and the interpolation samples named by its last command.
use super::child;
use crate::gs_net::hull_samples::{drawn, sent, snap};
use crate::net_glue::flag;
use godot::prelude::*;

type Obj = Gd<Object>;
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimPlaylotHullView {}

#[godot_api]
impl GSSimPlaylotHullView {
    #[func(gd_self)]
    fn _sent(this: Gd<Self>, mover: Variant) -> Variant {
        sent(&this.upcast(), &mover)
    }
    #[func(gd_self)]
    fn _drawn(this: Gd<Self>, other: Variant, older: i64, span: i64, render: f64) -> Variant {
        drawn(&this.upcast(), &other, older, span, render)
    }
    #[func(gd_self)]
    fn _snap(this: Gd<Self>, feet: Vector3) -> Vector3 {
        snap(this.upcast(), feet)
    }
    #[func(gd_self)]
    fn fill(this: Gd<Self>, mut command: Obj, tick: i64) {
        crate::fc_command::clear_view(&mut command);
        if let Some(net) = child(&this.upcast(), "_bridge").and_then(|bridge| child(&bridge, "net"))
        {
            crate::gs_net::game_io::fill(&mut command, &net, tick);
        }
    }
    #[func(gd_self)]
    fn live(this: Gd<Self>) -> bool {
        child(&this.upcast(), "_game")
            .and_then(|game| child(&game, "body_rules"))
            .is_some_and(|rules| flag(&rules, "solid") && flag(&rules, "unlag"))
    }
    #[func(gd_self)]
    fn record(this: Gd<Self>, tick: i64) {
        if let Some(game) = child(&this.upcast(), "_game") {
            crate::gs_net::playlot::record(&game, tick);
        }
    }
    #[func(gd_self)]
    fn around(this: Gd<Self>, mover: Variant, tick: i64, work: Callable) -> Variant {
        let Some(game) = child(&this.upcast(), "_game") else {
            return work.call(&[]);
        };
        let mut result = Variant::nil();
        crate::hull_step::against(&game, &mover, tick, || result = work.call(&[]));
        result
    }
}
