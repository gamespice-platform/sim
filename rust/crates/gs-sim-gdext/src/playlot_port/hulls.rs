//! The Playlot mover and the interpolation samples named by its last command.
use super::{child, object};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimPlaylotHullView {}

fn behaviour(hull: &Obj, id: &Variant) -> Option<Obj> {
    let key = id.stringify().to_string();
    let session = key.strip_prefix("u").unwrap_or(&key).parse::<i64>().ok()?;
    let bridge = child(hull, "_bridge")?;
    object(
        &bridge
            .get("_behaviours")
            .call("get", &[session.to_variant()]),
    )
}

fn sent(hull: &Obj, id: &Variant) -> Variant {
    let Some(behaviour) = behaviour(hull, id) else {
        return Variant::nil();
    };
    varray![
        behaviour.get("last_view_q"),
        behaviour.get("last_view_tick"),
        behaviour.get("last_view_back"),
        behaviour.get("last_view_span")
    ]
    .to_variant()
}

fn drawn(hull: &Obj, id: &Variant, older: i64, span: i64, render: f64) -> Variant {
    let Some(identity) = behaviour(hull, id).and_then(|behaviour| child(&behaviour, "identity"))
    else {
        return Variant::nil();
    };
    let Some(mut interp) = child(hull, "_bridge")
        .and_then(|bridge| child(&bridge, "net"))
        .and_then(|net| child(&net, "interpolator"))
    else {
        return Variant::nil();
    };
    let cut = child(hull, "view").map_or(0.0, |view| crate::game_frame::num(&view, "teleport_cut"));
    let net_id = whole(&identity, "net_id");
    let property = StringName::from("net_position");
    #[cfg(feature = "interp")]
    if let Some(native) =
        crate::gs_net::buffer_calls::stock_interpolator(&interp, if older >= 0 { 32 } else { 16 })
    {
        let native = native.bind();
        return if older >= 0 {
            native.value_between(net_id, property, older, older + span, render, cut)
        } else {
            native.value_at(net_id, property, render, cut)
        };
    }
    let mut args = vec![net_id.to_variant(), property.to_variant()];
    if older >= 0 {
        args.extend([older.to_variant(), (older + span).to_variant()]);
    }
    args.extend([render.to_variant(), cut.to_variant()]);
    interp.call(
        if older >= 0 {
            "value_between"
        } else {
            "value_at"
        },
        &args,
    )
}

fn snap(mut hull: Obj, feet: Vector3) -> Vector3 {
    let mut declaration = child(&hull, "_wire_var");
    if declaration.is_none()
        && let Some(game) = child(&hull, "_game")
        && let Ok(rows) = game.get("players").try_to::<AnyDictionary>()
    {
        for id in rows.keys_array().iter_shared() {
            let Some(mut behaviour) = behaviour(&hull, &id) else {
                continue;
            };
            let found =
                behaviour.call("find_var", &[StringName::from("net_position").to_variant()]);
            if let Some(var) = object(&found) {
                hull.set("_wire_var", &found);
                declaration = Some(var);
                break;
            }
        }
    }
    let Some(mut var) = declaration else {
        return feet;
    };
    static VAR: Stock = Stock::new("gs_net_var.gd", &["wire_value"]);
    let value = if VAR.extends(&var) && VAR.own(&var) == 0 {
        crate::net_bits::var::wire(
            &var,
            &crate::net_bits::var::declaration(&var),
            &feet.to_variant(),
        )
    } else {
        var.call("wire_value", &[feet.to_variant()])
    };
    value.try_to().unwrap_or(feet)
}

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
            crate::gs_net::playlot::fill(&mut command, &net, tick);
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
