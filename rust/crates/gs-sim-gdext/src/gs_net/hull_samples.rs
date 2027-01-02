//! A mover's command, the interpolated feet it saw, and its position grid.
use crate::game_frame::obj as child;
use crate::net_glue::whole;
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;
fn object(value: &Variant) -> Option<Obj> {
    value.try_to().ok()
}
fn behaviour(hull: &Obj, id: &Variant) -> Option<Obj> {
    let key = id.stringify().to_string();
    let session = key.strip_prefix("u").unwrap_or(&key).parse::<i64>().ok()?;
    let rows = crate::any_dict::element(&holder(hull)?.get("_behaviours"));
    object(&rows.get(&session.to_variant())?)
}

/// Whether `hull` keeps the session's behaviours and manager itself, instead of the bridge it hangs on.
fn whole_view(hull: &Obj) -> bool {
    hull.is_class("GSSimDeathrunHullView") || VIEWS.iter().any(|stock| stock.extends(hull))
}

/// What holds the behaviours `hull` reads.
fn holder(hull: &Obj) -> Option<Obj> {
    if whole_view(hull) {
        Some(hull.clone())
    } else {
        child(hull, "_bridge")
    }
}

/// The games' hull views whose two reads are all here; a class of its own may still declare them.
static VIEWS: [Stock; 3] = [
    Stock::new("mm_hull_view.gd", &["_view_of", "_drawn_feet"]),
    Stock::new("hs_hull_view.gd", &["_view_of", "_drawn_feet"]),
    Stock::new("sc_hull_view.gd", &["_view_of", "_drawn_feet"]),
];
/// The one of [`VIEWS`] whose commands name the view `hull_*`.
const NAMED_HULL: usize = 0;
const OWN_SENT: u32 = 1;
const OWN_DRAWN: u32 = 2;

/// The game's hull view behind `view` (a `GSPlayerHullView`), with the reads its own class declares; None for another's.
#[cfg(feature = "hull_view")]
pub(crate) fn wired(view: &Gd<RefCounted>) -> Option<(Obj, u32)> {
    let hull = view.get("snap_fn").try_to::<Callable>().ok()?.object()?;
    let stock = VIEWS.iter().find(|stock| stock.extends(&hull))?;
    let own = stock.own(&hull);
    Some((hull, own))
}

/// `[lag_q, command_tick, back, span]` of `mover`'s last command, or nil. A stand-in's id names no session.
#[cfg(feature = "hull_view")]
pub(crate) fn wired_sent(hull: &mut Obj, own: u32, mover: &Variant) -> Variant {
    if own & OWN_SENT != 0 {
        hull.call("_view_of", std::slice::from_ref(mover))
    } else if mover.get_type() == VariantType::STRING_NAME {
        sent(hull, mover)
    } else {
        Variant::nil()
    }
}

/// The feet this client drew `other` at, or nil.
#[cfg(feature = "hull_view")]
pub(crate) fn wired_drawn(
    hull: &Obj,
    own: u32,
    other: &Variant,
    older: i64,
    span: i64,
    render: f64,
) -> Variant {
    if own & OWN_DRAWN != 0 {
        let with = [
            other.clone(),
            older.to_variant(),
            span.to_variant(),
            render.to_variant(),
        ];
        hull.clone().call("_drawn_feet", &with)
    } else if other.get_type() == VariantType::STRING_NAME {
        drawn(hull, other, older, span, render)
    } else {
        Variant::nil()
    }
}

pub(crate) fn sent(hull: &Obj, id: &Variant) -> Variant {
    let Some(behaviour) = behaviour(hull, id) else {
        return Variant::nil();
    };
    let fields = if VIEWS[NAMED_HULL].extends(hull) {
        [
            "last_hull_q",
            "last_hull_tick",
            "last_hull_back",
            "last_hull_span",
        ]
    } else {
        [
            "last_view_q",
            "last_view_tick",
            "last_view_back",
            "last_view_span",
        ]
    };
    let row: VarArray = fields.iter().map(|name| behaviour.get(*name)).collect();
    row.to_variant()
}

pub(crate) fn drawn(hull: &Obj, id: &Variant, older: i64, span: i64, render: f64) -> Variant {
    let Some(identity) = behaviour(hull, id).and_then(|behaviour| child(&behaviour, "identity"))
    else {
        return Variant::nil();
    };
    let net = if whole_view(hull) {
        child(hull, "_net")
    } else {
        child(hull, "_bridge").and_then(|bridge| child(&bridge, "net"))
    };
    let Some(mut interp) = net.and_then(|net| child(&net, "interpolator")) else {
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

pub(crate) fn snap(mut hull: Obj, feet: Vector3) -> Vector3 {
    let mut declaration = child(&hull, "_wire_var");
    if declaration.is_none()
        && let Some(game) = child(&hull, "_game")
        && let Ok(rows) = game.get("players").try_to::<AnyDictionary>()
    {
        for id in rows.keys_array().iter_shared() {
            let Some(mut behaviour) = behaviour(&hull, &id) else {
                continue;
            };
            static BEHAVIOUR: Stock = Stock::new("gs_net_behaviour.gd", &["find_var"]);
            let found = if BEHAVIOUR.own(&behaviour) != 0 {
                behaviour.call("find_var", vslice![StringName::from("net_position")])
            } else {
                behaviour
                    .get("net_vars")
                    .try_to::<godot::builtin::AnyArray>()
                    .ok()
                    .and_then(|vars| {
                        vars.iter_shared().find(|item| {
                            object(item).is_some_and(|var| {
                                var.get("property").stringify() == "net_position"
                            })
                        })
                    })
                    .unwrap_or_default()
            };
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

/// The hull view of a game whose commands name what the sender drew (`mm_hull_view.gd`, `hs_hull_view.gd`,
/// `sc_hull_view.gd`): the grid every player's feet are recorded on each tick, and the calls a subclass's `super` reaches.
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNetHullView {}

#[godot_api]
impl GSSimNetHullView {
    /// `feet` as the wire carries them; the view's `snap_fn`.
    #[func(gd_self)]
    fn _snap(this: Gd<Self>, feet: Vector3) -> Vector3 {
        snap(this.upcast(), feet)
    }

    /// Server, after the tick's moves: every player's feet on the wire's grid, kept while players are solid.
    #[func(gd_self)]
    fn record(this: Gd<Self>, tick: i64) {
        crate::calls::hit("GSSimNetHullView.record");
        let hull = this.upcast::<Object>();
        let (Some(game), Some(mut view)) = (child(&hull, "_game"), child(&hull, "view")) else {
            return;
        };
        if !child(&game, "body_rules").is_some_and(|rules| rules.get("solid").booleanize()) {
            return;
        }
        let seconds = child(&game, "combat")
            .and_then(|combat| child(&combat, "config"))
            .map_or(1.0, |config| {
                crate::game_frame::num(&config, "max_rewind_ms") / 1000.0
            });
        let ticks = (seconds * crate::game_frame::num(&game, "tick_rate")).ceil() as i64;
        view.set("capacity", &(ticks + 4).to_variant());
        let mut feet = VarDictionary::new();
        for (key, player) in crate::any_dict::element(&game.get("players")).iter_shared() {
            if let Some(state) = object(&player)
                .and_then(|player| child(&player, "controller"))
                .and_then(|controller| child(&controller, "state"))
            {
                feet.set(&key, &state.get("position"));
            }
        }
        view.call("record", vslice![tick, feet]);
    }

    /// Client, building a command for `tick`: the lag and bracket as this client draws the others now, kept on `mine`
    /// (its own behaviour) for the predicted step. None when the rules are off or the interpolator is not running yet.
    #[cfg(feature = "net_bits")]
    #[func(gd_self)]
    fn fill(this: Gd<Self>, mut command: Obj, tick: i64, mine: Variant) {
        crate::calls::hit("GSSimNetHullView.fill");
        let hull = this.upcast::<Object>();
        let (fields, kept) = if VIEWS[NAMED_HULL].extends(&hull) {
            (
                ["hull_lag_q", "hull_back", "hull_span"],
                [
                    "last_hull_q",
                    "last_hull_back",
                    "last_hull_span",
                    "last_hull_tick",
                ],
            )
        } else {
            (
                ["view_lag_q", "view_back", "view_span"],
                [
                    "last_view_q",
                    "last_view_back",
                    "last_view_span",
                    "last_view_tick",
                ],
            )
        };
        for (field, none) in fields.iter().zip([-1i64, -1, 0]) {
            command.set(*field, &none.to_variant());
        }
        let on = child(&hull, "_game")
            .and_then(|game| child(&game, "body_rules"))
            .is_some_and(|rules| {
                rules.get("solid").booleanize() && rules.get("unlag").booleanize()
            });
        if on && let Some(net) = child(&hull, "_net") {
            crate::gs_net::game_io::fill_view(&mut command, &net, tick, fields);
        }
        if let Some(mut mine) = object(&mine) {
            for (field, to) in fields.iter().zip(kept) {
                mine.set(to, &command.get(*field));
            }
            mine.set(kept[3], &tick.to_variant());
        }
    }
}
