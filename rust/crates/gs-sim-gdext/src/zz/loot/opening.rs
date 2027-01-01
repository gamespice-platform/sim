//! Opening a box consumes its authored draw sequence. The wild and double
//! rolls draw only from eligible types, and a refused placement stops the run.
use super::{
    Obj, Rng, TAU, dict, drop_box, drop_weight, flag, float, list, num, obj, pair, random_type,
};
use crate::{stock::Stock, zz_tick::GSSimZzTick};
use godot::prelude::*;

static BOXES: Stock = Stock::new(
    "zz_boxes.gd",
    &[
        "open",
        "run",
        "_do_turret",
        "_do_effect",
        "_do_message",
        "_do_random",
        "_do_drop_boxes",
        "_pick",
        "_chaos_pick",
        "_places",
        "title_of",
    ],
);
static SOUNDS: Stock = Stock::new("gs_box_sounds.gd", &["fire", "slot_of", "sound_id_of"]);

pub(crate) fn sound(sounds: &mut Obj, kind: &StringName, event: &str, at: Vector3) {
    let event = StringName::from(event);
    if !SOUNDS.extends(sounds) || SOUNDS.own(sounds) != 0 {
        sounds.call("fire", vslice![*kind, event, at]);
        return;
    }
    let slot = dict(sounds, "_slots")
        .get(kind)
        .and_then(|v| v.to::<VarDictionary>().get(&event))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let id = if slot.get("enabled").is_some_and(|v| !v.booleanize()) {
        StringName::default()
    } else {
        StringName::from(format!("boxslot_{kind}_{event}").as_str())
    };
    let mut handle = 0;
    if let Some(mut manager) = obj(sounds, "manager")
        && !id.is_empty()
        && dict(sounds, "_installed").contains_key(&id)
    {
        let mut rng = sounds.get("_rng").to::<Rng>();
        let pitch = 1.
            + f64::from(rng.randf_range(-1., 1.))
                * slot.get("pitch_jitter").map_or(0., |v| float(&v));
        let volume = slot.get("volume").map_or(1., |v| float(&v));
        let ui = slot.get("mode").is_some_and(|v| v.to_string() == "ui")
            || (slot.is_empty() && event == "effect_end");
        if !crate::zz_own::says_again(&manager, &["play", "play_at"])
            && let Ok(desk) = manager
                .get("desk")
                .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
        {
            handle = desk.bind().start(
                id.clone(),
                if ui { Vector3::ZERO } else { at },
                !ui,
                volume,
                pitch,
            );
        } else if ui {
            handle = manager.call("play", vslice![id, volume, pitch]).to();
        } else {
            handle = manager.call("play_at", vslice![id, at, volume, pitch]).to();
        }
    }
    sounds.emit_signal("event_fired", vslice![*kind, event, at, id, handle]);
}

fn places(boxes: &mut Obj, id: &StringName) -> bool {
    if BOXES.own(boxes) & 512 != 0 {
        return boxes.call("_places", vslice![*id]).booleanize();
    }
    let Some(row) = dict(boxes, "types").get(id) else {
        return false;
    };
    row.to::<VarDictionary>()
        .at("outcomes")
        .to::<VarArray>()
        .iter_shared()
        .any(|outcome| {
            outcome
                .to::<VarDictionary>()
                .at("actions")
                .to::<VarArray>()
                .iter_shared()
                .any(|action| {
                    action
                        .to::<VarDictionary>()
                        .get("do")
                        .is_some_and(|v| v.to_string() == "turret")
                })
        })
}

fn chaos(boxes: &mut Obj, rng: &mut Rng) -> StringName {
    if BOXES.own(boxes) & 256 != 0 {
        return boxes.call("_chaos_pick", &[]).to();
    }
    let source = StringName::from("map");
    let found = list(boxes, "order")
        .iter_shared()
        .map(|v| v.to::<StringName>())
        .filter(|id| drop_weight(boxes, id, &source) > 0. && !places(boxes, id))
        .collect::<Vec<_>>();
    if found.is_empty() {
        return StringName::default();
    }
    found[rng.randi_range(0, found.len() as i32 - 1) as usize].clone()
}

fn pick(boxes: &mut Obj, rng: &mut Rng, outcomes: &VarArray) -> VarDictionary {
    if BOXES.own(boxes) & 128 != 0 {
        return boxes.call("_pick", vslice![*outcomes]).to();
    }
    let weight = |v: Variant| float(&v.to::<VarDictionary>().at("weight"));
    let mut roll = f64::from(rng.randf()) * outcomes.iter_shared().map(weight).sum::<f64>();
    for row in outcomes.iter_shared() {
        roll -= weight(row.clone());
        if roll <= 0. {
            return row.to();
        }
    }
    outcomes.at(outcomes.len() - 1).to()
}

fn chance(boxes: &Obj, config: &Obj, rng: &mut Rng, key: &str) -> bool {
    let roll = f64::from(rng.randf());
    roll < pair(
        boxes,
        rng,
        num(config, key),
        num(config, &format!("{key}_max")),
    )
}

pub(crate) fn open(boxes: &mut Obj, mut id: StringName, player: &Obj, at: Vector3, bonus: bool) {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 1 != 0 {
        boxes.call("open", vslice![id, *player, at, bonus]);
        return;
    }
    let types = dict(boxes, "types");
    if !types.contains_key(&id) {
        return;
    }
    let Some(game) = obj(boxes, "game") else {
        return;
    };
    let (Some(config), Some(mut sounds)) = (obj(&game, "config"), obj(boxes, "sounds")) else {
        return;
    };
    let mut rng = boxes.get("_rng").to::<Rng>();
    if !bonus && chance(boxes, &config, &mut rng, "box_chaos_wild") {
        let other = chaos(boxes, &mut rng);
        if !other.is_empty() && !places(boxes, &id) {
            id = other;
        }
    }
    let row = types.at(&id).to::<VarDictionary>();
    let outcome = pick(boxes, &mut rng, &row.at("outcomes").to());
    let extreme = !bonus && chance(boxes, &config, &mut rng, "box_chaos_extreme");
    let ctx = vdict! {"opener"=>player,"at"=>at,"box"=>&id,"bonus"=>bonus,"extreme"=>extreme};
    sound(&mut sounds, &id, "open", at);
    boxes.set("_open_box", &id.to_variant());
    boxes.set("_open_at", &at.to_variant());
    boxes.set("_extreme", &extreme.to_variant());
    run(boxes, &outcome.at("actions").to(), &ctx);
    boxes.set("_extreme", &false.to_variant());
    boxes.set("_open_box", &StringName::default().to_variant());
    if ctx.get("refused").is_some_and(|v| v.booleanize()) {
        sound(&mut sounds, &id, "deny", at);
        return;
    }
    sound(&mut sounds, &id, "reward", at);
    let title = if BOXES.own(boxes) & 1024 != 0 {
        boxes.call("title_of", vslice![id]).stringify()
    } else {
        row.get("title")
            .map_or_else(|| GString::from(&id), |v| v.stringify())
    };
    let who = player.get("player_id");
    let message = format!("{} opened {title}", player.get("display_name").stringify());
    boxes.emit_signal(
        "opened",
        vslice![who, id, outcome.at("title").stringify(), message],
    );
    if let Some(mut progress) = obj(&game, "progress") {
        crate::zz::progress::event(&mut progress, &who, 5);
    }
    if !bonus && chance(boxes, &config, &mut rng, "box_chaos_double") {
        let other = chaos(boxes, &mut rng);
        if !other.is_empty() {
            open(boxes, other, player, at, true);
        }
    }
}

fn drop_more(boxes: &mut Obj, action: &VarDictionary, at: Vector3, rng: &mut Rng) {
    let raw = action.get("count").unwrap_or_else(|| 2i64.to_variant());
    let count = if let Ok(range) = raw.try_to::<VarArray>() {
        if range.is_empty() {
            return;
        }
        rng.randi_range(range.at(0).to(), range.at(range.len() - 1).to())
    } else {
        raw.to::<i32>()
    };
    let id = action
        .get("type")
        .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
    let types = dict(boxes, "types");
    for _ in 0..count {
        let kind = if types.contains_key(&id) {
            id.clone()
        } else {
            random_type(boxes, &StringName::from("map"), rng)
        };
        let angle = f64::from(rng.randf()) * TAU;
        let point = at
            + Vector3::new(angle.cos() as f32, 0., angle.sin() as f32) * rng.randf_range(1., 2.5);
        drop_box(boxes, &kind, point);
    }
}

fn run(boxes: &mut Obj, actions: &VarArray, ctx: &VarDictionary) {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 2 != 0 {
        boxes.call("run", vslice![*actions, *ctx]);
        return;
    }
    let Some(mut game) = obj(boxes, "game") else {
        return;
    };
    let mut rng = boxes.get("_rng").to::<Rng>();
    for raw in actions.iter_shared() {
        let action = raw.to::<VarDictionary>();
        let verb = action
            .get("do")
            .map_or_else(String::new, |v| v.stringify().to_string());
        let mask = match verb.as_str() {
            "turret" => 4,
            "effect" => 8,
            "message" => 16,
            "random" => 32,
            "drop_boxes" => 64,
            _ => continue,
        };
        if BOXES.own(boxes) & mask != 0 {
            boxes.call(format!("_do_{verb}").as_str(), vslice![action, *ctx]);
            continue;
        }
        match verb.as_str() {
            "turret" => crate::zz::turrets::placement::action(boxes, &mut game, &action, ctx),
            "effect" => {
                let effect = action
                    .get("name")
                    .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
                let id = ctx
                    .get("box")
                    .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
                crate::zz_rules_box::activate::activate(boxes, &effect, &id, ctx);
            }
            "drop_boxes" => drop_more(boxes, &action, ctx.at("at").to(), &mut rng),
            "message" => {
                let who = ctx
                    .get("opener")
                    .and_then(|v| crate::zz_tick::as_obj(&v))
                    .map_or_else(
                        || "Somebody".to_owned(),
                        |player| player.get("display_name").stringify().to_string(),
                    );
                let mut text = action
                    .get("text")
                    .map_or_else(String::new, |v| v.stringify().to_string());
                if who == "You" {
                    text = text
                        .replace("{name} is ", "You are ")
                        .replace("{name} has ", "You have ");
                }
                game.emit_signal("notice", vslice![text.replace("{name}", &who)]);
            }
            "random" => {
                let mut choices = action
                    .get("choices")
                    .map_or_else(VarArray::new, |v| v.to::<VarArray>().duplicate_shallow());
                let count = action
                    .get("pick")
                    .map_or(1, |v| v.to::<i64>())
                    .min(choices.len() as i64);
                for _ in 0..count {
                    let at = rng.randi_range(0, choices.len() as i32 - 1) as usize;
                    run(boxes, &choices.at(at).to(), ctx);
                    choices.remove(at);
                }
            }
            _ => {}
        }
    }
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn open_box(mut boxes: Obj, id: StringName, player: Obj, at: Vector3, bonus: bool) {
        let _entered = crate::stock::entered(&boxes, "open");
        open(&mut boxes, id, &player, at, bonus);
    }

    #[func]
    fn box_actions(mut boxes: Obj, actions: VarArray, ctx: VarDictionary) {
        let _entered = crate::stock::entered(&boxes, "run");
        run(&mut boxes, &actions, &ctx);
    }
}
