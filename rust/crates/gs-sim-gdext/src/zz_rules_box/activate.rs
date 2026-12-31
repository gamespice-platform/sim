//! Effect registration, holder selection, expiry merging and per-opening draws.
use super::{Obj, Stock, as_obj, at, data_of, expiry, int, obj, real};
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
        return boxes.clone().call("span", vslice![id, key, low, high]).to();
    }
    loot::span(boxes, id, key, low, high)
}

pub(crate) fn number(boxes: &Obj, id: &StringName, key: &str, low: f64, high: f64) -> f64 {
    if BOXES.own(boxes) & 64 != 0 {
        return boxes
            .clone()
            .call("number", vslice![id, key, low, high])
            .to();
    }
    draw(boxes, span(boxes, id, key, low, high))
}

fn count(boxes: &Obj, id: &StringName, key: &str, low: i64, high: i64) -> i64 {
    if BOXES.own(boxes) & 128 != 0 {
        return boxes
            .clone()
            .call("count", vslice![id, key, low, high])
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
        return as_obj(&boxes.call("_handler", vslice![effect]));
    }
    let key = GString::from(effect);
    let mut handlers = dict(boxes, "_handlers");
    if let Some(v) = handlers.get(&key) {
        return as_obj(&v);
    }
    let mut script = as_obj(&dict(boxes, "_scripts").get(&key)?)?;
    let made = script.call("new", &[]);
    handlers.set(key, &made);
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
        return boxes.call("roll_duration", vslice![id, effect]).to();
    }
    let mut spec = row.get("duration").map_or_else(
        || vdict! {"mode"=>"instant","min"=>0.,"max"=>0.},
        |v| v.to::<VarDictionary>(),
    );
    if let Some(handler) = handler {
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
            spec = handler.clone().call("duration", vslice![config, spec]).to();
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
        return vec![StringName::new()];
    }
    let radius = if reach > 0. { reach } else { 8. };
    if BOXES.own(boxes) & 32 != 0 {
        let who = if impact == "everyone" { "team" } else { "near" };
        return boxes
            .call("_who", vslice![vdict! {"who"=>who,"radius"=>radius}, ctx])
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
            .call("_find", vslice![GString::from(effect), who])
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
        data.set("scales", scales);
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
            let player = ctx
                .get("opener")
                .and_then(|v| as_obj(&v))
                .map_or_else(|| StringName::new().to_variant(), |p| p.get("player_id"));
            data.set("player", player);
            data.set("boom", at(fx, "until"));
            data.set("left", left);
            data.set("flying", -1.);
            data.set("area", 0);
        }
        fx.set("until", -1.);
    } else if stacked {
        if crate::zz_own::says_again(handler, &["on_stack"]) {
            handler.clone().call("on_stack", vslice![boxes, fx]);
        }
    } else if crate::zz_own::says_again(handler, &["on_start"]) {
        handler.clone().call("on_start", vslice![boxes, fx, ctx]);
    }
}

pub(crate) fn activate(
    boxes: &mut Obj,
    effect: &StringName,
    id: &StringName,
    ctx: &VarDictionary,
) -> VarDictionary {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 1 != 0 {
        return boxes.call("activate", vslice![effect, id, ctx]).to();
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
                    vslice![handler, effect, row, id, seconds, who, ctx, impact, reach],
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
                fx = vdict! {"id"=>next,"what"=>GString::from(effect),"scale"=>1.,"until"=>until,"title"=>title,
                "who"=>GString::from(who),"box"=>GString::from(id),"stacks"=>1,"max_stacks"=>cap,"impact"=>&impact,
                "polarity"=>polarity,"radius"=>reach,"survives_round"=>at(&row,"survives_round").booleanize(),
                "params"=>&params,"data"=>VarDictionary::new(),"handler"=>&handler,"started"=>time,"at"=>&point};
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

#[godot_api]
impl GSSimZzTick {
    #[func]
    fn find_effect(mut boxes: Obj, effect: StringName, who: StringName) -> VarDictionary {
        find(&mut boxes, &effect, &who)
    }
    #[func]
    fn box_number(boxes: Obj, id: StringName, key: GString, low: f64, high: f64) -> f64 {
        number(&boxes, &id, &key.to_string(), low, high)
    }
    #[func]
    fn box_count(boxes: Obj, id: StringName, key: GString, low: i64, high: i64) -> i64 {
        count(&boxes, &id, &key.to_string(), low, high)
    }
    #[func]
    fn effect_duration(mut boxes: Obj, id: StringName, effect: StringName) -> f64 {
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
        activate(&mut boxes, &effect, &id, &ctx)
    }
}
