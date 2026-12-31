//! `GSSimScoreTable`: gs-match's `GSScoreboard` counters as a native table, written by the records' setters. Answers
//! the match's every-tick questions and builds the score and side messages. The script walks stay the fallback.

use godot::prelude::*;
use gs_sim_rank::table;

/// One scoreboard's records and team scores.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimScoreTable {
    pub(crate) table: table::Table,
}

#[godot_api]
impl GSSimScoreTable {
    /// Raised when a call changes meaning.
    #[constant]
    const API: i64 = 1;
    #[constant]
    const TEAM: i64 = table::TEAM;
    #[constant]
    const KILLS: i64 = table::KILLS;
    #[constant]
    const DEATHS: i64 = table::DEATHS;
    #[constant]
    const ASSISTS: i64 = table::ASSISTS;
    #[constant]
    const SCORE: i64 = table::SCORE;
    #[constant]
    const OBJECTIVES: i64 = table::OBJECTIVES;
    #[constant]
    const PRESENT: i64 = table::PRESENT;
    #[constant]
    const SPECTATING: i64 = table::SPECTATING;

    /// Adds a record under its key: nothing counted, present, not spectating. Returns its handle.
    #[func]
    fn add(&mut self, key: GString) -> i64 {
        crate::calls::hit("GSSimScoreTable.add");
        self.table.add(&key.to_string())
    }

    /// Drops a record. False when there is none.
    #[func]
    fn remove(&mut self, handle: i64) -> bool {
        crate::calls::hit("GSSimScoreTable.remove");
        self.table.remove(handle)
    }

    /// Writes one column of a record. False for a handle or column there is not.
    #[func]
    fn put(&mut self, handle: i64, column: i64, value: i64) -> bool {
        crate::calls::hit("GSSimScoreTable.put");
        self.table.put(handle, column, value)
    }

    /// Writes one team's score.
    #[func]
    fn put_team(&mut self, team: i64, score: i64) {
        crate::calls::hit("GSSimScoreTable.put_team");
        self.table.put_team(team, score);
    }

    #[func]
    fn clear_teams(&mut self) {
        crate::calls::hit("GSSimScoreTable.clear_teams");
        self.table.clear_teams();
    }

    /// The sessions the messages list, in order.
    #[func]
    fn seat(&mut self, sessions: PackedInt64Array) {
        crate::calls::hit("GSSimScoreTable.seat");
        self.table.seat(sessions.as_slice());
    }

    /// Changes whenever [method score_body] may have.
    #[func]
    fn scores_rev(&self) -> i64 {
        crate::calls::hit("GSSimScoreTable.scores_rev");
        self.table.scores_rev()
    }

    /// Changes whenever [method sides_text] may have.
    #[func]
    fn sides_rev(&self) -> i64 {
        crate::calls::hit("GSSimScoreTable.sides_rev");
        self.table.sides_rev()
    }

    /// The highest score of anybody present and not spectating, never below 0.
    #[func]
    fn best_score(&mut self) -> i64 {
        crate::calls::hit("GSSimScoreTable.best_score");
        self.table.best_score()
    }

    #[func]
    fn present_count(&mut self) -> i64 {
        crate::calls::hit("GSSimScoreTable.present_count");
        self.table.present_count()
    }

    #[func]
    fn count_on(&self, team: i64) -> i64 {
        crate::calls::hit("GSSimScoreTable.count_on");
        self.table.count_on(team)
    }

    /// Whether any player or team is at the limit; false settles that no score limit is reached.
    #[func]
    fn near(&mut self, limit: i64) -> bool {
        crate::calls::hit("GSSimScoreTable.near");
        self.table.near(limit)
    }

    /// The seated records and the team scores as varints.
    #[func]
    fn score_body(&self) -> PackedByteArray {
        crate::calls::hit("GSSimScoreTable.score_body");
        PackedByteArray::from(self.table.score_body().as_slice())
    }

    /// `id:team` for everybody seated, joined by `;`.
    #[func]
    fn sides_text(&self) -> GString {
        crate::calls::hit("GSSimScoreTable.sides_text");
        GString::from(self.table.sides_text().as_str())
    }
}

#[path = "score_table/records.rs"]
pub(crate) mod records;
