use super::*;
use crate::net::Sender;

const NO_TURN: Quat = [0.0, 0.0, 0.0, 1.0];

fn state(x: f32) -> State {
    State::new(Vec3::new(x, -2.5, 1200.125), NO_TURN, false, false)
}

fn pair(count: usize) -> (Sender, Glide) {
    let (mut sender, mut glide) = (Sender::default(), Glide::default());
    for _ in 0..count {
        sender.add(state(0.0));
        glide.add(state(0.0));
    }
    glide.play(0.0, |_, _| {});
    (sender, glide)
}

fn x_of(glide: &mut Glide, delta: f64, want: usize) -> Option<f32> {
    let mut found = None;
    glide.play(delta, |id, pose| {
        if id == want {
            found = Some(pose.at.x);
        }
    });
    found
}

#[test]
fn a_state_survives_the_wire() {
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let (mut sender, _) = pair(1);
    let sent = State::new(
        Vec3::new(-12.345, 6.0, 0.001),
        [0.0, -s, 0.0, -s],
        false,
        true,
    );
    let mut out = Vec::new();
    sender.moves(5, &[sent], 0, &mut out);
    let (head, mut reader) = Reader::new(&out).expect("a packet");
    assert_eq!((head.kind, head.time), (MOVES, 5));
    let (id, got) = reader.state().expect("a row");
    assert_eq!((id, got), (0, sent));
    assert!((got.at().x + 12.345).abs() < 1e-3 && got.burning());
    let q = got.turn();
    assert!((q[1].abs() - s).abs() < 2e-3 && (q[1] - q[3]).abs() < 4e-3);
}

#[test]
fn a_small_packet_takes_turns() {
    let (mut sender, _) = pair(40);
    sender.refresh = 0;
    sender.repeats = 0;
    let now = vec![state(3.0); 40];
    let (mut out, mut seen) = (Vec::new(), Vec::new());
    for _ in 0..40 {
        sender.moves(1, &now, 100, &mut out);
        assert!(out.len() <= 100);
        let Some((_, mut reader)) = Reader::new(&out) else {
            break;
        };
        while let Some((id, _)) = reader.state() {
            seen.push(id);
        }
    }
    seen.sort_unstable();
    assert_eq!(seen, (0..40).collect::<Vec<_>>());
}

#[test]
fn a_copy_glides_from_where_it_stood() {
    let (mut sender, mut glide) = pair(2);
    let (mut out, mut news) = (Vec::new(), Vec::new());
    sender.moves(10_000, &[state(0.0), state(1.0)], 0, &mut out);
    assert!(glide.receive(&out, &mut news));
    assert_eq!(x_of(&mut glide, 0.0, 1), Some(0.0));
    let half = x_of(&mut glide, 0.075, 1).expect("moving");
    assert!((half - 0.5).abs() < 0.01, "{half}");
    assert_eq!(x_of(&mut glide, 0.1, 1), Some(1.0));
    assert_eq!(x_of(&mut glide, 0.1, 1), None);
}

#[test]
fn a_new_round_brings_everything_home_and_the_old_one_is_not_heard() {
    let (mut sender, mut glide) = pair(2);
    let (mut old, mut out, mut news) = (Vec::new(), Vec::new(), Vec::new());
    let boom = News {
        what: What::Exploded,
        id: 1,
        at: Vec3::new(1.0, 2.0, 3.0),
        along: Vec3::new(0.0, 1.0, 0.0),
        seed: 9,
    };
    sender.events(1000, &[boom], &mut old);
    assert!(glide.receive(&old, &mut news));
    assert_eq!((news.len(), news[0].id, news[0].seed), (1, 1, 9));
    let mut gone = false;
    glide.play(0.0, |_, pose| gone = pose.gone);
    assert!(gone);
    sender.reset();
    sender.moves(2000, &[state(0.0); 2], 0, &mut out);
    assert!(glide.receive(&out, &mut news));
    glide.play(0.0, |id, pose| gone = id == 1 && pose.gone);
    assert!(!gone);
    assert!(!glide.receive(&old, &mut news));
}

#[test]
fn rubbish_is_no_packet() {
    let (_, mut glide) = pair(1);
    let mut news = Vec::new();
    assert!(!glide.receive(&[1, 0, 0], &mut news));
    assert!(!glide.receive(&[9, 0, 0, 1, 0, 0, 0, 0, 0], &mut news));
    assert!(glide.receive(
        &[MOVES, 0, 0, 1, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 1],
        &mut news
    ));
}

#[test]
fn a_joiner_gets_only_what_moved() {
    let (sender, mut glide) = pair(3);
    let mut out = Vec::new();
    sender.snapshot(50_000, &[state(0.0), state(0.0), state(50.0)], &mut out);
    assert!(out.len() < 26);
    glide.receive(&out, &mut Vec::new());
    assert_eq!(x_of(&mut glide, 0.0, 2), Some(50.0));
}

#[test]
fn props_built_again_are_heard_and_the_old_ones_are_not() {
    let (mut before, mut glide) = pair(2);
    let (mut old, mut out, mut news) = (Vec::new(), Vec::new(), Vec::new());
    before.reset();
    before.moves(1000, &[state(1.0); 2], 0, &mut old);
    // The server's new list of as many props, and a packet of the old one that comes first.
    let (mut after, _) = pair(2);
    assert!(glide.receive(&old, &mut news));
    after.moves(1100, &[state(5.0); 2], 0, &mut out);
    assert!(glide.receive(&out, &mut news));
    assert!(!glide.receive(&old, &mut news));
    // One prop more: its rows are not these rows.
    let (more, _) = pair(3);
    more.snapshot(1200, &[state(9.0); 3], &mut out);
    assert!(!glide.receive(&out, &mut news));
    x_of(&mut glide, 1.0, 0);
}

#[test]
fn a_broken_event_does_not_take_the_next_one_with_it() {
    let (sender, mut glide) = pair(2);
    let (mut out, mut news) = (Vec::new(), Vec::new());
    let bad = News {
        what: What::Lost,
        id: 0,
        at: Vec3::new(f32::NAN, 0.0, 0.0),
        along: Vec3::default(),
        seed: 1,
    };
    let good = News {
        id: 1,
        at: Vec3::default(),
        ..bad
    };
    sender.events(1000, &[bad, good], &mut out);
    assert!(glide.receive(&out, &mut news));
    assert_eq!((news.len(), news[0].id), (1, 1));
}
