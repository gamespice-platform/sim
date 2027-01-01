//! game-zombie-zone's infection timer and survival wave tick. The rare events they lead to (turning survivors, sending a
//! special) stay with the script and are asked for by name.

#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "npc_ai_think",
    feature = "volumes"
))]
mod infection;
#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "threat",
    feature = "brain",
    feature = "crowd",
    feature = "npc_director",
    feature = "npc_ai_think",
    feature = "volumes",
    feature = "spawn",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "hull_view",
    feature = "weapon",
    feature = "timer"
))]
mod stage;
use godot::builtin::VarDictionary;
use godot::prelude::*;

use crate::director_waves::{self, HORDE, ROUNDS};
use crate::zz_asks;

type Obj = Gd<Object>;

fn obj(of: &Obj, name: &str) -> Option<Obj> {
    of.get(name)
        .try_to::<Option<Obj>>()
        .ok()
        .flatten()
        .filter(|o| o.is_instance_valid())
}
fn real(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to_relaxed::<i64>().unwrap_or_default() as f64)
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

fn return_slots(waves: &mut Obj, n: i64) {
    static WAVES: crate::stock::Stock =
        crate::stock::Stock::new("gs_npc_director_waves.gd", &["give_back"]);
    if !WAVES.extends(waves) || WAVES.own(waves) != 0 {
        waves.call("give_back", vslice![n]);
        return;
    }
    if n > 0 {
        let sent = (whole(waves, "sent") - n).max(0).to_variant();
        waves.set("sent", &sent);
        let owed_now = (num(waves, "_owed") + n as f64).to_variant();
        waves.set("_owed", &owed_now);
    }
}

fn release(survival: &mut Obj, game: &mut Obj, horde: &mut Obj, waves: &mut Obj) {
    let refused = whole(horde, "refused_wave");
    if refused > 0 {
        return_slots(waves, refused);
        let total = whole(survival, "refused_spawns") + refused;
        survival.set("refused_spawns", &total.to_variant());
        horde.set("refused_wave", &0i64.to_variant());
    }
    let index = whole(waves, "index");
    horde.set("wave_index", &index.to_variant());
    let count = num(waves, "count");
    let ramp = ((index - 1) as f64 / (count - 1.0).max(1.0)).clamp(0.0, 1.0);
    let Some(config) = obj(game, "config") else {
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
    let cap = zz_asks::commons_cap(&config, zz_asks::team(game));
    let wave_room = (cap as f64 * share) as i64;
    horde.set("wave_room", &wave_room.to_variant());
    let room = wave_room - zz_asks::commons(horde) - zz_asks::pending_commons(horde);
    let n = director_waves::take(waves, room);
    if n > 0 {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think"
        ))]
        let queued = crate::zz_horde_tick::ground::wave(horde, n);
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think"
        )))]
        let queued = int(&horde.call("spawn_wave", &[n.to_variant()]));
        if queued < n {
            return_slots(waves, n - queued);
        }
    }
    let progress = num(waves, "sent") / num(waves, "budget").max(1.0);
    let time = num(survival, "_time");
    if whole(survival, "_specials_owed") > 0 && time >= num(survival, "_next_special") {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think"
        ))]
        crate::zz_horde_tick::spawns::wave_special(survival, horde);
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think"
        )))]
        survival.call("_send_special", std::slice::from_ref(&horde.to_variant()));
        let owed = whole(survival, "_specials_owed");
        let next = time + (40.0 / ((owed + 1) as f64).max(1.0)).max(4.0);
        survival.set("_next_special", &next.to_variant());
    }
    let brutes = whole(survival, "_brutes_owed");
    if brutes > 0 {
        let total = whole(survival, "_brutes_this_wave");
        if progress >= 1.0 / 3.0 * (total - brutes + 1) as f64 {
            #[cfg(all(
                feature = "zombie",
                feature = "figure",
                feature = "present",
                feature = "survivors",
                feature = "threat",
                feature = "brain",
                feature = "crowd",
                feature = "npc_director",
                feature = "npc_ai_think"
            ))]
            let made = crate::zz_horde_tick::spawns::brute(horde, "wave").is_some();
            #[cfg(not(all(
                feature = "zombie",
                feature = "figure",
                feature = "present",
                feature = "survivors",
                feature = "threat",
                feature = "brain",
                feature = "crowd",
                feature = "npc_director",
                feature = "npc_ai_think"
            )))]
            let made = !horde
                .call(
                    "spawn_brute",
                    vslice![Vector3::INF, StringName::from("wave")],
                )
                .is_nil();
            if made {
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
    pub(crate) fn infection_tick(mut infection: Obj, delta: f64) {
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
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "npc_ai_think",
            feature = "volumes"
        ))]
        infection::strike(&mut infection);
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "npc_ai_think",
            feature = "volumes"
        )))]
        infection.call("_strike", &[]);
    }

    /// `ZzSurvival.tick`.
    #[func]
    pub(crate) fn survival_tick(mut survival: Obj, delta: f64) {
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
        let mut alive = zz_asks::wave_alive(&horde);
        if whole(&waves, "style") == ROUNDS
            && whole(&waves, "stage") == HORDE
            && zz_asks::wave_brutes(&horde) > 0
        {
            alive = alive.max(whole(&waves, "straggler_count") + 1);
        }
        let n = zz_asks::team(&game);
        director_waves::tick(&waves, delta, alive, n);
        if whole(&waves, "stage") != HORDE {
            return;
        }
        if whole(&waves, "style") == ROUNDS {
            release(&mut survival, &mut game, &mut horde, &mut waves);
        } else {
            let strength = director_waves::strength(&waves);
            horde.set("intensity", &strength.to_variant());
        }
    }
}
