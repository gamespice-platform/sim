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
