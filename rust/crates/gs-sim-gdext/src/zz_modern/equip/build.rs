use super::{Obj, View, dress};
use crate::stock::Stock;
use godot::classes::{MeshInstance3D, Script};
use godot::prelude::*;
use godot::tools::try_load;

const ROOT: &str = "res://addons/zz_modern_weapons/";
static VIEW: Stock = Stock::new("zz_view_model.gd", &["show_weapon", "_dress", "_apply"]);
static ARMS: Stock = Stock::new("zz_view_arms.gd", &["hold", "reload", "forget_reload"]);

fn grip(
    arms: &mut View,
    anchor: &View,
    kind: &StringName,
    palm: Vector3,
    support: Vector3,
    one: bool,
) {
    let held = arms.get("_grip").try_to::<Obj>().ok();
    let changed = held.as_ref().is_none_or(|g| {
        g.get("anchor") != anchor.to_variant()
            || g.get("support").to::<Vector3>().is_finite() == one
            || g.get("kind").to::<StringName>() != *kind
    });
    let mut grip = if changed {
        let Ok(mut script) = try_load::<Script>("res://addons/gs_player_char/core/gs_view_grip.gd")
        else {
            return;
        };
        let Ok(mut grip) = script.call("new", &[]).try_to::<Obj>() else {
            return;
        };
        grip.set("anchor", &anchor.to_variant());
        grip.set("kind", &kind.to_variant());
        grip.set("forward", &Vector3::FORWARD.to_variant());
        arms.set("_grip", &grip.to_variant());
        if let Ok(mut rig) = arms.get("rig").try_to::<Obj>() {
            rig.call("set_held", &vslice![grip]);
        }
        grip
    } else {
        let Some(held) = held else {
            return;
        };
        held
    };
    grip.set("grip", &palm.to_variant());
    if !one {
        grip.set("support", &support.to_variant());
    }
}

fn reload(
    arms: &mut View,
    anchor: &View,
    id: &StringName,
    mag: Option<Gd<MeshInstance3D>>,
    art: &mut Gd<Script>,
) {
    arms.set("_reload_for", &id.to_variant());
    let row = art.call("magazine_of", &vslice![id]).to::<VarDictionary>();
    if row.is_empty() {
        return;
    }
    let (Some(size), Some(well)) = (row.get("size"), row.get("well")) else {
        return;
    };
    let size = size.to::<Vector3>();
    let well = well.to::<Vector3>();
    let real = mag.is_some();
    let prop = if let Some(mut mag) = mag {
        mag.reparent(anchor);
        mag
    } else {
        let mut prop = super::super::magazine::prop(size, None);
        let mut holder = anchor.clone();
        holder.add_child(&prop);
        prop.set_position(well - Vector3::UP * size.y * 0.5);
        prop
    };
    let Ok(mut script) = try_load::<Script>("res://addons/gs_player_char/core/gs_view_reload.gd")
    else {
        return;
    };
    let Ok(mut reload) = script.call("new", &[]).try_to::<Obj>() else {
        return;
    };
    reload.set("well", &well.to_variant());
    reload.set("length", &f64::from(size.y).to_variant());
    reload.set("prop", &prop.to_variant());
    reload.set("away", &Vector3::new(-0.08, -0.14, 0.05).to_variant());
    arms.set("_reload", &reload.to_variant());
    arms.set("_real_mag", &real.to_variant());
}

fn clear(arms: &mut View) {
    if ARMS.own(arms) & 4 != 0 {
        arms.call("forget_reload", &[]);
        return;
    }
    if let Ok(mut reload) = arms.get("_reload").try_to::<Obj>() {
        crate::view_reload::apply(&mut reload, arms.get("_grip"), -1.);
        if let Ok(mut prop) = reload.get("prop").try_to::<View>()
            && prop.is_instance_valid()
        {
            prop.queue_free();
        }
    }
    arms.set("_reload", &Variant::nil());
    arms.set("_real_mag", &false.to_variant());
    arms.set("_reload_for", &StringName::default().to_variant());
}

pub(in crate::zz_modern) fn show(mut view: View, id: StringName, draw: bool) {
    if VIEW.own(&view) & 1 != 0 {
        view.call("show_weapon", &vslice![id, draw]);
        return;
    }
    let (Ok(mut holder), Ok(mut arms), Ok(anchor), Ok(mut pose)) = (
        view.get("_holder").try_to::<View>(),
        view.get("_arms").try_to::<View>(),
        view.get("_animated").try_to::<View>(),
        view.get("pose").try_to::<Obj>(),
    ) else {
        return;
    };
    if let Ok(old) = view.get("_model").try_to::<View>() {
        holder.remove_child(&old);
        old.free();
        view.set("_model", &Variant::nil());
    }
    view.set("_parts", &VarDictionary::new().to_variant());
    clear(&mut arms);
    view.set("_mag_part", &Variant::nil());
    view.set("weapon_id", &id.to_variant());
    let Ok(mut art) = try_load::<Script>(&format!("{ROOT}zz_weapon_art.gd")) else {
        return;
    };
    pose.call("set_weapon", &vslice![id]);
    let profile = pose.get("profile").to::<VarDictionary>();
    view.set("_base_profile", &profile.duplicate_shallow().to_variant());
    view.set("_base_muzzle", &art.call("muzzle_point", &vslice![id]));
    let sockets = art
        .call("socket_points", &vslice![id])
        .to::<VarDictionary>();
    let palm = sockets
        .get("grip")
        .and_then(|v| v.try_to::<Vector3>().ok())
        .unwrap_or(Vector3::new(0., -0.05, 0.03));
    let z = profile
        .get("support")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default();
    let y = sockets
        .get("underbarrel")
        .and_then(|v| v.try_to::<Vector3>().ok())
        .map_or(-0.03, |at| at.y - 0.022);
    let support = if z == 0. {
        Vector3::INF
    } else {
        Vector3::new(-0.02, y, z as f32)
    };
    let Ok(mut hand) = try_load::<Script>(&format!("{ROOT}view/zz_view_arms.gd")) else {
        return;
    };
    let kind = hand.call("kind_of", &vslice![id]).to::<StringName>();
    let one =
        matches!(kind.to_string().as_str(), "knife" | "grenade" | "fists") || !support.is_finite();
    view.set("_palm", &palm.to_variant());
    view.set("_support", &support.to_variant());
    view.set("_hand_kind", &kind.to_variant());
    view.set("_one_handed", &one.to_variant());
    view.set("_slide_travel", &art.call("slide_travel", &vslice![id]));
    let Ok(model) = art.call("instantiate", &vslice![id]).try_to::<View>() else {
        return;
    };
    view.set("_model", &model.to_variant());
    holder.add_child(&model);
    view.set("_parts", &art.call("make_parts", &vslice![model, id]));
    let mag = try_load::<Script>(&format!("{ROOT}zz_magazine_cut.gd"))
        .ok()
        .and_then(|mut s| {
            s.call("split_magazine", &vslice![model, id])
                .try_to::<Gd<MeshInstance3D>>()
                .ok()
        });
    view.set("_mag_part", &mag.to_variant());
    if ARMS.own(&arms) & 1 != 0 {
        arms.call("hold", &vslice![anchor, id, palm, support]);
    } else {
        grip(&mut arms, &anchor, &kind, palm, support, one);
    }
    if ARMS.own(&arms) & 2 != 0 {
        arms.call("reload", &vslice![id, -1.0, mag]);
    } else {
        reload(&mut arms, &anchor, &id, mag, &mut art);
    }
    if VIEW.own(&view) & 2 != 0 {
        view.call("_dress", &[]);
    } else {
        dress::apply(view.clone(), false);
    }
    let aim = pose
        .get("profile")
        .to::<VarDictionary>()
        .get("aim")
        .and_then(|v| v.try_to::<Vector3>().ok())
        .unwrap_or(Vector3::INF);
    if aim.is_finite()
        && let Ok(mut glass) = try_load::<Script>(&format!("{ROOT}view/zz_optic_glass.gd"))
    {
        glass.call("dress", &vslice![model, Vector3::new(-aim.x, -aim.y, 0.)]);
    }
    if draw {
        let seconds = super::shot::current(&view).map_or(0.4, |(arsenal, _, def)| {
            super::shot::seconds(&arsenal, &def, def.get("deploy_ticks").to())
        });
        pose.set("_draw", &0.0.to_variant());
        pose.set("_draw_seconds", &seconds.max(0.05).to_variant());
        pose.set("_draw_reverse", &false.to_variant());
        pose.set("_reload", &(-1.0).to_variant());
        let at = view.get("_muzzle").to::<View>().get_global_position();
        view.emit_signal(
            "sound_requested",
            &vslice![StringName::from("draw"), id, at],
        );
    }
    if VIEW.own(&view) & 4 != 0 {
        view.call("_apply", &[]);
    } else {
        super::GSSimModernView::apply(view);
    }
}
