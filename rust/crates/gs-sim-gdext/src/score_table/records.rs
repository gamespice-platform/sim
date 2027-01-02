//! Match counters are native properties. A write updates the same table used by the
//! win conditions and by the score messages, including changes through an individual record.
// scripts read these properties by their underscore names
#![allow(non_snake_case)]
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::GSSimScoreTable;
use godot::prelude::*;
use gs_sim_rank::table;

#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimPlayerScore {
    #[var(set=set_team)]
    team: i64,
    #[var(set=set_kills)]
    kills: i64,
    #[var(set=set_deaths)]
    deaths: i64,
    #[var(set=set_assists)]
    assists: i64,
    #[var(set=set_score)]
    score: i64,
    #[var(set=set_present)]
    #[init(val = true)]
    present: bool,
    #[var(set=set_spectating)]
    spectating: bool,
    #[var(set=set_extra)]
    extra: VarDictionary,
    #[var]
    _table: Option<Gd<GSSimScoreTable>>,
    #[var]
    #[init(val=-1)]
    _row: i64,
}

impl GSSimPlayerScore {
    fn put(&mut self, column: i64, value: i64) {
        if let Some(table) = self._table.as_mut() {
            table.bind_mut().table.put(self._row, column, value);
        }
    }

    pub(crate) fn mirror(&mut self, row: &VarDictionary) {
        for (field, old) in [
            ("kills", self.kills),
            ("deaths", self.deaths),
            ("assists", self.assists),
            ("score", self.score),
        ] {
            let value = row
                .get(field)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or(0);
            if value == old {
                continue;
            }
            match field {
                "kills" => self.set_kills(value),
                "deaths" => self.set_deaths(value),
                "assists" => self.set_assists(value),
                _ => self.set_score(value),
            }
        }
        let objectives = row
            .get("objectives")
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        if self.objectives() != objectives {
            let mut extra = VarDictionary::new();
            if objectives > 0 {
                extra.set(&StringName::from("objectives"), objectives);
            }
            self.set_extra(extra);
        }
    }
}

#[godot_api]
impl GSSimPlayerScore {
    #[func]
    fn set_team(&mut self, value: i64) {
        self.team = value;
        self.put(0, value);
    }

    #[func]
    fn set_kills(&mut self, value: i64) {
        self.kills = value;
        self.put(1, value);
    }

    #[func]
    fn set_deaths(&mut self, value: i64) {
        self.deaths = value;
        self.put(2, value);
    }

    #[func]
    fn set_assists(&mut self, value: i64) {
        self.assists = value;
        self.put(3, value);
    }

    #[func]
    fn set_score(&mut self, value: i64) {
        self.score = value;
        self.put(4, value);
    }

    #[func]
    fn set_present(&mut self, value: bool) {
        self.present = value;
        self.put(6, value.into());
    }

    #[func]
    fn set_spectating(&mut self, value: bool) {
        self.spectating = value;
        self.put(7, value.into());
    }

    #[func]
    fn set_extra(&mut self, value: VarDictionary) {
        self.extra = value;
        self.note_extra();
    }
    #[func]
    fn net_kills(&self) -> i64 {
        self.kills - self.deaths
    }

    #[func]
    fn ratio(&self) -> f64 {
        self.kills as f64
            / if self.deaths == 0 {
                1.0
            } else {
                self.deaths as f64
            }
    }

    #[func]
    fn objectives(&self) -> i64 {
        self.extra
            .iter_shared()
            .map(|(_, v)| match v.get_type() {
                VariantType::INT => v.to::<i64>(),
                VariantType::FLOAT => v.to::<f64>() as i64,
                VariantType::BOOL => i64::from(v.booleanize()),
                _ => v.stringify().to_string().parse::<i64>().unwrap_or_default(),
            })
            .sum()
    }

    #[func]
    pub(crate) fn note_extra(&mut self) {
        self.put(table::OBJECTIVES, self.objectives());
    }

    #[func(gd_self)]
    pub(crate) fn join_table(mut this: Gd<Self>, mut table: Gd<GSSimScoreTable>) {
        let key = this.upcast_ref::<Object>().get("key").stringify();
        let mut record = this.bind_mut();
        let mut held = table.bind_mut();
        let row = held.table.add(&key.to_string());
        for (column, value) in [
            (table::TEAM, record.team),
            (table::KILLS, record.kills),
            (table::DEATHS, record.deaths),
            (table::ASSISTS, record.assists),
            (table::SCORE, record.score),
            (table::OBJECTIVES, record.objectives()),
            (table::PRESENT, i64::from(record.present)),
            (table::SPECTATING, i64::from(record.spectating)),
        ] {
            held.table.put(row, column, value);
        }
        drop(held);
        record._row = row;
        record._table = Some(table);
    }

    #[func]
    fn leave_table(&mut self) {
        if let Some(mut table) = self._table.take() {
            table.bind_mut().table.remove(self._row);
        }
        self._row = -1;
    }

    #[func]
    fn _put(&mut self, column: i64, value: i64) {
        self.put(column, value);
    }

    #[func(gd_self)]
    fn reset(mut this: Gd<Self>) {
        {
            let mut record = this.bind_mut();
            record.set_kills(0);
            record.set_deaths(0);
            record.set_assists(0);
            record.set_score(0);
            record.extra.clear();
            record.note_extra();
        }
        let mut obj = this.upcast::<Object>();
        for field in ["suicides", "team_kills", "streak", "best_streak"] {
            obj.set(field, &0.to_variant());
        }
        obj.set("damage_dealt", &0.0.to_variant());
        obj.set("damage_taken", &0.0.to_variant());
    }

    #[func(gd_self)]
    pub(crate) fn note_kill(mut this: Gd<Self>, #[opt(default = 1)] points: i64) {
        {
            let mut record = this.bind_mut();
            let kills = record.kills + 1;
            let score = record.score + points;
            record.set_kills(kills);
            record.set_score(score);
        }
        let mut obj = this.upcast::<Object>();
        let streak = obj.get("streak").to::<i64>() + 1;
        let best = obj.get("best_streak").to::<i64>().max(streak);
        obj.set("streak", &streak.to_variant());
        obj.set("best_streak", &best.to_variant());
    }

    #[func(gd_self)]
    pub(crate) fn note_death(mut this: Gd<Self>) {
        {
            let mut record = this.bind_mut();
            let deaths = record.deaths + 1;
            record.set_deaths(deaths);
        }
        this.upcast::<Object>().set("streak", &0.to_variant());
    }
}

#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimScoreboard {
    base: Base<Node>,
}

fn table_of(board: &Gd<Object>) -> Option<Gd<GSSimScoreTable>> {
    board.get("_table").try_to().ok()
}

pub(crate) fn team_score(board: &Gd<Object>, team: i64) -> i64 {
    board
        .get("_team_scores")
        .call("get", &[team.to_variant()])
        .try_to()
        .unwrap_or_default()
}

pub(crate) fn add_team_score(board: &Gd<Object>, team: i64, points: i64) {
    if team <= 0 || points == 0 {
        return;
    }
    let score = team_score(board, team) + points;
    board
        .get("_team_scores")
        .call("set", &[team.to_variant(), score.to_variant()]);
    if let Some(mut table) = table_of(board) {
        table.bind_mut().table.put_team(team, score);
    }
}

#[godot_api]
impl GSSimScoreboard {
    #[func(gd_self)]
    fn add_team_score(this: Gd<Self>, team: i64, points: i64) {
        add_team_score(&this.upcast(), team, points);
    }

    #[func(gd_self)]
    fn team_score(this: Gd<Self>, team: i64) -> i64 {
        team_score(&this.upcast(), team)
    }

    #[func(gd_self)]
    fn team_scores(this: Gd<Self>) -> VarDictionary {
        this.upcast::<Object>()
            .get("_team_scores")
            .to::<VarDictionary>()
            .duplicate_shallow()
    }

    #[func(gd_self)]
    fn _clear_team_scores(this: Gd<Self>) {
        let board = this.upcast::<Object>();
        board.get("_team_scores").call("clear", &[]);
        if let Some(mut table) = table_of(&board) {
            table.bind_mut().table.clear_teams();
        }
    }

    #[func(gd_self)]
    fn count_on(this: Gd<Self>, team: i64) -> i64 {
        table_of(&this.upcast()).map_or(0, |table| table.bind().table.count_on(team))
    }

    #[func(gd_self)]
    fn present_count(this: Gd<Self>) -> i64 {
        table_of(&this.upcast()).map_or(0, |mut table| table.bind_mut().table.present_count())
    }

    #[func(gd_self)]
    fn best_score(this: Gd<Self>) -> i64 {
        table_of(&this.upcast()).map_or(0, |mut table| table.bind_mut().table.best_score())
    }

    #[func(gd_self)]
    fn near_limit(this: Gd<Self>, limit: i64) -> bool {
        table_of(&this.upcast()).is_some_and(|mut table| table.bind_mut().table.near(limit))
    }

    #[func(gd_self)]
    fn score_table(this: Gd<Self>) -> Option<Gd<GSSimScoreTable>> {
        table_of(&this.upcast())
    }
}
