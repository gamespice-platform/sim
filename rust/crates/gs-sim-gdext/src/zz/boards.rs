//! A blow changes the boards immediately. Rebuild the crowd's obstacles
//! on a break and send fractional damage only at the wire's sixteenth marks.
use crate::{
    game_frame::{num, obj},
    gs_npc_ai::npc,
    stock::Stock,
    zombie::GSSimZombieBrains,
    zz_asks::{dict, now, npc_id},
    zz_tick::{GSSimZzTick, Obj, as_obj, rows},
};
use godot::classes::{CollisionShape3D, MeshInstance3D};
use godot::prelude::*;

mod mend;
pub(crate) use mend::repair;

static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &[
        "bash",
        "barricade_centre",
        "barricade_in_way",
        "set_barricades",
        "melee",
        "arms_of",
        "entity_id_for",
    ],
);
static GAME: Stock = Stock::new(
    "zz_game.gd",
    &["bash_barricade", "_tell_horde_barricades", "zombie_hit"],
);
static MAP: Stock = Stock::new("zz_map.gd", &["set_barricade", "barricade_bounds"]);

fn entry(of: &Obj, field: &str, id: &GString) -> Option<VarDictionary> {
    dict(of, field).get(&id.to_variant())?.try_to().ok()
}

fn material(map: &Obj) -> Option<Obj> {
    let mut script = map.get_script();
    while let Some(s) = script {
        if let Some(class) = s
            .get_script_constant_map()
            .get("ZzMaterials")
            .and_then(|v| as_obj(&v))
        {
            return Some(class);
        }
        script = s.get_base_script();
    }
    None
}

pub(crate) fn apply(game: &mut Obj, id: GString, fraction: f64, intact: bool) {
    static APPLY: Stock = Stock::new("zz_game.gd", &["apply_barricade"]);
    if !APPLY.extends(game) || APPLY.own(game) != 0 {
        game.call("apply_barricade", vslice![id, fraction, intact]);
        return;
    }
    let Some(mut row) = entry(game, "barricades", &id).filter(|row| !row.is_empty()) else {
        return;
    };
    let health = crate::game_frame::float(&row.at("max")) * fraction;
    row.set("health", health);
    row.set("intact", intact);
    if let Some(mut map) = obj(game, "map") {
        show(&mut map, &id, intact, fraction);
    }
}

fn show(map: &mut Obj, id: &GString, intact: bool, fraction: f64) {
    if MAP.own(map) & 1 != 0 {
        map.call("set_barricade", vslice![*id, intact, fraction]);
        return;
    }
    let Some(mut row) = entry(map, "_barricades", id) else {
        return;
    };
    let was = row.at("intact").booleanize();
    row.set("intact", intact);
    row.set("fraction", fraction);
    if was && !intact {
        let bounds = row.at("bounds").to::<Aabb>();
        let span = bounds
            .size
            .x
            .max(bounds.size.y)
            .max(bounds.size.z)
            .clamp(0.5, 3.);
        map.emit_signal("wood_broke", vslice![bounds.center(), span]);
    }
    if was != intact {
        for value in rows(&row.at("shapes")) {
            if let Ok(mut shape) = value.try_to::<Gd<CollisionShape3D>>()
                && shape.is_instance_valid()
            {
                shape.set_deferred("disabled", &(!intact).to_variant());
            }
        }
    }
    let shade = 0.3 + 0.7 * fraction.clamp(0., 1.);
    let step = ((shade / 0.233).round() * 0.233) as f32;
    let drawn = rows(&row.at("drawn"));
    if drawn.is_empty() {
        return;
    }
    let Some(mut materials) = material(map) else {
        return;
    };
    for value in drawn {
        let Ok(mut mesh) = value.try_to::<Gd<MeshInstance3D>>() else {
            continue;
        };
        if !mesh.is_instance_valid() {
            continue;
        }
        mesh.set_visible(intact);
        let tint = mesh
            .get_meta_ex("zz_tint")
            .default(&Color::WHITE.to_variant())
            .done()
            .to::<Color>();
        let id = mesh
            .get_meta_ex("zz_mat")
            .default(&"wood".to_variant())
            .done()
            .stringify();
        let color = Color::from_rgb(tint.r * step, tint.g * step, tint.b * step);
        let made = materials.call("material", vslice![id, color, "barricade"]);
        mesh.set("material_override", &made);
    }
}

fn refresh(horde: &mut Obj) -> Option<Gd<GSSimZombieBrains>> {
    let mut brains = horde
        .get("brains_native")
        .try_to::<Gd<GSSimZombieBrains>>()
        .ok()?;
    let config = obj(horde, "config")?;
    let reach = num(&config, "bash_reach");
    if num(horde, "_barricades_reach") != reach {
        if brains
            .bind_mut()
            .feed_barricades(horde.get("barricades").to(), 4., reach)
        {
            horde.set("_barricades_reach", &reach.to_variant());
        }
    }
    Some(brains)
}

pub(super) fn blocked(horde: &mut Obj, at: Vector3, wish: Vector3) -> bool {
    if HORDE.own(horde) & 4 != 0 {
        return !horde
            .call("barricade_in_way", vslice![at, wish])
            .stringify()
            .is_empty();
    }
    refresh(horde).is_some_and(|brains| brains.bind().barred(at, wish).is_some())
}

pub(super) fn centre(horde: &mut Obj, id: &GString) -> Vector3 {
    if HORDE.own(horde) & 2 != 0 {
        return horde.call("barricade_centre", vslice![*id]).to();
    }
    entry(horde, "barricades", id).map_or(Vector3::INF, |row| row.at("centre").to())
}

fn tell(game: &mut Obj) {
    if GAME.own(game) & 2 != 0 {
        game.call("_tell_horde_barricades", &[]);
        return;
    }
    let (Some(mut horde), Some(mut map)) = (obj(game, "horde"), obj(game, "map")) else {
        return;
    };
    let mut standing = VarDictionary::new();
    for (id, raw) in dict(game, "barricades").iter_shared() {
        let row = crate::any_dict::element(&raw);
        if !row.at("intact").booleanize() {
            continue;
        }
        let bounds = if MAP.own(&map) & 2 != 0 {
            map.call("barricade_bounds", vslice![id]).to()
        } else {
            entry(&map, "_barricades", &id.stringify())
                .map_or(Aabb::default(), |board| board.at("bounds").to())
        };
        standing.set(&id, bounds);
    }
    if HORDE.own(&horde) & 8 != 0 {
        horde.call("set_barricades", vslice![standing]);
        return;
    }
    let mut boards = horde.get("barricades").to::<VarDictionary>();
    boards.clear();
    for (id, raw) in standing.iter_shared() {
        let bounds = raw.to::<Aabb>();
        boards.set(&id, &vdict! {"bounds"=>bounds,"centre"=>bounds.center()});
    }
    horde.set("_barricades_reach", &(-1.0f64).to_variant());
    refresh(&mut horde);
}

fn hit(game: &mut Obj, id: &GString, amount: f64) {
    if GAME.own(game) & 1 != 0 {
        game.call("bash_barricade", vslice![*id, amount]);
        return;
    }
    let Some(mut board) = entry(game, "barricades", id) else {
        return;
    };
    if !board.at("intact").booleanize() || amount <= 0. {
        return;
    }
    let max = board.at("max").to::<f64>();
    let before = board.at("health").to::<f64>();
    let health = (before - amount).max(0.);
    board.set("health", health);
    board.set("torn_at", now(game));
    let intact = health > 0.;
    if intact && (before / max * 16.).floor() == (health / max * 16.).floor() {
        return;
    }
    let fraction = if intact { health / max } else { 0. };
    board.set("intact", intact);
    if let Some(mut map) = obj(game, "map") {
        show(&mut map, id, intact, fraction);
    }
    if !intact {
        tell(game);
    }
    game.emit_signal("barricade_changed", vslice![*id, fraction, intact]);
    if !intact {
        game.emit_signal(
            "notice",
            vslice![format!("They are through {}!", board.at("label"))],
        );
    }
}

pub(super) fn bash(horde: &mut Obj, id: &GString, npc: &Obj, delta: f64) {
    if HORDE.own(horde) & 1 != 0 {
        horde.call("bash", vslice![*id, *npc, delta]);
        return;
    }
    if !npc::is_alive(npc) {
        return;
    }
    let (Some(mut game), Some(config), Some(def)) =
        (obj(horde, "game"), obj(horde, "config"), obj(npc, "def"))
    else {
        return;
    };
    #[cfg(all(
        feature = "npc_director",
        feature = "npc_ai_think",
        feature = "volumes"
    ))]
    let arms = crate::zz_horde_tick::birth::arms(horde, npc, &def);
    #[cfg(not(all(
        feature = "npc_director",
        feature = "npc_ai_think",
        feature = "volumes"
    )))]
    let arms = horde.call("arms_of", vslice![npc]).to::<f64>();
    hit(&mut game, id, num(&config, "barricade_bash") * arms * delta);
}

pub(super) fn melee(horde: &mut Obj, npc: &Obj, victim: &StringName, amount: f64) {
    if HORDE.own(horde) & 16 != 0 {
        horde.call("melee", vslice![*npc, *victim, amount]);
        return;
    }
    if !npc::is_alive(npc) {
        return;
    }
    let Some(mut game) = obj(horde, "game") else {
        return;
    };
    let entity = npc_id(&game, horde, npc);
    let scale = obj(npc, "node").map_or(1., |body| {
        static BODY: Stock = Stock::new("zz_zombie_body.gd", &["limb_attack_scale"]);
        if !BODY.extends(&body) {
            return 1.;
        }
        #[cfg(feature = "motor")]
        return crate::horde_bodies::limb_scale(&body, true);
        #[cfg(not(feature = "motor"))]
        body.clone().call("limb_attack_scale", &[]).to()
    });
    if GAME.own(&game) & 4 != 0 {
        game.call("zombie_hit", vslice![*npc, entity, *victim, amount * scale]);
    } else {
        super::hazards::hits::strike(
            &mut game,
            Some(npc.clone()),
            entity,
            &victim.to_variant(),
            amount * scale,
            false,
        );
    }
}

pub(super) fn clear(game: &mut Obj, from: Vector3, to: Vector3) -> bool {
    #[cfg(feature = "seek")]
    if let Some(ray) = super::bots::wall_ray(game) {
        thread_local! {static QUERY:std::cell::RefCell<crate::sight::SightQuery>=Default::default();}
        let conf = ray.bind().conf();
        return QUERY.with(|query| conf.clear_to(&mut query.borrow_mut(), from, to));
    }
    crate::zz_asks::clear(game, from, to)
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn bash_barricade(mut game: Obj, id: GString, amount: f64) {
        let _entered = crate::stock::entered(&game, "bash_barricade");
        hit(&mut game, &id, amount)
    }
    #[func]
    fn show_barricade(mut map: Obj, id: GString, intact: bool, fraction: f64) {
        let _entered = crate::stock::entered(&map, "set_barricade");
        show(&mut map, &id, intact, fraction)
    }
    #[func]
    fn tell_barricades(mut game: Obj) {
        let _entered = crate::stock::entered(&game, "_tell_horde_barricades");
        tell(&mut game)
    }
    #[func]
    fn bash(mut horde: Obj, id: GString, npc: Obj, delta: f64) {
        let _entered = crate::stock::entered(&horde, "bash");
        bash(&mut horde, &id, &npc, delta)
    }
    #[func]
    fn melee(mut horde: Obj, npc: Obj, victim: StringName, amount: f64) {
        let _entered = crate::stock::entered(&horde, "melee");
        melee(&mut horde, &npc, &victim, amount)
    }
}
