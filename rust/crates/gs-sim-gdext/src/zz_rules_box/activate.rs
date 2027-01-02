//! Effect registration, holder selection, expiry merging and per-opening draws.
use super::{Obj, Stock, as_obj, at, data_of, expiry, int, obj, real};
use crate::any_dict::{AnyPush as _, AnySet as _};
use crate::{
    zz::loot,
    zz_asks::{dict, list, now},
    zz_survivor,
    zz_tick::{GSSimZzTick, flag},
};
use godot::{classes::RandomNumberGenerator, prelude::*};

static BOXES: Stock = Stock::new(
    "zz_boxes.gd",
    &[
        "activate",
        "roll_duration",
        "_handler",
        "_start_one",
        "_find",
        "_who",
        "number",
        "count",
        "span",
        "_draw",
    ],
);
mod once;
type Rng = Gd<RandomNumberGenerator>;

fn draw(boxes: &Obj, range: Vector2) -> f64 {
    if BOXES.own(boxes) & 512 != 0 {
        return boxes.clone().call("_draw", vslice![range]).to();
    }
    if flag(boxes, "_extreme") || range.x >= range.y {
        return f64::from(range.y);
    }
    let mut rng = boxes.get("_rng").to::<Rng>();
    f64::from(rng.randf_range(range.x, range.y))
}

fn span(boxes: &Obj, id: &StringName, key: &str, low: f64, high: f64) -> Vector2 {
    if BOXES.own(boxes) & 256 != 0 {
        return boxes
            .clone()
            .call("span", vslice![*id, key, low, high])
            .to();
    }
    loot::span(boxes, id, key, low, high)
}

pub(crate) fn number(boxes: &Obj, id: &StringName, key: &str, low: f64, high: f64) -> f64 {
    if BOXES.own(boxes) & 64 != 0 {
        return boxes
            .clone()
            .call("number", vslice![*id, key, low, high])
            .to();
    }
    draw(boxes, span(boxes, id, key, low, high))
}

fn count(boxes: &Obj, id: &StringName, key: &str, low: i64, high: i64) -> i64 {
    if BOXES.own(boxes) & 128 != 0 {
        return boxes
            .clone()
            .call("count", vslice![*id, key, low, high])
            .to();
    }
    let range = span(boxes, id, key, low as f64, high as f64);
    let top = range.y.round() as i32;
    if flag(boxes, "_extreme") {
        return i64::from(top);
    }
    let mut rng = boxes.get("_rng").to::<Rng>();
    i64::from(rng.randi_range(range.x.round() as i32, top))
}

fn handler(boxes: &mut Obj, effect: &StringName) -> Option<Obj> {
    if BOXES.own(boxes) & 4 != 0 {
        return as_obj(&boxes.call("_handler", vslice![*effect]));
    }
    let key = GString::from(effect);
    let mut handlers = dict(boxes, "_handlers");
    if let Some(v) = handlers.get(&key) {
        return as_obj(&v);
    }
    let mut script = as_obj(&dict(boxes, "_scripts").get(&key)?)?;
    let made = script.call("new", &[]);
    handlers.set(&key, &made);
    as_obj(&made)
}

fn duration(
    boxes: &mut Obj,
    config: &Obj,
    id: &StringName,
    effect: &StringName,
    handler: Option<&Obj>,
    row: &VarDictionary,
) -> f64 {
    if BOXES.own(boxes) & 2 != 0 {
        return boxes.call("roll_duration", vslice![*id, *effect]).to();
    }
    let mut spec = row.get("duration").map_or_else(
        || vdict! {"mode"=>"instant","min"=>0.,"max"=>0.},
        |v| v.to::<VarDictionary>(),
    );
    if let Some(handler) = handler {
        static HEAL: Stock = Stock::new("zz_box_heal.gd", &["duration"]);
        if HEAL.extends(handler)
            && HEAL.own(handler) == 0
            && at(&spec, "mode").stringify() != "seconds"
        {
            return -1.;
        }
        static INSTANT: Stock = Stock::new("zz_box_instakill.gd", &["duration"]);
        if INSTANT.extends(handler) && INSTANT.own(handler) == 0 {
            spec = spec.duplicate_shallow();
            for (field, key) in [("box_instakill_min", "min"), ("box_instakill_max", "max")] {
                let value = real(&config.get(field));
                if value >= 0. {
                    spec.set(key, value);
                }
            }
        } else if crate::zz_own::says_again(handler, &["duration"]) {
            spec = handler
                .clone()
                .call("duration", vslice![*config, spec])
                .to();
        }
    }
    let mut lo = real(&at(&spec, "min"));
    let mut hi = real(&at(&spec, "max")).max(lo);
    let settings = dict(config, "box_params");
    for (bound, value) in [("min", &mut lo), ("max", &mut hi)] {
        if let Some(v) = settings.get(format!("{id}.duration.{bound}"))
            && real(&v) >= 0.
        {
            *value = real(&v);
        }
    }
    match at(&spec, "mode").stringify().to_string().as_str() {
        "round" => -1.,
        "seconds" => draw(boxes, Vector2::new(lo as f32, hi.max(lo) as f32)),
        _ => 0.,
    }
}

fn holders(
    boxes: &mut Obj,
    game: &Obj,
    impact: &str,
    reach: f64,
    ctx: &VarDictionary,
) -> Vec<StringName> {
    if impact == "self" {
        return ctx
            .get("opener")
            .and_then(|v| as_obj(&v))
            .map(|p| p.get("player_id").to())
            .into_iter()
            .collect();
    }
    if impact != "everyone" && impact != "radius" {
        return vec![StringName::default()];
    }
    let radius = if reach > 0. { reach } else { 8. };
    if BOXES.own(boxes) & 32 != 0 {
        let who = if impact == "everyone" { "team" } else { "near" };
        return boxes
            .call("_who", vslice![vdict! {"who"=>who,"radius"=>radius}, *ctx])
            .to::<VarArray>()
            .iter_shared()
            .filter_map(|v| as_obj(&v))
            .map(|p| p.get("player_id").to())
            .collect();
    }
    let point = ctx.get("at").map_or(Vector3::ZERO, |v| v.to());
    crate::zz_asks::survivors(game)
        .into_iter()
        .filter(|p| zz_survivor::is_alive(p) && !flag(p, "watching"))
        .filter(|p| {
            impact == "everyone" || f64::from(zz_survivor::feet(p).distance_to(point)) <= radius
        })
        .map(|p| p.get("player_id").to())
        .collect()
}

fn find(boxes: &mut Obj, effect: &StringName, who: &StringName) -> VarDictionary {
    if BOXES.own(boxes) & 16 != 0 {
        return boxes
            .call("_find", vslice![GString::from(effect), *who])
            .to();
    }
    list(boxes, "effects")
        .iter_shared()
        .map(|v| v.to::<VarDictionary>())
        .find(|fx| {
            fx.contains_key("handler")
                && at(fx, "what").stringify() == GString::from(effect)
                && at(fx, "who").stringify() == GString::from(who)
        })
        .unwrap_or_default()
}

fn start(
    boxes: &mut Obj,
    game: &Obj,
    handler: &Obj,
    fx: &mut VarDictionary,
    ctx: &VarDictionary,
    stacked: bool,
) {
    static INSTANT: Stock = Stock::new("zz_box_instakill.gd", &["on_start"]);
    static HARD: Stock = Stock::new("zz_box_hard.gd", &["on_start", "on_stack", "_rise"]);
    static PRICE: Stock = Stock::new(
        "zz_box_depression.gd",
        &["on_start", "on_stack", "_draw_price"],
    );
    static BOMB: Stock = Stock::new("zz_box_time_bomb.gd", &["on_start", "on_stack"]);
    let builtin = |stock: &Stock| stock.extends(handler) && stock.own(handler) == 0;
    let id = StringName::from(&at(fx, "box").stringify());
    let mut data = data_of(fx);
    if builtin(&INSTANT) && !stacked {
        let draw = number(boxes, &id, "special_scale", 4., 4.);
        let cvar = obj(game, "config").map_or(4., |config| {
            real(&config.get("box_instakill_special_scale"))
        });
        data.set(
            "special",
            if (cvar - 4.).abs() < 0.00004 {
                draw
            } else {
                cvar
            },
        );
    } else if builtin(&HARD) {
        let mut scales = data
            .get("scales")
            .map_or_else(VarDictionary::new, |v| v.to());
        for (key, param, lo, hi) in [
            ("mob_rate", "spawn_rate", 1.05, 1.3),
            ("special_rate", "special_rate", 1.05, 1.4),
            ("special_health", "special_health", 1., 1.15),
            ("mob_size", "mob_size", 1., 1.2),
        ] {
            let old = scales.get(key).map_or(1., |v| real(&v));
            scales.set(key, old * number(boxes, &id, param, lo, hi));
        }
        data.set("scales", &scales);
        if let Some(mut horde) = obj(game, "horde") {
            let extra =
                int(&horde.get("box_special_extra")) + count(boxes, &id, "extra_mutants", 0, 1);
            horde.set("box_special_extra", &extra.to_variant());
        }
    } else if builtin(&PRICE) {
        let old = data.get("price").map_or(1., |v| real(&v));
        data.set("price", old * number(boxes, &id, "price_jitter", 1., 1.));
    } else if builtin(&BOMB) {
        let left = count(boxes, &id, "explosions", 1, 4).max(1);
        if stacked {
            data.set("left", int(&at(&data, "left")) + left);
        } else {
            let player = ctx.get("opener").and_then(|v| as_obj(&v)).map_or_else(
                || StringName::default().to_variant(),
                |p| p.get("player_id"),
            );
            data.set("player", &player);
            data.set("boom", &at(fx, "until"));
            data.set("left", left);
            data.set("flying", -1.);
            data.set("area", 0);
        }
        fx.set("until", -1.);
    } else if stacked {
        if crate::zz_own::says_again(handler, &["on_stack"]) {
            handler.clone().call("on_stack", vslice![*boxes, *fx]);
        }
    } else if once::start(boxes, game, handler, fx, ctx, &id, &mut data) {
        return;
    } else if simple(boxes, game, handler, fx, ctx, &id, &mut data) {
        return;
    } else if crate::zz_own::says_again(handler, &["on_start"]) {
        handler.clone().call("on_start", vslice![*boxes, *fx, *ctx]);
    }
}

fn simple(
    boxes: &Obj,
    game: &Obj,
    handler: &Obj,
    fx: &VarDictionary,
    ctx: &VarDictionary,
    id: &StringName,
    data: &mut VarDictionary,
) -> bool {
    static BURN: Stock = Stock::new("zz_box_burnt.gd", &["on_start"]);
    static CAREFUL: Stock = Stock::new("zz_box_careful.gd", &["on_start"]);
    static ANGRY: Stock = Stock::new("zz_box_angry.gd", &["on_start"]);
    static SWARM: Stock = Stock::new("zz_box_swarm.gd", &["on_start"]);
    static HEAL: Stock = Stock::new("zz_box_heal.gd", &["on_start"]);
    static WIND: Stock = Stock::new("zz_box_windfall.gd", &["on_start"]);
    static PLAGUE: Stock = Stock::new("zz_box_plague.gd", &["on_start"]);
    static BOMBS: Stock = Stock::new("zz_box_bombs_below.gd", &["on_start"]);
    static UPGRADE: Stock = Stock::new("zz_box_im_the_upgrade.gd", &["on_start"]);
    static SPEED: Stock = Stock::new("zz_box_speed.gd", &["on_start", "_modifier", "_give"]);
    static FLASH: Stock = Stock::new("zz_box_flashbang.gd", &["on_start"]);
    static AREA: Stock = Stock::new("zz_box_area.gd", &["on_start"]);
    let builtin = |stock: &Stock| stock.extends(handler) && stock.own(handler) == 0;
    let draw = |key: &str, low: f64, high: f64| number(boxes, id, key, low, high);
    if builtin(&BURN) {
        data.set("dps", draw("dps", 4., -1.));
        data.set("slow", draw("slow", 0.7, -1.));
    } else if builtin(&CAREFUL) {
        data.set("common", draw("common", 1.5, 3.));
        data.set("special", draw("special", 1.2, 2.));
        data.set("brute", draw("brute", 1., 1.5));
    } else if builtin(&ANGRY) {
        data.set("scales",&vdict!{"special_rate"=>draw("special_rate",1.3,2.),"special_health"=>draw("special_health",1.2,1.6)});
        if let Some(mut horde) = obj(game, "horde") {
            for (field, key, lo, hi) in [
                ("box_sprinters", "sprinters", 0.15, 0.4),
                ("box_sprint_speed", "sprint_speed", 1., 1.3),
                ("box_attack_rate", "attack_speed", 1.2, 1.6),
                ("box_mutant_speed", "mutant_speed", 1.1, 1.35),
            ] {
                horde.set(field, &draw(key, lo, hi).to_variant());
            }
        }
    } else if builtin(&SWARM) {
        data.set("scales", &vdict! {"mob_rate"=>draw("spawn_rate",1.5,3.)});
    } else if builtin(&HEAL) {
        data.set("left", count(boxes, id, "pulses", 2, 3).max(1));
        data.set("next", now(game));
    } else if builtin(&WIND) {
        for key in ["chance", "count"] {
            data.set(key, draw(key, 1., 1.));
        }
    } else if builtin(&PLAGUE) {
        data.set("dps", draw("dps", 2., -1.));
        data.set("radius", draw("radius", 3., -1.));
        data.set("contagion", draw("contagion", 0., -1.));
        data.set(
            "carriers",
            &Array::<StringName>::from_iter([StringName::from(&at(fx, "who").stringify())]),
        );
    } else if builtin(&BOMBS) {
        let left = count(boxes, id, "bombs", 6, 14).max(0);
        let time = now(game);
        data.set("left", left);
        data.set(
            "gap",
            (real(&at(fx, "until")) - time).max(0.) / left.max(1) as f64,
        );
        data.set("next", time);
        data.set("boom", time);
        data.set("turn", godot::global::randf() * std::f64::consts::TAU);
        data.set("step", std::f64::consts::TAU / left.max(1) as f64);
        data.set(
            "owner",
            ctx.get("opener")
                .and_then(|v| as_obj(&v))
                .map_or(0, |p| int(&p.get("entity_id"))),
        );
    } else if builtin(&UPGRADE) {
        let factor = draw("move_speed", 1.2, -1.);
        let key = if factor <= 1.05 {
            ""
        } else if (factor - 1.5).abs() < (factor - 1.2).abs() {
            "zz_upgrade_1"
        } else {
            "zz_upgrade_0"
        };
        data.set("move", &StringName::from(key));
        data.set("revive", draw("revive_speed", 2., -1.).max(0.01));
    } else if builtin(&SPEED) {
        let crawl = at(fx, "params")
            .to::<VarDictionary>()
            .get("modifier")
            .is_some_and(|v| v.stringify() == "crawl");
        super::GSSimZzBoxRules::give_modifier(
            boxes.clone(),
            super::name(if crawl {
                "zz_crawl_boost"
            } else {
                "zz_move_boost"
            }),
        );
    } else if builtin(&FLASH) {
        let point = at(fx, "at").to::<Vector3>() + Vector3::UP * 0.6;
        let only = at(fx, "who").stringify();
        let cone = draw("look_angle", 60., -1.).to_radians().cos();
        data.set("slow", draw("slow", 0.55, -1.));
        let mut stunned = Array::<StringName>::new();
        for mut p in crate::zz_asks::survivors(game) {
            let who = p.get("player_id").to::<StringName>();
            if (!only.is_empty() && GString::from(&who) != only) || !zz_survivor::is_alive(&p) {
                continue;
            }
            let Some(state) = obj(&p, "controller").and_then(|ctrl| obj(&ctrl, "state")) else {
                continue;
            };
            let eye = crate::zz_own::eye_position(&p, &state);
            let to = point - eye;
            let facing = if to.length() > 1. {
                f64::from(
                    zz_survivor::aim(&p)
                        .unwrap_or_default()
                        .dot(to.normalized_or_zero()),
                )
            } else {
                1.
            };
            if facing < cone {
                continue;
            }
            let hit = loot::ray(game, eye, point);
            if hit.is_finite() && hit.distance_to(point) > 1. {
                continue;
            }
            let seconds = draw("stun", 3., -1.);
            let until = real(&p.get("flash_until")).max(now(game) + seconds);
            p.set("flash_until", &until.to_variant());
            p.set("flash_sec", &seconds.to_variant());
            let strength = (0.6 + 0.4 * (facing - cone) / (1. - cone)).clamp(0.6, 1.);
            p.set("flash_strength", &strength.to_variant());
            stunned.push(&who);
        }
        data.set("stunned", &stunned);
    } else if builtin(&AREA) {
        return area(boxes, game, handler, fx, id, data);
    } else {
        return false;
    }
    true
}

fn area(
    boxes: &Obj,
    game: &Obj,
    handler: &Obj,
    fx: &VarDictionary,
    id: &StringName,
    data: &mut VarDictionary,
) -> bool {
    let kind = match super::kind_of(handler) {
        super::Kind::Acid => "box_acid",
        super::Kind::Fire => "box_fire",
        super::Kind::Lava => "box_lava",
        super::Kind::Electric => "box_electric",
        _ => return false,
    };
    if crate::zz_own::says_again(handler, &["kind", "roll"]) {
        let script = handler
            .get_script()
            .map(|s| s.get_path().to_string())
            .unwrap_or_default();
        if !script.ends_with(&format!("zz_{kind}.gd")) {
            return false;
        }
    }
    for other in list(boxes, "effects")
        .iter_shared()
        .map(|v| v.to::<VarDictionary>())
    {
        if at(&other, "what") == at(fx, "what")
            && at(&other, "started") == at(fx, "started")
            && at(&other, "at") == at(fx, "at")
        {
            let previous = data_of(&other);
            if previous.contains_key("spots") {
                for (key, value) in previous.iter_shared() {
                    if !data.contains_key(&key) {
                        data.set(&key, &value);
                    }
                }
                return true;
            }
        }
    }
    let mut point = at(fx, "at").to::<Vector3>();
    let ground = loot::ray(game, point + Vector3::UP * 0.5, point + Vector3::DOWN * 6.);
    if ground.is_finite() {
        point = ground;
    }
    let radius = number(boxes, id, "radius", real(&at(fx, "radius")), -1.) as f32;
    let seconds = (real(&at(fx, "until")) - now(game)).max(0.1);
    let mut spots = Array::<Vector4>::new();
    spots.push(Vector4::new(point.x, point.y, point.z, radius));
    for _ in 0..count(boxes, id, "satellites", 0, -1) {
        let angle = godot::global::randf() * std::f64::consts::TAU;
        let out = point
            + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32)
                * radius
                * godot::global::randf_range(1., 1.7) as f32;
        if !loot::ray(game, point + Vector3::UP * 0.5, out + Vector3::UP * 0.5).is_finite() {
            spots.push(Vector4::new(
                out.x,
                out.y,
                out.z,
                radius * number(boxes, id, "satellite_scale", 0.45, -1.) as f32,
            ));
        }
    }
    match kind {
        "box_acid" => data.set("dps", number(boxes, id, "dps", 20., -1.)),
        "box_fire" => {
            data.set("dps", number(boxes, id, "dps", 12., -1.));
            data.set("height", number(boxes, id, "flame_height", 2.8, -1.));
        }
        "box_lava" => {
            data.set("dps", number(boxes, id, "dps", 8., -1.));
            data.set("slow", number(boxes, id, "slow", 0.55, -1.));
        }
        _ => {
            data.set("still_speed", number(boxes, id, "still_speed", 0.6, -1.));
            data.set("held", &VarDictionary::new());
            data.set("next", &VarDictionary::new());
        }
    }
    let mut ids = PackedInt32Array::new();
    let height = real(&at(data, "height"));
    if let Some(mut hazards) = obj(game, "hazards") {
        for spot in spots.iter_shared() {
            ids.push(crate::zz::hazards::landing::add(
                &mut hazards,
                StringName::from(kind),
                Vector3::new(spot.x, spot.y, spot.z),
                f64::from(spot.w),
                seconds,
                0.,
                0,
                height,
            ) as i32);
        }
    }
    data.set("spots", &spots);
    data.set("ids", &ids);
    true
}

pub(crate) fn activate(
    boxes: &mut Obj,
    effect: &StringName,
    id: &StringName,
    ctx: &VarDictionary,
) -> VarDictionary {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 1 != 0 {
        return boxes.call("activate", vslice![*effect, *id, *ctx]).to();
    }
    let Some(handler) = handler(boxes, effect) else {
        return VarDictionary::new();
    };
    let Some(mut game) = obj(boxes, "game") else {
        return VarDictionary::new();
    };
    let Some(config) = obj(&game, "config") else {
        return VarDictionary::new();
    };
    let row = dict(boxes, "types")
        .get(id)
        .map_or_else(VarDictionary::new, |v| v.to());
    let seconds = duration(boxes, &config, id, effect, Some(&handler), &row);
    let reach = number(boxes, id, "radius", real(&at(&row, "radius")), -1.);
    let params = row
        .get("params")
        .map_or_else(VarDictionary::new, |v| v.to::<VarDictionary>());
    let mut impact = row
        .get("impact")
        .map_or_else(|| GString::from("game"), |v| v.stringify());
    if let Some(impacts) = params
        .get("impacts")
        .and_then(|v| v.try_to::<VarArray>().ok())
        && !impacts.is_empty()
    {
        let mut rng = boxes.get("_rng").to::<Rng>();
        impact = impacts
            .at(rng.randi_range(0, impacts.len() as i32 - 1) as usize)
            .stringify();
    }
    let point = ctx.get("at").unwrap_or_else(|| boxes.get("_open_at"));
    boxes.set("_open_at", &point);
    let holders = holders(boxes, &game, &impact.to_string(), reach, ctx);
    let mut first = VarDictionary::new();
    for who in &holders {
        let fx = if BOXES.own(boxes) & 8 != 0 {
            boxes
                .call(
                    "_start_one",
                    vslice![
                        handler, *effect, row, *id, seconds, *who, *ctx, impact, reach
                    ],
                )
                .to::<VarDictionary>()
        } else {
            let time = now(&game);
            let until = if seconds < 0. { -1. } else { time + seconds };
            let mut fx = if at(&params, "area").booleanize() {
                VarDictionary::new()
            } else {
                find(boxes, effect, who)
            };
            let mut cap = row.get("max_stacks").map_or(1, |v| int(&v));
            if params.contains_key("max_stacks") {
                cap = count(boxes, id, "max_stacks", cap, -1);
            }
            if !fx.is_empty() {
                let old = real(&at(&fx, "until"));
                fx.set(
                    "until",
                    if until < 0. || old < 0. {
                        -1.
                    } else {
                        old.max(until)
                    },
                );
                let stacks = int(&at(&fx, "stacks"));
                if at(&row, "stacks").booleanize() && (cap <= 0 || stacks < cap) {
                    fx.set("stacks", stacks + 1);
                    start(boxes, &game, &handler, &mut fx, ctx, true);
                }
            } else {
                let next = int(&boxes.get("_next_effect"));
                boxes.set("_next_effect", &(next + 1).to_variant());
                let title = row
                    .get("title")
                    .map_or_else(|| GString::from(effect), |v| v.stringify());
                let polarity = row
                    .get("polarity")
                    .map_or_else(|| GString::from("mixed"), |v| v.stringify());
                fx = vdict! {"id"=>next,"what"=>&GString::from(effect),"scale"=>1.,"until"=>until,"title"=>&title,
                "who"=>&GString::from(who),"box"=>&GString::from(id),"stacks"=>1,"max_stacks"=>cap,"impact"=>&impact,
                "polarity"=>&polarity,"radius"=>reach,"survives_round"=>at(&row,"survives_round").booleanize(),
                "params"=>&params,"data"=>&VarDictionary::new(),"handler"=>&handler,"started"=>time,"at"=>&point};
                if seconds != 0. {
                    list(boxes, "effects").push(&fx.to_variant());
                }
                start(boxes, &game, &handler, &mut fx, ctx, false);
                if seconds == 0. {
                    expiry::handler(&mut handler.clone(), boxes, &mut game, &fx);
                }
            }
            fx
        };
        if first.is_empty() {
            first = fx;
        }
    }
    if !holders.is_empty() {
        expiry::apply(boxes, &game);
        boxes.emit_signal("effects_changed", &[]);
    }
    first
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn find_effect(mut boxes: Obj, effect: StringName, who: StringName) -> VarDictionary {
        let _entered = crate::stock::entered(&boxes, "_find");
        find(&mut boxes, &effect, &who)
    }
    #[func]
    fn box_number(boxes: Obj, id: StringName, key: GString, low: f64, high: f64) -> f64 {
        let _entered = crate::stock::entered(&boxes, "number");
        number(&boxes, &id, &key.to_string(), low, high)
    }
    #[func]
    fn box_count(boxes: Obj, id: StringName, key: GString, low: i64, high: i64) -> i64 {
        let _entered = crate::stock::entered(&boxes, "count");
        count(&boxes, &id, &key.to_string(), low, high)
    }
    #[func]
    fn effect_duration(mut boxes: Obj, id: StringName, effect: StringName) -> f64 {
        let _entered = crate::stock::entered(&boxes, "roll_duration");
        let Some(config) = obj(&boxes, "game").and_then(|g| obj(&g, "config")) else {
            return 0.;
        };
        let handler = handler(&mut boxes, &effect);
        let row = dict(&boxes, "types")
            .get(&id)
            .map_or_else(VarDictionary::new, |v| v.to());
        duration(&mut boxes, &config, &id, &effect, handler.as_ref(), &row)
    }
    #[func]
    fn activate_box(
        mut boxes: Obj,
        effect: StringName,
        id: StringName,
        ctx: VarDictionary,
    ) -> VarDictionary {
        let _entered = crate::stock::entered(&boxes, "activate");
        activate(&mut boxes, &effect, &id, &ctx)
    }
}
