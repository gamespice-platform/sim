use super::*;

#[test]
fn a_round_starts_and_ends_on_the_score() {
    let mut m = Match {
        rules: Rules {
            score_limit: 2,
            min_players: 1,
            countdown_sec: 1.0,
            rounds_to_win: 1,
            ..Rules::default()
        },
        tick_rate: 10,
        ..Match::default()
    };
    let mut board = Board {
        present: 1,
        ..Board::default()
    };
    m.start(0);
    m.tick(&board, &mut Standard, 1);
    assert_eq!(m.state, State::Countdown);
    m.tick(&board, &mut Standard, 11);
    assert_eq!(m.state, State::Live);
    board.best_score = 2;
    m.tick(&board, &mut Standard, 12);
    assert_eq!((m.state, m.last_outcome), (State::MatchEnd, Outcome::Score));
}

#[test]
fn a_series_of_draws_ends_at_the_cap_for_the_round_leader() {
    let mut m = Match {
        rules: Rules {
            score_limit: 1,
            time_limit_sec: 1.0,
            min_players: 1,
            rounds_to_win: 2,
            ..Rules::default()
        },
        ..Match::default()
    };
    m.round_number = 3;
    m.state = State::Live;
    m.rounds_won = vec![(1, 1)];
    m.end_round(&Board::default(), &mut Standard, 1, Outcome::Time);
    assert_eq!((m.state, m.last_winner), (State::MatchEnd, 1));
}
