//! Native end of a live view model's hands_reached signal.
use super::{GSSimViewFollow, dict, model_of, object};
use crate::stock::Stock;
use godot::classes::{Node3D, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
static GRIP: Stock = Stock::new("gs_view_grip.gd", &["is_valid", "is_two_hand"]);

pub(super) fn valid(grip: &mut Obj) -> bool {
    if !GRIP.extends(grip) || GRIP.own(grip) & 1 != 0 {
        return grip.call("is_valid", &[]).booleanize();
    }
    grip.get("anchor")
        .try_to::<Gd<Node3D>>()
        .is_ok_and(|node| node.is_instance_valid() && node.is_inside_tree())
        && grip.get("grip").to::<Vector3>().is_finite()
}

pub(super) fn two(grip: &mut Obj) -> bool {
    if !GRIP.extends(grip) || GRIP.own(grip) & 2 != 0 {
        return grip.call("is_two_hand", &[]).booleanize();
    }
    grip.get("support").to::<Vector3>().is_finite()
}

pub(super) fn rule(host: &Obj) -> f64 {
    let Some(mut rules) = object(host, "rules").filter(|r| r.has_method("rule")) else {
        return 0.0;
    };
    static GAME: Stock = Stock::new("fc_game_combat.gd", &["rule"]);
    if GAME.extends(&rules) && GAME.own(&rules) == 0 {
        return rules
            .get("movement_rules")
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|values| values.get("fp_arms"))
            .and_then(|v| super::num(&v))
            .unwrap_or(0.);
    }
    super::num(&rules.call("rule", &vslice!["fp_arms"])).unwrap_or(0.)
}

fn art(host: &Obj) -> Option<Obj> {
    let mut rig = object(&object(host, "body")?, "weapons")?;
    static RIG: Stock = Stock::new("aw_weapon_rig_aim.gd", &["current_art"]);
    if !RIG.extends(&rig) || RIG.own(&rig) != 0 {
        return rig.call("current_art", &[]).try_to().ok();
    }
    let model = model_of(host)?;
    object(&model, "_source_art").or_else(|| object(&model, "_art"))
}

fn kind(script: &Obj, pose: &StringName, art: Option<Obj>) -> StringName {
    let kinds = dict(script, "hand_kinds");
    let poses = dict(script, "POSE_KINDS");
    #[cfg(feature = "arms")]
    return crate::arms::GSSimViewArms::hand_kind(art, kinds, pose.clone(), poses);
    #[cfg(not(feature = "arms"))]
    {
        let id = art.map_or_else(|| StringName::default().to_variant(), |a| a.get("id"));
        kinds
            .get(&id)
            .or_else(|| poses.get(pose))
            .and_then(|v| v.try_to().ok())
            .unwrap_or_else(|| "rifle".into())
    }
}

#[godot_api(secondary)]
impl GSSimViewFollow {
    #[func]
    fn reached(
        &self,
        anchor: Option<Gd<Node3D>>,
        at: Vector3,
        fore: Vector3,
        pose: StringName,
        host: Gd<Node3D>,
    ) {
        let Some(anchor) = anchor else { return };
        let mut fields = host.clone().upcast::<Object>();
        let Some(mut arms) = object(&fields, "arms") else {
            return;
        };
        let one = matches!(pose.to_string().as_str(), "melee" | "thrown" | "fists");
        let grip = object(&fields, "_grip")
            .filter(|g| g.get("anchor") == anchor.to_variant() && two(&mut g.clone()) != one);
        if grip.is_none() {
            let Ok(mut class) =
                try_load::<Script>("res://addons/gs_player_char/core/gs_view_grip.gd")
            else {
                return;
            };
            let Ok(mut grip) = class.call("new", &[]).try_to::<Obj>() else {
                return;
            };
            grip.set("anchor", &anchor.to_variant());
            grip.set("grip", &at.to_variant());
            if !one {
                grip.set("support", &fore.to_variant());
            }
            fields.set("_grip", &grip.to_variant());
            #[cfg(feature = "arms")]
            if let Ok(mut node) = arms.clone().try_cast::<Node3D>() {
                crate::arms_tick::set_held(&mut node, grip.to_variant());
            } else {
                arms.call("set_held", &vslice![grip]);
            }
            #[cfg(not(feature = "arms"))]
            arms.call("set_held", &vslice![grip]);
        }
        let art = art(&fields);
        let mut name = fields.get("_kind").to::<StringName>();
        if name.is_empty()
            || fields.get("_pose") != pose.to_variant()
            || fields.get("_kind_art") != art.to_variant()
        {
            fields.set("_pose", &pose.to_variant());
            fields.set("_kind_art", &art.to_variant());
            let Some(script) = &self.script else { return };
            name = kind(script, &pose, art);
            fields.set("_kind", &name.to_variant());
        }
        self.hands(host, anchor, at, fore, pose, name);
    }
}
