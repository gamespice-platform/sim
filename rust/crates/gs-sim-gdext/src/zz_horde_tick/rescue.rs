//! A stuck body can re-path, move to another reachable origin or leave.
//! Preserve the horde's random draw order and return removed wave slots.
use super::{GSSimZzHordeTick, Obj, ground, int, npc, num, obj};
use crate::{
    gs_npc::events,
    stock::Stock,
    zz::{deaths, volume_contacts},
    zz_tick::flag,
};
use godot::classes::{CharacterBody3D, RandomNumberGenerator};
use godot::prelude::*;

static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &[
        "_rescue_if_stuck",
        "_mark_stall",
        "_nudge_sideways",
        "survivor_position",
        "warp",
    ],
);
static BODY: Stock = Stock::new("zz_zombie_body.gd", &[]);
static NAV: Stock = Stock::new("gs_npc_nav_graph.gd", &[]);
static PATH: Stock = Stock::new("gs_npc_path.gd", &["current", "clear"]);

fn mark(horde: &mut Obj, npc: &Obj) {
    if HORDE.own(horde) & 2 != 0 {
        horde.call("_mark_stall", vslice![*npc]);
        return;
    }
    horde.set("_last_edge", &"-".to_variant());
    let Some(mut graph) = obj(horde, "spawner")
        .and_then(|s| obj(&s, "nav"))
        .filter(|g| NAV.extends(g))
    else {
        return;
    };
    let Some(config) = obj(horde, "config") else {
        return;
    };
    let path = obj(npc, "brain").and_then(|b| obj(&b, "path"));
    let next = path.map_or(Vector3::INF, |mut path| {
        if PATH.own(&path) & 1 != 0 {
            return path.call("current", vslice![Vector3::INF]).to();
        }
        path.get("points")
            .to::<PackedVector3Array>()
            .get(int(&path, "index") as usize)
            .unwrap_or(Vector3::INF)
    });
    let now = num(horde, "_time");
    let until = now + num(&config, "stuck_bad_edge_seconds");
    #[cfg(feature = "navbuild")]
    let (here, there) =
        crate::gs_npc::search::penalty::stall(&mut graph, now, until, npc::position(npc), next);
    #[cfg(not(feature = "navbuild"))]
    let (here, there) = {
        graph.call("expire_bad", vslice![now]);
        let here = graph
            .call("mark_bad", vslice![npc::position(npc), until])
            .to::<i64>();
        let there = if next == Vector3::INF {
            -1
        } else {
            graph.call("mark_bad", vslice![next, until]).to()
        };
        (here, there)
    };
    let stuck_marked = (int(horde, "stuck_marked") + i64::from(here >= 0) + i64::from(there >= 0)).to_variant();
    horde.set(
        "stuck_marked",
        &stuck_marked,
    );
    horde.set("_last_edge", &format!("{here}>{there}").to_variant());
}

fn force(npc: &Obj, id: &StringName, repath: bool) {
    let Some(mut brain) = obj(npc, "brain") else {
        return;
    };
    if repath && let Some(mut path) = obj(&brain, "path") {
        if PATH.own(&path) & 2 != 0 {
            path.call("clear", &[]);
        } else {
            path.set("points", &PackedVector3Array::new().to_variant());
            path.set("index", &0i64.to_variant());
        }
    }
    if !deaths::forced(&mut brain, id) {
        brain.call("force_target", vslice![*id]);
    }
}

fn sideways(horde: &mut Obj, body: &mut Gd<CharacterBody3D>, id: &StringName) -> bool {
    let target = if HORDE.own(horde) & 8 != 0 {
        horde.call("survivor_position", vslice![*id]).to()
    } else {
        ground::survivors(horde)
            .into_iter()
            .find(|(who, _)| who == id)
            .map_or(Vector3::INF, |(_, at)| at)
    };
    if HORDE.own(horde) & 4 != 0 {
        return horde
            .call("_nudge_sideways", vslice![*body, target])
            .booleanize();
    }
    let mut heading = target - body.get_global_position();
    heading.y = 0.;
    if !heading.is_finite() || heading.length() < 0.1 {
        return false;
    }
    let Ok(mut rng) = horde.get("_rng").try_to::<Gd<RandomNumberGenerator>>() else {
        return false;
    };
    let mut side = heading.normalized().cross(Vector3::UP) * 0.5;
    if rng.randf() < 0.5 {
        side = -side;
    }
    let from = body.get_global_transform();
    for step in [side, -side] {
        if !body.test_move(from, step) {
            body.set_global_position(from.origin + step);
            return true;
        }
    }
    false
}

fn forget(horde: &Obj, npc: &Obj) {
    if let Ok(mut stuck) = horde
        .get("stuck")
        .try_to::<Gd<crate::zz_stuck::GSSimStuckRescue>>()
    {
        stuck.bind_mut().forget(int(npc, "instance_id"));
    }
}

pub(super) fn apply(horde: &mut Obj, npc: &Obj, act: VarArray) {
    if HORDE.own(horde) & 1 != 0 {
        horde.call("_rescue_if_stuck", vslice![*npc, act]);
        return;
    }
    if act.len() < 3 {
        return;
    }
    let Some(mut body) = obj(npc, "node")
        .filter(|b| BODY.extends(b))
        .and_then(|b| b.try_cast::<CharacterBody3D>().ok())
    else {
        return;
    };
    if flag(&body.clone().upcast(), "at_prop") {
        forget(horde, npc);
        return;
    }
    let action = act.at(0).to::<i64>();
    let target = act.at(2).to::<StringName>();
    if matches!(action, 1 | 2) {
        mark(horde, npc);
    }
    match action {
        1 => {
            force(npc, &target, true);
            if sideways(horde, &mut body, &target) {
                let stuck_nudges = (int(horde, "stuck_nudges") + 1).to_variant();
                horde.set(
                    "stuck_nudges",
                    &stuck_nudges,
                );
            }
            let now = num(horde, "_time");
            let last = num(horde, "stuck_log_at");
            let gap = obj(horde, "config").map_or(0., |cfg| num(&cfg, "stuck_log_interval"));
            if last < 0. || now < last || now - last >= gap {
                horde.set("stuck_log_at", &now.to_variant());
                horde.set("stuck_log_skipped", &0i64.to_variant());
            } else {
                let stuck_log_skipped = (int(horde, "stuck_log_skipped") + 1).to_variant();
                horde.set(
                    "stuck_log_skipped",
                    &stuck_log_skipped,
                );
            }
        }
        3 => {
            if npc.get("owner_id").stringify() == "wave" {
                let refused_wave = (int(horde, "refused_wave") + 1).to_variant();
                horde.set(
                    "refused_wave",
                    &refused_wave,
                );
            }
            forget(horde, npc);
            if let Some(mut spawner) = obj(horde, "spawner") {
                events::remove(
                    &mut spawner,
                    int(npc, "instance_id"),
                    StringName::from("cleanup"),
                );
            }
        }
        _ => {
            let mut at = ground::point(horde, 14., 45., false, &StringName::default());
            if at == Vector3::INF {
                at = ground::origin(horde);
            }
            if at == Vector3::INF {
                return;
            }
            let Ok(mut rng) = horde.get("_rng").try_to::<Gd<RandomNumberGenerator>>() else {
                return;
            };
            let yaw = f64::from(rng.randf_range(0., 360.));
            if HORDE.own(horde) & 16 != 0 {
                horde.call("warp", vslice![*npc, at, yaw]);
            } else if !flag(&body.clone().upcast(), "anchored") {
                volume_contacts::warp_npc(npc, body.upcast(), at, yaw);
            }
            force(npc, &target, false);
        }
    }
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn rescue_stuck(mut horde: Obj, npc: Obj, act: VarArray) {
        let _entered = crate::stock::entered(&horde, "_rescue_if_stuck");
        apply(&mut horde, &npc, act)
    }
}
