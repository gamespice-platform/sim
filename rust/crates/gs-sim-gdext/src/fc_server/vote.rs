//! `GSSimFcVote`: the map vote's clock and leading score, once a tick (`game/fc_vote.gd`).

use godot::builtin::AnyArray;
use godot::prelude::*;

use crate::fc_tick::{int, object, path};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcVote {}

/// The match's best player's frags, or the leading team's total in a team mode; 0 without a match.
fn leading(vote: &Gd<Object>) -> i64 {
    let Some(node) = object(vote, "_match") else {
        return 0;
    };
    let Some(mut board) = object(&node, "scoreboard") else {
        return 0;
    };
    if !object(&node, "rules").is_some_and(|rules| rules.get("team_based").booleanize()) {
        return int(&board.call("best_score", &[]));
    }
    let scores = board.get("_team_scores").call("values", &[]);
    scores.try_to::<AnyArray>().map_or(0, |scores| {
        scores
            .iter_shared()
            .fold(0, |best, one| best.max(int(&one)))
    })
}

/// One tick of the vote. The match is compared every tick: a mode change builds a new one without telling the vote.
pub(super) fn advance(vote: &mut Gd<Object>, delta: f64) {
    let Some(mut director) = object(vote, "director") else {
        return;
    };
    let node = path(vote, &["game", "match_node"]);
    if node != object(vote, "_match") {
        vote.call("_bind_match", &[]);
    }
    crate::vote_tick::drive(director.clone(), delta);
    // Against the clock's own memory: it zeroes that on every restart.
    let top = leading(vote);
    if object(&director, "clock").is_some_and(|clock| int(&clock.get("top_score")) != top) {
        director.call("note_score", &[top.to_variant()]);
    }
    if let Some(feed) = object(vote, "feed") {
        crate::vote_tick::send_ballot(feed);
    }
}

#[godot_api]
impl GSSimFcVote {
    /// Advances the vote clock, reports the leading score and polls the ballot feed.
    #[func]
    fn advance(&self, mut vote: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcVote.advance");
        advance(&mut vote, delta);
    }

    #[func]
    fn leading_score(&self, vote: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimFcVote.leading_score");
        leading(&vote)
    }
}
