//! One-shot box outcomes. Draws share the opening's RNG and apply in profile order.
use crate::any_dict::AnySet as _;
use super::{
    Obj, Rng, Stock, as_obj, at, count, dict, int, loot, now, number, obj, real, span, zz_survivor,
};
use crate::{zz_asks, zz_tick::flag, zz_ticks::crates};
use godot::prelude::*;
use std::f64::consts::TAU;

fn direction() -> Vector3 {
    let angle = godot::global::randf() * TAU;
    Vector3::new(angle.cos() as f32, 0., angle.sin() as f32)
}

fn supplies(boxes: &Obj, game: &Obj, id: &StringName, at: Vector3) {
    let Some(mut loot) = obj(game, "loot") else {
        return;
    };
    let mut crates = obj(game, "crates");
    let origin = at + Vector3::UP * 0.6;
    for (key, kind) in [
        ("medkits", "medkit"),
        ("pills", "pills"),
        ("defibs", "defib"),
    ] {
        for _ in 0..count(boxes, id, key, 1, -1) {
            let along = direction();
            let speed = number(boxes, id, "force", 6., -1.) as f32;
            let kind = StringName::from(kind);
            if let Some(crates) = &mut crates {
                crates::launch(
                    crates,
                    origin,
                    (along + Vector3::UP) * speed * 0.6,
                    kind,
                    StringName::default(),
                    -1.,
                );
            } else {
                loot::add(
                    &mut loot,
                    kind,
                    StringName::default(),
                    origin + along + Vector3::DOWN * 0.5,
                    -1.,
                    0,
                );
            }
        }
    }
}

fn wishes(boxes: &Obj, game: &Obj, id: &StringName, at: Vector3) {
    if obj(game, "loot").is_none() {
        return;
    }
    let mut boxes = boxes.clone();
    let mut rng = boxes.get("_rng").to::<Rng>();
    let mut crates = obj(game, "crates");
    for _ in 0..count(&boxes, id, "boxes", 1, 5) {
        let item = loot::random_type(&mut boxes, &StringName::from("map"), &mut rng);
        if item.is_empty() {
            return;
        }
        let along = direction();
        let speed = number(&boxes, id, "speed", 3., 8.) as f32;
        if let Some(crates) = &mut crates {
            crates::launch(
                crates,
                at + Vector3::UP * 0.8,
                (along + Vector3::UP * 0.8) * speed,
                StringName::from("box"),
                item,
                -1.,
            );
        } else {
            loot::drop_box(&mut boxes, &item, at + along * 1.5);
        }
    }
}

fn meteor(
    boxes: &Obj,
    game: &Obj,
    id: &StringName,
    fx: &VarDictionary,
    data: &mut VarDictionary,
    owner: i64,
) {
    let Some(mut meteors) = obj(game, "sky").and_then(|sky| obj(&sky, "meteors")) else {
        return;
    };
    let time = now(game);
    let left = (real(&at(fx, "until")) - time).max(0.);
    let radius = real(&at(fx, "radius"));
    let mut params = vdict! {"radius"=>radius,"seconds"=>Vector2::splat(left as f32)};
    let file = at(fx, "params").to::<VarDictionary>();
    for key in [
        "interval",
        "count",
        "size",
        "damage",
        "down_size",
        "reach",
        "down_scale",
        "zombie_scale",
        "fire_size",
        "fire_radius",
        "fire_seconds",
        "burn_dps",
        "fall_speed",
        "drift",
        "max_live",
    ] {
        if file.contains_key(key) {
            params.set(key, span(boxes, id, key, 0., -1.));
        }
    }
    let centre = at(fx, "at");
    if crate::zz_own::says_again(&meteors, &["start"]) {
        let run = meteors.call("start", vslice![centre, params, owner]);
        data.set("run", &run);
        return;
    }
    let run = int(&meteors.get("_next_id"));
    meteors.set("_next_id", &(run + 1).to_variant());
    dict(&meteors,"_runs").set(run,&vdict!{"center"=>&centre,"owner"=>owner,"params"=>&params,"falling"=>&VarArray::new(),"next"=>time+0.5,"radius"=>radius,"until"=>time+left});
    data.set("run", run);
}

fn return_dead(boxes: &Obj, game: &mut Obj, id: &StringName) {
    let team = zz_asks::survivors(game);
    let mut cap = count(boxes, id, "capacity", 0, -1);
    if cap <= 0 {
        cap = int(&game.get("server_slots"));
        if cap <= 0 {
            cap = zz_asks::team(game).max(team.len() as i64);
        }
    }
    let mut left = ((cap as f64 * number(boxes, id, "fraction", 0.25, -1.)).ceil() as i64).max(1);
    let mut dead = VarArray::new();
    for player in team {
        if !zz_survivor::is_alive(&player) && real(&player.get("died_at")) >= 0. {
            dead.push(&player.to_variant());
        }
    }
    dead.shuffle();
    for v in dead.iter_shared() {
        if left <= 0 {
            break;
        }
        if let Some(mut player) = as_obj(&v)
            && crate::zz::life::rescue(game, &mut player)
        {
            left -= 1;
        }
    }
}

fn heal(p: &mut Obj, amount: f64, temporary: bool) {
    if !zz_survivor::is_up(p) || amount <= 0. {
        return;
    }
    let Some(mut health) = obj(p, "health") else {
        return;
    };
    let max = real(&health.get("max_health"));
    let temp = real(&p.get("temp_health"));
    let total = real(&health.get("health"));
    let real_hp = (total - temp).max(0.);
    let (hp, temp) = if temporary {
        let delta = amount.min((max - total).max(0.));
        (total + delta, temp + delta)
    } else {
        let healed = (real_hp + amount).min(max);
        let temp = temp.min((max - healed).max(0.));
        (healed + temp, temp)
    };
    p.set("temp_health", &temp.to_variant());
    health.set("health", &hp.to_variant());
}

fn help(boxes: &Obj, game: &mut Obj, id: &StringName, fx: &VarDictionary) {
    let Some(config) = obj(game, "config") else {
        return;
    };
    let cap = int(&config.get("max_incaps"));
    let boost = || number(boxes, id, "boost", 20., 50.);
    if let Some(mut player) = zz_asks::player(
        game,
        &StringName::from(&at(fx, "who").stringify()).to_variant(),
    ) {
        let amount = boost();
        if zz_survivor::is_down(&player) {
            crate::zz::life::revive(game, &mut player, None);
            heal(&mut player, amount, true);
            let incaps = int(&player.get("incaps"));
            if incaps >= cap {
                player.set("incaps", &(incaps - 1).max(0).to_variant());
            }
        } else if zz_survivor::is_up(&player)
            && let Some(health) = obj(&player, "health")
        {
            let max = real(&health.get("max_health"));
            let tier = max * number(boxes, id, "tier", 50., -1.) / 100.;
            let incaps = int(&player.get("incaps"));
            let real_hp = zz_survivor::real_health(&player);
            if incaps >= cap || (real_hp >= tier && incaps > 0) {
                player.set("incaps", &(incaps - 1).max(0).to_variant());
                heal(&mut player, amount, false);
            } else if real_hp < tier {
                heal(&mut player, tier - real_hp, false);
            } else {
                heal(&mut player, max, false);
            }
        }
    }
    let point = at(fx, "at").to::<Vector3>();
    let radius = real(&at(fx, "radius"));
    for mut body in zz_asks::survivors(game) {
        if int(&body.get("life")) != 2
            || real(&body.get("died_at")) < 0.
            || f64::from(zz_survivor::feet(&body).distance_to(point)) > radius
        {
            continue;
        }
        let Some(mut health) = obj(&body, "health") else {
            continue;
        };
        crate::zz::life::raise(game, &mut body, &config, &mut health, 0.01, None);
        let amount = boost() - real(&health.get("health"));
        heal(&mut body, amount, false);
        game.emit_signal("player_rescued", vslice![body.get("player_id")]);
        game.emit_signal(
            "notice",
            vslice![format!(
                "{} got back up.",
                body.get("display_name").stringify()
            )],
        );
    }
}

#[cfg(all(
    feature = "crowd",
    feature = "threat",
    feature = "brain",
    feature = "npc_director",
    feature = "senses",
    feature = "npc_ai_think"
))]
fn horde(boxes: &Obj, game: &Obj, id: &StringName) {
    let Some(mut horde) = obj(game, "horde") else {
        return;
    };
    let Some(config) = obj(&horde, "config") else {
        return;
    };
    let step = number(boxes, id, "difficulty_step", 0.25, -1.);
    let difficulty = (1. + (real(&config.get("difficulty")) - 1.) * step).max(0.);
    let size =
        (count(boxes, id, "size", 15, 35) as f64 * difficulty * real(&horde.get("mob_size_scale")))
            .round() as i64;
    horde.set(
        "box_rush_share",
        &number(boxes, id, "runners", 0.2, 0.5).to_variant(),
    );
    let until = now(game) + number(boxes, id, "rush_seconds", 15., 30.);
    horde.set("box_rush_until", &until.to_variant());
    crate::zz_horde_tick::ground::mob(&mut horde, size, &StringName::default());
}

#[cfg(all(
    feature = "crowd",
    feature = "threat",
    feature = "brain",
    feature = "npc_director",
    feature = "senses",
    feature = "npc_ai_think"
))]
fn ambush(boxes: &Obj, game: &Obj, id: &StringName, point: Vector3) {
    use crate::zz_horde_tick::{GSSimZzHordeTick, spawns};
    let Some(horde) = obj(game, "horde") else {
        return;
    };
    let Some(packs) = spawns::packs(&horde) else {
        return;
    };
    let kinds = spawns::builtins(&packs);
    if kinds.is_empty() {
        return;
    }
    for _ in 0..count(boxes, id, "mutants", 2, 4) {
        let angle = number(boxes, id, "angle", 0., TAU);
        let mut spot = point
            + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32)
                * number(boxes, id, "distance", 4., 10.) as f32;
        if let Some(mut nav) = obj(&horde, "nav") {
            let mut found = false;
            #[cfg(feature = "navbuild")]
            if !crate::zz_own::says_again(&nav, &["snap", "nearest_point"])
                && let Ok(points) = nav
                    .get("_native_points")
                    .try_to::<Gd<crate::navpoints::GSSimNavPoints>>()
            {
                let index = points.bind().nearest(spot, 3.);
                if index >= 0 {
                    spot = nav.get("points").to::<PackedVector3Array>()[index as usize];
                }
                found = true;
            }
            if !found {
                spot = nav.call("snap", vslice![spot, 3.]).to();
            }
        }
        let which = count(boxes, id, "kind", 0, kinds.len() as i64 - 1)
            .rem_euclid(kinds.len() as i64) as usize;
        GSSimZzHordeTick::spawn_special(
            horde.clone(),
            kinds[which].clone(),
            spot,
            StringName::from("special"),
            false,
        );
    }
}

pub(super) fn start(
    boxes: &Obj,
    game: &Obj,
    handler: &Obj,
    fx: &VarDictionary,
    ctx: &VarDictionary,
    id: &StringName,
    data: &mut VarDictionary,
) -> bool {
    static MED: Stock = Stock::new("zz_box_med_supplies.gd", &["on_start"]);
    static WISH: Stock = Stock::new("zz_box_more_wishes.gd", &["on_start"]);
    static TICK: Stock = Stock::new("zz_box_tick_tock.gd", &["on_start"]);
    static METEOR: Stock = Stock::new("zz_box_meteor_strike.gd", &["on_start", "_keys", "_system"]);
    static DEAD: Stock = Stock::new("zz_box_back_from_the_dead.gd", &["on_start"]);
    static HELP: Stock = Stock::new("zz_box_help.gd", &["on_start", "_lift", "_raise"]);
    let stock = |s: &Stock| s.extends(handler) && s.own(handler) == 0;
    let point = at(fx, "at").to::<Vector3>();
    let owner = ctx
        .get("opener")
        .and_then(|v| as_obj(&v))
        .map_or(0, |p| int(&p.get("entity_id")));
    if stock(&MED) {
        supplies(boxes, game, id, point);
    } else if stock(&WISH) {
        wishes(boxes, game, id, point);
    } else if stock(&DEAD) {
        return_dead(boxes, &mut game.clone(), id);
    } else if stock(&HELP) {
        help(boxes, &mut game.clone(), id, fx);
    } else if stock(&METEOR) {
        meteor(boxes, game, id, fx, data, owner);
    } else if stock(&TICK) {
        let fuse = (real(&at(fx, "until")) - now(game)).max(0.05);
        if let Some(mut crates) = obj(game, "crates") {
            crates::bomb(
                &mut crates,
                point,
                Vector3::ZERO,
                fuse,
                real(&at(fx, "radius")),
                number(boxes, id, "damage", 80., 160.),
                owner,
            );
        }
        if let Some(mut hazards) = obj(game, "hazards") {
            crate::zz::hazards::landing::add(
                &mut hazards,
                StringName::from("ticking"),
                point,
                0.6,
                fuse,
                0.,
                owner,
                0.,
            );
        }
    } else {
        #[cfg(feature = "weapon")]
        if Stock::new("zz_box_refill.gd", &["on_start"]).extends(handler)
            && !crate::zz_own::says_again(handler, &["on_start"])
        {
            let mut game = game.clone();
            for player in zz_asks::survivors(&game) {
                if zz_survivor::is_alive(&player)
                    && !flag(&player, "watching")
                    && loot::pickup::ammo(&player, 1., PackedStringArray::new()) > 0
                {
                    game.emit_signal("ammo_given", vslice![player.get("player_id")]);
                }
            }
            game.emit_signal("notice", vslice!["Ammo refilled."]);
            return true;
        }
        #[cfg(all(
            feature = "crowd",
            feature = "threat",
            feature = "brain",
            feature = "npc_director",
            feature = "senses",
            feature = "npc_ai_think"
        ))]
        {
            static MOB: Stock = Stock::new("zz_box_horde.gd", &["on_start"]);
            static AMBUSH: Stock = Stock::new("zz_box_ambush.gd", &["on_start"]);
            if stock(&MOB) {
                horde(boxes, game, id);
                return true;
            }
            if stock(&AMBUSH) {
                ambush(boxes, game, id, point);
                return true;
            }
        }
        return false;
    }
    true
}
