use super::map::*;

/// Four clusters along x, one metre each, areas 0 0 1 1, one portal (key 9) between the areas.
fn vis() -> MapVis {
    let mut v = MapVis::default();
    assert!(v.load(MapData {
        planes: vec![1., 0., 0., 1., 1., 0., 0., 2., 1., 0., 0., 3.],
        nodes: vec![1, 2, 1, 0, -2, -1, 2, -4, -3],
        leaf_cluster: vec![0, 1, 2, 3],
        cluster_area: vec![0, 0, 1, 1],
        pvs_offsets: vec![0, 1, 2, -1],
        pvs: vec![0b0111, 0b1111, 0b1110],
        head: 0,
        portals: vec![[9, 0, 1]],
    }));
    let bounds: Vec<Box3> = (0..5)
        .map(|i| Box3 {
            at: [i as f32, 0., 0.],
            size: [1.; 3],
        })
        .collect();
    assert!(v.set_items(&[1, 2, 3, 4, 5], &[0, 1, 2, 3, -1], &bounds));
    v
}

fn states(v: &mut MapVis, shadows: Shadows, lights: &[Light]) -> Vec<(usize, State)> {
    let mut out = Vec::new();
    v.resolve(shadows, lights, |i, s| out.push((i, s)));
    out
}

#[test]
fn a_box_finds_its_clusters_in_order() {
    let mut v = vis();
    let b = Box3 {
        at: [0.5, 0., 0.],
        size: [2., 1., 1.],
    };
    assert_eq!(v.clusters_in_box(b), [0, 1, 2]);
}

#[test]
fn only_changed_items_are_told() {
    let mut v = vis();
    assert_eq!(v.look([0.5, 0., 0.], 0.1, false), Look::Moved);
    assert_eq!(states(&mut v, Shadows::None, &[]), [(3, State::Hidden)]);
    assert_eq!(v.look([0.4, 0., 0.], 0.1, false), Look::Same);
    assert_eq!(v.look([1.5, 0., 0.], 0.1, false), Look::Moved);
    assert_eq!(states(&mut v, Shadows::None, &[]), [(3, State::Shown)]);
}

#[test]
fn a_row_past_the_data_sees_everything() {
    let mut v = vis();
    v.look([3.5, 0., 0.], 0.1, false);
    assert!((0..4).all(|c| v.sees(c)));
    assert!(!v.sees(-1) && !v.sees(99));
}

#[test]
fn a_closed_portal_hides_the_far_area() {
    let mut v = vis();
    v.set_portal_open(9, false);
    v.look([1.5, 0., 0.], 0.1, true);
    assert_eq!(
        states(&mut v, Shadows::None, &[]),
        [(2, State::Hidden), (3, State::Hidden)]
    );
    v.set_portal_open(9, true);
    assert_eq!(v.look([1.5, 0., 0.], 0.1, true), Look::Moved);
    assert_eq!(states(&mut v, Shadows::None, &[]).len(), 2);
}

#[test]
fn a_hidden_item_casts_only_where_a_light_reaches() {
    let lamp = |x: f32, reach: f32| Light {
        at: [x, 0.5, 0.5],
        reach,
        sun: None,
    };
    let sun = |dx: f32| Light {
        at: [0.5, 0.5, 0.5],
        reach: 100.,
        sun: Some([dx, 0., 0.]),
    };
    for (lights, want) in [
        (vec![lamp(3.5, 3.)], State::Casting),
        (vec![lamp(0.5, 0.2)], State::Hidden),
        (vec![lamp(90., 3.)], State::Hidden),
        (vec![sun(-1.)], State::Casting),
    ] {
        let mut v = vis();
        v.look([0.5, 0., 0.], 0.1, false);
        assert_eq!(
            states(&mut v, Shadows::Reaching, &lights),
            [(3, want)],
            "{lights:?}"
        );
    }
    let mut v = vis();
    v.look([0.5, 0., 0.], 0.1, false);
    assert_eq!(states(&mut v, Shadows::All, &[]), [(3, State::Casting)]);
}

#[test]
fn broken_arrays_are_refused() {
    let mut v = MapVis::default();
    assert!(!v.load(MapData::default()));
    assert!(!v.load(MapData {
        planes: vec![1., 0., 0., 1.],
        nodes: vec![0, 5, -1],
        ..MapData::default()
    }));
    let mut v = vis();
    assert!(!v.set_items(&[9], &[0], &[Box3::default()]));
}
