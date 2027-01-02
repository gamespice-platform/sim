//! The street grid belongs to the arena. Its invalidation on a rebuild or clearance change
//! also invalidates the paired native path search.
use super::GSSimBusPilot;
use crate::{
    bus_roads::{GSSimBusLookout, GSSimBusRoads, GSSimBusStreets},
    game_frame::{num, obj},
    stock::Stock,
};
use godot::classes::{
    AStarGrid2D, Node3D,
    a_star_grid_2d::{DiagonalMode, Heuristic},
};
use godot::prelude::*;
type Obj = Gd<Object>;

static ARENA: Stock = Stock::new(
    "bfh_arena.gd",
    &["street_route", "_has_roads", "_build_roads", "ramp_foot"],
);
static GAME: Stock = Stock::new(
    "bfh_game.gd",
    &[
        "_setup_lookout",
        "runners",
        "_players_on",
        "_nearest_runner",
        "_autopilot",
    ],
);

pub(super) fn setup(game: &mut Obj, pilot: &Gd<GSSimBusPilot>) {
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        game.call("_setup_lookout", &[]);
        return;
    }
    let own = GAME.own(game);
    let chase = own & 6 != 0;
    game.set("_lookout_asked", &true.to_variant());
    game.set("_own_chase", &chase.to_variant());
    let lookout = GSSimBusLookout::new_gd();
    game.set("_lookout", &lookout.to_variant());
    let mut pilot = pilot.clone();
    let mut pilot = pilot.bind_mut();
    pilot.set_own_choices(chase, own & 8 != 0);
    pilot.set_own_bots(own & 16 != 0);
    pilot.set_game(None, Some(lookout), 2, 2, game.get("_new_bus_command").to());
}

fn foot(arena: &mut Obj, radius: f64) -> Vector3 {
    if ARENA.own(arena) & 8 != 0 {
        return arena.call("ramp_foot", &[]).to();
    }
    let z = 14.0 - radius + 26.0 * 18.0f64.to_radians().cos() - 0.3;
    Vector3::new(0., 0.5, z as f32)
}

pub(super) fn roads(arena: &mut Obj) -> Option<Gd<GSSimBusRoads>> {
    if !ARENA.extends(arena) || ARENA.own(arena) & 6 != 0 {
        if !arena.call("_has_roads", &[]).booleanize() {
            return None;
        }
        return arena.get("_roads").try_to().ok();
    }
    stock_roads(arena)
}

fn stock_roads(arena: &mut Obj) -> Option<Gd<GSSimBusRoads>> {
    let radius = num(arena, "radius");
    let obstacles = arena.get("_obstacles").to::<PackedVector3Array>();
    let ramp = obj(arena, "_ramp").and_then(|n| n.try_cast::<Node3D>().ok());
    let has_ramp = ramp.is_some();
    let mut roads = arena.get("_roads").try_to::<Gd<GSSimBusRoads>>().ok();
    if let Some(roads) = roads.as_ref()
        && arena.get("_roads_count").to::<i64>() == obstacles.len() as i64
        && arena.get("_roads_ramp").booleanize() == has_ramp
        && num(arena, "_roads_radius") == radius
    {
        return Some(roads.clone());
    }
    let mut roads = roads.take().unwrap_or_else(GSSimBusRoads::new_gd);
    let deck = 14.0 - radius;
    let at = foot(arena, radius);
    let mut boxes = Vec::with_capacity(8);
    if has_ramp {
        boxes.extend([-2.5, 2.5, deck, f64::from(at.z)]);
    }
    boxes.extend([-11., 11., -radius, deck]);
    let (up, on) = ramp.map_or((Vector3::UP, Vector3::ZERO), |n| {
        let pose = n.get_transform();
        let up = pose.basis.orthonormalized().col_b();
        (up, pose.origin + up * 0.4)
    });
    roads.bind_mut().set_bowl(
        obstacles.clone(),
        arena.get("_obstacle_radii").to(),
        radius,
        PackedFloat64Array::from(boxes),
    );
    roads.bind_mut().set_ramp(has_ramp, up, on, at, radius);
    arena.set("_roads", &roads.to_variant());
    arena.set("_roads_asked", &true.to_variant());
    arena.set("_roads_count", &(obstacles.len() as i64).to_variant());
    arena.set("_roads_ramp", &has_ramp.to_variant());
    arena.set("_roads_radius", &radius.to_variant());
    Some(roads)
}

pub(super) fn street(arena: &mut Obj, from: Vector3, to: Vector3) -> Option<PackedVector3Array> {
    if !ARENA.extends(arena) || ARENA.own(arena) & 1 != 0 {
        return None;
    }
    Some(plan(arena, from, to))
}

fn plan(arena: &mut Obj, from: Vector3, to: Vector3) -> PackedVector3Array {
    let cached = arena
        .get("_route")
        .try_to::<Gd<GSSimBusStreets>>()
        .ok()
        .zip(arena.get("_route_grid").try_to::<Gd<AStarGrid2D>>().ok());
    let (streets, grid) = cached.unwrap_or_else(|| {
        let radius = num(arena, "radius");
        let deck = 14. - radius as f32;
        let at = foot(arena, radius);
        let slabs = Array::from(
            &[
                Rect2::new(Vector2::new(-2.5, deck), Vector2::new(5., at.z - deck)),
                Rect2::new(Vector2::new(-11., -radius as f32), Vector2::new(22., 14.)),
            ][..],
        );
        let mut grid = AStarGrid2D::new_gd();
        let size = (radius * 2.0 / 0.8).ceil() as i32 + 1;
        grid.set_region(Rect2i::new(Vector2i::ZERO, Vector2i::new(size, size)));
        grid.set_cell_size(Vector2::new(0.8, 0.8));
        grid.set_diagonal_mode(DiagonalMode::ONLY_IF_NO_OBSTACLES);
        grid.set_default_compute_heuristic(Heuristic::OCTILE);
        grid.set_default_estimate_heuristic(Heuristic::OCTILE);
        grid.update();
        let mut streets = GSSimBusStreets::new_gd();
        let runs = streets.bind_mut().lay(
            radius,
            arena.get("_obstacles").to(),
            arena.get("_obstacle_radii").to(),
            slabs,
            num(arena, "_route_clearance"),
            0.8,
            VarDictionary::new(),
        );
        for run in runs.as_slice().as_chunks::<3>().0 {
            grid.fill_solid_region(Rect2i::new(
                Vector2i::new(run[0], run[1]),
                Vector2i::new(1, run[2]),
            ));
        }
        arena.set("_route", &streets.to_variant());
        arena.set("_route_grid", &grid.to_variant());
        (streets, grid)
    });
    let ends = streets.bind().ends(from, to, 8);
    let &[ax, az, bx, bz] = ends.as_slice() else {
        return PackedVector3Array::new();
    };
    let path = grid.get_id_path(Vector2i::new(ax, az), Vector2i::new(bx, bz));
    streets.bind().pull(from, to, path)
}

#[godot_api(secondary)]
impl GSSimBusPilot {
    #[func]
    fn prepare_roads(&self, mut arena: Obj) -> bool {
        stock_roads(&mut arena).is_some()
    }
    #[func]
    fn street(&self, mut arena: Obj, from: Vector3, to: Vector3) -> PackedVector3Array {
        plan(&mut arena, from, to)
    }
}
