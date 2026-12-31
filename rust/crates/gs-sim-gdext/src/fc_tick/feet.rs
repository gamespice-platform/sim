//! Which view a lag-compensated mover sees the other players at, and which of them gs-net's interpolator can place near
//! it. One per net bridge: the game's `remote_lags_fn` is its `lags`, and a client's `hull_near` is the object itself.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use super::{float, int, object, path};
use crate::names::{held, names, read, read_dict};
use crate::stock::Stock;

/// Metres added to the reach asked for: a mirrored player's state is its last draw or a sample just read, in the wire's
/// rounding.
const MARGIN: f64 = 1.0;
/// Gathers before the net ids are read again: with every player known, and while one is not mirrored yet.
const KEEP_COMPLETE: i64 = 256;
const KEEP_PARTIAL: i64 = 32;
/// `FcGame.COLLISION_LAG_MAX_SEC`.
const LAG_MAX_SEC: f64 = 0.485;
/// How finely `net_crouch` reaches a client.
const CROUCH_BITS: f64 = 6.0;

static CONFIG: Stock = Stock::new("gs_net_config.gd", &["position_bits"]);
static GAME: Stock = Stock::new(
    "fc_game.gd",
    &[
        "collision_lag",
        "unlag_position_at",
        "unlag_position_between",
    ],
);
static INTERP: Stock = Stock::new("gs_net_interpolator.gd", &["value_at", "value_between"]);
static BRIDGE: Stock = Stock::new(
    "fc_net_bridge_late.gd",
    &[
        "_view_older",
        "remote_feet",
        "_remote_feet_at",
        "_position_wire",
    ],
);

names!(Names {
    last_view_lag,
    last_view_back,
    last_view_span,
    last_view_tick,
    max_unlag_ms,
    tick_rate,
    solid_trace,
    behaviours = "_behaviours",
    game,
    net,
    config,
    is_server,
    world_extent,
    position_step,
});

thread_local! { static NAMES: Names = Names::default(); }

/// `[at, older, span]`: the fractional tick drawn, the older sample's tick (< 0: none named) and the ticks to the newer.
pub(crate) type View = [f64; 3];

/// `FcGame.collision_lag`: the ticks `view_lag` counts for, -1 for none.
fn collision_lag(game: &Gd<Object>, view_lag: f64) -> f64 {
    if GAME.own(game) & 1 != 0 {
        return float(&game.clone().call("collision_lag", &[view_lag.to_variant()]));
    }
    NAMES.with(|k| {
        let most = float(&game.get(&k.max_unlag_ms));
        if view_lag < 0.0 || most <= 0.0 {
            return -1.0;
        }
        view_lag.min((most * 0.001).min(LAG_MAX_SEC) * read::<i64>(game, &k.tick_rate) as f64)
    })
}

/// The older snapshot tick the mover's view of `tick` is read from, aged for a repeated command; -1 when it named none.
fn older(back: i64, span: i64, sent: i64, tick: i64, lag: f64) -> i64 {
    if back < 0 {
        return -1;
    }
    let aged = if sent >= 0 { (tick - sent).max(0) } else { 0 };
    let mut older = tick - aged - back;
    if aged > 0 && span > 0 {
        while tick as f64 - lag > (older + span) as f64 {
            older += span;
        }
    }
    older
}

pub(crate) fn mover(bridge: &Gd<Object>, id: i64) -> Option<Gd<Object>> {
    let all = NAMES.with(|k| read_dict(bridge, &k.behaviours));
    all.get(id)?.try_to().ok()
}

/// The view player `id` had on `tick`; `None` with no lag to read at.
pub(crate) fn view(bridge: &Gd<Object>, id: i64, tick: i64) -> Option<View> {
    let mover = mover(bridge, id)?;
    NAMES.with(|k| {
        let game = held::<Object>(bridge, &k.game)?;
        let lag = collision_lag(&game, read(&mover, &k.last_view_lag));
        if lag < 0.0 {
            return None;
        }
        let span = read::<i64>(&mover, &k.last_view_span);
        let from = if BRIDGE.own(bridge) & 1 != 0 {
            let args = [mover.to_variant(), tick.to_variant(), lag.to_variant()];
            int(&bridge.clone().call("_view_older", &args))
        } else {
            let back = read(&mover, &k.last_view_back);
            older(back, span, read(&mover, &k.last_view_tick), tick, lag)
        };
        Some([tick as f64 - lag, from as f64, span as f64])
    })
}

/// The bridge bound to the actual feet reader. The lags callable belongs to the reader, not the bridge.
pub(crate) fn reader(lags: &Callable) -> Option<Gd<GSSimFcFeet>> {
    if lags.method_name()? != "lags" || lags.get_bound_arguments_count() != 0 {
        return None;
    }
    lags.object()?.try_cast().ok()
}

pub(crate) fn server_view(bridge: &Gd<Object>, feet_fn: &Callable) -> Option<[f64; 3]> {
    if feet_fn.object()?.instance_id() != bridge.instance_id()
        || feet_fn.method_name()? != "remote_feet"
        || !BRIDGE.extends(bridge)
        || BRIDGE.own(bridge) != 0
        || read::<bool>(bridge, &StringName::from("solid_trace"))
        || feet_fn.get_bound_arguments_count() != 0
    {
        return None;
    }
    let net = object(bridge, "net")?;
    if !NAMES.with(|k| read::<bool>(&net, &k.is_server)) {
        return None;
    }
    let config = object(&net, "config")?;
    Some(wire(&config))
}

/// The server's bridge behind the game's `remote_feet_fn`, when that is the stock one; what the ring can answer for.
pub(super) fn ring_view(feet_fn: &Callable, id: i64, tick: i64) -> Option<(View, [f64; 3])> {
    let bridge = feet_fn.object()?;
    let wire = server_view(&bridge, feet_fn)?;
    Some((view(&bridge, id, tick)?, wire))
}

/// `[position extent, position bits, crouch bits]`: how `net_position` and `net_crouch` reach a client.
fn wire(config: &Gd<Object>) -> [f64; 3] {
    let (extent, step) = NAMES.with(|k| {
        (
            float(&config.get(&k.world_extent)),
            float(&config.get(&k.position_step)),
        )
    });
    let bits = if CONFIG.own(config) != 0 {
        float(&config.clone().call("position_bits", &[]))
    } else if step <= 0.0 || extent <= 0.0 {
        32.0
    } else {
        let count = (extent * 2.0 / step).ceil() as u64;
        (u64::BITS - count.leading_zeros()).clamp(1, 32) as f64
    };
    [extent, bits, CROUCH_BITS]
}

/// A single hull query outside the batch. A custom bridge can still supply an
/// actual override, including a trace that sees the same result as the mover.
pub(crate) fn remote_for(feet: &Callable, other: i64, id: i64, tick: i64) -> Variant {
    if let Some(bridge) = feet.object()
        && feet.method_name() == Some(StringName::from("remote_feet"))
        && BRIDGE.extends(&bridge)
        && BRIDGE.own(&bridge) & 2 == 0
        && feet.get_bound_arguments_count() == 0
    {
        return remote(&bridge, other, id, tick);
    }
    feet.call(&vslice![other, id, tick])
}

pub(crate) fn remote(bridge: &Gd<Object>, other: i64, id: i64, tick: i64) -> Variant {
    let Some(mover) = mover(bridge, id) else {
        return Variant::nil();
    };
    let Some(game) = object(bridge, "game") else {
        return Variant::nil();
    };
    let view = view(bridge, id, tick);
    let answer = view.map_or_else(Variant::nil, |[at_tick, older, span]| {
        if BRIDGE.own(bridge) & 4 != 0 {
            return bridge.clone().call(
                "_remote_feet_at",
                &vslice![other, at_tick, older as i64, span as i64],
            );
        }
        at(bridge, other, [at_tick, older, span])
    });
    if bridge.get("solid_trace").booleanize() {
        let lag = view.map_or_else(
            || NAMES.with(|k| collision_lag(&game, read(&mover, &k.last_view_lag))),
            |v| tick as f64 - v[0],
        );
        bridge
            .clone()
            .call("_trace_feet", &vslice![other, mover, tick, lag, answer]);
    }
    answer
}

pub(crate) fn at(bridge: &Gd<Object>, other: i64, view: View) -> Variant {
    let [tick, older, span] = view;
    let Some(net) = object(bridge, "net") else {
        return Variant::nil();
    };
    let Some(mut game) = object(bridge, "game") else {
        return Variant::nil();
    };
    if net.get("is_server").booleanize() {
        if older >= 0.0 && (GAME.own(&game) & 6 != 0 || BRIDGE.own(bridge) & 8 != 0) {
            let wire = bridge.clone().call("_position_wire", &[other.to_variant()]);
            return game.call(
                "unlag_position_between",
                &vslice![other, older as i64, (older + span) as i64, tick, wire],
            );
        }
        if older < 0.0 && GAME.own(&game) & 2 != 0 {
            return game.call("unlag_position_at", &vslice![other, tick]);
        }
        #[cfg(feature = "unlag")]
        {
            let Some(ring) = super::unlag_ring(&game)
                .and_then(|r| r.try_cast::<crate::unlag::GSSimUnlagRing>().ok())
            else {
                return Variant::nil();
            };
            let wire = object(&net, "config").map_or([0.0; 3], |config| wire(&config));
            let (feet, _) = crate::hull_rows::seen(&ring.bind().rings, other, view, wire);
            return feet.map_or_else(Variant::nil, |p| {
                Vector3::new(p[0], p[1], p[2]).to_variant()
            });
        }
        #[cfg(not(feature = "unlag"))]
        return Variant::nil();
    }
    let Some(identity) = mover(bridge, other).and_then(|row| object(&row, "identity")) else {
        return Variant::nil();
    };
    let Some(mut interp) = object(&net, "interpolator") else {
        return Variant::nil();
    };
    let id = int(&identity.get("net_id"));
    let key = StringName::from("net_position");
    let cut = float(&game.get("TELEPORT_CUT"));
    if INTERP.own(&interp) != 0 {
        return if older >= 0.0 {
            interp.call(
                "value_between",
                &vslice![id, key, older as i64, (older + span) as i64, tick, cut],
            )
        } else {
            interp.call("value_at", &vslice![id, key, tick, cut])
        };
    }
    #[cfg(feature = "interp")]
    if let Some(native) = object(&interp, "_native")
        .and_then(|n| n.try_cast::<crate::interp::GSSimInterpolator>().ok())
    {
        let reader = native.bind();
        return if older >= 0.0 {
            reader.value_between(id, key, older as i64, (older + span) as i64, tick, cut)
        } else {
            reader.value_at(id, key, tick, cut)
        };
    }
    Variant::nil()
}

/// A net bridge's reader of who stands where for a mover.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcFeet {
    /// Not held: the bridge holds this.
    bridge: Option<InstanceId>,
    /// GameSpice Sim's interpolator behind gs-net's, while it keeps the draws read here.
    interpolator: Option<Gd<Object>>,
    #[init(val = -1)]
    generation: i64,
    #[init(val = -1)]
    known: i64,
    left: i64,
    /// The roster's net ids, in its order.
    pub(super) net_ids: PackedInt64Array,
}

#[godot_api]
impl GSSimFcFeet {
    /// Reads `bridge`'s movers, and `interpolator` (a GSNetInterpolator) while it keeps its draws; null: near asks answer
    /// for nobody.
    #[func]
    fn watch(&mut self, bridge: Gd<Object>, interpolator: Option<Gd<Object>>) {
        crate::calls::hit("GSSimFcFeet.watch");
        self.bridge = Some(bridge.instance_id());
        self.interpolator = interpolator
            .filter(|of| {
                of.has_method("keeps_draws") && of.clone().call("keeps_draws", &[]).booleanize()
            })
            .and_then(|of| object(&of, "_native"));
        self.generation = -1;
    }

    /// The one-off query used outside a server loop, and by a bridge that calls its base hook.
    #[func]
    fn remote_feet(&self, other_id: i64, mover_id: i64, tick: i64) -> Variant {
        self.bridge().map_or_else(Variant::nil, |bridge| {
            remote(&bridge, other_id, mover_id, tick)
        })
    }

    #[func]
    pub(crate) fn older(&self, mover: Gd<Object>, tick: i64, lag: f64) -> i64 {
        NAMES.with(|k| {
            older(
                read(&mover, &k.last_view_back),
                read(&mover, &k.last_view_span),
                read(&mover, &k.last_view_tick),
                tick,
                lag,
            )
        })
    }

    #[func]
    fn at(&self, other_id: i64, tick: f64, older: i64, span: i64) -> Variant {
        self.bridge().map_or_else(Variant::nil, |bridge| {
            at(&bridge, other_id, [tick, older as f64, span as f64])
        })
    }

    /// Whether the mover `id` can see the others elsewhere than now: it has sent a view lag and compensation is on (or
    /// the trace is, which prints each answer). A bot, or a person with no lag, is moved against the others as they are.
    #[func]
    pub(crate) fn lags(&self, id: i64) -> bool {
        crate::calls::hit("GSSimFcFeet.lags");
        let Some(bridge) = self.bridge() else {
            return false;
        };
        let (Some(mover), Some(game)) = (mover(&bridge, id), object(&bridge, "game")) else {
            return false;
        };
        NAMES.with(|k| {
            read::<bool>(&bridge, &k.solid_trace)
                || collision_lag(&game, read(&mover, &k.last_view_lag)) >= 0.0
        })
    }
}

impl GSSimFcFeet {
    pub(crate) fn bridge(&self) -> Option<Gd<Object>> {
        Gd::try_from_instance_id(self.bridge?).ok()
    }

    /// Indices into the roster, ascending, of the players that can be within `reach_sq` of `at`; `None` when unknown. A
    /// prefilter: the caller tests the players named.
    pub(super) fn near(
        &mut self,
        ids: &PackedInt64Array,
        generation: i64,
        at: Vector3,
        reach_sq: f64,
    ) -> Option<PackedInt32Array> {
        let from = self.interpolator.clone()?;
        self.refresh(ids, generation);
        let reach = reach_sq.sqrt() + MARGIN;
        #[cfg(feature = "interp")]
        {
            let from = from.try_cast::<crate::interp::GSSimInterpolator>().ok()?;
            Some(from.bind().near_ids(
                self.net_ids.clone(),
                StringName::from("net_position"),
                at,
                reach * reach,
            ))
        }
        #[cfg(not(feature = "interp"))]
        {
            let _ = (from, at, reach);
            None
        }
    }

    /// Rows of 5 (`index, known, x, y, z`), in roster order: the players whose feet, where the client's mover `id` saw
    /// them on `tick`, are within `reach_sq` of `at` (known 1), and those with no such reading (known 0). With the view
    /// they were read at and the interpolator.
    #[allow(clippy::type_complexity)]
    pub(super) fn between(
        &mut self,
        (ids, generation): (&PackedInt64Array, i64),
        (id, tick): (i64, i64),
        at: Vector3,
        [near_sq, reach_sq, cut]: [f64; 3],
    ) -> Option<(PackedFloat64Array, View, Gd<Object>)> {
        let from = self.interpolator.clone()?;
        let bridge = self.bridge()?;
        let net = path(&bridge, &["net"])?;
        if NAMES.with(|k| read::<bool>(&net, &k.is_server) || read::<bool>(&bridge, &k.solid_trace))
        {
            return None;
        }
        let view = view(&bridge, id, tick)?;
        self.refresh(ids, generation);
        let near = near_sq.sqrt() + MARGIN;
        let older = view[1] as i64;
        #[cfg(feature = "interp")]
        {
            let interp = from
                .clone()
                .try_cast::<crate::interp::GSSimInterpolator>()
                .ok()?;
            let rows = interp.bind().near_between(
                self.net_ids.clone(),
                StringName::from("net_position"),
                at,
                near * near,
                reach_sq,
                older,
                older + view[2] as i64,
                view[0],
                cut,
            );
            Some((rows, view, from))
        }
        #[cfg(not(feature = "interp"))]
        {
            let _ = (from, at, near, reach_sq, older, cut);
            None
        }
    }

    /// The roster's net ids, read again when it changed. One with none yet is filed as -1, which the interpolator does
    /// not know and so always names.
    fn refresh(&mut self, ids: &PackedInt64Array, generation: i64) {
        let Some(bridge) = self.bridge() else {
            return;
        };
        let all: AnyDictionary = NAMES.with(|k| read_dict(&bridge, &k.behaviours));
        self.left -= 1;
        let known = all.len() as i64;
        if generation == self.generation && known == self.known && self.left >= 0 {
            return;
        }
        let net_id = |id: &i64| {
            all.get(*id)
                .and_then(|of| super::as_object(&of))
                .and_then(|of| object(&of, "identity"))
                .map_or(0, |identity| int(&identity.get("net_id")))
        };
        let read: Vec<i64> = ids.as_slice().iter().map(net_id).collect();
        let complete = read.iter().all(|&id| id > 0);
        self.net_ids = read
            .iter()
            .map(|&id| if id > 0 { id } else { -1 })
            .collect();
        self.generation = generation;
        self.known = known;
        self.left = if complete {
            KEEP_COMPLETE
        } else {
            KEEP_PARTIAL
        };
    }
}

#[cfg(test)]
mod tests {
    use super::older;

    #[test]
    fn a_repeated_command_steps_to_the_pair_its_view_reached() {
        assert_eq!(older(-1, 2, 10, 10, 3.0), -1);
        assert_eq!(older(4, 2, 10, 10, 3.0), 6);
        assert_eq!(older(4, 2, 10, 13, 3.0), 8);
    }
}
