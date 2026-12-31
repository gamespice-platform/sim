//! `ZeeHeldFigure`: the Zee weapon in somebody else's hand, its arms and its kick.
use super::super::{hand_model, rig_hooks::GSSimRigHooks};
use super::{Obj, shot, switching, table, world};
use crate::stock::Stock;
use godot::classes::Script;
use godot::prelude::*;

static FIGURE: Stock = Stock::new(
    "zee_held_figure.gd",
    &[
        "_art_for",
        "_held_shown",
        "_held_updated",
        "_forced_hold",
        "_kicked",
        "_set_hold_kind",
    ],
);
/// Its people sit and dance: no gun arms meanwhile, unless a class above it says otherwise.
static ZOMBIE: Stock = Stock::new("zz_figure.gd", &["_forced_hold"]);
/// Wipeout's people hold a carried prop in both arms.
static CARRIER: Stock = Stock::new("wo_figure.gd", &["_forced_hold"]);
static PERSON: Stock = Stock::new("gs_humanoid_figure.gd", &["set_hold"]);
const ART_FOR: u32 = 1;
const SHOWN: u32 = 2;
const UPDATED: u32 = 4;
const FORCED: u32 = 8;
const KICKED: u32 = 16;
const ARMS: u32 = 32;
const MODEL: &str = "res://addons/zee_weapons/view/zee_world_model.gd";
/// `ZeeWeaponNet.KIND_SWING`.
const SWING: i64 = 2;
/// `GSHumanoidFigure.Hold`, and `ZeeHeldFigure.HOLD_FROM_WEAPON`.
const NONE: i64 = 0;
const GUN: i64 = 1;
const MELEE: i64 = 2;
const FROM_WEAPON: i64 = -1;

fn object(of: &Obj, key: &str) -> Option<Obj> {
    of.get(key)
        .try_to::<Obj>()
        .ok()
        .filter(Gd::is_instance_valid)
}

/// The art table's pose of a weapon, a rifle's for an id it does not have.
fn pose_of(id: &StringName) -> StringName {
    table()
        .and_then(|rows| rows.get(id))
        .and_then(|art| art.try_to::<Obj>().ok())
        .map_or_else(|| "rifle".into(), |art| art.get("pose").to())
}

fn built(figure: &mut Obj) -> Option<Obj> {
    if let Some(held) = object(figure, "held") {
        return Some(held);
    }
    let mut held = godot::tools::try_load::<Script>(MODEL)
        .ok()?
        .call("new", &[])
        .try_to::<Gd<Node3D>>()
        .ok()?;
    held.set_name("Held");
    // The games play somebody else's shot from their own counter, by kind; the hand draws the flash and the tracer.
    held.set("sounds", &false.to_variant());
    if !held.call("attach_to", &vslice![figure]).booleanize() {
        held.free();
        return None;
    }
    figure.set("held", &held.to_variant());
    Some(held.upcast())
}

/// The arms the person holds the weapon with: the game's own, a gun's, a melee weapon's or empty hands.
fn arms(figure: &mut Obj, own: u32) {
    if own & ARMS != 0 {
        figure.call("_set_hold_kind", &[]);
    } else {
        stock_arms(figure, own);
    }
}

fn stock_arms(figure: &mut Obj, own: u32) {
    let Some(mut person) = object(figure, "person") else {
        return;
    };
    // Written over every clip but a gun's, the arms would flatten a dance or a sit.
    let forced = if ZOMBIE.extends(figure) && ZOMBIE.own(figure) == 0 {
        match person.get("action").stringify().to_string().as_str() {
            "sit" | "dance" => NONE,
            _ => FROM_WEAPON,
        }
    } else if CARRIER.extends(figure) && CARRIER.own(figure) == 0 {
        if figure.get("carrying").booleanize() {
            GUN
        } else {
            FROM_WEAPON
        }
    } else if own & FORCED != 0 {
        figure.call("_forced_hold", &[]).to::<i64>()
    } else {
        FROM_WEAPON
    };
    let id = figure.get("holding").to::<StringName>();
    let kind = if forced != FROM_WEAPON {
        forced
    } else if id.is_empty()
        || !object(figure, "held").is_some_and(|held| held.get("visible").booleanize())
    {
        NONE
    } else {
        match pose_of(&id).to_string().as_str() {
            "melee" => MELEE,
            "thrown" => NONE,
            _ => GUN,
        }
    };
    if PERSON.extends(&person) && PERSON.own(&person) == 0 {
        person.set("hold", &kind.to_variant());
    } else {
        person.call("set_hold", &vslice![kind]);
    }
}

/// Draws `id` in the figure's right hand, or nothing for an empty id. The model is equipped again only when the id is not
/// the one it draws.
pub(crate) fn hold(figure: &mut Obj, id: &StringName, off: bool, reloading: bool) {
    let own = FIGURE.own(figure);
    figure.set("holding", &id.to_variant());
    figure.set("reloading_now", &(reloading && !id.is_empty()).to_variant());
    if id.is_empty() {
        if let Some(mut held) = object(figure, "held") {
            held.set("visible", &false.to_variant());
        }
        arms(figure, own);
        return;
    }
    let Some(mut held) = built(figure) else {
        return;
    };
    if held.get("_id").to::<StringName>() != *id {
        let art = table()
            .and_then(|rows| rows.get(id))
            .and_then(|art| art.try_to::<Obj>().ok());
        if let Some(art) = art {
            let art = if own & ART_FOR != 0 {
                figure
                    .call("_art_for", &vslice![id, art])
                    .try_to::<Obj>()
                    .ok()
            } else {
                Some(art)
            };
            hand_model::zee_world(&mut held, art);
        } else {
            held.call("clear", &[]);
        }
    }
    let shown = own & SHOWN == 0 || figure.call("_held_shown", &[]).booleanize();
    held.set("visible", &shown.to_variant());
    if world(&held, 2) {
        switching(&mut held, off);
    } else {
        held.call("on_switching", &vslice![off]);
    }
    arms(figure, own);
    if own & UPDATED != 0 {
        figure.call("_held_updated", &vslice![off]);
    }
}

/// How far a watched gun kicks per kind of use: the real recoil is on an outcome that does not travel.
fn recoil(kind: i64) -> Vector2 {
    match kind {
        SWING => Vector2::new(1.2, 0.0),
        3 | 5 => Vector2::new(2.0, 0.0),
        4 => Vector2::new(0.05, 0.0),
        _ => Vector2::new(0.6, 0.1),
    }
}

/// The weapon in the hand was used: one kick however many times, and the person's slash for a swing.
pub(crate) fn fired(figure: &mut Obj, times: i64, kind: i64) {
    if times <= 0 {
        return;
    }
    let Some(mut held) = object(figure, "held").filter(|h| h.get("visible").booleanize()) else {
        return;
    };
    if world(&held, 1)
        && let Ok(mut model) = held.clone().try_cast::<Node3D>()
    {
        shot::fired(&mut model, recoil(kind), kind, true);
    } else {
        held.call("on_fired", &vslice![recoil(kind), kind]);
    }
    if FIGURE.own(figure) & KICKED != 0 {
        figure.call("_kicked", &vslice![kind]);
    }
    if kind == SWING
        && let Some(mut person) = object(figure, "person")
    {
        #[cfg(feature = "figure")]
        crate::figure_strike::throw_in_hand(&mut person, false);
        #[cfg(not(feature = "figure"))]
        person.call("swing", &vslice![StringName::from("slash")]);
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn zee_hold(mut figure: Obj, id: StringName, switching: bool, reloading: bool) {
        hold(&mut figure, &id, switching, reloading);
    }
    #[func]
    fn zee_hold_arms(mut figure: Obj) {
        let own = FIGURE.own(&figure);
        stock_arms(&mut figure, own);
    }
    #[func]
    fn zee_hold_pose(id: StringName) -> StringName {
        pose_of(&id)
    }
    #[func]
    fn zee_hold_fired(mut figure: Obj, times: i64, kind: i64) {
        fired(&mut figure, times, kind);
    }
}
