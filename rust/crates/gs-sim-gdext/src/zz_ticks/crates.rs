//! Server crate placement, bomb fuses, physics and loot replication.
use crate::any_dict::AnySet as _;
use super::{GSSimZzTicks, Obj, as_obj, flag, int, num, obj};
use crate::{
    zz::loot,
    zz_asks::{dict, now},
    zz_shot_hits::props,
};
use godot::classes::{
    Node3D, PhysicsMaterial, PhysicsRayQueryParameters3D, RandomNumberGenerator, RigidBody3D,
};
use godot::prelude::*;

fn ready(crates: &Obj) -> Option<Obj> {
    obj(crates, "_box").filter(|body_box| {
        body_box
            .clone()
            .try_cast::<Node3D>()
            .is_ok_and(|node| node.is_inside_tree())
    })
}

fn moving(crates: &mut Obj, game: &Obj, config: &Obj) -> Option<Obj> {
    if !flag(game, "authoritative")
        || !flag(config, "physics_crates")
        || dict(crates, "_toys").len() as i64 >= int(config, "crate_max_bodies")
    {
        return None;
    }
    if ready(crates).is_none() && !crates.call("_ensure", &[]).booleanize() {
        return None;
    }
    ready(crates)
}

fn add_body(
    crates: &Obj,
    config: &Obj,
    body_box: &mut Obj,
    id: i64,
    kind: &StringName,
    at: Vector3,
) -> Option<Obj> {
    GSSimZzTicks::box_rules(
        body_box.clone(),
        config.clone(),
        crates.get("_lost_modes").to(),
    );
    let mut catalogue = obj(body_box, "catalogue")?;
    let toy = StringName::from("crate");
    let mut def = catalogue
        .call("get_def", vslice![toy])
        .to::<VarDictionary>()
        .duplicate_deep();
    def.set("mass", num(config, "crate_mass").max(0.25));
    def.set(
        "size",
        match kind.to_string().as_str() {
            "bomb" => Vector3::ONE * 0.3,
            "ammo" => Vector3::new(0.73, 0.44, 0.3),
            _ => Vector3::new(0.55, 0.45, 0.55),
        },
    );
    let toy = as_obj(body_box.call("add_toy", vslice![toy, at, 0., def]))?;
    obj(&toy, "body")?.set("continuous_cd", &true.to_variant());
    dict(crates, "_toys").set(id, &toy);
    dict(crates, "_sent").set(id, true);
    Some(toy)
}

pub(crate) fn launch(
    crates: &mut Obj,
    at: Vector3,
    velocity: Vector3,
    kind: StringName,
    item: StringName,
    life: f64,
) -> i64 {
    let Some(game) = obj(crates, "game") else {
        return -1;
    };
    let (Some(config), Some(mut loot)) = (obj(&game, "config"), obj(&game, "loot")) else {
        return -1;
    };
    let is_box = kind == "box";
    if !flag(&game, "authoritative") || (is_box && !flag(&config, "boxes_enabled")) {
        return -1;
    }
    if is_box {
        loot::limit_boxes(&mut loot, &config);
    }
    let body_box = moving(crates, &game, &config);
    let mut floor = at;
    if body_box.is_none() {
        let hit = loot::ray(&game, at + Vector3::UP * 0.5, at + Vector3::DOWN * 50.);
        if hit.is_finite() {
            floor = hit;
        }
    }
    crates.set("_launching", &true.to_variant());
    let id = loot::add(&mut loot, kind.clone(), item, floor, -1., 0);
    crates.set("_launching", &false.to_variant());
    if life > 0.
        && let Some(row) = dict(&loot, "entries").get(id)
    {
        let until = now(&game) + life;
        row.to::<VarDictionary>().set("until", until);
        let next = num(&loot, "_next_end").min(until);
        loot.set("_next_end", &next.to_variant());
    }
    if let Some(mut body_box) = body_box
        && let Some(mut toy) = add_body(crates, &config, &mut body_box, id, &kind, floor)
        && let Some(mut body) = obj(&toy, "body").and_then(|v| v.try_cast::<RigidBody3D>().ok())
    {
        if kind == "bomb" {
            let mut mat = PhysicsMaterial::new_gd();
            let mut rng = crates.get("_rng").to::<Gd<RandomNumberGenerator>>();
            let low = num(&config, "crate_bomb_friction_min");
            let high = num(&config, "crate_bomb_friction_max").max(low);
            mat.set_friction(rng.randf_range(low as f32, high as f32));
            body.set_physics_material_override(&mat);
        }
        props::hit(
            &mut body_box,
            &mut toy,
            &body.to_variant(),
            body.get_global_position(),
            velocity,
            f64::from(velocity.length() * body.get_mass()),
        );
    }
    id
}

pub(crate) fn bomb(
    crates: &mut Obj,
    at: Vector3,
    velocity: Vector3,
    fuse: f64,
    radius: f64,
    damage: f64,
    owner: i64,
) -> i64 {
    if crate::zz_own::says_again(crates, &["bomb", "launch"]) {
        return crates
            .call("bomb", vslice![at, velocity, fuse, radius, damage, owner])
            .to();
    }
    let id = launch(
        crates,
        at,
        velocity,
        StringName::from("bomb"),
        StringName::default(),
        -1.,
    );
    if id >= 0
        && let Some(game) = obj(crates, "game")
    {
        dict(crates, "_bombs").set(
            id,
            &vdict! {"at_time"=>now(&game)+fuse,"radius"=>radius,"damage"=>damage,"owner"=>owner},
        );
    }
    id
}

fn bombs(crates: &Obj, game: &mut Obj) {
    let bombs = dict(crates, "_bombs");
    if bombs.is_empty() {
        return;
    }
    let time = now(game);
    let Some(mut loot) = obj(game, "loot") else {
        return;
    };
    for id in bombs.keys_array().iter_shared() {
        let Some(live) = bombs
            .get(&id)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        if super::real(&live.at("at_time")) > time {
            continue;
        }
        let spot = dict(&loot, "entries")
            .get(&id)
            .map_or(Vector3::INF, |e| e.to::<VarDictionary>().at("at").to());
        loot::remove(&mut loot, id.to(), StringName::default());
        crate::zz::hazards::explode(
            game,
            spot,
            super::real(&live.at("radius")),
            super::real(&live.at("damage")),
            live.at("owner").to(),
            StringName::from("box"),
            1.,
            false,
        );
    }
}

pub(super) fn tick(crates: &mut Obj, game: &mut Obj, delta: f64, epsilon: f64, lost: Vector2i) {
    bombs(crates, game);
    let toys = dict(crates, "_toys");
    if toys.is_empty() {
        return;
    }
    let (Some(mut body_box), Some(config), Some(loot)) =
        (ready(crates), obj(game, "config"), obj(game, "loot"))
    else {
        return;
    };
    GSSimZzTicks::box_rules(body_box.clone(), config.clone(), lost);
    if !obj(&body_box, "rules").is_some_and(|r| flag(&r, "enabled")) {
        return;
    }
    let Ok(walkers) = crates
        .get("_walkers")
        .try_to::<Gd<crate::zz_walkers::GSSimZzWalkers>>()
    else {
        return;
    };
    walkers
        .bind()
        .push_survivors(dict(game, "players"), body_box.clone());
    if flag(&config, "crate_zombie_push")
        && let Some(mut spawner) = obj(game, "horde").and_then(|h| obj(&h, "spawner"))
    {
        let npcs = if crate::zz_own::says_again(&spawner, &["all_npcs"]) {
            spawner.call("all_npcs", &[]).to()
        } else {
            crate::gs_npc_ai::npc::living(&spawner)
                .into_iter()
                .map(|npc| npc.to_variant())
                .collect::<VarArray>()
                .upcast_any_array()
        };
        walkers.bind().push_zombies(npcs, body_box.clone());
    }
    crate::toy_box::advance(&mut body_box, delta);
    let entries = dict(&loot, "entries");
    let sent = dict(crates, "_sent");
    let pending = crates.get("_pending").to::<VarDictionary>();
    walkers.bind().note_moved(
        toys.clone(),
        entries.clone(),
        sent.clone(),
        pending.clone(),
        epsilon,
    );
    let since = num(crates, "_since_sync") + delta;
    crates.set("_since_sync", &since.to_variant());
    if pending.is_empty() || since < 1. / num(&config, "crate_sync_hz").max(1.) {
        return;
    }
    crates.set("_since_sync", &0.0f64.to_variant());
    let batch = walkers
        .bind()
        .take_moved(toys, entries, crate::any_dict::read(sent), pending);
    if !batch.is_empty() {
        crates.emit_signal("moved_many", vslice![batch]);
    }
}

#[godot_api(secondary)]
impl GSSimZzTicks {
    #[func]
    fn crate_bomb(
        mut crates: Obj,
        at: Vector3,
        velocity: Vector3,
        fuse: f64,
        radius: f64,
        damage: f64,
        owner: i64,
    ) -> i64 {
        let _entered = crate::stock::entered(&crates, "bomb");
        bomb(&mut crates, at, velocity, fuse, radius, damage, owner)
    }

    #[func]
    fn launch_crate(
        mut crates: Obj,
        at: Vector3,
        velocity: Vector3,
        kind: StringName,
        item: StringName,
        life: f64,
    ) -> i64 {
        launch(&mut crates, at, velocity, kind, item, life)
    }

    #[func]
    fn crate_added(id: i64, kind: StringName, item: StringName, at: Vector3, mut crates: Obj) {
        if flag(&crates, "_launching") || item == "station" {
            return;
        }
        let Some(game) = obj(&crates, "game") else {
            return;
        };
        let Some(config) = obj(&game, "config") else {
            return;
        };
        if !config
            .get("crate_kinds")
            .stringify()
            .to_string()
            .split(',')
            .any(|name| name == kind.to_string())
        {
            return;
        }
        if let Some(mut body_box) = moving(&mut crates, &game, &config) {
            add_body(&crates, &config, &mut body_box, id, &kind, at);
        }
    }

    #[func]
    fn crate_removed(id: i64, _by: StringName, crates: Obj) {
        let toy = dict(&crates, "_toys").remove(id).and_then(as_obj);
        dict(&crates, "_sent").remove(id);
        dict(&crates, "_bombs").remove(id);
        if let (Some(toy), Some(mut body_box)) = (toy, ready(&crates)) {
            crate::toy_box::remove_toy(&mut body_box, &toy);
        }
    }

    #[func]
    fn crate_lost(toy: Obj, mut crates: Obj) {
        let id = props::crate_id(&mut crates, &toy);
        if id < 0 {
            return;
        }
        let (Some(game), Some(body_box)) = (obj(&crates, "game"), ready(&crates)) else {
            return;
        };
        let mut keep =
            int(&body_box, "lost_mode") == i64::from(crates.get("_lost_modes").to::<Vector2i>().y);
        if keep
            && !body_box
                .get("_native")
                .try_to::<Gd<crate::toy_box::GSSimToyBox>>()
                .is_ok_and(|native| native.bind().rested(toy.clone()))
        {
            let origin = toy.get("rest").to::<Transform3D>().origin;
            keep = loot::ray(
                &game,
                origin + Vector3::UP * 0.5,
                origin + Vector3::DOWN * 4.,
            )
            .is_finite();
        }
        if !keep && let Some(mut loot) = obj(&game, "loot") {
            loot::remove(&mut loot, id, StringName::default());
        }
    }

    #[func]
    fn settle_crates(crates: Obj) {
        let (Some(game), Some(mut body_box)) = (obj(&crates, "game"), ready(&crates)) else {
            return;
        };
        let Some(mut space) = body_box
            .clone()
            .cast::<Node3D>()
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state())
        else {
            return;
        };
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collision_mask(
            (crate::zz_asks::world_mask(&game)
                | int(&body_box, "loose_layer")
                | int(&body_box, "solid_layer")) as u32,
        );
        for mut toy in dict(&crates, "_toys")
            .values_array()
            .iter_shared()
            .filter_map(as_obj)
        {
            let Some(body) = obj(&toy, "body").and_then(|v| v.try_cast::<RigidBody3D>().ok())
            else {
                continue;
            };
            if !body.is_sleeping() {
                continue;
            }
            let size = dict(&toy, "def").at("size").to::<Vector3>();
            let from = body.get_global_position();
            ray.set_from(from);
            ray.set_to(from + Vector3::DOWN * (size.length() * 0.5 + 0.05));
            ray.set_exclude(&array![body.get_rid()]);
            if space.intersect_ray(&ray).is_empty() {
                props::hit(
                    &mut body_box,
                    &mut toy,
                    &body.to_variant(),
                    from,
                    Vector3::DOWN,
                    0.5 * f64::from(body.get_mass()),
                );
            }
        }
    }
}
