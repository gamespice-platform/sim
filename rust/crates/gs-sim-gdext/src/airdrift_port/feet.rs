//! `AirdriftNetBridge`'s ring of where every player's feet stood at the end of a tick, for the hull rewind.

use godot::builtin::AnyDictionary;
use godot::classes::Object;
use godot::prelude::*;

type Obj = Gd<Object>;

/// Ticks kept past the rewind window.
const SPARE_TICKS: i64 = 4;

fn child(of: &Obj, name: &str) -> Option<Obj> {
    // A freed object does not convert.
    of.get(name).try_to::<Obj>().ok()
}

fn number(of: &Obj, name: &str) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

/// Every player's feet on one tick, onto the hull view's history.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftFeet {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimAirdriftFeet {
    /// Kept while players are solid, so turning the rewind on finds history already there. `ghost` is the id of the row
    /// that is nobody.
    #[func]
    pub(crate) fn record(&self, game: Obj, config: Obj, ghost: StringName, tick: i64) {
        crate::calls::hit("GSSimAirdriftFeet.record");
        let Some(mut hulls) = child(&game, "hull_view") else {
            return;
        };
        if !child(&game, "body_rules").is_some_and(|rules| rules.get("solid").booleanize()) {
            return;
        }
        let window = (number(&config, "max_rewind_sec") * number(&game, "tick_rate")).ceil();
        #[allow(clippy::cast_possible_truncation)] // a few hundred ticks
        hulls.set("capacity", &(window as i64 + SPARE_TICKS).to_variant());
        let Ok(players) = game.get("players").try_to::<AnyDictionary>() else {
            return;
        };
        let ghost = ghost.to_variant();
        let mut positions = VarDictionary::new();
        for (id, player) in players.iter_shared() {
            if id == ghost {
                continue;
            }
            let state = player
                .try_to::<Obj>()
                .ok()
                .and_then(|player| child(&player, "controller"))
                .and_then(|controller| child(&controller, "state"));
            if let Some(state) = state {
                positions.set(&id, &state.get("position"));
            }
        }
        // Asked until a player is replicated; from then on the ring snaps on its own grid.
        if !hulls.get("_grid_named").booleanize() {
            hulls.call("name_grid", &[]);
        }
        hulls.call("record", &[tick.to_variant(), positions.to_variant()]);
    }
}
