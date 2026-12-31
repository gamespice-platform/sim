use super::{KEYS, row_of};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
pub(crate) static ANIM: Stock = Stock::new(
    "zz_weapon_anim.gd",
    &[
        "set_blocking",
        "set_draw",
        "set_reloading",
        "loose",
        "start_use",
        "styles",
        "_last_draw",
    ],
);

fn cue(anim: &mut Obj, name: &str) {
    anim.emit_signal("cue", &vslice![StringName::from(name)]);
}

pub(crate) fn block(anim: &mut Obj, on: bool) {
    if ANIM.own(anim) & 1 != 0 {
        anim.call("set_blocking", &vslice![on]);
        return;
    }
    if on && !anim.get("blocking").booleanize() {
        cue(anim, "guard_up");
        anim.set("inspecting", &false.to_variant());
    }
    anim.set("blocking", &on.to_variant());
}

pub(crate) fn draw(anim: &mut Obj, fraction: f64) {
    if ANIM.own(anim) & 2 != 0 {
        anim.call("set_draw", &vslice![fraction]);
        return;
    }
    anim.set("_net_draw", &fraction.clamp(0., 1.).to_variant());
}

pub(crate) fn reload(anim: &mut Obj, on: bool, duration: f64) {
    if ANIM.own(anim) & 4 != 0 {
        anim.call("set_reloading", &vslice![on, duration]);
        return;
    }
    if on == anim.get("reloading").booleanize() {
        return;
    }
    anim.set("reloading", &on.to_variant());
    anim.set("loaded", &(!on).to_variant());
    if on {
        anim.set("_load_t", &0.0.to_variant());
        anim.set("_bolt_laid", &false.to_variant());
        anim.set("inspecting", &false.to_variant());
        if duration > 0. {
            anim.set("load_s", &duration.to_variant());
        }
        cue(anim, "reload_start");
    } else {
        anim.set("draw", &1.0.to_variant());
        cue(anim, "reload_done");
    }
}

pub(crate) fn loose(anim: &mut Obj) {
    if ANIM.own(anim) & 8 != 0 {
        anim.call("loose", &[]);
        return;
    }
    let row = KEYS.with(|keys| row_of(anim, keys));
    let bolt = row
        .get("projectile")
        .is_some_and(|v| v.stringify().to_string() == "bolt");
    let charge = if bolt {
        1.
    } else {
        let last = if ANIM.own(anim) & 64 != 0 {
            anim.call("_last_draw", &[]).to()
        } else {
            anim.get("_prev_draw").to()
        };
        anim.get("draw").to::<f64>().max(last)
    };
    anim.set("_prev_draw", &0.0.to_variant());
    if anim.get("_net_draw").to::<f64>() >= 0. {
        anim.set("_net_draw", &0.0.to_variant());
    }
    anim.emit_signal("loosed", &vslice![charge]);
    cue(anim, if bolt { "bolt_fire" } else { "bow_loose" });
    anim.set("_kick", &1.0.to_variant());
    anim.set("drawing", &false.to_variant());
    anim.set("draw", &0.0.to_variant());
    if bolt {
        anim.set("loaded", &false.to_variant());
    } else {
        anim.set("nocked", &false.to_variant());
        anim.set("_nock_wait", &0.32.to_variant());
        anim.set("_follow", &0.28.to_variant());
    }
    anim.set("style", &0_i64.to_variant());
    anim.set("style_t", &0.0.to_variant());
}

pub(crate) fn swing(anim: &mut Obj, mut style: i64, duration: f64) -> i64 {
    let own = ANIM.own(anim);
    if own & 16 != 0 {
        return anim.call("start_use", &vslice![style, duration]).to();
    }
    let row = KEYS.with(|keys| row_of(anim, keys));
    let swings = anim.get("swings").to::<i64>();
    if style < 0 {
        let list = if own & 32 != 0 {
            anim.call("styles", &[]).to::<VarArray>()
        } else {
            row.get("styles")
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default()
        };
        if list.is_empty() {
            return 0;
        }
        style = list.at(swings as usize % list.len()).to();
    }
    if anim.get("_holster_to").to::<f64>() > 0. {
        return 0;
    }
    anim.set("inspecting", &false.to_variant());
    anim.set("swings", &(swings + 1).to_variant());
    if matches!(style, 6 | 7) {
        loose(anim);
        return style;
    }
    anim.set("style", &style.to_variant());
    anim.set("style_t", &0.0.to_variant());
    let seconds = if duration > 0. {
        duration
    } else {
        anim.get("swing_s").to()
    };
    anim.set("style_dur", &seconds.to_variant());
    anim.set("_struck_sent", &false.to_variant());
    anim.emit_signal("used", &vslice![style]);
    if style == 5 {
        cue(anim, "bash");
    } else {
        let weight = row
            .get("weight")
            .map_or_else(|| "light".to_owned(), |v| v.stringify().to_string());
        cue(anim, &format!("swing_{weight}"));
    }
    style
}

pub(super) fn count(mut sender: Obj, style: i64) {
    let seq = (sender.get("seq").to::<i64>() + 1) % 16;
    sender.set("seq", &seq.to_variant());
    sender.set("style", &style.to_variant());
}
