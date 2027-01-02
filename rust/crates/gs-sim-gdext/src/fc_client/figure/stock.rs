//! The figure and weapon inputs shared by the standalone and batched player paths.
use super::*;
use crate::figure_batch::GSSimFigureBatch;
use crate::stock::Stock;

static FIGURE: Stock = Stock::new(
    "gs_humanoid_figure.gd",
    &[
        "set_motion",
        "aim",
        "set_hold",
        "animate",
        "set_throw_charge",
        "mesh",
    ],
);
static BODY: Stock = Stock::new("gs_humanoid_figure_body.gd", &["play_move"]);
static MOVE: Stock = Stock::new("gs_humanoid_move_pose.gd", &["play"]);
static WEAPONS: Stock = Stock::new("aw_weapon_rig.gd", &["view_model"]);
static GUN: Stock = Stock::new("aw_world_model.gd", &["equipped", "describe"]);
static VIEW: Stock = Stock::new("aw_view_model.gd", &["on_windup"]);
static POSE: Stock = Stock::new("aw_weapon_pose.gd", &["set_windup"]);
static BATCH: Stock = Stock::new("gs_humanoid_figure_batch.gd", &["animate_all"]);
static PLAYER: Stock = Stock::new("fc_player_build.gd", &["is_alive"]);

pub(crate) fn alive(body: &Gd<Object>) -> bool {
    if PLAYER.extends(body) && PLAYER.own(body) == 0 {
        child(body, &"health".into()).is_some_and(|h| yes(&h, &"alive".into()))
    } else {
        body.clone().call("is_alive", &[]).booleanize()
    }
}

pub(crate) fn view_model(weapons: &Gd<Object>) -> Option<Gd<Object>> {
    if WEAPONS.extends(weapons) && WEAPONS.own(weapons) == 0 {
        child(weapons, &"_view".into())
    } else {
        weapons.clone().call("view_model", &[]).try_to().ok()
    }
}

pub(crate) fn equipped(gun: &Gd<Object>) -> Variant {
    if GUN.extends(gun) && GUN.own(gun) & 1 == 0 {
        gun.get("_id")
    } else {
        gun.clone().call("equipped", &[])
    }
}

pub(super) fn drawn(body: &Gd<Object>, k: &Names) -> bool {
    let Some(model) = child(body, &"held".into()) else {
        return true;
    };
    if !GUN.extends(&model)
        || child(body, &k.figure)
            .is_some_and(|figure| field::<i64>(&figure, &k.first_person) != Some(0))
    {
        return true;
    }
    if GUN.own(&model) & 2 != 0 {
        return model
            .clone()
            .call("describe", &[])
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|d| d.get("has_model"))
            .is_some_and(|v| v.booleanize());
    }
    child(&model, &"_weapon".into()).is_some()
}

pub(crate) fn motion_plain(figure: &Gd<Object>) -> bool {
    FIGURE.extends(figure) && FIGURE.own(figure) & 7 == 0
}

pub(crate) fn mesh(figure: &Gd<Object>) -> Variant {
    if FIGURE.extends(figure) && FIGURE.own(figure) & 32 == 0 {
        figure.get("_mesh")
    } else {
        figure.clone().call("mesh", &[])
    }
}

pub(crate) fn aim(figure: &mut Gd<Object>, pitch: f64) {
    if !FIGURE.extends(figure) || FIGURE.own(figure) & 2 != 0 {
        figure.call("aim", &[pitch.to_variant()]);
        return;
    }
    let wrapped = if pitch.is_finite() {
        godot::global::wrapf(pitch, -std::f64::consts::PI, std::f64::consts::PI)
    } else {
        0.0
    };
    put(figure, &"_view_pitch".into(), wrapped);
    put(figure, &"aim_pitch".into(), wrapped.clamp(-1.15, 1.15));
}

pub(super) fn motion(figure: &mut Gd<Object>, motion: &VarDictionary, kind: i64, k: &Names) {
    let hooks = if FIGURE.extends(figure) {
        FIGURE.own(figure)
    } else {
        u32::MAX
    };
    if hooks & 1 != 0 {
        figure.call(&k.set_motion, &[motion.to_variant()]);
    } else {
        figure.set("_motion", &motion.to_variant());
        let on = |key: &str| motion.get(key).is_some_and(|v| v.booleanize());
        let downed = on("downed");
        for (key, value) in [
            ("sprinting", on("sprinting")),
            ("downed", downed),
            ("propped", downed && on("propped")),
            ("seated", on("seated")),
            ("driving", on("driving")),
        ] {
            let name = StringName::from(key);
            if yes(figure, &name) != value {
                put(figure, &name, value)
            }
        }
        if let Some(pitch) = motion
            .get("aim")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
        {
            aim(figure, pitch)
        }
    }
    if hooks & 4 != 0 {
        figure.call(&k.set_hold, &[kind.to_variant()]);
    } else if field::<i64>(figure, &"hold".into()) != Some(kind) {
        put(figure, &"hold".into(), kind)
    }
}

pub(super) fn play_move(figure: &mut Gd<Object>, named: &StringName, k: &Names) -> bool {
    if !BODY.extends(figure) || BODY.own(figure) != 0 {
        return figure.has_method(&k.play_move)
            && figure
                .call(&k.play_move, &[named.to_variant()])
                .booleanize();
    }
    let Some(mut movement) = child(figure, &"move_pose".into()) else {
        return false;
    };
    if MOVE.own(&movement) != 0 {
        return movement.call("play", &[named.to_variant()]).booleanize();
    }
    let length = if *named == k.dash {
        0.4
    } else if *named == k.launch {
        0.6
    } else {
        0.45
    };
    put(&mut movement, &"kind".into(), named.clone());
    put(&mut movement, &"direction".into(), Vector3::ZERO);
    put(&mut movement, &"_time".into(), 0.0);
    put(&mut movement, &"_left".into(), length);
    true
}

pub(super) fn charge(figure: &mut Gd<Object>, windup: f64, k: &Names) {
    if FIGURE.extends(figure) && FIGURE.own(figure) & 16 == 0 {
        if let Some(mut arms) = child(figure, &k.arms) {
            put(
                &mut arms,
                &"charge".into(),
                if windup.is_finite() { windup } else { -1.0 },
            )
        }
    } else {
        figure.call(&k.set_throw_charge, &[windup.to_variant()]);
    }
}

pub(super) fn hands(hands: &mut Gd<Object>, windup: f64, k: &Names) {
    if !VIEW.extends(hands) || VIEW.own(hands) != 0 {
        hands.call(&k.on_windup, &[windup.to_variant()]);
        return;
    }
    let value = if windup.is_finite() && windup >= 0.0 {
        windup
    } else {
        -1.0
    };
    put(hands, &"_game_windup".into(), value);
    let Some(mut pose) = child(hands, &"_pose".into()) else {
        return;
    };
    let combined = value.max(field::<f64>(hands, &"_cook_windup".into()).unwrap_or(-1.0));
    if POSE.own(&pose) != 0 {
        pose.call("set_windup", &[combined.to_variant()]);
    } else {
        put(
            &mut pose,
            &"_windup_target".into(),
            if combined >= 0.0 {
                combined.min(1.0)
            } else {
                -1.0
            },
        );
    }
}

pub(super) fn single(figure: &mut Gd<Object>, speed: f64, delta: f64, k: &Names) {
    if FIGURE.extends(figure)
        && FIGURE.own(figure) & 8 == 0
        && let Some(driver) = field::<Gd<GSSimFigureBatch>>(figure, &"_batch_driver".into())
    {
        let mut figures = VarArray::new();
        figures.push(&figure.to_variant());
        GSSimFigureBatch::animate(
            driver,
            figures.upcast_any_array(),
            PackedFloat64Array::from(&[speed][..]),
            PackedFloat64Array::from(&[delta][..]),
            1,
        );
    } else {
        figure.call(&k.animate, &[speed.to_variant(), delta.to_variant()]);
    }
}

pub(super) fn batch(mut batch: Gd<Object>) -> Gd<Object> {
    if let Ok(script) = batch.clone().try_cast::<godot::classes::Script>()
        && BATCH.own_script(script) == 0
    {
        if let Some(driver) = child(&batch, &"_driver".into()) {
            return driver;
        }
        if let Ok(driver) = batch.call("driver", &[]).try_to() {
            return driver;
        }
    }
    batch
}

pub(super) fn draw(
    batch: &mut Gd<Object>,
    figures: VarArray,
    speeds: PackedFloat64Array,
    deltas: PackedFloat64Array,
    k: &Names,
) {
    if let Ok(driver) = batch.clone().try_cast::<GSSimFigureBatch>() {
        GSSimFigureBatch::animate(driver, figures.upcast_any_array(), speeds, deltas, -1);
    } else {
        batch.call(
            &k.animate_all,
            &[
                figures.to_variant(),
                speeds.to_variant(),
                deltas.to_variant(),
            ],
        );
    }
}
