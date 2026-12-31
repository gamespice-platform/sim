//! Validate an incoming walker pose on the authority, then move the mirror.
use super::{Obj, Stock, dict, num, obj};
use godot::classes::Node3D;
use godot::prelude::*;
static GAME: Stock = Stock::new(
    "dd_game.gd",
    &["walk", "walkable", "_put_on_foot", "spawn_transform"],
);
static LOT: Stock = Stock::new("dd_lot.gd", &["contains"]);
static LAND: Stock = Stock::new("dd_land.gd", &["height_at", "on_land"]);
static GATE: Stock = Stock::new("dd_gate.gd", &["beyond"]);
fn local(node: &Obj, at: Vector3) -> Vector3 {
    node.clone().cast::<Node3D>().to_local(at)
}
fn height(land: &Obj, at: Vector3) -> f64 {
    let nx = land.get("nx").to::<i64>();
    let nz = land.get("nz").to::<i64>();
    let cell = num(land, "cell");
    if nx < 2 || nz < 2 || cell <= 0.0 {
        return -66.;
    }
    let origin = land.get("origin").to::<Vector2>();
    let x = f64::from(at.x - origin.x) / cell;
    let z = f64::from(at.z - origin.y) / cell;
    if x < 0. || z < 0. || x > (nx - 1) as f64 || z > (nz - 1) as f64 {
        return -66.;
    }
    let x = x.min((nx - 1) as f64 - 0.0001);
    let z = z.min((nz - 1) as f64 - 0.0001);
    let (gx, gz) = (x as usize, z as usize);
    let (tx, tz) = (x - gx as f64, z - gz as f64);
    let heights = land.get("heights").to::<PackedFloat32Array>();
    let rows = heights.as_slice();
    let stride = nx as usize;
    let i = gz * stride + gx;
    if i + stride + 1 >= rows.len() {
        return -66.;
    }
    let (a, b, c, d) = (
        rows[i] as f64,
        rows[i + 1] as f64,
        rows[i + stride + 1] as f64,
        rows[i + stride] as f64,
    );
    if tx >= tz {
        a + (b - a) * tx + (c - b) * tz
    } else {
        a + (c - d) * tx + (d - a) * tz
    }
}
pub(super) fn walkable(game: &mut Obj, at: Vector3) -> bool {
    if GAME.own(game) & 2 != 0 {
        return game.call("walkable", vslice![at]).booleanize();
    }
    if at.y < -12. || at.y > 80. {
        return false;
    }
    if let Some(mut lot) = obj(game, "lot") {
        let inside = if LOT.own(&lot) != 0 {
            lot.call("contains", vslice![at, 1.0]).booleanize()
        } else {
            let p = local(&lot, at);
            p.x.abs() <= 111. && p.z.abs() <= 76.
        };
        if inside {
            return at.y > -3. && at.y < 40.;
        }
    }
    let Some(mut land) = obj(game, "land") else {
        return false;
    };
    let on_land = if LAND.own(&land) != 0 {
        land.call("on_land", vslice![at]).booleanize()
    } else {
        let y = height(&land, at);
        y > -36. && f64::from(at.y) > y - 2.5
    };
    if !on_land {
        return false;
    }
    for value in dict(game, "gates").values_array().iter_shared() {
        let Ok(mut gate) = value.try_to::<Obj>() else {
            continue;
        };
        let beyond = if GATE.own(&gate) != 0 {
            gate.call("beyond", vslice![at]).booleanize()
        } else {
            let p = local(&gate, at);
            p.z < -0.5 && p.x.abs() <= 160.
        };
        if beyond {
            return false;
        }
    }
    true
}
fn move_to(driver: &mut Obj, at: Vector3, yaw: f64) {
    driver.set("walk_at", &at.to_variant());
    driver.set("walk_yaw", &yaw.to_variant());
    if let Some(mut walker) = obj(driver, "walker").and_then(|v| v.try_cast::<Node3D>().ok()) {
        walker.set_global_position(at);
        walker.set_rotation(Vector3::new(0., yaw as f32, 0.));
    }
}
pub(super) fn place(game: &mut Obj, driver: &mut Obj, at: Transform3D) {
    if GAME.own(game) & 4 != 0 {
        game.call("_put_on_foot", vslice![*driver, at]);
        return;
    }
    driver.set("on_foot", &true.to_variant());
    move_to(driver, at.origin, at.basis.get_euler().y as f64);
    game.emit_signal("walker_placed", vslice![driver.get("key")]);
}
pub(crate) fn walk_player(game: &mut Obj, key: &StringName, at: Vector3, yaw: f64) -> bool {
    if GAME.own(game) & 1 != 0 {
        return game.call("walk", vslice![*key, at, yaw]).booleanize();
    }
    let Some(mut driver) = dict(game, "drivers")
        .get(key)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return false;
    };
    if !driver.get("on_foot").booleanize()
        || obj(&driver, "walker").is_none()
        || !at.is_finite()
        || !yaw.is_finite()
    {
        return false;
    }
    if at.y < -12. {
        let spawn = game
            .call("spawn_transform", vslice![driver])
            .to::<Transform3D>();
        place(game, &mut driver, spawn);
        return false;
    }
    let before = driver.get("walk_at").to::<Vector3>();
    let step = at - before;
    if Vector2::new(step.x, step.z).length() > 4. || step.y.abs() > 8. || !walkable(game, at) {
        let now = num(game, "_now");
        if now - num(&driver, "corrected_at") >= 0.5 {
            driver.set("corrected_at", &now.to_variant());
            let basis = Basis::from_axis_angle(Vector3::UP, num(&driver, "walk_yaw") as f32);
            place(game, &mut driver, Transform3D::new(basis, before));
        }
        return false;
    }
    let pi = std::f64::consts::PI;
    move_to(&mut driver, at, (yaw + pi).rem_euclid(2. * pi) - pi);
    true
}
