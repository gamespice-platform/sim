//! The match's state machine (`GSMatch.tick` and `GSMatchRules`): warmup, countdown, live, intermission, match end.
//!
//! It owns the state, the round number and the rounds won. Scores, respawns and spawn points stay with the host, which
//! hands in a [`Board`] and does what each [`Event`] says, in order.

#[cfg(test)]
mod tests;

/// Numbered as `GSMatch.State`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Warmup,
    Countdown,
    Live,
    Intermission,
    MatchEnd,
}

/// Numbered as `GSMatchRules.Outcome`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    #[default]
    None,
    Score,
    Time,
    Elimination,
    Abandoned,
    Custom,
}

impl Outcome {
    pub fn from_code(code: i64) -> Self {
        match code {
            1 => Self::Score,
            2 => Self::Time,
            3 => Self::Elimination,
            4 => Self::Abandoned,
            5 => Self::Custom,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Rules {
    pub score_limit: i64,
    pub time_limit_sec: f64,
    pub rounds_to_win: i64,
    pub warmup_sec: f64,
    pub min_players: i64,
    pub countdown_sec: f64,
    pub freeze_during_countdown: bool,
    pub intermission_sec: f64,
    pub match_end_sec: f64,
    pub pause_when_empty: bool,
    pub team_based: bool,
}

/// What the rules read of the scores.
#[derive(Clone, Debug, Default)]
pub struct Board {
    pub present: i64,
    pub best_score: i64,
    /// Each playing team and its score, in the team manager's order. Empty outside a team mode.
    pub teams: Vec<(i64, i64)>,
}

/// Who decides a round. A game whose rules are its own answers here.
pub trait Judge {
    fn outcome(&mut self, rules: &Rules, board: &Board, elapsed_sec: f64) -> Outcome {
        if rules.score_limit > 0 {
            let reached = if rules.team_based && !board.teams.is_empty() {
                board.teams.iter().any(|&(_, s)| s >= rules.score_limit)
            } else {
                board.best_score >= rules.score_limit
            };
            if reached {
                return Outcome::Score;
            }
        }
        if rules.time_limit_sec > 0.0 && elapsed_sec >= rules.time_limit_sec {
            return Outcome::Time;
        }
        Outcome::None
    }

    /// The winning team; 0 for none or a tie.
    fn winner(&mut self, rules: &Rules, board: &Board) -> i64 {
        if !rules.team_based {
            return 0;
        }
        let (mut best, mut value, mut tied) = (0, i64::MIN, false);
        for &(id, score) in &board.teams {
            if score > value {
                (best, value, tied) = (id, score, false);
            } else if score == value {
                tied = true;
            }
        }
        if tied { 0 } else { best }
    }
}

/// The rules as `GSMatchRules` itself has them.
pub struct Standard;

impl Judge for Standard {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    StateChanged(State, State),
    FreezeChanged(bool),
    /// Zero the scores and rounds: a new match.
    MatchReset,
    /// Zero the round's scores, clear the kill feed, the respawns and the spawn points; rebalance if asked.
    RoundReset,
    ClearRespawns,
    RoundPreparing(i64),
    PlayersReleased,
    RoundStarted(i64),
    /// Everybody present is due a spawn now.
    SpawnPresent,
    RoundEnded(i64, i64, Outcome),
    MatchEnded(i64, Outcome),
}

/// An event, the state the match was in when it was said, and the tick.
pub type Told = (Event, State, i64);

#[derive(Clone, Debug, Default)]
pub struct Match {
    pub rules: Rules,
    pub tick_rate: i64,
    pub state: State,
    pub round_number: i64,
    pub state_since_tick: i64,
    /// Team and rounds, in the order each first won one.
    pub rounds_won: Vec<(i64, i64)>,
    pub last_outcome: Outcome,
    pub last_winner: i64,
    pub told: Vec<Told>,
    now: i64,
}

impl Match {
    pub fn is_live(&self) -> bool {
        self.state == State::Live
    }

    pub fn is_frozen(&self) -> bool {
        self.state == State::Countdown && self.rules.freeze_during_countdown
    }

    pub fn seconds_in_state(&self, tick: i64) -> f64 {
        (tick - self.state_since_tick) as f64 / self.tick_rate.max(1) as f64
    }

    pub fn start(&mut self, tick: i64) {
        self.reset_match(tick);
        self.transition(State::Warmup, tick);
    }

    pub fn stop(&mut self, tick: i64) {
        if self.state == State::Countdown {
            self.round_number -= 1;
        }
        self.say(Event::ClearRespawns, tick);
        self.transition(State::Idle, tick);
    }

    /// Ends the warmup or countdown now. False while idle.
    pub fn begin_round_now(&mut self, tick: i64) -> bool {
        match self.state {
            State::Idle => return false,
            State::Countdown => {
                self.now = tick;
                self.go_live(tick);
            }
            _ => {
                self.now = tick;
                self.begin_round_live(tick);
            }
        }
        true
    }

    pub fn tick(&mut self, board: &Board, judge: &mut dyn Judge, tick: i64) {
        self.now = tick;
        match self.state {
            State::Idle => {}
            State::Warmup => {
                if !self.enough(board) {
                    self.state_since_tick = tick;
                } else if self.rules.warmup_sec <= 0.0
                    || self.seconds_in_state(tick) >= self.rules.warmup_sec
                {
                    self.prepare_round(tick);
                }
            }
            State::Countdown => {
                if self.rules.pause_when_empty && !self.enough(board) {
                    self.round_number -= 1;
                    self.say(Event::ClearRespawns, tick);
                    self.transition(State::Warmup, tick);
                } else if self.seconds_in_state(tick) >= self.rules.countdown_sec {
                    self.go_live(tick);
                }
            }
            State::Live => {
                if self.rules.pause_when_empty && !self.enough(board) {
                    self.end_round(board, judge, tick, Outcome::Abandoned);
                    return;
                }
                let elapsed = self.seconds_in_state(tick);
                let outcome = judge.outcome(&self.rules, board, elapsed);
                if outcome != Outcome::None {
                    self.end_round(board, judge, tick, outcome);
                }
            }
            State::Intermission => {
                if self.seconds_in_state(tick) < self.rules.intermission_sec {
                } else if self.rules.pause_when_empty && !self.enough(board) {
                    self.transition(State::Warmup, tick);
                } else {
                    self.prepare_round(tick);
                }
            }
            State::MatchEnd => {
                if self.seconds_in_state(tick) < self.rules.match_end_sec {
                } else if self.enough(board) {
                    self.reset_match(tick);
                    self.prepare_round(tick);
                } else {
                    self.start(tick);
                }
            }
        }
    }

    fn say(&mut self, event: Event, tick: i64) {
        self.told.push((event, self.state, tick));
    }

    fn enough(&self, board: &Board) -> bool {
        board.present >= self.rules.min_players
    }

    fn reset_match(&mut self, tick: i64) {
        self.now = tick;
        self.round_number = 0;
        self.rounds_won.clear();
        self.say(Event::MatchReset, tick);
    }

    fn transition(&mut self, to: State, tick: i64) {
        if to == self.state {
            return;
        }
        let (from, was_frozen) = (self.state, self.is_frozen());
        self.state = to;
        self.state_since_tick = tick;
        self.say(Event::StateChanged(from, to), tick);
        if was_frozen != self.is_frozen() {
            self.say(Event::FreezeChanged(self.is_frozen()), tick);
        }
    }

    fn go_live(&mut self, tick: i64) {
        self.transition(State::Live, tick);
        self.say(Event::PlayersReleased, tick);
        self.say(Event::RoundStarted(self.round_number), tick);
    }

    fn reset_for_round(&mut self, tick: i64) {
        self.round_number += 1;
        self.say(Event::RoundReset, tick);
    }

    fn prepare_round(&mut self, tick: i64) {
        if self.rules.countdown_sec <= 0.0 {
            self.begin_round_live(tick);
            return;
        }
        self.reset_for_round(tick);
        self.transition(State::Countdown, tick);
        self.say(Event::RoundPreparing(self.round_number), tick);
        self.say(Event::SpawnPresent, tick);
    }

    fn begin_round_live(&mut self, tick: i64) {
        self.reset_for_round(tick);
        self.transition(State::Live, tick);
        self.say(Event::RoundStarted(self.round_number), tick);
        self.say(Event::SpawnPresent, tick);
    }

    fn end_round(&mut self, board: &Board, judge: &mut dyn Judge, tick: i64, outcome: Outcome) {
        let winner = judge.winner(&self.rules, board);
        (self.last_outcome, self.last_winner) = (outcome, winner);
        if winner > 0 {
            match self.rounds_won.iter_mut().find(|(t, _)| *t == winner) {
                Some((_, n)) => *n += 1,
                None => self.rounds_won.push((winner, 1)),
            }
        }
        self.say(Event::ClearRespawns, tick);
        self.say(Event::RoundEnded(self.round_number, winner, outcome), tick);
        if self.match_is_over() {
            self.last_winner = self.match_winner(winner);
            self.transition(State::MatchEnd, tick);
            self.say(Event::MatchEnded(self.last_winner, outcome), tick);
        } else {
            self.transition(State::Intermission, tick);
        }
    }

    fn match_is_over(&self) -> bool {
        let rules = &self.rules;
        if rules.rounds_to_win <= 1
            || self
                .rounds_won
                .iter()
                .any(|&(_, n)| n >= rules.rounds_to_win)
        {
            return true;
        }
        self.round_number >= rules.rounds_to_win * 2 - 1
    }

    /// The series' winner: the team with the most rounds, 0 when level or free-for-all.
    fn match_winner(&self, round_winner: i64) -> i64 {
        if self.rules.rounds_to_win <= 1 {
            return round_winner;
        }
        let (mut best, mut top) = (0, 0);
        for &(team, won) in &self.rounds_won {
            if won > top {
                (best, top) = (team, won);
            } else if won == top {
                best = 0;
            }
        }
        best
    }
}
