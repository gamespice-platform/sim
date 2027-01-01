//! Box effects on damage, and the grouped rows sent to the HUD.
use super::GSSimZzBoxRules;
use crate::{
    game_frame::{float, obj},
    stock::Stock,
    zz_asks::{list, now, player},
};
use godot::prelude::*;

type Obj = Gd<Object>;
static BOXES: Stock = Stock::new(
    "zz_boxes.gd",
    &[
        "effects_summary",
        "_who_name",
        "damage_scale_for",
        "zombie_damage",
    ],
);

fn who(game: &Obj, boxes: &mut Obj, id: &GString) -> GString {
    let name = StringName::from(id);
    if BOXES.own(boxes) & 2 != 0 {
        return boxes.call("_who_name", vslice![name]).stringify();
    }
    if name.is_empty() {
        return GString::from("everybody");
    }
    player(game, &name.to_variant())
        .map_or_else(|| id.clone(), |p| p.get("display_name").stringify())
}

pub(crate) fn summary(boxes: &mut Obj) -> VarArray {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 1 != 0 {
        return boxes
            .call("effects_summary", &[])
            .try_to()
            .unwrap_or_default();
    }
    let Some(game) = obj(boxes, "game") else {
        return VarArray::new();
    };
    let at = now(&game);
    let mut rows = VarDictionary::new();
    for effect in list(boxes, "effects")
        .iter_shared()
        .filter_map(|v| v.try_to::<VarDictionary>().ok())
    {
        let kind = effect.at("what").stringify();
        let holder = effect.at("who").stringify();
        let key = format!("{kind}|{holder}");
        let mut row = rows.get(key.as_str()).map_or_else(|| {
            let made = vdict!{"id"=>&kind, "title"=>&effect.at("title"), "stacks"=>0i64, "seconds"=>0f64,
                "who"=>&who(&game, boxes, &holder), "scale"=>1f64};
            rows.set(key.as_str(), &made);
            made
        }, |v| v.to::<VarDictionary>());
        let stacks =
            row.at("stacks").to::<i64>() + effect.get("stacks").map_or(1, |v| v.to::<i64>());
        let until = float(&effect.at("until"));
        let last = float(&row.at("seconds"));
        let seconds = if until < 0. || last < 0. {
            -1.
        } else {
            last.max(until - at)
        };
        let scale = float(&row.at("scale")) * float(&effect.at("scale"));
        row.set("stacks", stacks);
        row.set("seconds", seconds);
        row.set("scale", scale);
    }
    rows.values_array()
}

pub(crate) fn scale(boxes: &mut Obj, id: &StringName) -> f64 {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 4 != 0 {
        return float(&boxes.call("damage_scale_for", vslice![*id]));
    }
    let holder = GString::from(id);
    list(boxes, "effects")
        .iter_shared()
        .filter_map(|v| v.try_to::<VarDictionary>().ok())
        .filter(|row| row.at("what").stringify() == "damage" && row.at("who").stringify() == holder)
        .map(|row| float(&row.at("scale")))
        .product()
}

pub(crate) fn damage(
    boxes: &mut Obj,
    kind: &StringName,
    maximum: f64,
    mut amount: f64,
    by: &StringName,
) -> f64 {
    if !BOXES.extends(boxes) || BOXES.own(boxes) & 8 != 0 {
        return float(&boxes.call("zombie_damage", vslice![*kind, maximum, amount, *by]));
    }
    static INSTANT: Stock = Stock::new("zz_box_instakill.gd", &["modify_zombie_damage"]);
    static BASE: Stock = Stock::new("zz_box_effect.gd", &["modify_zombie_damage"]);
    for row in list(boxes, "effects")
        .iter_shared()
        .filter_map(|v| v.try_to::<VarDictionary>().ok())
    {
        let holder = row.at("who").stringify();
        if !holder.is_empty() && holder != GString::from(by) {
            continue;
        }
        let Some(mut handler) = row.get("handler").and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        if INSTANT.extends(&handler) && INSTANT.own(&handler) == 0 {
            if kind == &StringName::from("common") || kind == &StringName::from("sleeper") {
                amount = amount.max(maximum * 2. + 1.);
            } else {
                let scale = row
                    .get("data")
                    .and_then(|v| v.try_to::<VarDictionary>().ok())
                    .and_then(|data| data.get("special"))
                    .map_or(4., |v| float(&v));
                amount *= scale;
            }
        } else if !BASE.extends(&handler) || BASE.own(&handler) != 0 {
            amount = float(&handler.call(
                "modify_zombie_damage",
                vslice![*boxes, row, *kind, maximum, amount],
            ));
        }
    }
    amount
}

#[godot_api(secondary)]
impl GSSimZzBoxRules {
    #[func]
    fn effects_summary(mut boxes: Obj) -> VarArray {
        let _entered = crate::stock::entered(&boxes, "effects_summary");
        summary(&mut boxes)
    }

    #[func]
    fn damage_scale(mut boxes: Obj, player_id: StringName) -> f64 {
        let _entered = crate::stock::entered(&boxes, "damage_scale_for");
        scale(&mut boxes, &player_id)
    }

    #[func]
    fn zombie_damage(
        mut boxes: Obj,
        kind: StringName,
        maximum: f64,
        amount: f64,
        by: StringName,
    ) -> f64 {
        let _entered = crate::stock::entered(&boxes, "zombie_damage");
        damage(&mut boxes, &kind, maximum, amount, &by)
    }
}
