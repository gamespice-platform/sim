//! What a map's volumes do to one player after its own motor ran, on the server and in the owner's prediction alike:
//! pushes, gravity, conveyors, ladder and water, then the pit its feet are in or a spawn after a fall. A map's or mod's
//! own mechanics, ladder or swim script runs itself, around the rest.

use crate::fc_tick::global;
use crate::fc_tick::roster_passes::volumes_ready;
use crate::map_places::GSSimMapPlaces;
use crate::names::{held, names, read, write};
use crate::own_tick::GSSimOwnTick;
use crate::roster_tick::add;
use godot::builtin::AnyArray;
use godot::prelude::*;

type Obj = Gd<Object>;
#[cfg(feature = "volumes")]
static PREFILTER: crate::stock::Stock =
    crate::stock::Stock::new("fc_volume_prefilter.gd", &["_tell_visit", "send"]);

/// Where the pit's index is in [method GSSimMapPlaces.visit]'s answer; below 0 in none.
const PIT: usize = 1;

names!(Keys {
    _map,
    controller,
    motor,
    state,
    tunables,
    ladder,
    swim,
    gravity,
    reach,
    waist,
    wish,
    now,
    volumes,
    mechanics,
    simulate,
    update,
    mode_id,
    volume_pre,
    send,
    mechanics_skips,
    _tick_start,
    _hull_tick,
    _jumped_off_tick,
    _boxes,
    _own_mech,
    _own_pits,
    _builds,
    _visit,
    _visit_build,
    _visit_rules,
    _visit_stock,
    _tell_visit,
    _on,
    _native,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Whether `of` runs the script `stock` itself.
fn runs(of: &Obj, stock: &'static str) -> bool {
    of.get_script().map(|s| s.instance_id()) == global(stock).map(|s| s.instance_id())
}

/// The volumes of the player's map on it, which stood at `start` when the tick began: `GSSimMapPlaces.visit`'s
/// answer, `None` when the map has none or nothing could run.
fn volumes(k: &Keys, p: &Obj, start: Vector3, delta: f64) -> Option<PackedFloat64Array> {
    let mut pre: Obj = held(p, &k.volume_pre)?;
    let map: Obj = held(p, &k._map)?;
    volumes_ready(&mut pre, Some(&map));
    let own: bool = read(&pre, &k._own_mech);
    if !own && read::<i64>(&pre, &k._boxes) == 0 {
        return None;
    }
    let controller: Obj = held(p, &k.controller)?;
    let motor: Obj = held(&controller, &k.motor)?;
    let state: Obj = held(&controller, &k.state)?;
    let mut ladder: Obj = held(p, &k.ladder)?;
    let mut swim: Obj = held(p, &k.swim)?;
    let stock = runs(&ladder, "res://maps/fc_ladder_mode.gd") && runs(&swim, "GSFpsSwimMode");
    let number = |of: &Obj, name: &StringName| read::<f64>(of, name) as f32;
    let rules = Vector3::new(
        number(&held(&motor, &k.tunables)?, &k.gravity),
        number(&ladder, &k.reach),
        number(&swim, &k.waist),
    );
    let build: i64 = read(&pre, &k._builds);
    if read::<i64>(&pre, &k._visit_build) != build
        || read::<Vector3>(&pre, &k._visit_rules) != rules
        || read::<bool>(&pre, &k._visit_stock) != stock
    {
        write(&mut pre, &k._visit_build, build);
        write(&mut pre, &k._visit_rules, rules);
        write(&mut pre, &k._visit_stock, stock);
        let told = [&map, &motor, &state, &ladder, &swim].map(|o| o.to_variant());
        #[cfg(feature = "volumes")]
        if PREFILTER.extends(&pre) && PREFILTER.own(&pre) & 1 == 0 {
            crate::fc_tick::places::visit(&pre, &map, &motor, &state, &ladder, &swim, stock)?;
        } else {
            pre.call(&k._tell_visit, &told);
        }
        #[cfg(not(feature = "volumes"))]
        pre.call(&k._tell_visit, &told);
    }
    let (motor_v, state_v) = (motor.to_variant(), state.to_variant());
    if own && let Some(mut mechanics) = held::<Object>(&map, &k.mechanics) {
        let args = [
            motor_v.clone(),
            state_v.clone(),
            start.to_variant(),
            delta.to_variant(),
        ];
        mechanics.call(&k.simulate, &args);
    }
    let visit: Obj = held(&pre, &k._visit)?;
    let mut out = None;
    if read(&visit, &k._on)
        && let Some(mut places) = held::<GSSimMapPlaces>(&visit, &k._native)
    {
        let since = read::<i64>(&ladder, &k.now) - read::<i64>(&ladder, &k._jumped_off_tick);
        let wish: Vector3 = read(&ladder, &k.wish);
        let ran = places
            .bind_mut()
            .run(motor, state.clone(), start, wish, since, delta);
        out = (!ran.is_empty()).then_some(ran);
    }
    if !stock {
        let filled = |of: &Obj| read_volumes(k, of);
        if filled(&ladder) {
            ladder.call(&k.update, &[motor_v.clone(), state_v.clone()]);
        }
        if filled(&swim) && crate::fps_state::get(&state, "mode") != ladder.get(&k.mode_id) {
            swim.call(&k.update, &[motor_v, state_v]);
        }
    }
    out
}

fn read_volumes(k: &Keys, mode: &Obj) -> bool {
    let volumes = mode.get(&k.volumes).try_to::<AnyArray>();
    volumes.is_ok_and(|v| !v.is_empty())
}

#[godot_api(secondary)]
impl GSSimOwnTick {
    /// The map's volumes on [param player], which stood at [param start] when the tick began:
    /// [method GSSimMapPlaces.visit]'s answer, empty when the map has none.
    #[func]
    fn volumes(&self, player: Gd<Object>, start: Vector3, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimOwnTick.volumes");
        KEYS.with(|k| volumes(k, &player, start, delta))
            .unwrap_or_default()
    }

    /// The map's volumes on [param player] at [param tick], its node on its feet, then the pit it is in or a spawn after
    /// a fall. A player marked clear of every volume skips all but the fall.
    #[func]
    fn visit_volumes(&self, mut player: Gd<Object>, tick: i64, delta: f64) {
        crate::calls::hit("GSSimOwnTick.visit_volumes");
        self.visit_volumes_of(&mut player, tick, delta);
    }
}

impl GSSimOwnTick {
    pub(super) fn visit_volumes_of(&self, p: &mut Obj, tick: i64, delta: f64) -> Option<()> {
        KEYS.with(|k| {
            let map: Obj = held(p, &k._map)?;
            let controller: Obj = held(p, &k.controller)?;
            let state: Obj = held(&controller, &k.state)?;
            let moves = held::<Object>(&controller, &k.motor).is_some();
            let start: Vector3 = read(p, &k._tick_start);
            let clear = self.turn.skips(p, tick, start) == Some(true);
            let mut out = None;
            if clear {
                if held::<Object>(&map, &k.mechanics).is_some() {
                    add(p, &k.mechanics_skips, 1);
                }
            } else if moves {
                out = volumes(k, p, start, delta);
            }
            let feet: Vector3 = crate::fps_state::get(&state, "position")
                .try_to()
                .unwrap_or_default();
            if moves {
                self.turn.placed(p, &map, feet);
            }
            if !clear && self.sent(k, p, &map, feet, out) {
                return None;
            }
            self.turn.fell_out(p, &map, feet)
        })
    }

    /// Whether the pit the feet are in, or the map script's own answer for them, sent the player somewhere.
    fn sent(
        &self,
        k: &Keys,
        p: &Obj,
        map: &Obj,
        feet: Vector3,
        out: Option<PackedFloat64Array>,
    ) -> bool {
        let Some(mut pre) = held::<Object>(p, &k.volume_pre) else {
            return false;
        };
        let out = out.unwrap_or_default();
        let inside = out.get(PIT).is_some_and(|pit| pit >= 0.0);
        if !inside && !read::<bool>(&pre, &k._own_pits) {
            return false;
        }
        if !self.turn.imported(map) {
            return false;
        }
        #[cfg(feature = "volumes")]
        if PREFILTER.extends(&pre) && PREFILTER.own(&pre) & 2 == 0 {
            return crate::fc_tick::places::send(
                &pre,
                p,
                map,
                out.get(PIT).unwrap_or(-1.0) as i64,
                feet,
                read(p, &k._hull_tick),
            );
        }
        // On the game tick, never the state's: a jail's gate opened on it.
        let args = [
            p.to_variant(),
            out.to_variant(),
            map.to_variant(),
            feet.to_variant(),
            p.get(&k._hull_tick),
        ];
        pre.call(&k.send, &args).booleanize()
    }
}
