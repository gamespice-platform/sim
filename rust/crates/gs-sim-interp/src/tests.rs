use super::*;

/// A test variant: (kind, number). Kind 0 blends linearly, kind 1 is discrete.
#[derive(Clone, Debug, PartialEq)]
struct T(u8, f64);

impl Other for T {
    fn same_kind(&self, other: &Self) -> bool {
        self.0 == other.0
    }
    fn blend(&self, to: &Self, alpha: f64) -> Option<Self> {
        (self.0 == 0).then_some(T(0, self.1 + (to.1 - self.1) * alpha))
    }
}

type I = Interp<T, ()>;

const POS: u32 = 1;
const YAW: u32 = 2;
const FLAG: u32 = 3;
const AIM: u32 = 4;

const CFG: Config = Config {
    max_ticks: 6.0,
    ease_max: 4.0,
    ease_sec: 0.1,
};

fn pos(x: f32) -> Values<T> {
    vec![(POS, Value::Vec3([x, 0.0, -x]))]
}

fn get(values: &Values<T>, key: u32) -> Value<T> {
    find(values, key).cloned().expect("key")
}

fn ticks(interp: &I, id: i64) -> Vec<i64> {
    let track = interp.track(id).expect("track");
    track.samples.iter().map(|s| s.borrow().tick).collect()
}

#[test]
fn push_orders_merges_and_caps() {
    let mut interp = I::default();
    interp.push(1, 10, pos(1.0));
    interp.push(1, 14, pos(3.0));
    interp.push(1, 12, pos(2.0));
    assert_eq!(ticks(&interp, 1), vec![10, 12, 14]);

    interp.push(
        1,
        12,
        vec![
            (YAW, Value::Float(0.5)),
            (POS, Value::Vec3([9.0, 9.0, 9.0])),
        ],
    );
    let track = interp.track(1).unwrap();
    let merged = track.samples[1].borrow();
    assert_eq!(merged.values[0], (POS, Value::Vec3([9.0, 9.0, 9.0])));
    assert_eq!(merged.values[1], (YAW, Value::Float(0.5)));
    drop(merged);

    for t in 20..60 {
        interp.push(1, t, pos(t as f32));
    }
    assert_eq!(interp.track(1).unwrap().len(), TRACK_CAPACITY);
    assert_eq!(ticks(&interp, 1)[0], 28);
}

#[test]
fn sample_blends_holds_and_counts() {
    let mut interp = I::default();
    assert!(interp.sample(1, 5.0, &CFG).is_empty());
    interp.push(1, 10, pos(1.0));
    assert_eq!(interp.sample(1, 99.0, &CFG), pos(1.0));
    assert_eq!(interp.counts, Counts::default());

    interp.push(
        1,
        14,
        vec![
            (POS, Value::Vec3([3.0, 0.0, -3.0])),
            (YAW, Value::Float(2.0)),
            (FLAG, Value::Other(T(1, 7.0))),
        ],
    );
    interp.push(
        1,
        12,
        vec![
            (POS, Value::Vec3([2.0, 0.0, -2.0])),
            (FLAG, Value::Other(T(1, 5.0))),
            (AIM, Value::Other(T(0, 1.0))),
        ],
    );
    // Between 12 and 14 at a quarter: newer's keys, then the older-only one.
    let out = interp.sample(1, 12.5, &CFG);
    assert_eq!(out[0], (POS, Value::Vec3([2.25, 0.0, -2.25])));
    assert_eq!(out[1], (YAW, Value::Float(2.0)));
    assert_eq!(out[2], (FLAG, Value::Other(T(1, 5.0))));
    assert_eq!(out[3], (AIM, Value::Other(T(0, 1.0))));
    // Past the midpoint the discrete value switches.
    assert_eq!(
        get(&interp.sample(1, 13.0, &CFG), FLAG),
        Value::Other(T(1, 7.0))
    );
    // Older than everything: the oldest.
    assert_eq!(interp.sample(1, 3.0, &CFG), pos(1.0));
    assert_eq!(
        interp.counts,
        Counts {
            cuts: 0,
            samples: 3,
            stalls: 0,
            extrapolations: 0
        }
    );
}

#[test]
fn extrapolates_positions_up_to_the_cap() {
    let mut interp = I::default();
    interp.push(
        1,
        10,
        vec![
            (POS, Value::Vec3([0.0, 0.0, 0.0])),
            (YAW, Value::Float(1.0)),
        ],
    );
    interp.push(
        1,
        12,
        vec![
            (POS, Value::Vec3([2.0, 4.0, 0.0])),
            (YAW, Value::Float(3.0)),
        ],
    );

    // On the newest: a stall, held.
    assert_eq!(
        get(&interp.sample(1, 12.0, &CFG), POS),
        Value::Vec3([2.0, 4.0, 0.0])
    );
    // Ahead: positions continue, a float holds.
    let out = interp.sample(1, 15.0, &CFG);
    assert_eq!(out[0], (POS, Value::Vec3([5.0, 10.0, 0.0])));
    assert_eq!(out[1], (YAW, Value::Float(3.0)));
    // Past the cap: held.
    assert_eq!(
        get(&interp.sample(1, 18.5, &CFG), POS),
        Value::Vec3([2.0, 4.0, 0.0])
    );
    assert_eq!(
        interp.counts,
        Counts {
            cuts: 0,
            samples: 3,
            stalls: 3,
            extrapolations: 1
        }
    );
}

#[test]
fn resume_eases_the_jump_and_skips_a_teleport() {
    let mut interp = I::default();
    interp.push(1, 10, pos(0.0));
    interp.push(1, 12, pos(2.0));
    // Extrapolating at 13: x = 3.
    let out = interp.draw(1, 13.0, 0.016, &CFG).unwrap();
    assert_eq!(get(&out, POS), Value::Vec3([3.0, 0.0, -3.0]));

    // The stream resumes lower than the guess: what the guess would draw now (3.5) less the
    // drawn value is carried and decays.
    interp.push(1, 14, pos(2.5));
    let out = interp.draw(1, 13.5, 0.016, &CFG).unwrap();
    let drawn: f32 = 2.0 + (2.5 - 2.0) * 0.75;
    let jump = 3.5 - drawn;
    let keep = (-0.016f64 / 0.1).exp() as f32;
    let off = jump * keep;
    assert_eq!(
        get(&out, POS),
        Value::Vec3([drawn + off, 0.0, -drawn + -off])
    );

    // A teleport is not eased: a fresh stream far away.
    let mut far = I::default();
    far.push(1, 10, pos(0.0));
    far.push(1, 12, pos(2.0));
    far.draw(1, 13.0, 0.016, &CFG).unwrap();
    far.push(1, 14, pos(100.0));
    let out = far.draw(1, 13.5, 0.016, &CFG).unwrap();
    let drawn: f32 = 2.0 + (100.0 - 2.0) * 0.75;
    assert_eq!(get(&out, POS), Value::Vec3([drawn, 0.0, -drawn]));
    assert!(far.track(1).unwrap().offsets.is_empty());
}

#[test]
fn easing_is_off_until_frames_are_driven() {
    let mut interp = I::default();
    interp.push(1, 10, pos(0.0));
    interp.push(1, 12, pos(2.0));
    interp.draw(1, 13.0, 0.0, &CFG).unwrap();
    assert!(interp.track(1).unwrap().ahead_from.is_none());
}

#[test]
fn a_merge_reaches_the_samples_remembered() {
    let mut interp = I::default();
    interp.push(1, 10, pos(0.0));
    interp.push(1, 12, pos(2.0));
    interp.draw(1, 13.0, 0.016, &CFG).unwrap();
    interp.push(1, 12, pos(4.0));
    let track = interp.track(1).unwrap();
    let (newest, _) = track.ahead_from.as_ref().unwrap();
    assert_eq!(newest.borrow().values, pos(4.0));
}

#[test]
fn forget_clear_and_prune() {
    let mut interp = I::default();
    for id in 1..=4 {
        interp.push(id, 1, pos(0.0));
    }
    interp.forget(2);
    interp.prune(&[1, 3, 9]);
    assert_eq!(interp.track_count(), 2);
    assert!(interp.track(4).is_none());
    interp.clear();
    assert_eq!(interp.track_count(), 0);
}

/// A repeat is a push of the newest sample's own values, so the two draw the same.
#[test]
fn push_repeat_equals_pushing_the_newest_values() {
    let mut a = I::default();
    let mut b = I::default();
    for interp in [&mut a, &mut b] {
        interp.push(1, 10, pos(1.0));
        interp.push(1, 14, pos(3.0));
    }
    assert!(a.push_repeat(1, 18));
    b.push(1, 18, pos(3.0));
    assert_eq!(ticks(&a, 1), ticks(&b, 1));
    for render in [11.0, 14.0, 16.5, 18.0, 20.0] {
        assert_eq!(a.sample(1, render, &CFG), b.sample(1, render, &CFG));
    }

    // Nothing to repeat: no track, or the newest is at that tick or later.
    assert!(!a.push_repeat(2, 18));
    assert!(!a.push_repeat(1, 18));
    assert!(!a.push_repeat(1, 12));
    assert_eq!(ticks(&a, 1), vec![10, 14, 18]);

    for t in 19..60 {
        assert!(a.push_repeat(1, t));
    }
    assert_eq!(a.track(1).unwrap().len(), TRACK_CAPACITY);
}

#[test]
fn may_stand_near_keeps_every_place_an_entity_can_be() {
    let mut interp = Interp::<T, Option<Values<T>>>::default();
    let near = |i: &Interp<T, Option<Values<T>>>, id| {
        i.may_stand_near(id, POS, |plan| plan.as_ref(), [0.0; 3], 4.0)
    };
    // No track, then a track never drawn: not known, so kept.
    assert!(near(&interp, 1));
    interp.push(1, 10, pos(50.0));
    assert!(near(&interp, 1));
    // Drawn and sampled far away: dropped.
    *interp.plan_mut(1).unwrap() = Some(pos(49.0));
    assert!(!near(&interp, 1));
    // Drawn near, or a newer sample near: kept. `pos(1.0)` is sqrt(2) m away.
    *interp.plan_mut(1).unwrap() = Some(pos(1.0));
    assert!(near(&interp, 1));
    *interp.plan_mut(1).unwrap() = Some(pos(49.0));
    interp.push(1, 12, pos(1.0));
    assert!(near(&interp, 1));
    // The near sample ages out of the newest ones.
    for t in 13..21 {
        assert!(near(&interp, 1));
        interp.push(1, t, pos(50.0));
    }
    assert!(!near(&interp, 1));
    // A sample without the position says nothing about it: kept.
    interp.push(1, 30, vec![(YAW, Value::Float(1.0))]);
    assert!(near(&interp, 1));
}

fn along(x: f32) -> Values<T> {
    vec![(POS, Value::Vec3([x, 0.0, 0.0]))]
}

fn shot(render: f64) -> Shot {
    Shot {
        eye: [0.0, 1.0, 0.0],
        aim: [1.0, 0.0, 0.0],
        cone: 0.9,
        render,
        newest: 1 << 62,
        fresh: true,
        room: (-1, -1),
        slack: 0.2,
        max_ticks: 6.0,
        per_m: 1000.0,
    }
}

#[test]
fn a_shot_names_a_targets_own_pair_and_its_ease() {
    type D = Interp<T, Option<Values<T>>>;
    let mut interp = D::default();
    for (t, x) in [(10, 5.0), (12, 6.0), (16, 8.0)] {
        interp.push(1, t, along(x));
    }
    let body = [6.0, 0.0, 0.0];
    let ask = |i: &D, body, feet, shot: &Shot| {
        i.view_target(1, Some(POS), |plan| plan.as_ref(), body, || feet, shot)
    };
    let named = |older, newer, ease| Some(Target { older, newer, ease });
    // Not drawn: it stands at its feet, here on the line at tick 11, then 0.25 m off it.
    let on = [5.5, 0.0, 0.0];
    assert_eq!(ask(&interp, body, on, &shot(11.0)), named(10, 12, [0; 3]));
    let off = [5.75, 0.0, -0.5];
    assert_eq!(
        ask(&interp, body, off, &shot(11.0)),
        named(10, 12, [250, 0, -500])
    );
    // A stale frame measures no ease, and the room's pair then says it all.
    let mut s = shot(11.0);
    s.fresh = false;
    s.room = (10, 12);
    assert_eq!(ask(&interp, body, off, &s), None);
    // The last draw goes before the feet.
    *interp.plan_mut(1).unwrap() = Some(along(5.5));
    s.fresh = true;
    assert_eq!(ask(&interp, body, off, &s), None);
    // Past the newest: run on, then held past the cap. Named even when the room has the pair.
    let mut s = shot(18.0);
    s.room = (12, 16);
    *interp.plan_mut(1).unwrap() = Some(along(9.0));
    assert_eq!(ask(&interp, body, on, &s), named(12, 16, [0; 3]));
    s.render = 23.0;
    assert_eq!(ask(&interp, body, on, &s), named(12, 16, [1000, 0, 0]));
    // Within the slack it clamps to the newer sample.
    s.render = 16.125;
    assert_eq!(ask(&interp, body, on, &s), named(12, 16, [1000, 0, 0]));
    // A sample the frame on screen had not seen does not count.
    s.newest = 15;
    assert_eq!(ask(&interp, body, on, &s).map(|t| t.newer), Some(12));
    // Before the oldest, one sample only, an unknown entity: nothing to name.
    assert_eq!(ask(&interp, body, on, &shot(10.0)), None);
    s.newest = 11;
    assert_eq!(ask(&interp, body, on, &s), None);
    assert_eq!(
        interp.view_target(2, Some(POS), |_| None, body, || on, &s),
        None
    );
    // Behind the aim: out, unless the cone names every one or the body is at the eye.
    let behind = [-6.0, 0.0, 0.0];
    let mut s = shot(11.0);
    assert_eq!(ask(&interp, behind, on, &s), None);
    assert!(ask(&interp, [0.0; 3], on, &s).is_some());
    s.cone = -2.0;
    assert!(ask(&interp, behind, on, &s).is_some());
}

#[test]
fn a_teleport_is_cut_to_one_tick() {
    let mut interp = I {
        cut: Some(Cut {
            key: POS,
            distance: 30.0,
        }),
        ..I::default()
    };
    interp.push(1, 10, pos(0.0));
    interp.push(1, 13, pos(2.0));
    assert_eq!(ticks(&interp, 1), vec![10, 13]);

    // Held where it stood until the tick before the jump.
    interp.push(1, 16, pos(500.0));
    assert_eq!(ticks(&interp, 1), vec![10, 13, 15, 16]);
    assert_eq!(interp.counts.cuts, 1);
    let out = interp.sample(1, 14.9, &CFG);
    assert_eq!(get(&out, POS), Value::Vec3([2.0, 0.0, -2.0]));

    // One tick apart, late, or without the property: nothing to cut.
    interp.push(1, 17, pos(0.0));
    interp.push(1, 12, pos(900.0));
    interp.push(1, 20, vec![(YAW, Value::Float(0.5))]);
    assert_eq!(ticks(&interp, 1), vec![10, 12, 13, 15, 16, 17, 20]);

    // Off: the jump is glided across the gap.
    interp.cut = None;
    interp.push(2, 10, pos(0.0));
    interp.push(2, 13, pos(500.0));
    assert_eq!(ticks(&interp, 2), vec![10, 13]);
}

#[test]
fn a_repeated_sample_moves_the_cut_up() {
    let mut interp = I {
        cut: Some(Cut {
            key: POS,
            distance: 30.0,
        }),
        ..I::default()
    };
    interp.push(1, 10, pos(1.0));
    assert!(interp.push_repeat(1, 13));
    interp.push(1, 16, pos(500.0));
    assert_eq!(ticks(&interp, 1), vec![10, 13, 15, 16]);
}

#[test]
fn an_angle_turns_the_short_way() {
    let yaw = |v: f64| vec![(YAW, Value::Float(v)), (AIM, Value::Float(v))];
    let mut interp = I::default();
    assert!(!interp.wants_angles(1));
    interp.push(1, 10, yaw(350.0));
    interp.push(1, 20, yaw(14.0));
    assert!(interp.wants_angles(1));
    interp.set_angles(1, vec![YAW]);
    assert!(!interp.wants_angles(1));
    let drawn = interp.sample(1, 15.0, &CFG);
    assert_eq!(get(&drawn, YAW), Value::Float(2.0));
    assert_eq!(get(&drawn, AIM), Value::Float(182.0));
    assert_eq!(interp.value_at(1, YAW, 17.5, 0.0), Some(Value::Float(8.0)));
    assert_eq!(
        interp.value_between(1, YAW, 10, 20, 17.5, 0.0),
        Some(Value::Float(8.0))
    );
    assert_eq!(lerp_degrees(4.0, 356.0, 0.5), 360.0);
    assert_eq!(lerp_degrees(10.0, 50.0, 0.25), 20.0);
}
