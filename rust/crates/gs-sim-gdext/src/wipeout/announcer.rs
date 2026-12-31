//! Only the actual announcement and the screen copy need the game's wording.
use super::map::{child, flag, num, real};
use crate::stock::Stock;
use godot::classes::Time;
use godot::prelude::*;

type Obj = Gd<Object>;
static ANNOUNCER: Stock = Stock::new("wo_announcer.gd", &["tick"]);
static GAME: Stock = Stock::new("wo_game.gd", &["seconds_left", "course_limit"]);
static COURSE: Stock = Stock::new("wo_course.gd", &["screen_count", "show_on_screens"]);

pub(super) fn tick(announcer: &mut Obj, game: &mut Obj) {
    if ANNOUNCER.own(announcer) != 0 || !ANNOUNCER.extends(announcer) {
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
            !stage
                .get("_screens")
                .to::<godot::builtin::AnyArray>()
                .is_empty()
        } else {
            stage.has_method("screen_count")
                && stage.call("screen_count", &[]).try_to::<i64>().unwrap_or(0) > 0
        };
        if screens {
            announcer.set("_screen_msec", &now.to_variant());
            let text = announcer.call("screen_text", &[]);
            stage.call("show_on_screens", &[text]);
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
