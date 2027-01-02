//! Match countdown, score plates and the team's current flag.
use super::*;
use crate::hud_widgets::GSSimHudNode;
use godot::classes::Engine;
static SLOW: Stock = Stock::new(
    "fc_hud.gd",
    &[
        "_present_slow",
        "present_scores",
        "_setup_left",
        "_objective_line",
        "control_point_rows",
        "carrying_flag_text",
    ],
);
static SIDES: Stock = Stock::new(
    "fc_hud_labels.gd",
    &["_side_tag", "_side_score", "_show_scores"],
);
static MATCH: Stock = Stock::new("gs_match.gd", &["seconds_remaining", "_ticks_in_state"]);
static MODE: Stock = Stock::new("fc_mode.gd", &["is_team_mode"]);
static STRIP: Stock = Stock::new("gs_score_strip.gd", &["show_clock", "show_scores"]);
static BOARD: Stock = Stock::new(
    "gs_scoreboard.gd",
    &["ranked", "players", "find", "team_score"],
);
static MAP: Stock = Stock::new("fc_map_round.gd", &["setup_left"]);

fn remaining(round: &mut Obj) -> f64 {
    if !MATCH.extends(round) || MATCH.own(round) != 0 {
        return round.call("seconds_remaining", &[]).to();
    }
    let (Some(cfg), Some(rules)) = (obj(round, "config"), obj(round, "rules")) else {
        return -1.;
    };
    let state = whole(round, "state");
    let field = match state {
        1 => "warmup_sec",
        2 => "countdown_sec",
        3 => "time_limit_sec",
        4 => "intermission_sec",
        5 => "match_end_sec",
        _ => return -1.,
    };
    let duration = num(&rules, field);
    if matches!(state, 1 | 3) && duration <= 0. {
        return -1.;
    }
    let elapsed = (whole(round, "_current_tick") - whole(round, "state_since_tick")) as f64
        / num(&cfg, "tick_rate");
    (duration - elapsed).max(0.)
}
fn setup(hud: &mut Obj, game: &Obj) -> f64 {
    if SLOW.own(hud) & 4 != 0 {
        return hud.call("_setup_left", &[]).to();
    }
    let Some(io) = obj(game, "map_io") else {
        return 0.;
    };
    let Some(mut rounds) = obj(&io, "rounds") else {
        return 0.;
    };
    if !MAP.extends(&rounds) || MAP.own(&rounds) != 0 {
        return rounds.call("setup_left", &[]).to();
    }
    let end = whole(&rounds, "until");
    if end <= 0 {
        return 0.;
    }
    let owner = obj(&rounds, "node")
        .and_then(|node| obj(&node, "world"))
        .and_then(|world| obj(&world, "io"))
        .unwrap_or(io);
    ((end - whole(&owner, "now")) as f64 / num(&owner, "rate")).max(0.)
}
fn clock(seconds: f64) -> String {
    let n = seconds.max(0.).ceil() as i64;
    if n >= 3600 {
        format!("{}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
    } else {
        format!("{}:{:02}", n / 60, n % 60)
    }
}
fn change(strip: &mut Gd<Control>, fields: &[(&str, Variant)]) {
    let mut dirty = false;
    for (name, value) in fields {
        if strip.get(*name) != *value {
            strip.set(*name, value);
            dirty = true;
        }
    }
    if dirty {
        strip.queue_redraw();
    }
}
fn timer(strip: &mut Gd<Control>, round: &mut Obj, hud: &Obj, setup: f64) {
    let mut seconds = num(hud, "remaining_override");
    if seconds.is_nan() {
        seconds = remaining(round);
    }
    let (text, low, caption) = if setup > 0. {
        (clock(setup), setup <= 10., "Setup")
    } else if seconds < 0. {
        let state = match whole(round, "state") {
            1 => "Warmup",
            2 => "Countdown",
            3 => "Live",
            4 => "Intermission",
            5 => "Match End",
            _ => "Idle",
        };
        (state.to_owned(), false, "")
    } else {
        (clock(seconds), seconds <= 30., "")
    };
    if STRIP.own(strip) & 1 != 0 {
        strip.call("show_clock", vslice![text, low, caption, ""]);
        return;
    }
    change(
        strip,
        &[
            ("clock", text.to_variant()),
            ("clock_low", low.to_variant()),
            ("target", caption.to_variant()),
            ("mode_name", "".to_variant()),
        ],
    );
}
fn plates(hud: &mut Obj, strip: &mut Gd<Control>, rows: Array<VarDictionary>) {
    if rows.len() > 2 {
        if strip.get("teams") != rows.to_variant() || !strip.get("sides").booleanize() {
            strip.set("teams", &rows.to_variant());
            strip.set("sides", &true.to_variant());
            strip.queue_redraw();
        }
        return;
    }
    let a = rows.at(0);
    let b = rows.at(1);
    if SIDES.own(hud) & 4 != 0 {
        hud.call(
            "_show_scores",
            vslice![
                a.at("score"),
                b.at("score"),
                a.at("tag"),
                b.at("tag"),
                a.at("colour"),
                b.at("colour")
            ],
        );
        return;
    }
    change(
        strip,
        &[
            ("teams", Array::<VarDictionary>::new().to_variant()),
            ("sides", true.to_variant()),
            ("left_score", a.at("score")),
            ("right_score", b.at("score")),
            ("left_tag", a.at("tag")),
            ("right_tag", b.at("tag")),
            ("left_colour", a.at("colour")),
            ("right_colour", b.at("colour")),
        ],
    );
}
fn team(
    hud: &mut Obj,
    board: &mut Obj,
    side: &Obj,
    ctf: &Option<Obj>,
    flags: &[Obj],
) -> VarDictionary {
    let id = whole(side, "id");
    let hooks = SIDES.own(hud);
    let mut label = side
        .get("display_name")
        .stringify()
        .to_string()
        .to_uppercase();
    if hooks & 1 != 0 {
        label = hud
            .call("_side_tag", vslice![*side])
            .stringify()
            .to_string();
    } else if let Some(ctf) = ctf
        && let Some(flag) = flags.iter().find(|f| super::objectives::home(f) == id)
    {
        match whole(flag, "state") {
            1 => label.push_str(" · TAKEN"),
            2 => {
                let left = (num(flag, "return_left") / num(ctf, "tick_rate").max(1.)).ceil() as i64;
                if left > 0 {
                    label.push_str(&format!(" · {left}s"));
                } else {
                    label.push_str(" · DROPPED");
                }
            }
            _ => (),
        }
    }
    let score = if hooks & 2 != 0 {
        hud.call("_side_score", vslice![*side]).to::<i64>()
    } else if let Some(ctf) = ctf {
        ctf.get("scores")
            .to::<AnyDictionary>()
            .get(id)
            .map_or(0, |n| n.to())
    } else if BOARD.own(board) & 8 != 0 {
        board.call("team_score", vslice![id]).to()
    } else {
        #[cfg(feature = "rank")]
        {
            crate::score_table::records::team_score(board, id)
        }
        #[cfg(not(feature = "rank"))]
        {
            board.call("team_score", vslice![id]).to()
        }
    };
    vdict! {"tag"=>label,"score"=>score,"colour"=>&side.get("colour")}
}
fn ranked(board: &mut Obj, records: &AnyDictionary) -> AnyArray {
    #[cfg(feature = "rank")]
    if BOARD.own(board) & 3 == 0 {
        let ranker = crate::rank::GSSimScoreRank::new_gd();
        let mut rows = VarArray::new();
        for (_, record) in records.iter_shared() {
            rows.push(&record);
        }
        let sorted = ranker.bind().ranked(rows.to_variant().to());
        return sorted.to_variant().to();
    }
    board.call("ranked", &[]).to()
}
fn scores(hud: &mut Obj, game: &mut Obj, strip: &mut Gd<Control>, setup: f64, flags: &[Obj]) {
    if SLOW.own(hud) & 2 != 0 {
        hud.call("present_scores", &[]);
        return;
    }
    let Some(mut round) = obj(game, "match_node") else {
        return;
    };
    timer(strip, &mut round, hud, setup);
    let Some(mut board) = obj(&round, "scoreboard") else {
        return;
    };
    let player = player(hud);
    let id = player.as_ref().map_or(0, |p| whole(p, "player_id"));
    let mut rows = Array::<VarDictionary>::new();
    if mode(game).is_some_and(|mut m| {
        if MODE.own(&m) != 0 {
            m.call("is_team_mode", &[]).booleanize()
        } else {
            whole(&m, "team_count") >= 2
        }
    }) {
        let mut sides = crate::fc_tick::who::sides(game)
            .to::<AnyArray>()
            .iter_shared()
            .filter_map(|s| s.try_to::<Obj>().ok())
            .filter(|s| !flag(s, "is_spectator"))
            .collect::<Vec<_>>();
        if sides.len() >= 2 {
            let mine = if player.is_some() {
                crate::fc_tick::who::side(game, id)
            } else {
                0
            };
            if let Some(i) = sides.iter().position(|side| whole(side, "id") == mine) {
                let first = sides.remove(i);
                sides.insert(0, first);
            }
            let ctf = obj(game, "objectives").and_then(|o| obj(&o, "ctf"));
            for side in sides {
                rows.push(&team(hud, &mut board, &side, &ctf, flags));
            }
            plates(hud, strip, rows);
            return;
        }
    }
    let records = board.get("_records").to::<AnyDictionary>();
    let mine = player.and_then(|_| {
        let key = id.to_string();
        if BOARD.own(&board) & 4 != 0 {
            board.call("find", vslice![key]).try_to().ok()
        } else {
            records.get(key)?.try_to::<Obj>().ok()
        }
    });
    let other = ranked(&mut board, &records)
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .find(|r| flag(r, "present") && Some(r) != mine.as_ref());
    let left = mine.as_ref().map_or(0, |r| whole(r, "score"));
    let right = other.as_ref().map_or(0, |r| whole(r, "score"));
    let place = if mine.is_some() && (other.is_none() || left >= right) {
        "2ND"
    } else {
        "1ST"
    };
    let name = other.map_or_else(
        || "-".to_owned(),
        |r| r.get("display_name").stringify().to_string().to_uppercase(),
    );
    rows.push(&vdict! {"tag"=>"YOU","score"=>left,"colour"=>Color::from_rgb(0.22,0.5,0.95)});
    rows.push(&vdict!{"tag"=>format!("{place}  {name}"),"score"=>right,"colour"=>Color::from_rgb(0.9,0.24,0.32)});
    plates(hud, strip, rows);
}
fn present(hud: &mut Obj, only_scores: bool) {
    let (Some(mut game), Some(mut strip)) = (obj(hud, "game"), child(hud, "strip")) else {
        return;
    };
    let setup = setup(hud, &game);
    let items = super::objectives::items(&game);
    let flags = items
        .iter()
        .filter(|p| super::objectives::kind(p) == 3)
        .cloned()
        .collect::<Vec<_>>();
    scores(hud, &mut game, &mut strip, setup, &flags);
    if only_scores {
        return;
    }
    let hooks = SLOW.own(hud);
    let line = if hooks & 8 != 0 {
        hud.call("_objective_line", &[]).stringify().to_string()
    } else {
        super::objectives::line(&game, &items)
    };
    crate::game_hud::label(hud, "objective_label", &line);
    if let Some(mut cp) = child(hud, "control_points") {
        let rows = if hooks & 16 != 0 {
            hud.call("control_point_rows", &[]).to()
        } else {
            super::objectives::rows(&game, &items, setup)
        };
        super::objectives::show_points(&mut cp, rows);
    }
    super::objectives::follow(&game, &items);
    let carried = if hooks & 32 != 0 {
        hud.call("carrying_flag_text", &[]).stringify().to_string()
    } else {
        super::objectives::carried(hud, &flags)
    };
    crate::game_hud::label(hud, "carry_label", &carried);
    show(hud, "carry_label", !carried.is_empty());
}
#[godot_api(secondary)]
impl GSSimHudNode {
    #[func(gd_self)]
    fn _present_slow(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_present_slow");
        let mut hud = this.upcast::<Object>();
        if Engine::singleton().is_editor_hint() || !SLOW.extends(&hud) {
            return;
        }
        if SLOW.own(&hud) & 1 != 0 {
            hud.call("_present_slow", &[]);
        } else {
            present(&mut hud, false);
        }
    }
    #[func(gd_self)]
    fn present_scores(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "present_scores");
        present(&mut this.upcast(), true);
    }
    #[func(gd_self)]
    fn control_point_rows(this: Gd<Self>) -> Array<VarDictionary> {
        let mut hud = this.upcast::<Object>();
        let Some(game) = obj(&hud, "game") else {
            return Array::new();
        };
        super::objectives::rows(
            &game,
            &super::objectives::items(&game),
            setup(&mut hud, &game),
        )
    }
    #[func(gd_self)]
    fn carrying_flag_text(this: Gd<Self>) -> GString {
        let hud = this.upcast::<Object>();
        let Some(game) = obj(&hud, "game") else {
            return GString::new();
        };
        let flags = super::objectives::items(&game)
            .into_iter()
            .filter(|p| super::objectives::kind(p) == 3)
            .collect::<Vec<_>>();
        GString::from(super::objectives::carried(&hud, &flags).as_str())
    }
}
