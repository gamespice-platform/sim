//! Release the map's own commons at wave start, recall wanderers at dawn,
//! and give overtime stragglers to the same cull as an ordinary watch pass.
use super::{GSSimZzHordeTick, Obj, dict, ground, int, npc, num, obj};
use crate::{
    gs_npc::events,
    stock::Stock,
    zz_tick::{as_obj, rows},
};
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &[
        "send_map_commons",
        "clear_wave_stragglers",
        "dawn",
        "start_pacing",
        "start_waves",
        "stop_pacing",
    ],
);
static SPAWNER: Stock = Stock::new("gs_npc_spawner.gd", &["npcs_of", "all_npcs"]);

fn members(spawner: &mut Obj, owner: &str) -> Vec<Obj> {
    if SPAWNER.own(spawner) & 1 != 0 {
        return rows(&spawner.call("npcs_of", vslice![StringName::from(owner)]))
            .iter()
            .filter_map(as_obj)
            .collect();
    }
    let ids = dict(spawner, "_by_owner")
        .get(&StringName::from(owner).to_variant())
        .unwrap_or_default();
    let all = dict(spawner, "_npcs");
    rows(&ids)
        .iter()
        .filter_map(|id| all.get(id).and_then(|v| as_obj(&v)))
        .collect()
}

fn target(team: &[(StringName, Vector3)], rng: &mut Gd<RandomNumberGenerator>, npc: &Obj) -> bool {
    let Some(mut brain) = obj(npc, "brain") else {
        return false;
    };
    if team.is_empty() {
        return false;
    }
    let id = &team[rng.randi_range(0, team.len() as i32 - 1) as usize].0;
    if !crate::zz::deaths::forced(&mut brain, id) {
        brain.call("force_target", vslice![*id]);
    }
    true
}

pub(crate) fn send(horde: &mut Obj) -> i64 {
    if HORDE.own(horde) & 1 != 0 {
        return horde.call("send_map_commons", &[]).to();
    }
    let team = ground::survivors(horde);
    if team.is_empty() {
        return 0;
    }
    let Some(mut spawner) = obj(horde, "spawner") else {
        return 0;
    };
    let Ok(mut rng) = horde.get("_rng").try_to::<Gd<RandomNumberGenerator>>() else {
        return 0;
    };
    members(&mut spawner, "map")
        .iter()
        .filter(|npc| {
            npc::is_alive(npc)
                && obj(npc, "def").is_some_and(|def| def.get("id").stringify() == "common")
                && target(&team, &mut rng, npc)
        })
        .count() as i64
}

fn distance(npc: &Obj, team: &[(StringName, Vector3)]) -> f64 {
    let at = npc::position(npc);
    team.iter()
        .map(|(_, point)| f64::from(at.distance_to(*point)))
        .fold(f64::INFINITY, f64::min)
}

pub(crate) fn dawn(horde: &mut Obj, far: f64) -> i64 {
    if HORDE.own(horde) & 4 != 0 {
        return horde.call("dawn", vslice![far]).to();
    }
    let Some(mut spawner) = obj(horde, "spawner") else {
        return 0;
    };
    let team = ground::survivors(horde);
    let all = if SPAWNER.own(&spawner) & 2 != 0 {
        rows(&spawner.call("all_npcs", &[]))
            .iter()
            .filter_map(as_obj)
            .collect()
    } else {
        npc::living(&spawner)
    };
    let mut removed = 0;
    for npc in all {
        if npc::is_alive(&npc)
            && npc.get("owner_id").stringify() != "map"
            && distance(&npc, &team) > far
        {
            events::remove(
                &mut spawner,
                int(&npc, "instance_id"),
                StringName::from("cleanup"),
            );
            removed += 1;
        }
    }
    removed
}

pub(crate) fn stragglers(horde: &mut Obj, far: f64) -> i64 {
    if HORDE.own(horde) & 2 != 0 {
        return horde.call("clear_wave_stragglers", vslice![far]).to();
    }
    let Some(mut spawner) = obj(horde, "spawner") else {
        return 0;
    };
    let team = ground::survivors(horde);
    let Ok(mut rng) = horde.get("_rng").try_to::<Gd<RandomNumberGenerator>>() else {
        return 0;
    };
    let mut lost = Vec::new();
    for npc in members(&mut spawner, "wave") {
        if !npc::is_alive(&npc) {
            continue;
        }
        if distance(&npc, &team) > far
            || obj(&npc, "def").is_some_and(|def| def.get("id").stringify() == "brute")
        {
            lost.push(npc);
        } else {
            target(&team, &mut rng, &npc);
        }
    }
    let Some(mut watch) = obj(horde, "wcull") else {
        return 0;
    };
    super::watch::tidy(&mut watch, &lost)
}

pub(crate) fn pace(horde: &mut Obj, active: bool, waves: bool, survival: bool) {
    let (bit, method) = if !active {
        (32, "stop_pacing")
    } else if waves {
        (16, "start_waves")
    } else {
        (8, "start_pacing")
    };
    if HORDE.own(horde) & bit != 0 {
        if bit == 8 {
            horde.call(method, vslice![survival]);
        } else {
            horde.call(method, &[]);
        }
        return;
    }
    horde.set("pacing", &active.to_variant());
    horde.set("waves_mode", &waves.to_variant());
    let mut director_on = false;
    if active {
        horde.set("survival", &survival.to_variant());
        let mut next = [f64::INFINITY; 3];
        if !waves
            && let (Some(config), Ok(mut rng)) = (
                obj(horde, "config"),
                horde.get("_rng").try_to::<Gd<RandomNumberGenerator>>(),
            )
        {
            let now = num(horde, "_time");
            let interval = |rng: &mut Gd<RandomNumberGenerator>, lo: &str, hi: &str| {
                f64::from(rng.randf_range(num(&config, lo) as f32, num(&config, hi) as f32))
            };
            next[0] = now
                + interval(&mut rng, "mob_interval_min", "mob_interval_max")
                    * if survival { 0.5 } else { 1. };
            next[1] = now + f64::from(rng.randf_range(8., 20.));
            if num(&config, "brute_interval_max") > 0. {
                next[2] = now
                    + interval(&mut rng, "brute_interval_min", "brute_interval_max")
                        * if survival { 0.6 } else { 1. };
            }
            director_on = config.get("director_enabled").booleanize();
        }
        for (key, time) in ["_next_mob", "_next_special", "_next_brute"]
            .into_iter()
            .zip(next)
        {
            horde.set(key, &time.to_variant());
        }
    }
    if let Some(mut director) = obj(horde, "director") {
        director.set("enabled", &director_on.to_variant());
    }
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn send_map_commons(mut horde: Obj) -> i64 {
        let _entered = crate::stock::entered(&horde, "send_map_commons");
        send(&mut horde)
    }
    #[func]
    fn stragglers(mut horde: Obj, far: f64) -> i64 {
        let _entered = crate::stock::entered(&horde, "clear_wave_stragglers");
        stragglers(&mut horde, far)
    }
    #[func]
    fn dawn(mut horde: Obj, far: f64) -> i64 {
        let _entered = crate::stock::entered(&horde, "dawn");
        dawn(&mut horde, far)
    }
    #[func]
    fn pacing(mut horde: Obj, active: bool, waves: bool, survival: bool) {
        let hook = match (active, waves) {
            (false, _) => "stop_pacing",
            (true, true) => "start_waves",
            (true, false) => "start_pacing",
        };
        let _entered = crate::stock::entered(&horde, hook);
        pace(&mut horde, active, waves, survival)
    }
}
