//! What Zombie Zone's survivor script (`zz_player.gd`) and downed rules answer, computed from their properties, so
//! the per-tick ports run no script for a stock survivor. A script that says one of these again is still asked.

use std::cell::RefCell;
use std::collections::HashMap;

#[cfg(not(feature = "survivors"))]
use godot::classes::ClassDb;
use godot::classes::Node;
use godot::prelude::*;

/// `ZzPlayer.Life.DOWN`.
const DOWN: i64 = 1;
/// Eye heights of `ZzPlayer`: on the floor, standing, crouched.
const EYE_DOWN: f32 = 0.45;
const EYE_UP: f64 = 1.6256;
const EYE_CROUCHED: f64 = 1.372 - 0.15;

thread_local! {
    static AGAIN: RefCell<HashMap<(i64, &'static str), bool>> = RefCell::new(HashMap::new());
}

fn object(of: Variant) -> Option<Gd<Object>> {
    of.try_to().ok()
}

/// Whether `of`'s script says one of `methods` again over the script it extends (the method listed more than once),
/// or is not GDScript. A script's methods do not change while it is loaded. A method of `of` that is
/// [`crate::stock::entered`] does not count.
pub fn says_again(of: &Gd<Object>, methods: &[&'static str]) -> bool {
    let Some(script) = of.get_script() else {
        return false;
    };
    if !script.is_class("GDScript") {
        return true;
    }
    let id = script.instance_id().to_i64();
    let own = of.instance_id().to_i64();
    methods.iter().any(|&method| {
        if crate::stock::is_entered(own, method) {
            return false;
        }
        if let Some(known) = AGAIN.with(|a| a.borrow().get(&(id, method)).copied()) {
            return known;
        }
        let again = script
            .get_script_method_list()
            .iter_shared()
            .filter(|m| m.get("name").is_some_and(|n| n.to_string() == method))
            .count()
            > 1;
        AGAIN.with(|a| a.borrow_mut().insert((id, method), again));
        again
    })
}

/// `ZzPlayer.can_crawl_now`: the downed rules' answer for the kind of weapon in hand.
pub fn can_crawl_now(player: &Gd<Object>) -> bool {
    let mut asked = player.clone();
    let mut ask = move || asked.call("can_crawl_now", &[]).booleanize();
    if says_again(player, &["can_crawl_now", "downed_kind", "held_id"]) {
        return ask();
    }
    let Some(rules) = object(player.get("downed_rules")) else {
        return true;
    };
    if says_again(&rules, &["can_crawl"]) {
        return ask();
    }
    // A mirrored body has no rig: its remembered id is the script's to read (it never simulates).
    let rig = object(player.get("weapons")).or_else(|| {
        let node = player.clone().try_cast::<Node>().ok()?;
        node.get_node_or_null("Weapons").map(Gd::upcast)
    });
    let Some(rig) = rig else { return ask() };
    let mut primary = false;
    if let Some(arsenal) = object(rig.get("arsenal")) {
        if says_again(&arsenal, &["current", "current_def"]) {
            return ask();
        }
        let tags = arsenal
            .get("_slots")
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|slots| slots.get(&arsenal.get("_current")))
            .and_then(object)
            .and_then(|slot| object(slot.get("def")))
            .and_then(|def| def.get("tags").try_to::<Array<StringName>>().ok());
        if let Some(tags) = tags {
            let has = |tier: &str| tags.contains(&StringName::from(tier));
            primary = !has("sidearm") && (has("primary") || has("heavy"));
        }
    }
    let rule = if primary {
        "crawl_primary"
    } else {
        "crawl_pistol"
    };
    rules.get(rule).booleanize()
}

/// `ZzPlayer.eye_position`, over the motor's state.
pub fn eye_position(player: &Gd<Object>, state: &Gd<Object>) -> Vector3 {
    if says_again(player, &["eye_position"]) {
        return player
            .clone()
            .call("eye_position", &[])
            .try_to()
            .unwrap_or_default();
    }
    let feet: Vector3 = crate::fps_state::get(state, "position")
        .try_to()
        .unwrap_or_default();
    let up = if player.get("life").try_to_relaxed::<i64>().unwrap_or(0) == DOWN {
        EYE_DOWN
    } else {
        let crouch: f64 = crate::fps_state::get(state, "crouch_fraction")
            .try_to_relaxed()
            .unwrap_or(0.0);
        (EYE_UP + (EYE_CROUCHED - EYE_UP) * crouch) as f32
    };
    feet + Vector3::new(0.0, up, 0.0)
}

/// `ZzPlayerState.level_at`: the water level over `feet`, from gs-sim's copy of the map's water.
pub fn level_at(
    player: &mut Gd<Object>,
    feet: Vector3,
    eye: Vector3,
    swim: &Gd<Object>,
    dry: i64,
) -> i64 {
    if says_again(player, &["level_at"]) {
        let with = [feet.to_variant(), eye.to_variant()];
        return player.call("level_at", &with).try_to().unwrap_or(dry);
    }
    #[cfg(feature = "survivors")]
    {
        use crate::survivors::GSSimWaterBoxes;
        let native = player
            .get("water_native")
            .try_to::<Gd<GSSimWaterBoxes>>()
            .unwrap_or_else(|_| {
                let mut native = GSSimWaterBoxes::new_gd();
                native.bind_mut().load(player.get("water").to());
                player.set("water_native", &native.to_variant());
                native
            });
        return native
            .bind()
            .level(feet, eye, swim.get("waist").to::<f64>());
    }
    #[cfg(not(feature = "survivors"))]
    let mut water = match object(player.get("water_native")) {
        Some(water) => water,
        None => {
            let made = ClassDb::singleton().instantiate("GSSimWaterBoxes");
            let Ok(mut water) = made.try_to::<Gd<Object>>() else {
                return dry;
            };
            water.call("load", &[player.get("water")]);
            player.set("water_native", &made);
            water
        }
    };
    #[cfg(not(feature = "survivors"))]
    let with = [feet.to_variant(), eye.to_variant(), swim.get("waist")];
    #[cfg(not(feature = "survivors"))]
    water.call("level", &with).try_to().unwrap_or(dry)
}
