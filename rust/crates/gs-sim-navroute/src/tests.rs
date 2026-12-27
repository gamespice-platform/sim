use super::*;

const CELLS: Cells = Cells {
    size: 0.25,
    height: 0.25,
    merge: 0.1,
};

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// Unit-ish squares of side 2 at these places, joined where they touch.
fn floor(places: &[(i32, i32)]) -> RouteMesh {
    let (mut vertices, mut polys, mut offsets) = (Vec::new(), Vec::new(), vec![0]);
    for &(x, z) in places {
        let (x, z) = (x as f32 * 2.0, z as f32 * 2.0);
        for (dx, dz) in [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)] {
            polys.push(vertices.len() as i32);
            vertices.push(v(x + dx, 0.0, z + dz));
        }
        offsets.push(polys.len() as i32);
    }
    RouteMesh::new(&vertices, &polys, &offsets, CELLS).unwrap()
}

fn way(mesh: &RouteMesh, from: Vec3, to: Vec3) -> Way {
    mesh.way(from, to, &mut Scratch::default()).unwrap()
}

#[test]
fn one_polygon_is_a_straight_line() {
    let mesh = floor(&[(0, 0)]);
    let w = way(&mesh, v(0.5, 1.0, 0.5), v(1.5, 0.0, 1.5));
    assert_eq!(w.points, [v(0.5, 0.0, 0.5), v(1.5, 0.0, 1.5)]);
    assert_eq!(w.rides, [-1, -1]);
}

#[test]
fn the_way_turns_at_the_inner_corner() {
    // an L: along x, then up z
    let mesh = floor(&[(0, 0), (1, 0), (2, 0), (2, 1), (2, 2)]);
    let w = way(&mesh, v(0.5, 0.0, 0.5), v(5.5, 0.0, 5.5));
    assert_eq!(w.points.first(), Some(&v(0.5, 0.0, 0.5)));
    assert_eq!(w.points.last(), Some(&v(5.5, 0.0, 5.5)));
    assert!(w.points.contains(&v(4.0, 0.0, 2.0)));
}

#[test]
fn an_island_is_walked_to_its_nearest_point() {
    let mesh = floor(&[(0, 0), (1, 0), (5, 0)]);
    let w = way(&mesh, v(0.5, 0.0, 1.0), v(11.0, 0.0, 1.0));
    assert_eq!(w.points.last(), Some(&v(4.0, 0.0, 1.0)));
}

#[test]
fn a_link_joins_islands_and_marks_its_start_once() {
    let mut mesh = floor(&[(0, 0), (1, 0), (5, 0)]);
    assert!(mesh.set_links(&[v(3.5, 0.5, 1.0)], &[v(10.5, 0.5, 1.0)], &[7], &[1.0]));
    assert_eq!(mesh.joined(), 1);
    let w = way(&mesh, v(0.5, 0.0, 1.0), v(11.5, 0.0, 1.0));
    let starts: Vec<_> = w.rides.iter().filter(|&&r| r == 7).collect();
    assert_eq!(starts.len(), 1);
    let at = w.rides.iter().position(|&r| r == 7).unwrap();
    assert_eq!(w.points[at], v(3.5, 0.0, 1.0));
    assert_eq!(w.points[at + 1], v(10.5, 0.0, 1.0));
    // one way only, and gone when the links are replaced
    let back = way(&mesh, v(11.5, 0.0, 1.0), v(0.5, 0.0, 1.0));
    assert_eq!(back.points.last(), Some(&v(10.0, 0.0, 1.0)));
    assert!(mesh.set_links(&[], &[], &[], &[]));
    let w = way(&mesh, v(0.5, 0.0, 1.0), v(11.5, 0.0, 1.0));
    assert_eq!(w.points.last(), Some(&v(4.0, 0.0, 1.0)));
}

#[test]
fn a_far_point_is_taken_to_the_nearest_polygon() {
    let mesh = floor(&[(0, 0), (1, 0), (2, 0)]);
    let on = mesh.nearest(v(40.0, 9.0, 1.0)).unwrap();
    assert_eq!((on.polygon, on.at), (2, v(6.0, 0.0, 1.0)));
    // on the shared edge the first polygon wins
    assert_eq!(mesh.nearest(v(2.0, 0.0, 1.0)).unwrap().polygon, 0);
}

#[test]
fn a_scratch_serves_any_mesh() {
    let (small, big) = (
        floor(&[(0, 0), (1, 0)]),
        floor(&[(0, 0), (1, 0), (2, 0), (3, 0)]),
    );
    let mut scratch = Scratch::default();
    let (from, to) = (v(0.5, 0.0, 1.0), v(7.5, 0.0, 1.0));
    for mesh in [&small, &big, &small, &big] {
        let kept = mesh.way(from, to, &mut scratch);
        assert_eq!(kept, mesh.way(from, to, &mut Scratch::default()));
    }
}

#[test]
fn bad_input_is_refused() {
    let square = [v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(1.0, 0.0, 1.0)];
    let make = |vertices: &[Vec3], polys: &[i32], offsets: &[i32]| {
        RouteMesh::new(vertices, polys, offsets, CELLS).err()
    };
    assert_eq!(make(&square, &[0, 1, 2], &[0, 3]), None);
    assert_eq!(make(&square, &[0, 1, 2], &[0, 2]), Some(Bad::Offsets));
    assert_eq!(make(&square, &[0, 1, 5], &[0, 3]), Some(Bad::Corner));
    assert_eq!(make(&[v(f32::NAN, 0.0, 0.0)], &[], &[0]), Some(Bad::Vertex));
}

/// A hall 20 by 10 of one polygon, a room 2 by 2 behind its far wall.
fn hall() -> RouteMesh {
    let vertices = [
        v(0.0, 0.0, 0.0),
        v(20.0, 0.0, 0.0),
        v(20.0, 0.0, 10.0),
        v(0.0, 0.0, 10.0),
        v(22.0, 0.0, 0.0),
        v(22.0, 0.0, 10.0),
    ];
    let polys = [0, 1, 2, 3, 1, 4, 5, 2];
    RouteMesh::new(&vertices, &polys, &[0, 4, 8], CELLS).unwrap()
}

fn side_way(sides: &Sides, side: i32, from: Vec3, to: Vec3) -> Way {
    sides.way(side, from, to, &mut Scratch::default()).unwrap()
}

/// The way ends on the point, give or take the rounding of its projection onto a cut polygon.
fn ends_at(way: &Way, at: Vec3) -> bool {
    way.points
        .last()
        .is_some_and(|&p| (p - at).length() < 0.0001)
}

/// How much of the way is inside the box, metres.
fn inside(way: &Way, (lo, hi): Hold) -> f32 {
    let mut found = 0.0;
    for pair in way.points.windows(2) {
        let step = (pair[1] - pair[0]).times(0.01);
        for i in 0..100 {
            let at = pair[0] + step.times(i as f32 + 0.5);
            let within = |v: f32, lo: f32, hi: f32| v > lo + 0.001 && v < hi - 0.001;
            if within(at.x, lo.x, hi.x) && within(at.z, lo.z, hi.z) {
                found += step.length();
            }
        }
    }
    found
}

const MIDDLE: Hold = (
    Vec3 {
        x: 8.0,
        y: -1.0,
        z: -1.0,
    },
    Vec3 {
        x: 12.0,
        y: 2.0,
        z: 7.0,
    },
);

#[test]
fn only_the_side_that_is_hurt_walks_around() {
    let mut sides = Sides::new(hall());
    let (from, to) = (v(2.0, 0.0, 2.0), v(21.0, 0.0, 2.0));
    let before = side_way(&sides, 2, from, to);
    assert!(sides.avoid(2, &[MIDDLE]).unwrap() > 0);
    let round = side_way(&sides, 2, from, to);
    assert_eq!(inside(&round, MIDDLE), 0.0, "{:?}", round.points);
    assert!(ends_at(&round, to), "{:?}", round.points);
    assert!(!round.short);
    assert!(round.points.len() > 2);
    let other = side_way(&sides, 3, from, to);
    assert_eq!(other, before);
    assert!(inside(&other, MIDDLE) > 3.9);
    // and nothing is kept off once it is taken back
    assert_eq!(sides.avoid(2, &[]), Ok(0));
    assert_eq!(side_way(&sides, 2, from, to), before);
}

#[test]
fn a_goal_in_the_hurt_is_stopped_short_of() {
    let mut sides = Sides::new(hall());
    sides.avoid(2, &[MIDDLE]).unwrap();
    let w = side_way(&sides, 2, v(2.0, 0.0, 2.0), v(9.0, 0.0, 2.0));
    assert!(w.short);
    assert_eq!(inside(&w, MIDDLE), 0.0);
    assert!((w.points.last().unwrap().x - 8.0).abs() < 0.001);
}

#[test]
fn a_body_in_the_hurt_leaves_it() {
    let mut sides = Sides::new(hall());
    sides.avoid(2, &[MIDDLE]).unwrap();
    let from = v(9.0, 0.0, 2.0);
    let w = side_way(&sides, 2, from, v(2.0, 0.0, 2.0));
    assert!(ends_at(&w, v(2.0, 0.0, 2.0)), "{:?}", w.points);
    assert!(!w.short);
    // even when it is sent somewhere else inside
    let w = side_way(&sides, 2, from, v(10.0, 0.0, 3.0));
    assert!(w.short);
    let last = *w.points.last().unwrap();
    assert!(
        last.x <= 8.001 || last.x >= 11.999 || last.z >= 6.999,
        "{last:?}"
    );
}

#[test]
fn a_wall_to_wall_hurt_is_not_crossed() {
    let mut sides = Sides::new(hall());
    let across = (v(8.0, -1.0, -1.0), v(12.0, 2.0, 11.0));
    sides.avoid(2, &[across]).unwrap();
    let w = side_way(&sides, 2, v(2.0, 0.0, 2.0), v(21.0, 0.0, 2.0));
    assert!(w.short);
    assert!(w.points.iter().all(|p| p.x <= 8.001));
}

#[test]
fn a_hurt_on_another_floor_holds_nothing() {
    let mut sides = Sides::new(hall());
    let above = (v(8.0, 3.0, -1.0), v(12.0, 5.0, 7.0));
    assert_eq!(sides.avoid(2, &[above]), Ok(0));
    assert!(!sides.avoids(2));
}

#[test]
fn a_ride_into_the_hurt_is_not_taken() {
    let mut sides = Sides::new(floor(&[(0, 0), (1, 0), (5, 0), (6, 0)]));
    let ride = |sides: &mut Sides| {
        sides.set_links(&[v(3.5, 0.0, 1.0)], &[v(10.5, 0.0, 1.0)], &[7], &[1.0])
    };
    assert!(ride(&mut sides));
    sides
        .avoid(2, &[(v(9.0, -1.0, -1.0), v(11.0, 1.0, 3.0))])
        .unwrap();
    let (from, to) = (v(0.5, 0.0, 1.0), v(13.5, 0.0, 1.0));
    for _ in 0..2 {
        let w = side_way(&sides, 2, from, to);
        assert!(w.short && !w.rides.contains(&7), "{w:?}");
        assert!(w.points.iter().all(|p| p.x <= 4.0));
        assert!(side_way(&sides, 3, from, to).rides.contains(&7));
        // links that land later are kept off as well
        assert!(ride(&mut sides));
    }
}

#[test]
fn overlapping_hurts_leave_the_ways_between() {
    // many boxes over a floor of many polygons: every goal the plain mesh reaches outside them is still reached
    let places: Vec<_> = (0..100).map(|i| (i % 10, i / 10)).collect();
    let mut sides = Sides::new(floor(&places));
    let holds = [
        (v(3.0, -1.0, 3.0), v(8.5, 1.0, 5.0)),
        (v(7.0, -1.0, 4.0), v(9.0, 1.0, 12.3)),
        (v(12.0, -1.0, 0.7), v(14.0, 1.0, 17.0)),
    ];
    sides.avoid(2, &holds).unwrap();
    let from = v(0.5, 0.0, 0.5);
    for i in 0..400 {
        let to = v((i % 20) as f32 + 0.55, 0.0, (i / 20) as f32 + 0.45);
        let held = |&(lo, hi): &Hold| to.x > lo.x && to.x < hi.x && to.z > lo.z && to.z < hi.z;
        let w = side_way(&sides, 2, from, to);
        assert_eq!(w.short, holds.iter().any(held), "{to:?}");
        for hold in holds {
            assert!(inside(&w, hold) < 0.01, "{to:?} {:?}", w.points);
        }
    }
}

#[test]
fn rides_join_the_parts_one_way_and_one_after_the_other() {
    let mut sides = Sides::new(floor(&[(0, 0), (1, 0), (5, 0), (9, 0)]));
    let at = |x: f32| v(x, 0.0, 1.0);
    assert!(sides.joined(at(0.5), at(3.5)));
    assert!(!sides.joined(at(0.5), at(11.0)));
    let (from, to) = ([at(3.5), at(11.5)], [at(10.5), at(18.5)]);
    assert!(sides.set_links(&from, &to, &[1, 2], &[1.0, 1.0]));
    assert!(sides.joined(at(0.5), at(11.0)));
    assert!(sides.joined(at(0.5), at(19.0)));
    assert!(!sides.joined(at(19.0), at(11.0)));
    assert!(sides.set_links(&[], &[], &[], &[]));
    assert!(!sides.joined(at(0.5), at(11.0)));
}

#[test]
fn a_far_goal_that_can_be_walked_to_is_reached() {
    let places: Vec<_> = (0..5000).map(|x| (x, 0)).collect();
    let mesh = floor(&places);
    let (from, to) = (v(1.0, 0.0, 1.0), v(9999.0, 0.0, 1.0));
    assert!(way(&mesh, from, to).short);
    let w = side_way(&Sides::new(mesh), 0, from, to);
    assert!(!w.short);
    assert!(ends_at(&w, to), "{:?}", w.points.last());
}
