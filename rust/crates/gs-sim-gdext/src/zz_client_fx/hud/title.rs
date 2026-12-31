//! The title, countdown and short objective line, built when their signature changes.
use super::{Obj, flag, int, num, obj, zz_asks};
use godot::prelude::*;

pub(super) fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.).ceil() as i64;
    if whole >= 3600 {
        format!("{}:{:02}:{:02}", whole / 3600, whole / 60 % 60, whole % 60)
    } else {
        format!("{}:{:02}", whole / 60, whole % 60)
    }
}

#[derive(Default)]
struct Title {
    heading: String,
    clock: String,
    under: String,
    sub: String,
    low: bool,
}

fn hold(row: &VarDictionary) -> Title {
    let number = |field: &str| {
        row.get(field)
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or_default()
    };
    let index = number("index");
    let count = number("count");
    let left = row
        .get("left")
        .map_or(-1., |v| crate::game_frame::float(&v));
    let mut title = Title::default();
    if left >= 0. {
        title.low = left <= 10.;
        title.clock = clock(left);
    }
    match (number("style"), number("stage")) {
        (0, 2) => {
            title.heading = if index < count {
                format!("Wave {index} of {count}")
            } else {
                "The last wave".into()
            };
            let twist = row
                .get("twist")
                .map_or_else(GString::new, |v| v.stringify());
            if !twist.is_empty() {
                title.heading.push_str(&format!(
                    " · {}",
                    twist.to_variant().call("capitalize", &[]).stringify()
                ));
            }
            title.clock = number("remaining").max(0).to_string();
            title.under = "left".into();
            title.low = false;
        }
        (0, 1) => {
            title.heading = if index <= 1 { "Get ready" } else { "Breather" }.into();
            title.under = format!("until wave {index}");
        }
        (0, _) => {
            return Title {
                heading: format!("All {count} waves held"),
                ..Default::default()
            };
        }
        (1, 2) => {
            title.heading = if index < count {
                format!("Night {index} of {count}")
            } else {
                "The last night".into()
            };
            title.under = "until dawn".into();
        }
        (1, 1) => {
            title.heading = format!("Day {index}");
            title.under = "until dark · mend the barricades, restock".into();
        }
        (1, _) => {
            return Title {
                heading: "Morning".into(),
                ..Default::default()
            };
        }
        _ => {
            title.heading = "Hold out".into();
            if left >= 0. {
                title.under = "left".into();
            }
        }
    }
    title
}

fn next_map(game: &Obj, seconds: f64) -> Title {
    let next = game.get(if flag(game, "authoritative") {
        "next_map_id"
    } else {
        "remote_next_map"
    });
    let current = obj(game, "map")
        .and_then(|map| zz_asks::dict(&map, "doc").get("id"))
        .map_or_else(GString::new, |v| v.stringify());
    let again = next.stringify().is_empty() || next.stringify() == current;
    let mut title = Title {
        clock: clock(seconds),
        ..Default::default()
    };
    if again {
        title.heading = "Trying again".into();
        title.under = "until this map starts again".into();
    } else {
        let name = obj(game, "catalogue")
            .and_then(|catalogue| zz_asks::dict(&catalogue, "maps").get(&next))
            .and_then(|row| row.try_to::<VarDictionary>().ok())
            .and_then(|row| row.get("name"))
            .unwrap_or(next);
        title.heading = format!("Next: {}", name.stringify());
        title.under = "until the next map".into();
    }
    title
}

pub(super) fn rebuild(hud: &mut Obj, game: &Obj, survival_state: &Variant, next: f64, grace: f64) {
    let doc = zz_asks::dict(game, "map_doc");
    let phase = int(game, "phase");
    let survival = zz_asks::is_survival(game);
    let mut title = Title {
        heading: doc
            .get("name")
            .map_or_else(String::new, |v| v.stringify().to_string()),
        ..Default::default()
    };
    if phase == 1 {
        if !survival {
            title.heading = "Leave the shelter when you are ready".into();
        }
    } else if survival
        && let Ok(row) = survival_state.try_to::<VarDictionary>()
        && !row.is_empty()
    {
        title = hold(&row);
    } else if phase == 0 && next >= 0. {
        title = next_map(game, next);
    } else if survival {
        let held = num(game, "survival_elapsed");
        title.clock = clock(held.floor());
        let goal = num(game, "survival_goal");
        title.under = if goal > 0. {
            format!("held — rescue in {}", clock(goal - held))
        } else {
            "held".into()
        };
    }

    let index = zz_asks::current_objective(game) as usize;
    let objective = doc
        .get("objectives")
        .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
        .and_then(|list| list.get(index))
        .and_then(|v| v.try_to::<VarDictionary>().ok());
    if let Some(row) = objective {
        let label = row.at("label").stringify();
        if zz_asks::list(game, "objective_states")
            .get(index)
            .is_some_and(|v| v.stringify() == "holding")
        {
            let progress = zz_asks::list(game, "objective_progress")
                .get(index)
                .map_or(0., |v| crate::game_frame::float(&v));
            let left = (progress - zz_asks::now(game)).max(0.);
            title.clock = clock(left);
            title.low = left <= 10.;
            title.under = format!("{label} — hold out");
        } else if title.clock.is_empty() {
            title.sub = format!("Objective: {label}");
        }
    } else if !survival && phase == 2 {
        title.sub = "Make for the shelter".into();
    }
    if grace > 0. {
        title.sub = format!("Zombies arrive in {}", clock(grace));
    }
    if let Some(mut label) = obj(hud, "_top") {
        label.set("text", &title.heading.to_variant());
    }
    if let Some(mut label) = obj(hud, "_top_sub") {
        label.set("text", &title.sub.to_variant());
    }
    hud.set("_top_clock", &title.clock.to_variant());
    hud.set("_top_clock_low", &title.low.to_variant());
    hud.set("_top_under", &title.under.to_variant());
}
