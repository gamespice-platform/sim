//! The engine's capsule rest contact and overlap over boxes, hulls and trimeshes: hand-worked
//! contacts on a face and on an edge, the rest margin, and the overlap boundary.

use gs_sim_trace::gjk::{F3, GShape, Geom, Xf};
use gs_sim_trace::mirror::Mirror;
use gs_sim_trace::sat::{Capsule, Rest, solve};

const MARGIN: f32 = 0.0001;

fn shape(geom: Geom) -> GShape {
    GShape::new(geom, Xf::IDENTITY, 1, 0, [0, 0])
}

fn unit_box() -> GShape {
    shape(Geom::Box([1.0; 3]))
}

fn unit_hull() -> GShape {
    let verts = (0..8)
        .map(|k| [0, 1, 2].map(|a| if k >> a & 1 == 0 { -1.0 } else { 1.0 }))
        .collect();
    shape(Geom::hull(verts).unwrap())
}

fn floor() -> GShape {
    let (a, b, c, d) = (
        [-5.0, 0.0, -5.0],
        [5.0, 0.0, -5.0],
        [5.0, 0.0, 5.0],
        [-5.0, 0.0, 5.0],
    );
    // `Plane(v0, v1, v2)` faces up: the engine skips a capsule behind a face.
    shape(Geom::faces(vec![a, b, c, a, c, d]).unwrap())
}

fn capsule(at: F3) -> Capsule {
    Capsule {
        at,
        radius: 0.5,
        height: 2.0,
    }
}

fn rest(q: &Capsule, s: &GShape) -> Rest {
    let mut r = Rest::default();
    r.feed(q, s, MARGIN, 7);
    r
}

fn near(a: F3, b: F3, tol: f32) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= tol)
}

#[test]
fn capsule_resting_on_a_box_face_touches_the_top_under_its_centre() {
    let r = rest(&capsule([0.2, 1.99, -0.3]), &unit_box());
    assert_eq!(r.shape, Some(7));
    assert!(near(r.point, [0.2, 1.0, -0.3], 1e-5), "{:?}", r.point);
    assert!(near(r.normal, [0.0, 1.0, 0.0], 1e-6), "{:?}", r.normal);
    // 1 cm deep, plus the rest margin on the capsule.
    assert!((r.len - (0.01 + MARGIN)).abs() < 1e-5, "{}", r.len);
}

#[test]
fn a_hull_cube_rests_like_the_box() {
    let q = capsule([0.2, 1.99, -0.3]);
    let (b, h) = (rest(&q, &unit_box()), rest(&q, &unit_hull()));
    assert!(near(b.point, h.point, 1e-6), "{:?} {:?}", b.point, h.point);
    assert!(
        near(b.normal, h.normal, 1e-6),
        "{:?} {:?}",
        b.normal,
        h.normal
    );
    assert!((b.len - h.len).abs() < 1e-6);
}

#[test]
fn capsule_resting_on_a_trimesh_floor_touches_under_its_centre() {
    let r = rest(&capsule([1.5, 0.995, 2.0]), &floor());
    assert_eq!(r.shape, Some(7));
    assert!(near(r.point, [1.5, 0.0, 2.0], 1e-5), "{:?}", r.point);
    assert!(near(r.normal, [0.0, 1.0, 0.0], 1e-6), "{:?}", r.normal);
    assert!((r.len - (0.005 + MARGIN)).abs() < 1e-5, "{}", r.len);
}

#[test]
fn capsule_over_a_box_edge_rests_on_the_edge_along_the_diagonal() {
    // The bottom sphere's centre is at (1.25, 1.35): 0.43 from the edge at (1, 1).
    let r = rest(&capsule([1.25, 1.85, 0.0]), &unit_box());
    assert!(near(r.point, [1.0, 1.0, 0.0], 1e-5), "{:?}", r.point);
    let d = (0.25_f32 * 0.25 + 0.35 * 0.35).sqrt();
    assert!(
        near(r.normal, [0.25 / d, 0.35 / d, 0.0], 1e-5),
        "{:?}",
        r.normal
    );
    assert!((r.len - (0.5 - d + MARGIN)).abs() < 1e-5, "{}", r.len);
}

#[test]
fn the_rest_margin_reports_a_capsule_just_above_the_face() {
    let r = rest(&capsule([0.0, 2.00005, 0.0]), &unit_box());
    assert_eq!(r.shape, Some(7));
    assert!(r.len > 0.0 && r.len < MARGIN);
    let clear = rest(&capsule([0.0, 2.001, 0.0]), &unit_box());
    assert_eq!(clear.shape, None);
}

#[test]
fn overlap_has_no_margin() {
    for s in [unit_box(), unit_hull()] {
        assert!(solve(&capsule([0.0, 1.9999, 0.0]), &s, 0.0, None));
        assert!(!solve(&capsule([0.0, 2.0001, 0.0]), &s, 0.0, None));
    }
    assert!(solve(&capsule([0.0, 0.9999, 0.0]), &floor(), 0.0, None));
    assert!(!solve(&capsule([0.0, 1.0001, 0.0]), &floor(), 0.0, None));
    // Under the floor is behind every face.
    assert!(!solve(&capsule([0.0, -0.9999, 0.0]), &floor(), 0.0, None));
}

#[test]
fn mirror_rest_info_and_intersect_pick_the_shapes_on_the_mask() {
    let mut far = GShape::new(
        Geom::Box([1.0; 3]),
        Xf {
            origin: [10.0, 0.0, 0.0],
            ..Xf::IDENTITY
        },
        2,
        1,
        [0, 0],
    );
    far.layer = 2;
    let m = Mirror::with_shapes(Vec::new(), vec![unit_box(), far]);
    let (point, normal, i) = m.rest_info([0.0, 1.99, 0.0], 0.5, 2.0, 1).unwrap();
    assert_eq!(i, 0);
    assert!(near(point, [0.0, 1.0, 0.0], 1e-5));
    assert!(near(normal, [0.0, 1.0, 0.0], 1e-6));
    assert!(m.rest_info([0.0, 1.99, 0.0], 0.5, 2.0, 2).is_none());
    assert!(m.intersect([10.0, 1.9, 0.0], 0.5, 2.0, 2));
    assert!(!m.intersect([10.0, 1.9, 0.0], 0.5, 2.0, 1));
}
