//! [`GSSimMatch`]: `gs-match`'s state machine run natively (`gs_sim_match`).
//!
//! Rules are read off the script's `GSMatchRules` by property name. The scores, the respawn queue and the spawn points
//! stay with the host, which sends [method set_board] and does what [method take_events] says, in order. A game whose
//! rules decide a round themselves gives [method set_judge] its own two methods; they must not call this object.

pub(crate) mod damage;
use godot::prelude::*;
use gs_sim_match::{Board, Event, Judge, Match, Outcome, Rules, Standard, State};

/// Bumped when a method's meaning or arguments change.
const API: i64 = 1;
/// Values per row of `take_events`.
const EVENT_ROW: i64 = 6;

struct Scripted<'a> {
    outcome: Option<&'a Callable>,
    winner: Option<&'a Callable>,
}

impl Judge for Scripted<'_> {
    fn outcome(&mut self, rules: &Rules, board: &Board, elapsed_sec: f64) -> Outcome {
        match self.outcome {
            Some(c) => Outcome::from_code(
                c.call(&[elapsed_sec.to_variant()])
                    .try_to_relaxed::<i64>()
                    .unwrap_or(0),
            ),
            None => Standard.outcome(rules, board, elapsed_sec),
        }
    }

    fn winner(&mut self, rules: &Rules, board: &Board) -> i64 {
        match self.winner {
            Some(c) => c.call(&[]).try_to_relaxed::<i64>().unwrap_or(0),
            None => Standard.winner(rules, board),
        }
    }
}

fn state_code(s: State) -> i64 {
    s as i64
}

fn event_row(event: Event) -> [i64; 4] {
    match event {
        Event::StateChanged(from, to) => [0, state_code(from), state_code(to), 0],
        Event::FreezeChanged(on) => [1, i64::from(on), 0, 0],
        Event::MatchReset => [2, 0, 0, 0],
        Event::RoundReset => [3, 0, 0, 0],
        Event::ClearRespawns => [4, 0, 0, 0],
        Event::RoundPreparing(n) => [5, n, 0, 0],
        Event::PlayersReleased => [6, 0, 0, 0],
        Event::RoundStarted(n) => [7, n, 0, 0],
        Event::SpawnPresent => [8, 0, 0, 0],
        Event::RoundEnded(n, winner, outcome) => [9, n, winner, outcome as i64],
        Event::MatchEnded(winner, outcome) => [10, winner, outcome as i64, 0],
    }
}

/// One match's state, round and rounds won.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimMatch {
    game: Match,
    board: Board,
    outcome_fn: Option<Callable>,
    winner_fn: Option<Callable>,
}

#[godot_api]
impl GSSimMatch {
    /// The API level: callers check it and say loudly what is missing.
    #[constant]
    const API: i64 = API;
    /// Values per row of [method take_events].
    #[constant]
    const EVENT_STRIDE: i64 = EVENT_ROW;

    /// A `GSMatchRules` and the match's tick rate. False, with the reason printed, when a property is missing.
    #[func]
    fn set_rules(&mut self, rules: Gd<Object>, tick_rate: i64) -> bool {
        crate::calls::hit("GSSimMatch.set_rules");
        let mut wrong: Vec<&str> = Vec::new();
        let mut r = Rules::default();
        macro_rules! take {
            ($($name:ident: $ty:ty),*) => {
                $(match rules.get(stringify!($name)).try_to::<$ty>() {
                    Ok(v) => r.$name = v,
                    Err(_) => wrong.push(stringify!($name)),
                })*
            };
        }
        take!(
            score_limit: i64, time_limit_sec: f64, rounds_to_win: i64, warmup_sec: f64, min_players: i64,
            countdown_sec: f64, freeze_during_countdown: bool, intermission_sec: f64, match_end_sec: f64,
            pause_when_empty: bool, team_based: bool
        );
        if !wrong.is_empty() {
            godot_error!("GSSimMatch: the rules have no usable {}", wrong.join(", "));
            return false;
        }
        self.game.rules = r;
        self.game.tick_rate = tick_rate;
        true
    }

    /// `outcome(elapsed_sec) -> int` and `winner() -> int`; an invalid Callable keeps the standard rule.
    #[func]
    fn set_judge(&mut self, outcome: Callable, winner: Callable) {
        crate::calls::hit("GSSimMatch.set_judge");
        self.outcome_fn = outcome.is_valid().then_some(outcome);
        self.winner_fn = winner.is_valid().then_some(winner);
    }

    /// The players present, the best single score, and each playing team with its score (empty outside a team mode).
    #[func]
    fn set_board(
        &mut self,
        present: i64,
        best_score: i64,
        teams: PackedInt64Array,
        scores: PackedInt64Array,
    ) {
        crate::calls::hit("GSSimMatch.set_board");
        self.board.present = present;
        self.board.best_score = best_score;
        self.board.teams.clear();
        self.board.teams.extend(
            teams
                .as_slice()
                .iter()
                .copied()
                .zip(scores.as_slice().iter().copied()),
        );
    }

    #[func]
    fn start(&mut self, tick: i64) {
        crate::calls::hit("GSSimMatch.start");
        self.game.start(tick);
    }

    #[func]
    fn stop(&mut self, tick: i64) {
        crate::calls::hit("GSSimMatch.stop");
        self.game.stop(tick);
    }

    #[func]
    fn begin_round_now(&mut self, tick: i64) -> bool {
        crate::calls::hit("GSSimMatch.begin_round_now");
        self.game.begin_round_now(tick)
    }

    #[func]
    fn tick(&mut self, tick: i64) {
        crate::calls::hit("GSSimMatch.tick");
        let mut judge = Scripted {
            outcome: self.outcome_fn.as_ref(),
            winner: self.winner_fn.as_ref(),
        };
        self.game.tick(&self.board, &mut judge, tick);
    }

    /// Rows of `[tick, state then, what, a, b, c]` since the last call. What: 0 state changed (from, to), 1 freeze (on),
    /// 2 reset the match, 3 reset for a round, 4 clear respawns, 5 round preparing (number), 6 players released,
    /// 7 round started (number), 8 spawn everybody present, 9 round ended (number, winner, outcome), 10 match ended
    /// (winner, outcome).
    #[func]
    fn take_events(&mut self) -> PackedInt64Array {
        crate::calls::hit("GSSimMatch.take_events");
        let mut out = Vec::new();
        for (event, state, tick) in std::mem::take(&mut self.game.told) {
            out.extend([tick, state_code(state)]);
            out.extend(event_row(event));
        }
        PackedInt64Array::from(out.as_slice())
    }

    /// `[state, round, state since tick, last outcome, last winner, frozen]`.
    #[func]
    fn now(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimMatch.now");
        let g = &self.game;
        PackedInt64Array::from(
            [
                state_code(g.state),
                g.round_number,
                g.state_since_tick,
                g.last_outcome as i64,
                g.last_winner,
                i64::from(g.is_frozen()),
            ]
            .as_slice(),
        )
    }

    /// Each team that has won a round and how many, flat.
    #[func]
    fn rounds_won(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimMatch.rounds_won");
        let flat: Vec<i64> = self
            .game
            .rounds_won
            .iter()
            .flat_map(|&(t, n)| [t, n])
            .collect();
        PackedInt64Array::from(flat.as_slice())
    }
}
