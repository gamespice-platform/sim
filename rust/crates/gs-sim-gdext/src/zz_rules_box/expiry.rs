//! Remove all expired effects before notifying any handler. A second
//! invulnerability effect can still be active when the first one ends.
use super::GSSimZzBoxRules;
use super::{Obj, Stock};
use crate::any_dict::{AnyPush as _, AnySet as _};
use crate::{
    zz_asks,
    zz_modifiers::ZzModifiers,
    zz_tick::{as_obj, rows},
};
use godot::builtin::AnyArray;
use godot::prelude::*;

static BOXES: Stock = Stock::new(
    "zz_boxes.gd",
    &["_end", "_apply", "_has", "_product", "end_round"],
);
static GAME: Stock = Stock::new("zz_game.gd", &["player_by_id", "survivors"]);
static HAZARDS: Stock = Stock::new("zz_hazards.gd", &["remove"]);
static METEORS: Stock = Stock::new("zz_meteors.gd", &["stop"]);

fn entry(row: &VarDictionary, key: &str) -> Variant {
    row.get(key).unwrap_or_default()
}

fn player(game: &mut Obj, fx: &VarDictionary) -> Option<Obj> {
    let id = StringName::from(&entry(fx, "who").stringify());
    if GAME.own(game) & 1 != 0 {
        return as_obj(&game.call("player_by_id", vslice![id]));
    }
    zz_asks::player(game, &id.to_variant())
}

fn has(boxes: &mut Obj, who: &StringName, what: &str) -> bool {
    if BOXES.own(boxes) & 4 != 0 {
        return boxes.call("_has", vslice![*who, what]).booleanize();
    }
    rows(&boxes.get("effects")).iter().any(|row| {
        let fx = crate::any_dict::element(row);
        entry(&fx, "what").stringify() == what
            && entry(&fx, "who").stringify() == who.to_string().as_str()
    })
}

fn product(boxes: &mut Obj, what: &str) -> f64 {
    if BOXES.own(boxes) & 8 != 0 {
        return boxes.call("_product", vslice![what]).to();
    }
    let mut result = 1.;
    for row in rows(&boxes.get("effects")) {
        let fx = crate::any_dict::element(&row);
        if !entry(&fx, "who").stringify().is_empty() {
            continue;
        }
        if entry(&fx, "what").stringify() == what {
            result *= crate::game_frame::float(&entry(&fx, "scale"));
        }
        let data = crate::any_dict::element(&entry(&fx, "data"));
        let scales = crate::any_dict::element(&entry(&data, "scales"));
        if let Some(value) = scales.get(what) {
            result *= crate::game_frame::float(&value);
        }
    }
    result
}

pub(super) fn apply(boxes: &mut Obj, game: &Obj) {
    if BOXES.own(boxes) & 2 != 0 {
        boxes.call("_apply", &[]);
        return;
    }
    let Some(mut horde) = super::obj(game, "horde") else {
        return;
    };
    for (field, key) in [
        ("mob_rate_scale", "mob_rate"),
        ("mob_size_scale", "mob_size"),
        ("special_rate_scale", "special_rate"),
        ("special_health_scale", "special_health"),
        ("zombie_speed_scale", "zombie_speed"),
    ] {
        let mut value = product(boxes, key);
        if key == "zombie_speed" && has(boxes, &StringName::default(), "freeze") {
            value = 0.;
        }
        horde.set(field, &value.to_variant());
    }
}

pub(super) fn remove(game: &Obj, id: i64) {
    let Some(mut hazards) = super::obj(game, "hazards") else {
        return;
    };
    if HAZARDS.own(&hazards) != 0 {
        hazards.call("remove", vslice![id]);
        return;
    }
    if zz_asks::dict(&hazards, "areas").remove(id).is_some() {
        hazards.emit_signal("area_ended", vslice![id]);
    }
}

pub(super) fn handler(effect: &mut Obj, boxes: &Obj, game: &mut Obj, fx: &VarDictionary) {
    static BASE: Stock = Stock::new("zz_box_effect.gd", &["on_end"]);
    static ANGRY: Stock = Stock::new("zz_box_angry.gd", &["on_end"]);
    static HARD: Stock = Stock::new("zz_box_hard.gd", &["on_end"]);
    static AREA: Stock = Stock::new("zz_box_area.gd", &["on_end"]);
    static TIME: Stock = Stock::new("zz_box_time_bomb.gd", &["on_end", "_silence"]);
    static GYM: Stock = Stock::new("zz_box_hit_the_gym.gd", &["on_end"]);
    static UPGRADE: Stock = Stock::new("zz_box_im_the_upgrade.gd", &["on_end"]);
    static SPEED: Stock = Stock::new("zz_box_speed.gd", &["on_end", "_modifier"]);
    static METEOR: Stock = Stock::new("zz_box_meteor_strike.gd", &["on_end", "_system"]);
    let stock = |kind: &Stock| kind.extends(effect) && kind.own(effect) == 0;
    let mut data = crate::any_dict::element(&entry(fx, "data"));
    if stock(&ANGRY) {
        if let Some(mut horde) = super::obj(game, "horde") {
            horde.set("box_sprinters", &(-1.0f64).to_variant());
            for key in ["box_sprint_speed", "box_attack_rate", "box_mutant_speed"] {
                horde.set(key, &1.0f64.to_variant());
            }
        }
    } else if stock(&HARD) {
        if let Some(mut horde) = super::obj(game, "horde") {
            horde.set("box_special_extra", &0i64.to_variant());
        }
    } else if stock(&AREA) {
        if let Some(ids) = data
            .get("ids")
            .and_then(|v| v.try_to::<PackedInt32Array>().ok())
        {
            for &id in ids.as_slice() {
                remove(game, i64::from(id));
            }
        }
    } else if stock(&TIME) {
        remove(game, super::int(&entry(&data, "area")));
        data.set("area", 0i64);
    } else if stock(&GYM) {
        if let Some(mut p) = player(game, fx)
            && let Some(mut arsenal) =
                super::obj(&p, "weapons").and_then(|w| super::obj(&w, "arsenal"))
            && let Some(carry) = super::obj(game, "carry")
        {
            arsenal.set("carry", &carry.get("carry"));
            p.set("carry_dirty", &true.to_variant());
        }
    } else if stock(&UPGRADE) {
        let id = entry(&data, "move").to_string();
        if !id.is_empty()
            && let Some(controller) = player(game, fx).and_then(|p| super::obj(&p, "controller"))
        {
            ZzModifiers::default().change(&controller, &id, false);
        }
    } else if stock(&SPEED) {
        let params = crate::any_dict::element(&entry(fx, "params"));
        let id = if entry(&params, "modifier").stringify() == "crawl" {
            "zz_crawl_boost"
        } else {
            "zz_move_boost"
        };
        let players = if GAME.own(game) & 2 != 0 {
            rows(&game.call("survivors", &[]))
                .iter()
                .filter_map(as_obj)
                .collect()
        } else {
            zz_asks::survivors(game)
        };
        for p in players {
            if let Some(controller) = super::obj(&p, "controller") {
                ZzModifiers::default().change(&controller, id, false);
            }
        }
    } else if stock(&METEOR) {
        if let Some(mut meteors) = super::obj(game, "sky").and_then(|s| super::obj(&s, "meteors")) {
            let id = super::int(&entry(&data, "run"));
            if METEORS.own(&meteors) != 0 {
                meteors.call("stop", vslice![id]);
            } else if let Some(mut run) = zz_asks::dict(&meteors, "_runs")
                .get(id)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
            {
                run.set("until", 0.);
            }
        }
    } else if !stock(&BASE) {
        effect.call("on_end", vslice![*boxes, *fx]);
    }
}

pub(crate) fn end(boxes: &mut Obj, gone: VarArray) {
    if gone.is_empty() {
        return;
    }
    if BOXES.own(boxes) & 1 != 0 {
        boxes.call("_end", vslice![gone]);
        return;
    }
    let Some(mut game) = super::obj(boxes, "game") else {
        return;
    };
    let mut effects = boxes.get("effects").to::<AnyArray>();
    let keep = effects
        .iter_shared()
        .filter(|v| !gone.contains(v))
        .collect::<Vec<_>>();
    effects.clear();
    for value in keep {
        effects.push(&value);
    }
    for row in gone.iter_shared() {
        let fx = crate::any_dict::element(&row);
        if let Some(mut effect) = as_obj(&entry(&fx, "handler")) {
            handler(&mut effect, boxes, &mut game, &fx);
        }
        let from = StringName::from(
            &fx.get("box")
                .unwrap_or_else(|| entry(&fx, "box_id"))
                .stringify(),
        );
        if !from.is_empty()
            && zz_asks::dict(boxes, "types").contains_key(&from.to_variant())
            && let Some(mut sounds) = super::obj(boxes, "sounds")
        {
            let id = fx.get("id").unwrap_or_else(|| entry(&fx, "what"));
            let at = fx.get("at").unwrap_or_else(|| Vector3::ZERO.to_variant());
            #[cfg(all(feature = "present", feature = "figure", feature = "volumes"))]
            if !crate::zz_own::says_again(&sounds, &["effect_end"]) {
                let mut ended = zz_asks::dict(&sounds, "_ended");
                let key = format!("{from}/{}", id.stringify());
                if !ended.contains_key(key.as_str()) {
                    ended.set(key, true);
                    crate::zz::loot::opening::sound(&mut sounds, &from, "effect_end", at.to());
                }
            } else {
                sounds.call("effect_end", vslice![from, id, at]);
            }
            #[cfg(not(all(feature = "present", feature = "figure", feature = "volumes")))]
            sounds.call("effect_end", vslice![from, id, at]);
        }
        if entry(&fx, "what").stringify() == "invulnerable"
            && let Some(p) = player(&mut game, &fx)
            && let Some(mut health) = super::obj(&p, "health")
            && !has(boxes, &p.get("player_id").to(), "invulnerable")
        {
            health.set("invulnerable", &false.to_variant());
        }
    }
    apply(boxes, &game);
    boxes.emit_signal("effects_changed", &[]);
}

pub(crate) fn round(boxes: &mut Obj) {
    if BOXES.own(boxes) & 16 != 0 {
        boxes.call("end_round", &[]);
        return;
    }
    let mut gone = VarArray::new();
    for row in rows(&boxes.get("effects")) {
        let fx = crate::any_dict::element(&row);
        let game = fx.get("impact").is_none_or(|v| v.stringify() == "game");
        if super::real(&entry(&fx, "until")) < 0.
            || (game && !entry(&fx, "survives_round").booleanize())
        {
            gone.push(&row);
        }
    }
    end(boxes, gone);
}

#[godot_api(secondary)]
impl GSSimZzBoxRules {
    #[func]
    fn end_effects(mut boxes: Obj, gone: VarArray) {
        let _entered = crate::stock::entered(&boxes, "_end");
        end(&mut boxes, gone)
    }
    #[func]
    fn end_round(mut boxes: Obj) {
        let _entered = crate::stock::entered(&boxes, "end_round");
        round(&mut boxes)
    }
}
