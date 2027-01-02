//! A weapon switch or armour change picks the next footstep's gear layer.
use super::*;
type Obj = Gd<Object>;
static GEAR: Stock = Stock::new(
    "fc_presentation_vars_and_frame.gd",
    &["gear_of", "_wear", "_wear_armour"],
);
static STEPS: Stock = Stock::new("gs_audio_footsteps.gd", &["set_gear"]);
static CATALOGUE: Stock = Stock::new("gs_weapon_catalogue.gd", &["get_def", "_ensure_indexed"]);
static AVATAR: Stock = Stock::new("gs_avatar.gd", &["part_in"]);
pub(in crate::fc_tick) fn kind(presentation: &mut Obj, player: &Obj) -> StringName {
    if GEAR.own(presentation) & 1 != 0 {
        return presentation.call("gear_of", vslice![*player]).to();
    }
    if let Some(arsenal) = object(player, "arsenal") {
        let def = if !player.get("mirrored").booleanize() {
            as_object(&crate::held_slot::current_def(&arsenal))
        } else {
            let id = player.get("mirror_weapon");
            object(&arsenal, "catalogue").and_then(|mut catalogue| {
                if id.stringify().is_empty() {
                    return None;
                }
                if CATALOGUE.own(&catalogue) != 0 || !catalogue.get("_indexed").booleanize() {
                    return catalogue.call("get_def", vslice![id]).try_to().ok();
                }
                catalogue
                    .get("_by_id")
                    .to::<VarDictionary>()
                    .get(&id)?
                    .try_to()
                    .ok()
            })
        };
        if let Some(def) = def {
            let name = match def.get("slot").to::<i64>() {
                1 => "melee",
                2 => "pistol",
                3 => "rifle",
                4 if !crate::fc_tick::global("AwWeaponIds")
                    .is_some_and(|ids| ids.get("_thrown_before_heavy").booleanize()) =>
                {
                    "heavy"
                }
                _ => "",
            };
            if !name.is_empty() {
                return StringName::from(name);
            }
        }
    }
    if player.get("chute_worn").booleanize()
        || object(player, "health").is_some_and(|h| crate::game_frame::num(&h, "armour") > 0.)
    {
        return StringName::from("tactical");
    }
    if let Some(mut avatar) = object(player, "avatar") {
        let body = StringName::from("body");
        let part = if AVATAR.own(&avatar) != 0 {
            avatar.call("part_in", vslice![body]).stringify()
        } else {
            avatar
                .get("parts")
                .to::<VarDictionary>()
                .get(&body)
                .map_or_else(GString::new, |v| v.stringify())
        };
        let kit = presentation
            .get_script()
            .and_then(|s| object(&s.clone().upcast(), "FcStepGear"))
            .and_then(|class| class.get("kit_bodies").try_to::<Array<StringName>>().ok());
        if kit.is_some_and(|parts| parts.contains(&StringName::from(&part))) {
            return StringName::from("tactical");
        }
    }
    StringName::from("light")
}
pub(in crate::fc_tick) fn update(presentation: &mut Obj, player: &Obj) {
    let Some(mut steps) = object(presentation, "steps") else {
        return;
    };
    let gear = kind(presentation, player);
    if STEPS.own(&steps) != 0 {
        steps.call("set_gear", vslice![*player, gear]);
    } else {
        steps.get("_gear").call("set", vslice![*player, gear]);
    }
}
fn connect(source: &mut Obj, name: &str, call: &Callable) {
    if source.has_signal(name) && !source.is_connected(name, call) {
        source.connect(name, call);
    }
}
pub(super) fn follow(presentation: &mut Obj, mut player: Obj) {
    let custom = GEAR.own(presentation);
    let Some(native) = object(presentation, "_walkers") else {
        return;
    };
    let wear = if custom & 2 != 0 {
        Callable::from_object_method(presentation, "_wear").bindv(&varray![&player])
    } else {
        Callable::from_object_method(&native, "wear_gear").bindv(&varray![&*presentation, &player])
    };
    let armour = if custom & 4 != 0 {
        Callable::from_object_method(presentation, "_wear_armour").bindv(&varray![&player])
    } else {
        Callable::from_object_method(&native, "wear_armour")
            .bindv(&varray![&*presentation, &player])
    };
    connect(&mut player, "mirror_weapon_changed", &wear);
    if let Some(mut arsenal) = object(&player, "arsenal") {
        connect(&mut arsenal, "held_changed", &wear);
    }
    if let Some(mut health) = object(&player, "health") {
        connect(&mut health, "armour_changed", &armour);
    }
    if custom & 2 != 0 {
        presentation.call("_wear", vslice![player]);
    } else {
        update(presentation, &player);
    }
}
