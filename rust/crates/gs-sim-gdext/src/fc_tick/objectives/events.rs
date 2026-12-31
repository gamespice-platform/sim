//! Objectives as announced, scored and forwarded by Fatal Contact.
use super::GSSimFcObjectives;
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static HOST: Stock = Stock::new(
    "fc_objectives.gd",
    &[
        "_score",
        "_on_event",
        "_on_player_killed",
        "_announce_flag",
        "_on_ctf_ended",
        "_on_cp_captured",
        "_on_cp_started",
        "_on_cp_broken",
        "_on_cp_swept",
        "_on_completed",
        "_on_round_met",
        "_map_round",
    ],
);
static MATCH: Stock = Stock::new("gs_match.gd", &["is_live"]);
static EFFECTS: Stock = Stock::new("fc_effects.gd", &["may_capture"]);
static MANAGER: Stock = Stock::new("gs_effect_manager.gd", &["may_capture", "is_down"]);
static STATE: Stock = Stock::new("gs_effect_state.gd", &["may_capture"]);
static DOWN: Stock = Stock::new("gs_downed.gd", &["is_down"]);

pub(super) fn live(matched: &mut Obj) -> bool {
    if MATCH.extends(matched) && MATCH.own(matched) == 0 {
        matched.get("state").to::<i64>() == 3
    } else {
        matched.call("is_live", &[]).booleanize()
    }
}

pub(super) fn may_capture(effects: &mut Obj, id: i64) -> bool {
    if !EFFECTS.extends(effects) || EFFECTS.own(effects) != 0 {
        return effects.call("may_capture", &vslice![id]).booleanize();
    }
    let Some(mut manager) = obj(effects, "manager") else {
        return true;
    };
    if !MANAGER.extends(&manager) || MANAGER.own(&manager) != 0 {
        return manager.call("may_capture", &vslice![id]).booleanize();
    }
    let get = |key: &str| {
        manager
            .get(key)
            .to::<VarDictionary>()
            .get(id)
            .and_then(|v| v.try_to::<Obj>().ok())
    };
    if let Some(mut state) = get("_states") {
        if !STATE.extends(&state) || STATE.own(&state) != 0 {
            if !state.call("may_capture", &[]).booleanize() {
                return false;
            }
        } else if state.get("_no_capture").booleanize() {
            return false;
        }
    }
    let Some(mut down) = get("_downed") else {
        return true;
    };
    if !DOWN.extends(&down) || DOWN.own(&down) != 0 {
        return !down.call("is_down", &[]).booleanize();
    }
    !matches!(down.get("state").to::<i64>(), 1 | 2)
}

fn round(host: &mut Obj, game: &Obj) -> Option<Obj> {
    if HOST.own(host) & 2048 != 0 {
        return host.call("_map_round", &[]).try_to().ok();
    }
    if !game.get("is_authority").booleanize() {
        return None;
    }
    obj(game, "map_io").and_then(|io| obj(&io, "rounds"))
}

fn team_name(team: i64) -> String {
    match team {
        1 => "Red".to_string(),
        2 => "Blue".to_string(),
        _ => format!("Team {team}"),
    }
}

fn player_name(game: &mut Obj, by: &GString) -> Option<String> {
    let id = by.to_string().parse::<i64>().ok()?;
    super::super::who::player_of(game, id)
        .map(|player| player.get("display_name").stringify().to_string())
}

fn score(game: &mut Obj, by: GString, id: StringName, points: i64) {
    let Some(mut matched) = obj(game, "match_node") else {
        return;
    };
    let tick = game.get("_tick").to::<i64>();
    #[cfg(feature = "rank")]
    crate::match_tick::score::objective(&mut matched, by, id, tick, points);
    #[cfg(not(feature = "rank"))]
    matched.call("report_objective", &vslice![by, id, tick, points]);
}

fn team_score(game: &Obj, team: i64, points: i64) {
    let Some(mut board) = obj(game, "match_node").and_then(|matched| obj(&matched, "scoreboard"))
    else {
        return;
    };
    #[cfg(feature = "rank")]
    {
        static BOARD: Stock = Stock::new("gs_scoreboard.gd", &["add_team_score"]);
        if BOARD.extends(&board) && BOARD.own(&board) == 0 {
            crate::score_table::records::add_team_score(&board, team, points);
            return;
        }
    }
    board.call("add_team_score", &vslice![team, points]);
}

fn cp(host: &Obj) -> bool {
    host.get("layout").to::<StringName>() == "cp"
}

#[godot_api(secondary)]
impl GSSimFcObjectives {
    #[func]
    fn score(
        &self,
        id: StringName,
        team: i64,
        by: GString,
        points: i64,
        personal: i64,
        mut host: Obj,
    ) {
        if HOST.own(&host) & 1 != 0 {
            host.call("_score", &vslice![id, team, by, points, personal]);
        } else {
            Self::score_stock(host, id, team, by, points, personal);
        }
    }

    #[func]
    fn score_stock(host: Obj, id: StringName, team: i64, by: GString, points: i64, personal: i64) {
        let Some(mut game) = obj(&host, "game") else {
            return;
        };
        if !by.is_empty() && personal > 0 {
            score(&mut game, by, id, personal);
        } else if team > 0 && points > 0 {
            team_score(&game, team, points);
        }
    }

    #[func]
    fn event(&self, id: StringName, what: StringName, data: VarDictionary, mut host: Obj) {
        if HOST.own(&host) & 2 != 0 {
            host.call("_on_event", &vslice![id, what, data]);
        } else {
            Self::event_stock(host, id, what, data);
        }
    }

    #[func]
    fn event_stock(mut host: Obj, id: StringName, what: StringName, data: VarDictionary) {
        host.emit_signal("objective_event", &vslice![id, what, data]);
    }

    #[func]
    fn completed(&self, id: StringName, team: i64, by: GString, mut host: Obj) {
        if HOST.own(&host) & 512 != 0 {
            host.call("_on_completed", &vslice![id, team, by]);
        }
    }

    #[func]
    fn round_met(&self, id: StringName, team: i64, by: GString, mut host: Obj) {
        if HOST.own(&host) & 1024 != 0 {
            host.call("_on_round_met", &vslice![id, team, by]);
        }
    }

    #[func]
    fn player_killed(&self, entry: Obj, mut host: Obj) {
        if HOST.own(&host) & 4 != 0 {
            host.call("_on_player_killed", &vslice![entry]);
        } else {
            Self::player_killed_stock(host, entry);
        }
    }

    #[func]
    fn player_killed_stock(host: Obj, entry: Obj) {
        let Some(set) = obj(&host, "manager").and_then(|manager| obj(&manager, "objectives"))
        else {
            return;
        };
        let key = entry.get("victim_key");
        static CTF: Stock = Stock::new("gs_objective_ctf.gd", &["player_died"]);
        if let Some(mut ctf) = obj(&host, "ctf")
            && CTF.own(&ctf) != 0
        {
            ctf.call("player_died", &[key]);
            return;
        }
        for item in set.get("objectives").to::<AnyArray>().iter_shared() {
            let Ok(mut flag) = item.try_to::<Obj>() else {
                continue;
            };
            if obj(&flag, "def").is_some_and(|def| def.get("kind").to::<i64>() == 3)
                && flag.get("carrier") == key
            {
                let at = flag.get("at").to();
                crate::gs_objective::drive::drop_flag(&mut flag, at);
            }
        }
    }

    #[func]
    fn announce_flag(&self, team: i64, what: StringName, data: VarDictionary, mut host: Obj) {
        if HOST.own(&host) & 8 != 0 {
            host.call("_announce_flag", &vslice![team, what, data]);
        } else {
            Self::announce_flag_stock(host, team, what, data);
        }
    }

    #[func]
    fn announce_flag_stock(mut host: Obj, team: i64, what: StringName, data: VarDictionary) {
        let Some(mut game) = obj(&host, "game") else {
            return;
        };
        if !game.get("is_authority").booleanize() {
            return;
        }
        let who = data
            .get("by")
            .map_or_else(GString::new, |by| by.stringify());
        if let Some(mut round) = round(&mut host, &game) {
            round.call("flag", &vslice![team, what, who]);
        }
        let mut text = match what.to_string().as_str() {
            "taken" => format!("Team {team}'s flag was taken"),
            "dropped" => format!("Team {team}'s flag was dropped"),
            "returned" => format!("Team {team}'s flag was returned"),
            "captured" => format!(
                "Team {} captured a flag",
                data.get("team").map_or(0, |team| team.to::<i64>())
            ),
            _ => return,
        };
        if what != "captured"
            && let Some(name) = player_name(&mut game, &who)
        {
            text.push_str(&format!(" by {name}"));
        }
        game.emit_signal("ctf_announced", &vslice![text]);
    }

    #[func]
    fn ctf_ended(&self, winner: i64, reason: StringName, mut host: Obj) {
        if HOST.own(&host) & 16 != 0 {
            host.call("_on_ctf_ended", &vslice![winner, reason]);
        } else {
            Self::ctf_ended_stock(host, winner, reason);
        }
    }

    #[func]
    fn ctf_ended_stock(mut host: Obj, winner: i64, _reason: StringName) {
        if let Some(game) = obj(&host, "game")
            && let Some(mut map) = round(&mut host, &game)
        {
            map.call("won", &vslice![winner]);
        }
    }

    #[func]
    fn cp_captured(&self, id: StringName, team: i64, by: GString, mut host: Obj) {
        if HOST.own(&host) & 32 != 0 {
            host.call("_on_cp_captured", &vslice![id, team, by]);
        } else {
            Self::cp_captured_stock(host, id, team, by);
        }
    }

    #[func]
    fn cp_captured_stock(mut host: Obj, id: StringName, team: i64, by: GString) {
        if !cp(&host) {
            return;
        }
        let Some(mut game) = obj(&host, "game") else {
            return;
        };
        host.set("_cp_last_by", &by.to_variant());
        if let Some(mut map) = round(&mut host, &game) {
            map.call("captured", &vslice![id, team, by]);
        }
        if !by.is_empty() {
            score(&mut game, by.clone(), StringName::from("cp_captures"), 0);
        }
        let point = obj(&host, "manager")
            .and_then(|m| obj(&m, "objectives"))
            .and_then(|set| set.get("_by_id").to::<VarDictionary>().get(&id))
            .and_then(|row| row.try_to::<Obj>().ok())
            .and_then(|objective| obj(&objective, "def"))
            .map_or_else(
                || id.to_string(),
                |def| def.get("display_name").stringify().to_string(),
            );
        let mut text = format!("{} captured {point}", team_name(team));
        if let Some(name) = player_name(&mut game, &by) {
            text.push_str(&format!(" ({name})"));
        }
        game.emit_signal("ctf_announced", &vslice![text]);
        host.get("_cp_owners").to::<VarDictionary>().set(&id, team);
        game.emit_signal("cp_seen", &vslice![StringName::from("captured"), id, team]);
    }

    #[func]
    fn cp_started(&self, id: StringName, team: i64, by: GString, mut host: Obj) {
        if HOST.own(&host) & 64 != 0 {
            host.call("_on_cp_started", &vslice![id, team, by]);
        } else {
            Self::cp_started_stock(host, id, team, by);
        }
    }

    #[func]
    fn cp_started_stock(mut host: Obj, id: StringName, team: i64, by: GString) {
        if cp(&host)
            && let Some(game) = obj(&host, "game")
            && let Some(mut map) = round(&mut host, &game)
        {
            map.call("capturing", &vslice![id, team, by, true]);
        }
    }

    #[func]
    fn cp_broken(&self, id: StringName, team: i64, reason: StringName, mut host: Obj) {
        if HOST.own(&host) & 128 != 0 {
            host.call("_on_cp_broken", &vslice![id, team, reason]);
        } else {
            Self::cp_broken_stock(host, id, team, reason);
        }
    }

    #[func]
    fn cp_broken_stock(mut host: Obj, id: StringName, team: i64, _reason: StringName) {
        if cp(&host)
            && let Some(game) = obj(&host, "game")
            && let Some(mut map) = round(&mut host, &game)
        {
            map.call("capturing", &vslice![id, team, "", false]);
        }
    }

    #[func]
    fn cp_swept(&self, team: i64, mut host: Obj) {
        if HOST.own(&host) & 256 != 0 {
            host.call("_on_cp_swept", &vslice![team]);
        } else {
            Self::cp_swept_stock(host, team);
        }
    }

    #[func]
    fn cp_swept_stock(mut host: Obj, team: i64) {
        let Some(mut game) = obj(&host, "game") else {
            return;
        };
        if !cp(&host) || !game.get("is_authority").booleanize() {
            return;
        }
        if let Some(mut map) = round(&mut host, &game) {
            map.call("won", &vslice![team]);
        }
        game.emit_signal(
            "ctf_announced",
            &vslice![format!("{} holds every point", team_name(team))],
        );
        game.emit_signal(
            "cp_seen",
            &vslice![StringName::from("swept"), StringName::default(), team],
        );
        let by = host.get("_cp_last_by").to::<GString>();
        if by
            .to_string()
            .parse::<i64>()
            .is_ok_and(|id| super::super::who::side(&mut game, id) == team)
        {
            let counter = StringName::from("cp_sweeps");
            if HOST.own(&host) & 1 != 0 {
                host.call("_score", &vslice![counter, team, by, 1i64, 1i64]);
            } else {
                score(&mut game, by, counter, 1);
            }
        } else {
            team_score(&game, team, 1);
        }
    }
}
