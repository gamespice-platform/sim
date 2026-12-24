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
