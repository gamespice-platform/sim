//! Local damage and the body sounds heard from a nearby survivor.
use super::{GSSimZzFrame, Obj, obj, pins};
use crate::{
    zz_asks::{dict, list},
    zz_survivor,
    zz_tick::int,
};
use godot::{
    classes::{CanvasLayer, ShaderMaterial, Time},
    prelude::*,
};

fn flash(client: &Obj, name: &str) {
    let Some(mut effects) = obj(client, "game").and_then(|game| obj(&game, "effects")) else {
        return;
    };
    let key = StringName::from(name);
    if !crate::zz_own::says_again(&effects, &["flash"])
        && let Ok(desk) = effects
            .get("_desk")
            .try_to::<Gd<crate::gs_fx::desk::GSSimFxDesk>>()
    {
        crate::gs_fx::desk::GSSimFxDesk::flash(desk, key);
    } else {
        effects.call("flash", vslice![key]);
    }
}

fn flinch(client: &Obj, amount: f64) {
    let Some(mut platform) = obj(client, "platform") else {
        return;
    };
    if crate::zz_own::says_again(&platform, &["note_hit"]) {
        platform.call("note_hit", vslice![amount]);
        return;
    }
    let Some(mut source) = obj(&platform, "_hit_flinch") else {
        return;
    };
    if crate::zz_own::says_again(&source, &["note_hit", "_tunables"]) {
        source.call("note_hit", vslice![amount, 1.]);
        return;
    }
    let Some(mut aim) = obj(&source, "_aim_break") else {
        return;
    };
    let tune = source.get("tunables_fn").to::<Callable>();
    let sampler = source.get("sampler_fn").to::<Callable>();
    let tune = if tune.is_valid() {
        tune.call(&[]).try_to::<Obj>().ok()
    } else if sampler.is_valid() {
        crate::zz_client_tick::flinch_hook(&sampler)
            .unwrap_or_else(|| sampler.call(&[]))
            .try_to::<Obj>()
            .ok()
            .and_then(|sampler| obj(&sampler, "tunables"))
    } else {
        None
    };
    if let Some(tune) = tune {
        crate::hit_flinch::note_hit(
            &mut aim,
            Time::singleton().get_ticks_msec() as f64 * 0.001,
            &tune,
            amount,
            1.,
        );
    }
}

fn voice(player: &Obj) -> &'static str {
    let mut skin = player.get("class_skin").stringify().to_string();
    if skin.is_empty()
        && let Some(avatar) = obj(player, "avatar")
        && avatar.get("schema_id").stringify() == "zz_people"
    {
        skin = dict(&avatar, "parts")
            .get(&StringName::from("skin"))
            .map_or_else(String::new, |v| v.stringify().to_string());
    }
    let index = skin
        .strip_prefix("skin_")
        .and_then(|name| name.chars().next())
        .and_then(|v| "abcdefghijklmnopqr".find(v))
        .unwrap_or_else(|| {
            let slot = (godot::global::hash(&player.get("player_id").stringify().to_variant())
                & 0x7fffffff)
                % 6;
            [0, 1, 2, 4, 5, 10][slot as usize]
        });
    match index % 4 {
        0 => "m2",
        1 => "f1",
        2 => "f2",
        _ if (index / 4).is_multiple_of(2) => "m1",
        _ => "m3",
    }
}

fn grunt(client: &Obj, player: &mut Obj, own: bool) {
    let Some(mut audio) = obj(client, "audio") else {
        return;
    };
    let time = Time::singleton().get_ticks_msec();
    if player.has_meta("zz_grunted")
        && time.saturating_sub(player.get_meta("zz_grunted").to::<i64>() as u64) < 900
    {
        return;
    }
    player.set_meta("zz_grunted", &(time as i64).to_variant());
    let id = StringName::from(
        format!("grunt_{}{}", voice(player), if own { "_own" } else { "" }).as_str(),
    );
    let pos = zz_survivor::feet(player) + Vector3::UP * 1.5;
    if crate::zz_own::says_again(&audio, &["play_flat", "play_at_point"]) {
        if own {
            audio.call("play_flat", vslice![id]);
        } else {
            audio.call("play_at_point", vslice![id, pos]);
        }
    } else if let Some(mut manager) = obj(&audio, "manager") {
        if own {
            crate::audio_nodes::play(&mut manager, id, 1.);
        } else {
            crate::zz_client_fx::hands_watch::at(&mut audio, &id, pos);
        }
    }
}

fn shove(client: &Obj, player: Option<Obj>, own: bool) {
    if own && let Some(mut model) = obj(client, "view_model") {
        if !crate::zz_own::says_again(&model, &["on_swing"])
            && let Some(mut pose) = obj(&model, "_pose")
        {
            crate::gs_weapon::action::swing(&mut pose);
        } else {
            model.call("on_swing", &[]);
        }
    }
    if let Some(mut person) = player
        .and_then(|p| obj(&p, "figure"))
        .and_then(|f| obj(&f, "person"))
    {
        #[cfg(feature = "figure")]
        crate::figure_strike::swing(&mut person, StringName::from("punch"));
        #[cfg(not(feature = "figure"))]
        person.call("swing", vslice![StringName::from("punch")]);
    }
}

fn splash(hud: &Obj, amount: f64) {
    let Ok(mut layer) = hud.clone().try_cast::<CanvasLayer>() else {
        return;
    };
    let blood = if let Some(node) = layer.get_node_or_null("Blood") {
        node.try_cast::<CanvasLayer>().ok()
    } else if let Some(path) = hud
        .get_script()
        .map(|s| s.get_path().to_string())
        .and_then(|path| {
            path.rsplit_once('/')
                .map(|(root, _)| format!("{root}/zz_hud_blood.gd"))
        })
        && let Ok(mut script) = godot::tools::try_load::<godot::classes::Script>(&path)
    {
        let Some(mut blood) = script.call("new", &[]).try_to::<Gd<CanvasLayer>>().ok() else {
            return;
        };
        blood.set_name("Blood");
        blood.set_layer(layer.get_layer() - 1);
        layer.add_child(&blood);
        Some(blood)
    } else {
        None
    };
    if let Some(blood) = blood {
        GSSimZzFrame::blood_hit(blood, amount);
    }
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn blood_hit(mut layer: Gd<CanvasLayer>, amount: f64) {
        let mut spots = layer.get("_spots").to::<PackedVector4Array>();
        let mut ages = layer.get("_ages").to::<PackedFloat32Array>();
        if spots.is_empty() || ages.is_empty() {
            return;
        }
        let next = layer.get("_next").to::<i64>() as usize % spots.len();
        let angle = godot::global::randf() * std::f64::consts::TAU;
        let around = Vector2::new(angle.cos() as f32, angle.sin() as f32);
        let at = Vector2::splat(0.5)
            + around / around.x.abs().max(around.y.abs())
                * godot::global::randf_range(0.34, 0.48) as f32;
        let size = 0.09 + 0.11 * (amount / 25.).clamp(0., 1.) as f32;
        spots[next] = Vector4::new(at.x, at.y, size, 1.);
        ages[next] = 0.;
        layer.set("_spots", &spots.to_variant());
        layer.set("_ages", &ages.to_variant());
        layer.set("_next", &(((next + 1) % spots.len()) as i64).to_variant());
        if let Some(viewport) = layer.get_viewport()
            && let Ok(mut material) = layer.get("_paint").try_to::<Gd<ShaderMaterial>>()
        {
            let viewport = viewport.get_visible_rect().size;
            material
                .set_shader_parameter("aspect", &(viewport.x / viewport.y.max(1.)).to_variant());
            material.set_shader_parameter("spots", &spots.to_variant());
        }
        layer.set_visible(true);
        layer.set_process(true);
    }
    #[func]
    fn hurt_mark(hud: Obj, from: Vector3, amount: f64) {
        let Some(player) = obj(&hud, "player") else {
            return;
        };
        let marks = list(&hud, "_hurt_marks");
        if marks.len() < 4 {
            return;
        }
        let to = from - zz_survivor::feet(&player);
        if Vector2::new(to.x, to.z).length() < 0.1 {
            return;
        }
        let Some(state) = obj(&player, "controller").and_then(|c| obj(&c, "state")) else {
            return;
        };
        let yaw = crate::fps_state::value::<f64>(&state, "yaw").to_radians();
        let right = f64::from(to.x) * yaw.cos() - f64::from(to.z) * yaw.sin();
        let forward = -f64::from(to.x) * yaw.sin() - f64::from(to.z) * yaw.cos();
        let index = (right.atan2(forward) / std::f64::consts::FRAC_PI_2).round() as i64;
        marks
            .at(index.rem_euclid(4) as usize)
            .to::<VarDictionary>()
            .set("left", 1.2 * (amount / 10.).clamp(0.5, 1.5));
    }
    #[func]
    fn remote_hurt(amount: f64, from: Vector3, client: Obj) {
        flinch(&client, amount);
        flash(&client, "hurt");
        let Some(mut player) = obj(&client, "player") else {
            return;
        };
        if zz_survivor::is_up(&player) {
            if let Some(mut audio) = obj(&client, "audio") {
                let weight = (amount / 40.).clamp(0., 1.);
                let id = StringName::from("hurt");
                let volume = 0.5 + 0.5 * weight;
                let pitch = 1.08 - 0.14 * weight;
                if !crate::zz_own::says_again(&audio, &["play"])
                    && let Some(desk) = obj(&audio, "manager").and_then(|m| {
                        m.get("desk")
                            .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
                            .ok()
                    })
                {
                    desk.bind().start(id, Vector3::ZERO, false, volume, pitch);
                } else {
                    audio.call("play", vslice![id, volume, pitch]);
                }
            }
            grunt(&client, &mut player, true);
        }
        let Some(mut hud) = obj(&client, "hud") else {
            return;
        };
        if crate::zz_own::says_again(&hud, &["hurt_from"]) {
            hud.call("hurt_from", vslice![from, amount]);
        } else {
            Self::hurt_mark(hud.clone(), from, amount);
        }
        if from.distance_to(zz_survivor::feet(&player)) > 0.7
            && let Some(settings) = obj(&client, "settings").and_then(|s| obj(&s, "settings"))
            && crate::settings::read(
                &settings,
                &StringName::from("gore"),
                true.to_variant(),
                "get_bool",
            )
            .booleanize()
        {
            splash(&hud, amount);
        }
    }
    #[func]
    fn local_hurt(id: StringName, amount: f64, from: Vector3, client: Obj) {
        if id == "local" {
            Self::remote_hurt(amount, from, client);
        } else if let Some(mut player) =
            obj(&client, "game").and_then(|g| crate::zz_asks::player(&g, &id.to_variant()))
        {
            grunt(&client, &mut player, false);
        }
    }
    #[func]
    fn local_shove(id: StringName, client: Obj) {
        let player =
            obj(&client, "game").and_then(|g| crate::zz_asks::player(&g, &id.to_variant()));
        shove(&client, player, id == "local");
    }
    #[func]
    fn remote_body(id: i64, what: i64, client: Obj) {
        let own = id == int(&client, "_watch_id");
        let player = obj(&client, "game").and_then(|g| {
            crate::zz_asks::player(
                &g,
                &StringName::from(format!("u{id}").as_str()).to_variant(),
            )
        });
        if what == 5 {
            shove(&client, player, own);
        } else if !own && let Some(mut player) = player {
            grunt(&client, &mut player, false);
        }
    }
    #[func]
    fn phase_received(phase: i64, client: Obj) {
        if phase == 2 && obj(&client, "hud").is_some() {
            flash(&client, "go");
        }
    }
    #[func]
    fn text_notice(text: GString, client: Obj) {
        if text.is_empty() {
            return;
        }
        pins::shout(&client, &text.to_string(), 3.);
        if let Some(mut chat) = obj(&client, "chat") {
            chat.call("notice", vslice![text]);
        }
    }
}
