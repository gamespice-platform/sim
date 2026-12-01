use super::*;

// A 4 x 4 pane, 0.1 thick, facing +z, centred on the origin.
fn pane() -> Pane {
    Pane {
        position: [-2.0, -2.0, -0.05],
        size: [4.0, 4.0, 0.1],
        normal: [0.0, 0.0, 1.0],
    }
}

fn body(at: [f32; 3], speed: [f32; 3]) -> Mover {
    Mover {
        position: at,
        speed,
        grow: 0.5 + 0.866,
        kind: KIND_BODY,
    }
}

fn walker(at: [f32; 3], speed: [f32; 3]) -> Mover {
    Mover {
        position: at,
        speed,
        grow: 0.0,
        kind: KIND_WALKER,
    }
}

#[test]
fn a_body_thrown_into_a_pane_strikes_it() {
    assert!(strikes(&pane(), &body([0.0, 0.0, 0.5], [0.0, 0.0, -10.0])));
}

#[test]
fn slow_or_along_does_not() {
    assert!(!strikes(&pane(), &body([0.0, 0.0, 0.5], [0.0, 0.0, -2.0])));
    assert!(!strikes(&pane(), &body([0.0, 0.0, 0.5], [10.0, 0.0, 0.0])));
    // Exactly the impact speed is not above it.
    assert!(!strikes(&pane(), &body([0.0, 0.0, 0.5], [0.0, 0.0, 6.0])));
}

#[test]
fn far_does_not() {
    assert!(!strikes(&pane(), &body([0.0, 0.0, 5.0], [0.0, 0.0, -10.0])));
}

#[test]
fn a_grown_face_counts() {
    let p = pane();
    // x high face grown by 1: -2 - 1 + (4 + 2) = 3.
    assert!(p.grown_has(1.0, [3.0, 0.0, 0.0]));
    assert!(!p.grown_has(1.0, [3.0001, 0.0, 0.0]));
}

#[test]
fn a_walker_hits_by_chest_or_feet() {
    // Running into a wall: feet 0.1 up, chest 0.9 up, both inside.
    assert!(strikes(&pane(), &walker([0.0, 0.0, 0.3], [0.0, 0.0, -8.0])));
    // Landing on a floor pane (normal up): the chest is above the box, the feet are in it.
    let floor = Pane {
        position: [-2.0, -0.05, -2.0],
        size: [4.0, 0.1, 4.0],
        normal: [0.0, 1.0, 0.0],
    };
    assert!(strikes(&floor, &walker([0.0, 0.0, 0.0], [0.0, -9.0, 0.0])));
    assert!(!strikes(&floor, &walker([0.0, 2.0, 0.0], [0.0, -9.0, 0.0])));
}

#[test]
fn sweep_is_pane_major_in_mover_order() {
    let other = Pane {
        position: [8.0, -2.0, -0.05],
        ..pane()
    };
    let movers = [
        body([10.0, 0.0, 0.5], [0.0, 0.0, -10.0]),
        walker([0.0, 0.0, 0.3], [0.0, 0.0, -8.0]),
        body([0.0, 0.0, 0.5], [0.0, 0.0, -10.0]),
    ];
    let mut out = vec![99];
    sweep(&[pane(), other], &movers, &mut out);
    assert_eq!(out, vec![0, 1, 0, 2, 1, 0]);
    sweep(&[pane()], &[], &mut out);
    assert!(out.is_empty());
}
