//! game-zombie-zone's infection timer and survival wave tick. The rare events they lead to (turning survivors, sending a
//! special) stay with the script and are asked for by name.

use godot::builtin::VarDictionary;
use godot::prelude::*;

type Obj = Gd<Object>;

const SURVIVORS: i64 = 1;
const ROUNDS: i64 = 0;
const HORDE: i64 = 2;

fn obj(of: &Obj, name: &str) -> Option<Obj> {
    of.get(name)
        .try_to::<Option<Obj>>()
        .ok()
        .flatten()
        .filter(|o| o.is_instance_valid())
}
fn real(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to::<i64>().unwrap_or_default() as f64)
}
fn num(of: &Obj, name: &str) -> f64 {
    real(&of.get(name))
}
fn int(v: &Variant) -> i64 {
    v.try_to::<i64>()
        .unwrap_or_else(|_| v.try_to::<f64>().unwrap_or_default() as i64)
}
fn whole(of: &Obj, name: &str) -> i64 {
    int(&of.get(name))
}

/// Survivors alive, playing and harmable; at least one. `can_be_harmed` is the game's gate, asked by name.
fn team(game: &mut Obj) -> i64 {
    let Some(mut roster) = obj(game, "roster") else {
        return 1;
    };
    let on = roster.call(
        "on_side",
        &[
            game.get("players"),
            game.get("sides"),
            SURVIVORS.to_variant(),
        ],
    );
    let mut n = 0;
    for i in 0..int(&on.call("size", &[])) {
        let Ok(player) = on.call("get", &[i.to_variant()]).try_to::<Obj>() else {
            continue;
        };
        if player.get("watching").booleanize() {
            continue;
        }
        if !player.clone().call("is_alive", &[]).booleanize() {
            continue;
        }
        if game
            .call("can_be_harmed", &[player.get("player_id")])
            .booleanize()
        {
            n += 1;
        }
    }
    n.max(1)
}

fn release(survival: &mut Obj, game: &mut Obj, horde: &mut Obj, waves: &mut Obj) {
    let refused = whole(horde, "refused_wave");
    if refused > 0 {
        waves.call("give_back", &[refused.to_variant()]);
        let total = whole(survival, "refused_spawns") + refused;
        survival.set("refused_spawns", &total.to_variant());
        horde.set("refused_wave", &0i64.to_variant());
    }
    let index = whole(waves, "index");
    horde.set("wave_index", &index.to_variant());
    survival.call("_note_wave", &[index.to_variant()]);
    let count = num(waves, "count");
    let ramp = ((index - 1) as f64 / (count - 1.0).max(1.0)).clamp(0.0, 1.0);
    let Some(mut config) = obj(game, "config") else {
        return;
    };
    let id = game
        .get("map_doc")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|doc| doc.get("id"))
        .map(|v| v.to_string())
        .unwrap_or_default();
    let by_map = config
        .get("wave_alive_share_by_map")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|d| d.get(&GString::from(id.as_str()).to_variant()));
    let base = by_map
        .map_or_else(|| num(&config, "wave_alive_share"), |v| real(&v))
        .clamp(0.1, 1.0);
    let share = base + (1.0 - base) * (ramp * ramp);
    let cap = config.call("commons_cap", &[team(game).to_variant()]);
    let wave_room = (real(&cap) * share) as i64;
    horde.set("wave_room", &wave_room.to_variant());
    let room =
        wave_room - int(&horde.call("commons", &[])) - int(&horde.call("pending_commons", &[]));
    let n = int(&waves.call("take", &[room.to_variant()]));
    if n > 0 {
        let queued = int(&horde.call("spawn_wave", &[n.to_variant()]));
        if queued < n {
            waves.call("give_back", &[(n - queued).to_variant()]);
        }
    }
    let progress = num(waves, "sent") / num(waves, "budget").max(1.0);
    let time = num(survival, "_time");
    if whole(survival, "_specials_owed") > 0 && time >= num(survival, "_next_special") {
        survival.call("_send_special", std::slice::from_ref(&horde.to_variant()));
        let owed = whole(survival, "_specials_owed");
        let next = time + (40.0 / ((owed + 1) as f64).max(1.0)).max(4.0);
        survival.set("_next_special", &next.to_variant());
    }
    let brutes = whole(survival, "_brutes_owed");
    if brutes > 0 {
        let total = int(&survival.call("_brutes_total", &[]));
        if progress >= 1.0 / 3.0 * (total - brutes + 1) as f64 {
            let wave = StringName::from("wave").to_variant();
            let made = horde.call("spawn_brute", &[Vector3::INF.to_variant(), wave]);
            if !made.is_nil() {
                survival.set("_brutes_owed", &(brutes - 1).to_variant());
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzWaves {}

#[godot_api]
impl GSSimZzWaves {
    /// `ZzInfection.tick`; `_strike` turns the chosen ones, once.
    #[func]
    fn infection_tick(mut infection: Obj, delta: f64) {
        crate::calls::hit("GSSimZzWaves.infection_tick");
        if infection.get("done").booleanize() {
            return;
        }
        let Some(game) = obj(&infection, "game") else {
            return;
        };
        let after = obj(&game, "config").map_or(0.0, |c| num(&c, "infect_after_seconds"));
        if after <= 0.0 || obj(&game, "horde").is_none() {
            return;
        }
        let clock = num(&infection, "clock") + delta;
        infection.set("clock", &clock.to_variant());
        if clock < after {
            return;
        }
        infection.set("done", &true.to_variant());
        infection.call("_strike", &[]);
    }

    /// `ZzSurvival.tick`.
    #[func]
    fn survival_tick(mut survival: Obj, delta: f64) {
        crate::calls::hit("GSSimZzWaves.survival_tick");
        let (Some(mut waves), Some(mut game)) = (obj(&survival, "waves"), obj(&survival, "game"))
        else {
            return;
        };
        let Some(mut horde) = obj(&game, "horde") else {
            return;
        };
        let time = num(&survival, "_time") + delta;
        survival.set("_time", &time.to_variant());
        let mut alive = int(&horde.call("wave_alive", &[]));
        if whole(&waves, "style") == ROUNDS
            && whole(&waves, "stage") == HORDE
            && int(&horde.call("wave_brutes", &[])) > 0
        {
            alive = alive.max(whole(&waves, "straggler_count") + 1);
        }
        let n = team(&mut game);
        waves.call(
            "tick",
            &[delta.to_variant(), alive.to_variant(), n.to_variant()],
        );
        if whole(&waves, "stage") != HORDE {
            return;
        }
        if whole(&waves, "style") == ROUNDS {
            release(&mut survival, &mut game, &mut horde, &mut waves);
        } else {
            let strength = waves.call("strength", &[]);
            horde.set("intensity", &strength);
        }
    }
}
