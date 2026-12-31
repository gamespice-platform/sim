//! The presentation shares a report player between all the remote hands on this screen.
use super::GSSimFcRecoil;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static PRESENT: Stock = Stock::new(
    "fc_presentation_vars_and_frame.gd",
    &["remote_shot", "_share_shots_with"],
);
static SETUP: Stock = Stock::new(
    "fc_presentation_setup.gd",
    &["_remote_shot", "register_late", "_hush_others"],
);
static FX: Stock = Stock::new("aw_shot_fx.gd", &[]);
static SHOTS: Stock = Stock::new("gs_shot_player.gd", &["fire", "has_shot", "warm_shot"]);

#[godot_api(secondary)]
impl GSSimFcRecoil {
    #[func(gd_self)]
    fn share_shots(this: Gd<Self>, mut hand: Gd<Node>, view: Obj) {
        let listener = if PRESENT.own(&view) & 2 != 0 {
            view.callable("_share_shots_with")
        } else {
            this.callable("share_child").bind(&vslice![view])
        };
        if !hand.is_connected("child_entered_tree", &listener) {
            hand.connect("child_entered_tree", &listener);
        }
    }

    #[func(gd_self)]
    fn share_child(this: Gd<Self>, mut child: Gd<Node>, view: Obj) {
        if !FX.extends(&child) {
            return;
        }
        let report = if PRESENT.own(&view) & 1 != 0 {
            view.callable("remote_shot")
        } else {
            this.callable("remote_shot").bind(&vslice![view])
        };
        child.set("shot_sound", &report.to_variant());
        child.set("layered_shots", &false.to_variant());
    }

    #[func]
    fn remote_shot(
        &self,
        id: StringName,
        kind: StringName,
        at: Vector3,
        _indoors: bool,
        view: Obj,
    ) -> bool {
        Self::remote_stock(view, id, kind, at)
    }

    #[func]
    fn remote_stock(mut view: Obj, id: StringName, kind: StringName, at: Vector3) -> bool {
        if view.get("_first_remote_shot").booleanize() {
            view.set("_first_remote_shot", &false.to_variant());
            view.call_deferred("_record_first_remote_shot", &[]);
        }
        if !SETUP.extends(&view) || SETUP.own(&view) & 1 != 0 {
            return view
                .call("_remote_shot", &vslice![id, kind, at])
                .booleanize();
        }
        Self::report_with_registration(view, id, kind, at)
    }

    #[func]
    fn report_with_registration(
        mut view: Obj,
        id: StringName,
        kind: StringName,
        at: Vector3,
    ) -> bool {
        if kind == "shot" {
            if SETUP.own(&view) & 2 != 0 {
                view.call("register_late", &vslice![id]);
            } else {
                Self::register_late(view.clone(), id.clone());
            }
        }
        Self::report_stock(view, id, kind, at)
    }

    #[func]
    fn report_stock(view: Obj, id: StringName, kind: StringName, at: Vector3) -> bool {
        let Some(mut shots) = obj(&view, "shots") else {
            return false;
        };
        if obj(&view, "audio").is_none() {
            return false;
        }
        let Ok(sound) = godot::tools::try_load::<godot::classes::Script>(
            "res://addons/fc_weapons/view/aw_weapon_sound.gd",
        ) else {
            return false;
        };
        let class = crate::gs_weapon::aw_sound::class(&sound, &id, &kind.to_string());
        let gun = if kind == "shot" {
            gun_id(&crate::gs_weapon::aw_sound::gun(&id).0)
        } else {
            StringName::default()
        };
        let shot = if has(&mut shots, &gun) {
            gun
        } else {
            let Some(class) = crate::shot_report::stock_class(&class) else {
                return false;
            };
            StringName::from(&format!("shot_{class}"))
        };
        let quiet = class == "suppressed";
        if !SHOTS.extends(&shots) || SHOTS.own(&shots) & 1 != 0 {
            return shots
                .call("fire", &vslice![shot, at, quiet])
                .try_to::<Obj>()
                .is_ok_and(|answer| {
                    answer.get("ok").booleanize() && answer.get("value").to::<i64>() > 0
                });
        }
        crate::shot_report::fire_layers(&shots, &shot, at, quiet, 1.0)
    }

    #[func]
    fn register_late(mut view: Obj, id: StringName) {
        #[cfg(feature = "audio")]
        {
            let (Some(mut shots), Some(audio)) = (obj(&view, "shots"), obj(&view, "audio")) else {
                return;
            };
            let (gun, late, _) = crate::gs_weapon::aw_sound::gun(&id);
            if !late || gun.is_empty() || has(&mut shots, &gun_id(&gun)) {
                return;
            }
            let Some(mut shot) = crate::gs_weapon::layered::gun_shot(&gun) else {
                return;
            };
            if SETUP.own(&view) & 4 != 0 {
                view.call("_hush_others", &vslice![shot]);
            } else {
                let gain = num(&shot, "gain_db") - num(&audio, "loudness_trim_db");
                shot.set("gain_db", &gain.to_variant());
                if num(&shot, "max_distance") > 100.0 {
                    shot.set("near_unit_size", &9.0f64.to_variant());
                    shot.set("far_unit_size", &30.0f64.to_variant());
                    shot.set("max_distance", &500.0f64.to_variant());
                }
            }
            let Ok(mut player) = shots.try_cast::<Node>() else {
                return;
            };
            crate::shot_player::register::register(&mut player, shot.clone());
            warm(&mut player, &shot);
        }
    }
}

fn gun_id(gun: &StringName) -> StringName {
    if gun.is_empty() {
        StringName::default()
    } else {
        StringName::from(&format!("aw_gun_{gun}"))
    }
}

fn has(shots: &mut Obj, id: &StringName) -> bool {
    if id.is_empty() {
        return false;
    }
    if !SHOTS.extends(shots) || SHOTS.own(shots) & 2 != 0 {
        return shots.call("has_shot", &vslice![id]).booleanize();
    }
    shots.get("_shots").to::<VarDictionary>().contains_key(id)
}

#[cfg(feature = "audio")]
fn warm(player: &mut Gd<Node>, shot: &Obj) {
    if !SHOTS.extends(player) || SHOTS.own(player) & 4 != 0 {
        if player.has_method("warm_shot") {
            player.call("warm_shot", &vslice![shot]);
        }
        return;
    }
    if obj(player.upcast_ref(), "manager")
        .and_then(|manager| obj(&manager, "sink"))
        .is_none()
    {
        return;
    }
    let mut paths = player.get("_warm_paths").to::<Array<GString>>();
    let before = paths.len();
    for layer in [
        "attack",
        "body",
        "tail_small",
        "tail_medium",
        "tail_large",
        "tail_hall",
        "tail_outdoor",
        "far",
        "suppressed_body",
        "suppressed_far",
    ] {
        for path in shot.get(layer).to::<PackedStringArray>().as_slice() {
            if !paths.contains(path) {
                paths.push(path);
            }
        }
    }
    if before != paths.len() && player.get("_asleep").booleanize() {
        player.set("_asleep", &false.to_variant());
        player.set_process(true);
    }
}
