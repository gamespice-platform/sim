//! Team search uses its own graph filter. Restore the horde's filter
//! before returning to a bot that may immediately ask another question.
use crate::any_dict::AnySet as _;
use super::{BEHAVIOURS, FAR, GSSimZzBots};
use crate::{
    game_frame::obj,
    stock::Stock,
    zz_asks::{self, dict},
    zz_tick::{Obj, flag, int, rows},
};
use godot::prelude::*;

static BOTS: Stock = Stock::new(
    "zz_bots.gd",
    &[
        "_nav_ready",
        "_route",
        "_barricade_box",
        "_log_behaviour",
        "_nudge",
        "_relocate",
        "_log_idle",
        "_spawn_post",
    ],
);
static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &["nav_blocks_play", "infected_left", "nearest_zombie"],
);
static NAV: Stock = Stock::new("gs_npc_nav_graph.gd", &["is_ready"]);
static ZZ: Stock = Stock::new("zz_nav_graph.gd", &[]);
static NOTES: Stock = Stock::new("zz_nav_notes.gd", &["is_ready", "hold_for"]);
static PERSONA: Stock = Stock::new("gs_bot_persona.gd", &["pick"]);
static MAP: Stock = Stock::new("zz_map.gd", &["barricade_bounds"]);
static GAME: Stock = Stock::new("zz_game.gd", &["barricade_to_mend"]);

fn graph(owner: &Obj) -> Option<Obj> {
    let horde = obj(owner, "game").and_then(|game| obj(&game, "horde"))?;
    obj(&horde, "spawner").and_then(|s| obj(&s, "nav"))
}

pub(in crate::zz) fn ready(owner: &mut Obj) -> bool {
    if BOTS.own(owner) & 1 != 0 {
        return owner.call("_nav_ready", &[]).booleanize();
    }
    let Some(mut horde) = obj(owner, "game").and_then(|game| obj(&game, "horde")) else {
        return false;
    };
    let blocked = if HORDE.own(&horde) & 1 != 0 {
        horde.call("nav_blocks_play", &[]).booleanize()
    } else {
        flag(&horde, "_map_nav_pending")
    };
    if blocked {
        return false;
    }
    let Some(mut nav) = graph(owner) else {
        return false;
    };
    if !NAV.extends(&nav) || NAV.own(&nav) != 0 {
        return nav.call("is_ready", &[]).booleanize();
    }
    obj(&nav, "data").is_some() && !dict(&nav, "_adjacency").is_empty()
}

pub(in crate::zz) fn route(
    owner: &mut Obj,
    from: Vector3,
    to: Vector3,
    partial: bool,
    horizon: i64,
) -> (PackedVector3Array, bool) {
    if BOTS.own(owner) & 2 != 0 {
        let answers = rows(&owner.call("_route", vslice![from, to, partial, horizon]));
        return (
            answers
                .first()
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default(),
            answers.get(1).is_some_and(|v| v.booleanize()),
        );
    }
    let Some(mut nav) = graph(owner) else {
        return (PackedVector3Array::new(), false);
    };
    let original = nav.get("filter");
    if ZZ.extends(&nav) {
        let filter = nav.get("bot_filter");
        nav.set("filter", &filter);
    }
    #[cfg(all(feature = "navbuild", feature = "npc_ai_think"))]
    let path = crate::gs_npc::search::single(&mut nav, from, to, 2.5, partial, true, horizon);
    #[cfg(not(all(feature = "navbuild", feature = "npc_ai_think")))]
    let path: Option<PackedVector3Array> = None;
    let path = path.unwrap_or_else(|| {
        nav.call(
            "find_smooth_path",
            vslice![from, to, 2.5f64, partial, horizon],
        )
        .to()
    });
    let short = flag(&nav, "last_partial");
    nav.set("filter", &original);
    (path, short)
}

pub(super) fn nearest(horde: &mut Obj, at: Vector3) -> Variant {
    if HORDE.own(horde) & 4 != 0 {
        return horde.call("nearest_zombie", vslice![at]);
    }
    let Ok(table) = horde
        .get("tables")
        .try_to::<Gd<crate::zz::horde::GSSimZzHorde>>()
    else {
        return Variant::nil();
    };
    let found = table.bind().nearest_zombie(horde.clone(), at);
    found.to_variant()
}

pub(super) fn remaining(horde: &mut Obj) -> i64 {
    if HORDE.own(horde) & 2 != 0 {
        return horde.call("infected_left", &[]).to();
    }
    zz_asks::infected_left(horde)
}

pub(super) fn pick(persona: &mut Obj, roll: f64, last: &StringName) -> StringName {
    if !PERSONA.extends(persona) || PERSONA.own(persona) != 0 {
        return persona.call("pick", vslice![roll, *last]).to();
    }
    let mix = dict(persona, "mix");
    let mut weights = BEHAVIOURS.map(|name| {
        mix.get(&StringName::from(name).to_variant())
            .map_or(0., |v| crate::game_frame::float(&v))
    });
    let mut total = weights.iter().sum::<f64>();
    if total <= 0. {
        weights.fill(1.);
        total = weights.len() as f64;
    }
    if let Some(index) = BEHAVIOURS.iter().position(|name| last.to_string() == *name)
        && total - weights[index] > 0.
    {
        total -= weights[index];
        weights[index] = 0.;
    }
    let mut point = roll.clamp(0., 0.999999) * total;
    for (name, weight) in BEHAVIOURS.into_iter().zip(weights) {
        point -= weight;
        if point < 0. {
            return StringName::from(name);
        }
    }
    StringName::from("scout")
}

pub(super) fn log_idle(owner: &mut Obj, with: &[Variant]) {
    if BOTS.own(owner) & 64 != 0 {
        owner.call("_log_idle", with);
    }
}

pub(super) fn log(owner: &mut Obj, with: &[Variant]) {
    if BOTS.own(owner) & 8 != 0 {
        owner.call("_log_behaviour", with);
    }
}

pub(super) fn hold(notes: &mut Obj, seat: i64) -> Vector3 {
    if NOTES.own(notes) != 0 {
        return if notes.call("is_ready", &[]).booleanize() {
            notes.call("hold_for", vslice![seat]).to()
        } else {
            FAR
        };
    }
    if int(notes, "state") != 3 {
        return FAR;
    }
    let chokes = rows(&notes.get("chokes"));
    if chokes.is_empty() {
        return FAR;
    }
    let mut i = seat % chokes.len() as i64;
    let lap = seat / chokes.len() as i64;
    for _ in 0..=chokes.len() {
        let Some(row) = chokes.get(i as usize).map(crate::any_dict::element) else {
            return FAR;
        };
        if row.at("overrun").booleanize() {
            i = row.at("fallback").to();
            continue;
        }
        let mut at = row.at("hold").to::<Vector3>();
        if at == FAR || lap == 0 {
            return at;
        }
        let angle = lap as f64 * 2.39996;
        let mut off = Vector3::new(angle.cos() as f32, 0., angle.sin() as f32) * 1.4;
        let mut toward = row.at("at").to::<Vector3>() - at;
        toward.y = 0.;
        if toward.length() > 0.1 && off.dot(toward) < 0. {
            let n = toward.normalized();
            off -= n * (2. * off.dot(n));
        }
        at += off;
        return at;
    }
    FAR
}

pub(super) fn post(owner: &mut Obj, seat: i64) -> Vector3 {
    if !BOTS.extends(owner) || BOTS.own(owner) & 128 != 0 {
        return owner.call("_spawn_post", vslice![seat]).to();
    }
    let Some(mut map) = obj(owner, "game").and_then(|game| obj(&game, "map")) else {
        return Vector3::INF;
    };
    let mut kept = dict(owner, "_spawn_posts");
    let key = varray![map.instance_id().to_i64(), seat];
    if let Some(at) = kept.get(&key) {
        return at.to();
    }
    let (at, _) = zz_asks::starts::start(&mut map, &GString::from("survivors"), seat);
    kept.set(&key, at);
    at
}

pub(super) fn bounds(owner: &mut Obj, game: &Obj, id: &str) -> Aabb {
    if BOTS.own(owner) & 4 != 0 {
        return owner.call("_barricade_box", vslice![id]).to();
    }
    let Some(mut map) = obj(game, "map") else {
        return Aabb::default();
    };
    if MAP.own(&map) != 0 {
        return map.call("barricade_bounds", vslice![id]).to();
    }
    dict(&map, "_barricades")
        .get(&id.to_variant())
        .map(|v| crate::any_dict::element(&v))
        .and_then(|row| row.get("bounds"))
        .map_or(Aabb::default(), |v| v.to())
}

pub(super) fn mend(game: &mut Obj, who: &Obj, eye: Vector3) -> i64 {
    if GAME.own(game) != 0 {
        return game.call("barricade_to_mend", vslice![*who]).to();
    }
    let (Some(map), Some(config)) = (obj(game, "map"), obj(game, "config")) else {
        return -1;
    };
    let list = dict(game, "map_doc")
        .get(&"barricades".to_variant())
        .and_then(|v| v.try_to().ok())
        .unwrap_or_else(crate::any_dict::no_array);
    crate::zz_onlookers::GSSimZzOnlookers::to_mend(
        list,
        dict(game, "barricades"),
        dict(&map, "_barricades"),
        eye,
        crate::game_frame::num(&config, "use_reach") + 0.6,
    )
}

pub(in crate::zz) fn escape(
    owner: &mut Obj,
    who: &Obj,
    direction: Vector3,
    yaw: f64,
    relocate: bool,
) -> bool {
    let method = if relocate { "_relocate" } else { "_nudge" };
    if BOTS.own(owner) & (if relocate { 32 } else { 16 }) != 0 {
        return owner
            .call(method, vslice![*who, direction, yaw])
            .booleanize();
    }
    #[cfg(all(
        feature = "npc_director",
        feature = "npc_ai_think",
        feature = "volumes",
        feature = "spawn"
    ))]
    if let Ok(body) = who.clone().try_cast::<godot::classes::CharacterBody3D>() {
        let moved = if relocate {
            crate::zz_horde_tick::watch::relocate(body.clone(), direction, false)
                || crate::zz_horde_tick::watch::relocate(body.clone(), direction, true)
        } else {
            crate::zz_horde_tick::watch::nudge(body.clone(), direction)
        };
        if moved {
            crate::zz::volume_contacts::warp_player(
                &mut who.clone(),
                body.get_global_position(),
                yaw,
            );
        }
        return moved;
    }
    false
}

#[godot_api(secondary)]
impl GSSimZzBots {
    #[func]
    fn spawn_post(mut owner: Obj, seat: i64) -> Vector3 {
        let _entered = crate::stock::entered(&owner, "_spawn_post");
        post(&mut owner, seat)
    }
    #[func]
    fn escape(mut owner: Obj, who: Obj, direction: Vector3, yaw: f64, relocate: bool) -> bool {
        let hook = if relocate { "_relocate" } else { "_nudge" };
        let _entered = crate::stock::entered(&owner, hook);
        escape(&mut owner, &who, direction, yaw, relocate)
    }
    #[func]
    fn nav_ready(mut owner: Obj) -> bool {
        let _entered = crate::stock::entered(&owner, "_nav_ready");
        ready(&mut owner)
    }
    #[func]
    fn route(mut owner: Obj, from: Vector3, to: Vector3, partial: bool, horizon: i64) -> VarArray {
        let _entered = crate::stock::entered(&owner, "_route");
        let (path, short) = route(&mut owner, from, to, partial, horizon);
        varray![&path, short]
    }
}
