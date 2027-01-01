//! Full-screen hurt and wound shaders. Fade from the last health drop, retaining
//! the death overlay and the short loading-cover warm-up.
use super::*;
use godot::classes::{ShaderMaterial, Time};
static OVERLAYS: Stock = Stock::new(
    "fc_hud_overlays.gd",
    &[
        "_present_hurt",
        "_present_blood",
        "_fill_viewport",
        "_low_health_ease",
    ],
);
static BLOOD: Stock = Stock::new(
    "fc_hud_blood.gd",
    &["follow", "draw_strength", "death_look"],
);
pub(super) fn fill(hud: &Gd<Control>, piece: &mut Gd<Control>) {
    if OVERLAYS.own(hud) & 4 != 0 {
        hud.clone().call("_fill_viewport", vslice![*piece]);
        return;
    }
    if !hud.is_inside_tree() {
        return;
    }
    let inverse = hud.get_global_transform().affine_inverse();
    piece.set_position(inverse * Vector2::ZERO);
    piece.set_size(inverse.basis_xform(hud.get_viewport_rect().size));
}
fn wound(piece: &mut Gd<Control>, rules: Option<&Obj>, fraction: f64, delta: f64) -> f64 {
    let Some(rules) = rules.filter(|r| flag(r, "blood") && fraction >= 0.) else {
        piece.set("_spatter", &0.0f64.to_variant());
        piece.set("_last", &(-1.0f64).to_variant());
        return 0.;
    };
    let last = num(&piece.clone().upcast(), "_last");
    let mut spatter = num(&piece.clone().upcast(), "_spatter");
    let fade = num(rules, "blood_fade_sec");
    if fade <= 0. {
        spatter = 0.;
    } else if last >= 0. && fraction < last - 0.001 {
        if spatter <= 0.
            && let Ok(mut mat) = piece.get("material").try_to::<Gd<ShaderMaterial>>()
        {
            mat.set_shader_parameter("seed", &(godot::global::randf() * 100.).to_variant());
        }
        spatter = (spatter + (last - fraction) * 2. * num(rules, "blood_hit")).min(1.);
    } else {
        spatter = (spatter - delta / fade).max(0.);
    }
    piece.set("_last", &fraction.to_variant());
    piece.set("_spatter", &spatter.to_variant());
    let min = num(rules, "blood_health");
    let held = if min > 0. {
        ((min - fraction) / min).clamp(0., 1.) * 0.7
    } else {
        0.
    };
    held.max(spatter).min(1.)
}
fn blood(frame: &mut Frame, control: &Gd<Control>, fraction: f64, warming: bool, now: i64) {
    let Some(mut piece) = child(&frame.hud, "blood_overlay") else {
        return;
    };
    if OVERLAYS.own(&frame.hud) & 2 != 0 {
        frame
            .hud
            .call("_present_blood", vslice![frame.alive, warming]);
        return;
    }
    let delta = ((now - whole(&frame.hud, "_blood_msec")) as f64 / 1000.).clamp(0., 0.25);
    frame.hud.set("_blood_msec", &now.to_variant());
    let rules = obj(&frame.hud, "blood_rules");
    let gore = obj(&frame.hud, "blood_settings").is_none_or(|settings| {
        let value = settings
            .get("_values")
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|values| values.get(&StringName::from("gore")));
        value.is_none_or(|v| v.booleanize())
    });
    let fraction = if gore { fraction } else { -1. };
    let own = BLOOD.own(&piece);
    if fraction >= 0. && frame.hud.get("_blood_player") != frame.player.to_variant() {
        if own & 1 != 0 {
            piece.call("follow", vslice![-1.0f64, 0.0f64, Variant::nil()]);
        } else {
            wound(&mut piece, None, -1., 0.);
        }
        frame.hud.set("_blood_player", &frame.player.to_variant());
    }
    let mut strength = if own & 1 != 0 {
        piece.call("follow", vslice![fraction, delta, rules]).to()
    } else {
        wound(&mut piece, rules.as_ref(), fraction, delta)
    };
    let mut opacity = rules.as_ref().map_or(0., |r| num(r, "blood_opacity"));
    let dead = gore
        && num(&frame.hud, "blood_dead") > 0.
        && rules.as_ref().is_some_and(|r| flag(r, "blood"));
    if dead {
        strength = num(&frame.hud, "blood_dead");
        opacity = (opacity * 1.4).min(1.);
    }
    if dead != flag(&frame.hud, "_blood_was_dead") {
        frame.hud.set("_blood_was_dead", &dead.to_variant());
        if own & 4 != 0 {
            piece.call("death_look", vslice![dead]);
        } else if let Ok(mut mat) = piece.get("material").try_to::<Gd<ShaderMaterial>>() {
            mat.set_shader_parameter("inner", &(if dead { 0.35f64 } else { 0.72 }).to_variant());
            if dead {
                mat.set_shader_parameter("seed", &(godot::global::randf() * 100.).to_variant());
            }
        }
    }
    if warming {
        strength = strength.max(0.5);
        opacity = 0.01;
    }
    if strength > 0. {
        fill(control, &mut piece);
    }
    if own & 2 != 0 {
        piece.call("draw_strength", vslice![strength, opacity]);
        return;
    }
    let visible = strength > 0. && opacity > 0.;
    alpha(&mut piece, if visible { opacity } else { 0. });
    piece.set_visible(visible);
    if visible && let Ok(mut mat) = piece.get("material").try_to::<Gd<ShaderMaterial>>() {
        mat.set_shader_parameter("amount", &strength.to_variant());
        let size = piece.get_size();
        mat.set_shader_parameter("aspect", &(size.x / size.y.max(1.)).to_variant());
    }
}
pub(super) fn hurt(frame: &mut Frame, control: &Gd<Control>) {
    let Some(mut overlay) = child(&frame.hud, "hurt_overlay") else {
        return;
    };
    if OVERLAYS.own(&frame.hud) & 1 != 0 {
        let present_hurt = frame.live();
        frame.hud.call("_present_hurt", vslice![present_hurt]);
        return;
    }
    let warm = whole(&frame.hud, "_hurt_warm_frames");
    let now = Time::singleton().get_ticks_msec() as i64;
    let fraction = frame
        .player
        .as_ref()
        .filter(|_| frame.alive)
        .and_then(|p| obj(p, "health"))
        .filter(|health| num(health, "max_health") > 0.)
        .map_or(-1., |health| {
            num(&health, "health") / num(&health, "max_health")
        });
    blood(frame, control, fraction, warm > 0, now);
    let mut hurt = 0.0f64;
    if !frame.alive {
        frame.hud.set("_low_since_msec", &(-1i64).to_variant());
    }
    if fraction >= 0. {
        let depth = ((0.35 - fraction) / 0.35).clamp(0., 1.);
        let low = depth > 0.;
        let ease = if OVERLAYS.own(&frame.hud) & 8 != 0 {
            frame.hud.call("_low_health_ease", vslice![low]).to()
        } else if !low {
            frame.hud.set("_low_since_msec", &(-1i64).to_variant());
            1.
        } else {
            let mut since = whole(&frame.hud, "_low_since_msec");
            if since < 0 {
                since = now;
                frame.hud.set("_low_since_msec", &now.to_variant());
            }
            1. - 0.45 * ((now - since) as f64 / 5000.).clamp(0., 1.)
        };
        hurt = (depth * depth).min(0.55) * ease;
    }
    if frame.alive
        && let Some(source) = obj(&frame.hud, "flash_source")
    {
        hurt = hurt.max((f64::from(source.get("flash_colour").to::<Color>().a) * 0.8).min(0.22));
    }
    if warm > 0 {
        frame.hud.set("_hurt_warm_frames", &(warm - 1).to_variant());
        hurt = hurt.max(0.01);
    }
    alpha(&mut overlay, hurt);
    if hurt > 0. {
        fill(control, &mut overlay);
    }
}
