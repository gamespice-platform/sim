//! `GSSimFcShotTurn`: the tick's shots of Fatal Contact in order, each traced where its shooter saw the others: the command
//! carries how far behind the client was drawing (-1 for a local player or bot: nothing is rewound).

use super::shots::GSSimFcShots;
use crate::names::held;
use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary, VarDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    attacker, _tick, _fired_tick, _unlag_shooter, _unlag_shot, _unlag_ray, _unlag_nearest, _unlag_skipped,
    _unlag_ahead, _resolving_shot, _unlag_fired_tick, _unlag_traded, shot_debug, _rust_tick, guns, shots, rust,
    _confirm_traded_hits, _log_shot_debug,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcShotTurn {
    #[init(val = Names::new())]
    k: Names,
}

fn number(row: &AnyArray, at: usize) -> Option<f64> {
    let v = row.get(at)?;
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .ok()
}

fn resolve_shot(game: &Obj, shot: &Variant, view_tick: f64) {
    let view = view_tick.to_variant();
    let Ok(mut bridge) = game.get("bullet_bridge").try_to::<Obj>() else {
        if let Ok(mut combat) = game.get("combat").try_to::<Obj>() {
            static COMBAT: crate::stock::Stock =
                crate::stock::Stock::new("gs_combat_manager.gd", &["resolve_shot"]);
            if COMBAT.extends(&combat)
                && COMBAT.own(&combat) == 0
                && let Ok(native) = combat
                    .get("_shots")
                    .try_to::<Gd<crate::gs_combat::resolve::GSSimCombatShots>>()
                && let Ok(shot) = shot.try_to::<Obj>()
            {
                native.bind().resolve(combat, shot, view_tick);
            } else {
                combat.call("resolve_shot", &[shot.clone(), view]);
            }
        }
        return;
    };
    let tuning = shot
        .try_to::<Obj>()
        .ok()
        .and_then(|s| crate::fc_tick::weapon_def(&s.get("weapon_id")))
        .map(|def| def.get("tuning"))
        .unwrap_or_default();
    #[cfg(feature = "weapon")]
    if let Ok(shot) = shot.try_to::<Obj>() {
        crate::gs_weapon::bullet_bridge::resolve_shot(
            &mut bridge,
            shot,
            tuning.try_to().ok(),
            view_tick,
        );
    }
    #[cfg(not(feature = "weapon"))]
    bridge.call("resolve_shot", &[shot.clone(), tuning, view]);
}

#[godot_api]
impl GSSimFcShotTurn {
    /// Shot [param shot] resolved by the game's combat, or by its ballistics while they run.
    #[func]
    fn resolve(&self, game: Obj, shot: Variant, view_tick: f64) {
        crate::calls::hit("GSSimFcShotTurn.resolve");
        resolve_shot(&game, &shot, view_tick);
    }

    /// [param commands] is `{player id: [move, fire, view lag, base tick, ...]}`. [`GSSimFcShots::take`] has the combat
    /// world resolve a shot; the script resolves the ones it refuses.
    #[func]
    pub(crate) fn run(&self, mut game: Obj, shots: AnyArray, commands: AnyDictionary) {
        crate::calls::hit("GSSimFcShotTurn.run");
        if shots.is_empty() {
            return;
        }
        let k = &self.k;
        let native = field::<Obj>(&game, &k._rust_tick)
            .and_then(|r| field::<Obj>(&r, &k.guns))
            .and_then(|g| field::<Obj>(&g, &k.shots))
            .and_then(|s| held::<GSSimFcShots>(&s, &k.rust));
        let tick: i64 = field(&game, &k._tick).unwrap_or(0);
        let fired_ticks = game.get(&k._fired_tick);
        for shot in shots.iter_shared() {
            let Ok(shot_obj) = shot.try_to::<Obj>() else {
                continue;
            };
            let shooter = shot_obj.get(&k.attacker);
            fired_ticks.call("set", &[shooter.clone(), tick.to_variant()]);
            let pair = commands
                .get(&shooter)
                .and_then(|pair| pair.try_to::<AnyArray>().ok())
                .unwrap_or_else(crate::any_dict::no_array);
            let lag = number(&pair, 2).unwrap_or(-1.0);
            // The tick the client measured that lag from: a command applied late (or a late tap) is still traced at the
            // frame the shooter drew, never one tick on per tick of delay (fc-native-jumpy-hitreg-1).
            let base = number(&pair, 3).map_or(tick, |b| if b >= 0.0 { b as i64 } else { tick });
            let from = base.min(tick);
            game.set(&k._unlag_shooter, &shooter);
            put(&mut game, &k._unlag_shot, true);
            // Every human shot, a view lag or not: one the client sent with none is traced unrewound.
            if pair.len() > 2 && field(&game, &k.shot_debug).unwrap_or(false) {
                game.set(&k._unlag_ray, &shot);
                for name in [&k._unlag_nearest, &k._unlag_skipped, &k._unlag_ahead] {
                    put(&mut game, name, VarDictionary::new());
                }
            }
            game.set(&k._resolving_shot, &shot);
            put(&mut game, &k._unlag_fired_tick, from);
            let view = if lag >= 0.0 { from as f64 - lag } else { -1.0 };
            let taken = native.as_ref().is_some_and(|n| n.bind().take(&shot_obj));
            if !taken {
                resolve_shot(&game, &shot, view);
            }
            // Before the shot stops being the one resolving: the bridge names the tap a HIT was from by it.
            if game.get(&k._unlag_traded).booleanize() {
                game.call(&k._confirm_traded_hits, std::slice::from_ref(&shot));
            }
            put(&mut game, &k._unlag_fired_tick, -1_i64);
            game.set(&k._resolving_shot, &Variant::nil());
            put(&mut game, &k._unlag_shot, false);
            if game.get(&k._unlag_ray).booleanize() {
                game.call(
                    &k._log_shot_debug,
                    &[shot.clone(), lag.to_variant(), view.to_variant()],
                );
            }
        }
    }
}
