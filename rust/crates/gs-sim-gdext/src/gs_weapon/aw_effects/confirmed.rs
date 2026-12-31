//! A server-confirmed body hit the presentation ray missed.
use super::{Fx, GSSimRigHooks, crowd};
use crate::gs_weapon::sounds::override_for;
use crate::shot_frame::GSSimShotFrame;
use crate::stock::Stock;
use godot::classes::{Script, Time};
use godot::prelude::*;

static SHOT: Stock = Stock::new("aw_shot_fx.gd", &["play_body_hit", "_play"]);
static CROWD: Stock = Stock::new("aw_shot_crowd.gd", &["impact", "_on_body"]);

pub(crate) fn body(fx: &mut Fx, at: Vector3, direction: Vector3) {
    if !SHOT.extends(fx) || SHOT.own(fx) & 1 != 0 {
        fx.call("play_body_hit", &vslice![at, direction]);
    } else {
        stock(fx, at, direction);
    }
}

fn stock(fx: &mut Fx, at: Vector3, direction: Vector3) {
    if !fx.get("visuals").booleanize() || !fx.is_inside_tree() || !at.is_finite() {
        return;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    if now - fx.get("_last_body_msec").to::<i64>() < 200
        && fx.get("_last_body_at").to::<Vector3>().distance_to(at) < 0.5
    {
        return;
    }
    let Some(mut host) = crowd(fx) else { return };
    let id = fx.get("_swing_id").to::<StringName>();
    let hit = godot::tools::try_load::<Script>("res://addons/fc_weapons/view/aw_weapon_sound.gd")
        .ok()
        .and_then(|sound| override_for(&sound, &id, &StringName::from("hit")));
    let heard = hit.is_none();
    #[cfg(feature = "present")]
    if CROWD.extends(&host)
        && CROWD.own(&host) & 1 == 0
        && let Ok(mut native) = host
            .get("_crowd")
            .try_to::<Gd<crate::shot_crowd::GSSimShotCrowd>>()
    {
        let rounds = host.get("_rounds").to::<VarDictionary>();
        let size = rounds
            .get(&StringName::default())
            .and_then(|row| row.try_to::<PackedFloat64Array>().ok())
            .and_then(|row| row.as_slice().get(2).copied())
            .unwrap_or_default();
        let rules = PackedFloat64Array::from([0.0, if heard { 1.0 } else { 0.0 }]);
        let drawn = native.bind_mut().impact_at(
            fx.clone(),
            at,
            -direction,
            Variant::nil(),
            -1,
            1,
            size,
            rules,
        );
        host.set_process(true);
        if drawn == 2 {
            if CROWD.own(&host) & 2 != 0 {
                host.call("_on_body", &vslice![fx, at]);
            } else {
                fx.set("_last_body_at", &at.to_variant());
                fx.set("_last_body_msec", &now.to_variant());
            }
        }
    } else {
        host.call(
            "impact",
            &vslice![
                fx,
                at,
                -direction,
                Variant::nil(),
                -1i64,
                1i64,
                StringName::default(),
                heard
            ],
        );
    }
    #[cfg(not(feature = "present"))]
    host.call(
        "impact",
        &vslice![
            fx,
            at,
            -direction,
            Variant::nil(),
            -1i64,
            1i64,
            StringName::default(),
            heard
        ],
    );
    if let Some(stream) = hit {
        let falloff = StringName::from("impact");
        if SHOT.own(fx) & 2 == 0
            && let Ok(driver) = fx.get("_shot_driver").try_to::<Gd<GSSimShotFrame>>()
        {
            GSSimShotFrame::voice(driver, fx.clone(), Some(stream), at, -6.0, falloff);
        } else {
            fx.call("_play", &vslice![stream, at, -6.0, falloff]);
        }
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_body_hit(mut fx: Fx, at: Vector3, direction: Vector3) {
        stock(&mut fx, at, direction);
    }
}
