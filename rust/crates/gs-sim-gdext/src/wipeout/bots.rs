//! The route and random keys are handed over when a stage is built.
//! On a tick the racing profile is refreshed at its own interval and any
//! remaining walkers are handed to the map's navigation.

use super::watch::GSSimWipeoutWatch;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

use super::map::{child, flag, num, real};
#[cfg(feature = "brain")]
use super::{io_bot::GSSimWipeoutIoBot, runners::GSSimWipeoutRunners};

type Obj = Gd<Object>;
static RUNNERS: Stock = Stock::new(
    "wo_runners.gd",
    &[
        "run",
        "_ready_for",
        "_on_due",
        "tune",
        "sent",
        "race_order",
    ],
);
static GAME: Stock = Stock::new("wo_game_runners.gd", &["_drive_io", "race_order"]);
static IO: Stock = Stock::new("wo_io_bot.gd", &["run", "_on_asks"]);

#[cfg(feature = "brain")]
pub(super) fn skill(racer: &mut Obj) -> Option<PackedFloat64Array> {
    static RACER: Stock = Stock::new("wo_racer.gd", &["value", "reaction"]);
    if !RACER.extends(racer) || RACER.own(racer) != 0 {
        return None;
    }
    let profile = child(racer, "settings").and_then(|cfg| child(&cfg, "profile"));
    let preset = profile
        .as_ref()
        .map_or_else(|| racer.get("preset"), |p| p.get("preset_name"));
    racer.set("preset", &preset);
    let column = match preset.to_string().as_str() {
        "easy" => 3,
        "hard" => 5,
        "nightmare" => 6,
        _ => 4,
    };
    let errors = real(racer, "mistakes");
    let rows = racer.get("_spec").try_to::<AnyArray>().ok()?;
    let overrides = racer.get("overrides").to::<VarDictionary>();
    let mut skill = PackedFloat64Array::new();
    for name in [
        "fumble", "rash", "timing", "landing", "hop_miss", "risk", "variety", "recover",
    ] {
        let value = overrides.get(name).or_else(|| {
            rows.iter_shared()
                .filter_map(|v| v.try_to::<AnyArray>().ok())
                .find(|row| row.get(0).is_some_and(|s| s.to_string() == name))?
                .get(column)
        })?;
        let raw = value.try_to_relaxed::<f64>().ok()?;
        skill.push(match name {
            "landing" => 1.0 + (raw - 1.0) * errors.clamp(0.0, 1.0),
            "variety" | "risk" => raw,
            _ => raw * errors.max(0.0),
        });
    }
    let reaction = profile.map_or(0.3, |p| real(&p, "reaction"));
    skill.push(reaction * errors.max(0.0));
    Some(skill)
}

#[cfg(feature = "brain")]
fn ready(game: &Obj, wrapper: &mut Obj) -> Option<Gd<GSSimWipeoutRunners>> {
    let mut native = wrapper
        .get("_native")
        .try_to::<Gd<GSSimWipeoutRunners>>()
        .ok()?;
    let mut due = wrapper
        .get("_due")
        .try_to::<Gd<crate::due_watch::GSSimDueWatch>>()
        .ok()?;
    if RUNNERS.own(wrapper) & 2 != 0 {
        return wrapper
            .call("_ready_for", &[game.to_variant()])
            .booleanize()
            .then_some(native);
    }
    if !due.bind_mut().due(game.clone(), num(game, "_tick"), 16) {
        return Some(native);
    }
    if RUNNERS.own(wrapper) & 4 != 0
        || flag(wrapper, "_rebuilt")
        || wrapper.get("_stage") != game.get("stage")
        || wrapper.get("_random_from") != game.get("random")
    {
        wrapper.call("_on_due", &[game.to_variant()]);
    } else if RUNNERS.own(wrapper) & 8 != 0 {
        wrapper.call("tune", &[game.to_variant()]);
    } else if let (Some(cfg), Some(racer)) = (child(game, "config"), child(game, "racer"))
        && let Some(aim) = child(&racer, "settings").and_then(|s| child(&s, "profile"))
    {
        native.bind_mut().tune_from(cfg, racer, aim);
    }
    Some(native)
}

#[cfg(feature = "brain")]
fn run(game: &Obj, wrapper: &mut Obj, mode: i64) -> AnyArray {
    if RUNNERS.own(wrapper) & 1 != 0 || !RUNNERS.extends(wrapper) {
        return wrapper
            .call("run", vslice![*game, mode])
            .try_to()
            .unwrap_or_else(|_| crate::any_dict::no_array());
    }
    let Some(mut native) = ready(game, wrapper) else {
        return crate::any_dict::no_array();
    };
    let Some(mut stage) = child(wrapper, "_stage") else {
        return crate::any_dict::no_array();
    };
    let deck = super::stage::deck(&stage);
    let hazards = super::stage::hazards(&mut stage);
    let players = game.get("players").to();
    let sides = game.get("sides").to();
    let pickups = game.get("pickups").to();
    let out = native.bind_mut().run(
        players,
        Some(stage),
        deck,
        hazards,
        sides,
        pickups,
        child(game, "props"),
        num(game, "_tick"),
        num(game, "tick_rate"),
        num(game, "round_number"),
        mode,
    );
    out.upcast_any_array()
}

#[cfg(feature = "brain")]
fn local(game: &mut Obj, walkers: AnyArray) {
    if walkers.is_empty() {
        return;
    }
    if GAME.own(game) & 1 != 0 {
        game.call("_drive_io", &[walkers.to_variant()]);
        return;
    }
    let Some(stage) = child(game, "stage") else {
        return;
    };
    let source = child(&stage, "io").filter(|io| !io.get("world").is_nil());
    let changed = child(game, "_io_bot").is_none_or(|bot| bot.get("source") != source.to_variant());
    if changed {
        let Some(player) = walkers.get(0).and_then(|v| v.try_to::<Obj>().ok()) else {
            return;
        };
        let tunables = child(&player, "controller").and_then(|c| child(&c, "tunables"));
        game.call("_build_io_bot", vslice![source, tunables]);
    }
    let Some(mut bot) = child(game, "_io_bot") else {
        return;
    };
    let tick = num(game, "_tick");
    if IO.own(&bot) & 1 != 0 || !IO.extends(&bot) {
        bot.call("run", vslice![walkers, tick]);
        return;
    }
    let Ok(mut native) = bot.get("_mind").try_to::<Gd<GSSimWipeoutIoBot>>() else {
        return;
    };
    let asks = native.bind_mut().run(walkers, tick);
    if asks.is_empty() {
        return;
    }
    if IO.own(&bot) & 2 != 0 {
        bot.call("_on_asks", &[asks.to_variant()]);
        return;
    }
    let Some(mut clock) = source
        .and_then(|io| child(&io, "world"))
        .and_then(|w| child(&w, "io"))
    else {
        return;
    };
    for ask in asks
        .iter_shared()
        .filter_map(|v| v.try_to::<VarArray>().ok())
    {
        let Some(name) = ask.get(0) else {
            continue;
        };
        if name.to_string() == "bake" {
            bot.call("_bake", &[]);
            continue;
        }
        let Some(index) = ask.get(1).and_then(|v| v.try_to::<i64>().ok()) else {
            continue;
        };
        #[cfg(feature = "movers")]
        match name.to_string().as_str() {
            "use" => {
                crate::map_use::use_index(&mut clock, index, Variant::nil());
            }
            "shoot" => {
                crate::map_shots::hurt(&mut clock, index, 1000.0, Vector3::ZERO, Variant::nil());
            }
            _ => {}
        }
        #[cfg(not(feature = "movers"))]
        clock.call(&name.stringify().to_string(), &[index.to_variant()]);
    }
}

/// `WoGame.race_order`: everybody still racing or home, in race order; nobody on an arena.
pub(super) fn order(game: &mut Obj) -> Array<StringName> {
    #[cfg(feature = "brain")]
    if GAME.own(game) & 2 == 0 && GAME.extends(game) {
        let (Some(mut stage), Some(mut runners)) = (child(game, "stage"), child(game, "runners"))
        else {
            return Array::new();
        };
        static STAGE: Stock = Stock::new("wo_course_base.gd", &["is_course"]);
        let course = if STAGE.own(&stage) != 0 {
            stage.call("is_course", &[]).booleanize()
        } else {
            flag(&stage, "_course")
        };
        if !course {
            return Array::new();
        }
        if RUNNERS.own(&runners) & 32 == 0 && RUNNERS.extends(&runners) {
            return ready(game, &mut runners).map_or_else(Array::new, |native| {
                native.bind().race_order(game.get("players").to())
            });
        }
        return names(&runners.call("race_order", vslice![*game]));
    }
    names(&game.call("race_order", &[]))
}

/// The ids of a script's own order, whatever its array is typed as.
fn names(order: &Variant) -> Array<StringName> {
    order.try_to::<AnyArray>().map_or_else(
        |_| Array::new(),
        |ids| {
            ids.iter_shared()
                .map(|id| StringName::from(&id.stringify()))
                .collect()
        },
    )
}

pub(super) fn drive(game: &mut Obj) {
    #[cfg(feature = "brain")]
    {
        let (Some(cfg), Some(mut racer), Some(mut runners)) = (
            child(game, "config"),
            child(game, "racer"),
            child(game, "runners"),
        ) else {
            return;
        };
        racer.set("mistakes", &cfg.get("bot_mistakes"));
        let mode = match num(game, "phase") {
            0 | 1 => 0,
            4 => 2,
            _ => 1,
        };
        let walkers = run(game, &mut runners, mode);
        local(game, walkers);
    }
    #[cfg(not(feature = "brain"))]
    let _ = game;
}

pub(super) fn sent(game: &Obj, player: &Obj, at: Vector3) {
    let Some(mut runners) = child(game, "runners") else {
        return;
    };
    let id = player.get("player_id").to::<StringName>();
    #[cfg(feature = "brain")]
    if RUNNERS.own(&runners) & 16 == 0 && RUNNERS.extends(&runners) {
        if let Some(mut native) = ready(game, &mut runners) {
            native.bind_mut().sent(id, at);
        }
        return;
    }
    runners.call("sent", vslice![*game, id, at]);
}

#[godot_api(secondary)]
impl GSSimWipeoutWatch {
    #[func]
    fn game_bots(mut game: Obj) {
        drive(&mut game);
    }
}
