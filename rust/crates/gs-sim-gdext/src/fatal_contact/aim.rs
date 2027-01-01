//! A shot carries its target's sample pair, or the room's sample pair from the command.
//! The server uses the same interpolation and extrapolation limits as the view that fired it.
use super::dispatch::GSSimFcTransportNode;
use crate::game_frame::{num, obj};
use crate::net_glue::{at, flag, int, len, whole};
use crate::stock::Stock;
use godot::builtin::Dictionary;
use godot::prelude::*;

type Obj = Gd<Object>;
const SLACK: f64 = 0.2;
const STALL: f64 = 1.0;
static BRIDGE: Stock = Stock::new(
    "fc_net_bridge.gd",
    &[
        "_shot_source",
        "_target_source",
        "_judged_ease",
        "_count_shot",
        "_position_wire",
        "shot_feet",
        "shot_crouch",
    ],
);
static GAME: Stock = Stock::new(
    "fc_game.gd",
    &[
        "count_shot_rewind",
        "unlag_position_at",
        "unlag_position_between",
        "unlag_crouch_between",
        "unlag_crouch_at",
    ],
);
static NET: Stock = Stock::new("gs_net_behaviour.gd", &["find_var"]);
static VAR: Stock = Stock::new("gs_net_var.gd", &["wire_value"]);

/// `FcGameState.count_shot_rewind`.
pub(in crate::fatal_contact) fn mark(game: &mut Obj, key: StringName) {
    if GAME.own(game) & 1 != 0 {
        game.call("count_shot_rewind", &[key.to_variant()]);
        return;
    }
    // The script's dictionary is typed, so it does not convert to a `VarDictionary`.
    let Ok(mut counts) = game
        .get("shot_rewind_counts")
        .try_to::<Dictionary<StringName, i64>>()
    else {
        return;
    };
    let previous = counts.get(&key).unwrap_or(0);
    counts.set(&key, previous + 1);
    game.set("_last_rewind_key", &key.to_variant());
}
fn count(bridge: &mut Obj, key: &str, enabled: bool) {
    if !enabled {
        return;
    }
    let key = StringName::from(key);
    if BRIDGE.own(bridge) & 8 != 0 {
        bridge.call("_count_shot", vslice![key, true]);
    } else if let Some(mut game) = obj(bridge, "game") {
        mark(&mut game, key);
    }
}
fn ease(bridge: &mut Obj, offset: Vector3, enabled: bool) -> Vector3 {
    if offset == Vector3::ZERO {
        return offset;
    }
    let limit = obj(bridge, "game").map_or(0., |game| num(&game, "shot_ease_max"));
    if limit > 0. && f64::from(offset.length()) > limit {
        count(bridge, "refused_ease", enabled);
        return Vector3::ZERO;
    }
    count(bridge, "eased", enabled);
    offset
}
fn sample(bridge: &mut Obj, pair: Vector2i, view: f64, max_span: i64, enabled: bool) -> VarArray {
    let (a, b) = (i64::from(pair.x), i64::from(pair.y));
    let span = b - a;
    if span <= 0 || (max_span > 0 && span > max_span) {
        count(bridge, "refused_span", enabled);
        return VarArray::new();
    }
    if view < a as f64 - STALL - SLACK {
        count(bridge, "refused_view", enabled);
        return VarArray::new();
    }
    let (kind, stamp) = if view <= b as f64 + SLACK {
        ("target", view.clamp(a as f64, b as f64))
    } else {
        let max = obj(bridge, "net")
            .and_then(|net| obj(&net, "config"))
            .map_or(0., |c| {
                num(&c, "max_extrapolation_sec") * num(&c, "tick_rate")
            });
        if view - b as f64 > max {
            ("target_held", b as f64)
        } else {
            ("target_ahead", view)
        }
    };
    count(bridge, kind, enabled);
    varray![&StringName::from(kind), a, b, stamp]
}
fn reject(bridge: &mut Obj, why: &str) -> VarArray {
    bridge.set("shot_ring_why", &why.to_variant());
    VarArray::new()
}
fn select(bridge: &mut Obj, other: i64, shooter: i64, view: f64, enabled: bool) -> VarArray {
    bridge.set("shot_ring_why", &"".to_variant());
    let (Some(shooter), Some(mut game)) = (
        crate::fc_tick::feet::mover(bridge, shooter),
        obj(bridge, "game"),
    ) else {
        return reject(bridge, "no view");
    };
    let tick = whole(&shooter, "last_view_tick");
    if tick < 0 {
        return reject(bridge, "no view");
    }
    let base = whole(&shooter, "last_view_base");
    let target_tick = whole(&shooter, "last_view_targets_tick");
    let limit = whole(&game, "shot_bracket_max_span");
    let targets = shooter.get("last_view_targets");
    if targets.booleanize()
        && let Some(identity) =
            crate::fc_tick::feet::mover(bridge, other).and_then(|row| obj(&row, "identity"))
    {
        let named = targets.call("get", &[identity.get("net_id")]);
        if !named.is_nil() && base < 0 && target_tick != tick {
            count(bridge, "held", enabled);
        } else if !named.is_nil() {
            let pair = at(&named, 0).to::<Vector2i>();
            let hooks = BRIDGE.own(bridge);
            let mut own = if hooks & 2 != 0 {
                bridge
                    .call("_target_source", vslice![pair, view, limit, enabled])
                    .to::<VarArray>()
            } else {
                sample(bridge, pair, view, limit, enabled)
            };
            if own.is_empty() {
                return reject(bridge, &format!("own pair {pair} refused at view {view}"));
            }
            let offset = at(&named, 1).to::<Vector3>();
            let judged = if hooks & 4 != 0 {
                bridge
                    .call("_judged_ease", vslice![offset, enabled])
                    .to::<Vector3>()
            } else {
                ease(bridge, offset, enabled)
            };
            own.push(&judged.to_variant());
            if enabled
                && flag(&game, "shot_debug")
                && own.at(0) != StringName::from("target").to_variant()
            {
                game.call(
                    "note_shot_ahead",
                    vslice![other, shooter, pair, view, own.at(0)],
                );
            }
            return own;
        }
    }
    let back = whole(&shooter, "last_view_back");
    if back < 0 {
        return reject(bridge, "no pair sent");
    }
    let span = whole(&shooter, "last_view_span");
    let base = if base >= 0 { base } else { tick };
    let older = base - back;
    let newer = older + span;
    if span < 0 || (limit > 0 && span > limit) {
        count(bridge, "refused_span", enabled);
        return VarArray::new();
    }
    if view < older as f64 - STALL - SLACK || view > newer as f64 + SLACK {
        return reject(
            bridge,
            &format!(
                "view {view} outside {older}..{newer} (command {target_tick}, applied {tick}, base {base})"
            ),
        );
    }
    count(bridge, "bracket", enabled);
    varray![
        &StringName::from("bracket"),
        older,
        newer,
        view.clamp(older as f64, newer as f64)
    ]
}
fn source(bridge: &mut Obj, other: i64, shooter: i64, view: f64, enabled: bool) -> VarArray {
    if BRIDGE.own(bridge) & 1 != 0 {
        bridge
            .call("_shot_source", vslice![other, shooter, view, enabled])
            .to()
    } else {
        select(bridge, other, shooter, view, enabled)
    }
}
fn position_wire(bridge: &Obj, id: i64) -> Callable {
    let Some(mut other) = crate::fc_tick::feet::mover(bridge, id) else {
        return Callable::invalid();
    };
    let spec = if NET.own(&other) != 0 {
        other
            .call("find_var", &[StringName::from("net_position").to_variant()])
            .try_to::<Obj>()
            .ok()
    } else {
        let rows = other.get("net_vars");
        (0..len(&rows))
            .filter_map(|i| at(&rows, i).try_to::<Obj>().ok())
            .find(|var| var.get("property") == StringName::from("net_position").to_variant())
    };
    spec.filter(|v| v.has_method("wire_value"))
        .map_or_else(Callable::invalid, |v| {
            Callable::from_object_method(&v, "wire_value")
        })
}
fn snap(wire: &Callable, p: Vector3) -> Vector3 {
    if !wire.is_valid() {
        return p;
    }
    if let Some(var) = wire.object()
        && VAR.extends(&var)
        && VAR.own(&var) == 0
    {
        let d = crate::net_bits::var::declaration(&var);
        return crate::net_bits::var::wire(&var, &d, &p.to_variant()).to();
    }
    wire.call(&[p.to_variant()]).to()
}
fn sample_at(game: &mut Obj, id: i64, tick: f64) -> Option<Vector3> {
    #[cfg(feature = "unlag")]
    if GAME.own(game) & 2 == 0 {
        let ring = crate::fc_tick::unlag_ring(game)?
            .try_cast::<crate::unlag::GSSimUnlagRing>()
            .ok()?;
        let [x, y, z] = ring.bind().rings.position_at(id, tick)?;
        return Some(Vector3::new(x, y, z));
    }
    game.call("unlag_position_at", vslice![id, tick])
        .try_to()
        .ok()
}
fn shot_feet(bridge: &mut Obj, id: i64, shooter: i64, view: f64) -> Variant {
    let row = source(bridge, id, shooter, view, true);
    if row.is_empty() {
        return Variant::nil();
    }
    let Some(mut game) = obj(bridge, "game") else {
        return Variant::nil();
    };
    let (a, b, t) = (int(&row.at(1)), int(&row.at(2)), row.at(3).to::<f64>());
    let wire = if BRIDGE.own(bridge) & 16 != 0 {
        bridge
            .call("_position_wire", &[id.to_variant()])
            .to::<Callable>()
    } else {
        position_wire(bridge, id)
    };
    let ease = if row.len() > 4 {
        row.at(4).to::<Vector3>()
    } else {
        Vector3::ZERO
    };
    let ahead = row.at(0) == StringName::from("target_ahead").to_variant();
    if !ahead && GAME.own(&game) & 4 != 0 {
        let answer = game.call("unlag_position_between", vslice![id, a, b, t, wire]);
        return answer
            .try_to::<Vector3>()
            .map_or_else(|_| Variant::nil(), |p| (p + ease).to_variant());
    }
    let (Some(a_pos), Some(b_pos)) = (
        sample_at(&mut game, id, a as f64),
        sample_at(&mut game, id, b as f64),
    ) else {
        return Variant::nil();
    };
    let (p, q) = (snap(&wire, a_pos), snap(&wire, b_pos));
    let feet = if b <= a {
        p
    } else if ahead {
        q + (q - p) / (b - a) as f32 * (t - b as f64) as f32
    } else {
        p.lerp(q, ((t - a as f64) / (b - a) as f64).clamp(0., 1.) as f32)
    };
    (feet + ease).to_variant()
}
fn shot_crouch(bridge: &mut Obj, id: i64, shooter: i64, view: f64) -> f64 {
    let row = source(bridge, id, shooter, view, false);
    if row.is_empty() {
        return -1.;
    }
    let Some(mut game) = obj(bridge, "game") else {
        return -1.;
    };
    let (a, b, t) = (int(&row.at(1)), int(&row.at(2)), row.at(3).to::<f64>());
    #[cfg(feature = "unlag")]
    if GAME.own(&game) & 24 == 0 {
        let Some(ring) = crate::fc_tick::unlag_ring(&game)
            .and_then(|v| v.try_cast::<crate::unlag::GSSimUnlagRing>().ok())
        else {
            return -1.;
        };
        let ring = ring.bind();
        let (left, right) = (
            ring.rings.crouch_at(id, a as f64),
            ring.rings.crouch_at(id, b as f64),
        );
        if left < 0. || right < 0. {
            return -1.;
        }
        if b <= a {
            return left;
        }
        return left + (right - left) * ((t - a as f64) / (b - a) as f64).clamp(0., 1.);
    }
    game.call("unlag_crouch_between", vslice![id, a, b, t]).to()
}
pub(crate) fn target(
    asked: &Callable,
    id: i64,
    shooter: i64,
    view: f64,
    crouch: bool,
) -> Option<Variant> {
    let mut bridge = asked.object()?;
    let (method, mask) = if crouch {
        ("shot_crouch", 64)
    } else {
        ("shot_feet", 32)
    };
    if !BRIDGE.extends(&bridge)
        || BRIDGE.own(&bridge) & mask != 0
        || asked.method_name().is_none_or(|name| name != method)
        || asked.get_bound_arguments_count() != 0
    {
        return None;
    }
    Some(if crouch {
        shot_crouch(&mut bridge, id, shooter, view).to_variant()
    } else {
        shot_feet(&mut bridge, id, shooter, view)
    })
}
#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn _position_wire(this: Gd<Self>, other_id: i64) -> Callable {
        position_wire(&this.upcast(), other_id)
    }
    #[func(gd_self)]
    fn _count_shot(this: Gd<Self>, key: StringName, count: bool) {
        if count && let Some(mut game) = obj(&this.upcast(), "game") {
            mark(&mut game, key);
        }
    }
    #[func(gd_self)]
    fn _judged_ease(this: Gd<Self>, offset: Vector3, count: bool) -> Vector3 {
        ease(&mut this.upcast(), offset, count)
    }
    #[func(gd_self)]
    fn _target_source(
        this: Gd<Self>,
        pair: Vector2i,
        view_tick: f64,
        max_span: i64,
        count: bool,
    ) -> VarArray {
        sample(&mut this.upcast(), pair, view_tick, max_span, count)
    }
    #[func(gd_self)]
    fn _shot_source(
        this: Gd<Self>,
        other_id: i64,
        shooter_id: i64,
        view_tick: f64,
        count: bool,
    ) -> VarArray {
        select(&mut this.upcast(), other_id, shooter_id, view_tick, count)
    }
    #[func(gd_self)]
    fn shot_feet(this: Gd<Self>, other_id: i64, shooter_id: i64, view_tick: f64) -> Variant {
        shot_feet(&mut this.upcast(), other_id, shooter_id, view_tick)
    }
    #[func(gd_self)]
    fn shot_crouch(this: Gd<Self>, other_id: i64, shooter_id: i64, view_tick: f64) -> f64 {
        shot_crouch(&mut this.upcast(), other_id, shooter_id, view_tick)
    }
    #[func(gd_self)]
    fn remote_feet(this: Gd<Self>, other_id: i64, mover_id: i64, tick: i64) -> Variant {
        crate::fc_tick::feet::remote(&this.upcast(), other_id, mover_id, tick)
    }
    #[func(gd_self)]
    fn _remote_feet_at(
        this: Gd<Self>,
        other_id: i64,
        view_tick: f64,
        older: i64,
        span: i64,
    ) -> Variant {
        crate::fc_tick::feet::at(
            &this.upcast(),
            other_id,
            [view_tick, older as f64, span as f64],
        )
    }
    #[func(gd_self)]
    fn _view_older(this: Gd<Self>, mover: Obj, tick: i64, lag: f64) -> i64 {
        let Some(feet) = obj(&this.upcast(), "_feet")
            .and_then(|f| f.try_cast::<crate::fc_tick::feet::GSSimFcFeet>().ok())
        else {
            return -1;
        };
        feet.bind().older(mover, tick, lag)
    }
}
