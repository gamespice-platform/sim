//! The announcement itself is the script's; the clock, the hurry and the big screens are read here.
use super::map::{child, flag, num, real};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Time;
use godot::prelude::*;

type Obj = Gd<Object>;
static ANNOUNCER: Stock = Stock::new("wo_announcer.gd", &["tick", "screen_text", "_name"]);
static GAME: Stock = Stock::new("wo_game.gd", &["seconds_left", "course_limit"]);
static COURSE: Stock = Stock::new("wo_course.gd", &["screen_count", "show_on_screens"]);

/// What the big screens show: LIVE, the course's clock and the first three in the race.
fn screen_text(announcer: &mut Obj, game: &mut Obj) -> GString {
    let seconds = real(game, "course_elapsed") as i64;
    let mut text = format!("LIVE  {}:{:02}", seconds / 60, seconds % 60);
    let me = announcer.get("me").stringify();
    let players = game.get("players").to::<AnyDictionary>();
    for (place, id) in super::bots::order(game).iter_shared().take(3).enumerate() {
        let name = if id.to_string() == me.to_string() {
            "YOU".to_string()
        } else if ANNOUNCER.own(announcer) & 4 != 0 {
            let name = announcer.call("_name", vslice![id]).stringify();
            name.to_string().to_uppercase()
        } else {
            players
                .get(&id)
                .and_then(|who| who.try_to::<Obj>().ok())
                .map(|who| {
                    who.get("display_name")
                        .stringify()
                        .to_string()
                        .to_uppercase()
                })
                .unwrap_or_default()
        };
        text.push_str(&format!("\n{}  {name}", place + 1));
    }
    GString::from(&text)
}

/// Writes `text` on every big screen this course has.
fn show(stage: &mut Obj, text: &GString) {
    if !COURSE.extends(stage) || COURSE.own(stage) & 2 != 0 {
        stage.call("show_on_screens", vslice![*text]);
        return;
    }
    for screen in stage.get("_screens").to::<AnyArray>().iter_shared() {
        // A screen may have been freed with its piece.
        if let Ok(mut screen) = screen.try_to::<Obj>() {
            screen.set("text", &text.to_variant());
        }
    }
}

pub(super) fn tick(announcer: &mut Obj, game: &mut Obj) {
    if ANNOUNCER.own(announcer) & 1 != 0 || !ANNOUNCER.extends(announcer) {
        announcer.call("tick", &[]);
        return;
    }
    if num(game, "phase") != 2 {
        return;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    if now - num(announcer, "_screen_msec") > 500
        && let Some(mut stage) = child(game, "stage")
    {
        let screens = if COURSE.extends(&stage) && COURSE.own(&stage) & 1 == 0 {
            !stage.get("_screens").to::<AnyArray>().is_empty()
        } else {
            stage.has_method("screen_count")
                && stage
                    .call("screen_count", &[])
                    .try_to_relaxed::<i64>()
                    .unwrap_or(0)
                    > 0
        };
        if screens {
            announcer.set("_screen_msec", &now.to_variant());
            let text = if ANNOUNCER.own(announcer) & 2 != 0 {
                announcer.call("screen_text", &[]).stringify()
            } else {
                screen_text(announcer, game)
            };
            show(&mut stage, &text);
        }
    }
    if flag(announcer, "_hurried") {
        return;
    }
    let left = if GAME.own(game) & 1 != 0 {
        game.call("seconds_left", &[]).to::<f64>()
    } else {
        let limit = if GAME.own(game) & 2 != 0 {
            game.call("course_limit", &[]).to::<f64>()
        } else {
            #[cfg(feature = "survivors")]
            let limit = crate::round_clock::limit(
                game,
                "course_doc",
                "course_seconds",
                "wo_course_seconds",
            );
            #[cfg(not(feature = "survivors"))]
            let limit = game.call("course_limit", &[]).to::<f64>();
            limit
        };
        limit - real(game, "course_elapsed")
    };
    if left > 0. && left <= 10. {
        announcer.call("hurry", &[]);
    }
}
