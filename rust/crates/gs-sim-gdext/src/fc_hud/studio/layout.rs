use super::*;
pub(super) fn column(view: &mut Obj, size: Vector2) -> Rect2 {
    if STUDIO.own(view) & 512 != 0 {
        return view.call("_column_rect", &[]).to();
    }
    let u = size.y / 900.;
    Rect2::new(
        Vector2::new(size.x - 548. * u, 112. * u),
        Vector2::new(500. * u, size.y * 0.69 - 112. * u),
    )
}
pub(super) fn row_rect(view: &mut Obj, index: usize) -> Rect2 {
    if STUDIO.own(view) & 1024 != 0 {
        return view.call("_row_rect", vslice![index as i64]).to();
    }
    let size = view.clone().cast::<Control>().get_size();
    let u = size.y / 900.;
    let col = column(view, size);
    Rect2::new(
        col.position + Vector2::new(0., (74. + index as f32 * 60.) * u),
        Vector2::new(col.size.x, 52. * u),
    )
}
fn camera(view: &mut Obj, cam: &mut Gd<Camera3D>, size: Vector2, bounds: Aabb) {
    if STUDIO.own(view) & 32 != 0 {
        view.call("_place_camera", &[]);
        return;
    }
    let length = bounds.size.x.max(bounds.size.y * 1.6).max(0.05);
    let slope = (cam.get_fov().to_radians() * 0.5).tan();
    let half = slope * size.x / size.y.max(1.);
    let distance =
        length * 0.5 / (half * 0.4) * num(view, "_zoom") as f32 * num(view, "_fit") as f32;
    let basis = Basis::from_euler(
        EulerOrder::YXZ,
        Vector3::new(num(view, "_pitch") as f32, num(view, "_yaw") as f32, 0.),
    );
    let bob = Vector3::UP * (num(view, "_time") as f32 * 0.9).sin() * length * 0.004;
    let at = view.get("_focus").to::<Vector3>() + bob + basis * Vector3::BACK * distance;
    cam.set_transform(Transform3D::new(basis, at));
    cam.set_h_offset(distance * half * 0.26);
    cam.set_v_offset(-distance * slope * 0.06 + num(view, "_lift") as f32);
}
fn project(view: &mut Obj, cam: &Gd<Camera3D>, scale: Vector2, p: Vector3) -> Vector2 {
    if STUDIO.own(view) & 256 != 0 {
        return view.call("_project", vslice![p]).to();
    }
    if !cam.is_inside_tree() || cam.is_position_behind(p) {
        return Vector2::new(-1000., -1000.);
    }
    cam.unproject_position(p) * scale
}
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn fit(
    view: &mut Obj,
    cam: &Gd<Camera3D>,
    size: Vector2,
    blend: f64,
    top: f32,
    bottom: f32,
    chip: Vector2,
    upper: bool,
    lower: bool,
) {
    if STUDIO.own(view) & 128 != 0 {
        view.call("_fit_rows", vslice![blend, top, bottom, chip, upper, lower]);
        return;
    }
    let u = size.y / 900.;
    let low = if upper { 192. * u + chip.y } else { 96. * u };
    let high = size.y * 0.62 - if lower { chip.y + 56. * u } else { 0. };
    let span = bottom - top;
    let room = high - low;
    if span <= 1. || room <= 1. {
        return;
    }
    let current = num(view, "_fit");
    let target = (current * (span / room) as f64).max(1.);
    view.set("_fit", &(current + (target - current) * blend).to_variant());
    let middle = (top + bottom) * 0.5;
    let desired = if span < room {
        middle.max(low + span * 0.5).min(high - span * 0.5)
    } else {
        (low + high) * 0.5
    };
    let dist = cam.get_position().distance_to(view.get("_focus").to());
    let per_px = 2. * dist * (cam.get_fov().to_radians() * 0.5).tan() / size.y.max(1.);
    let lift =
        (num(view, "_lift") + (desired - middle) as f64 * per_px as f64 * blend).to_variant();
    view.set("_lift", &lift);
}
pub(super) fn place(view: &mut Obj, size: Vector2, k: f64) {
    let Some(mut cam) = obj(view, "_camera").and_then(|n| n.try_cast::<Camera3D>().ok()) else {
        return;
    };
    let bounds = view.get("_box").to::<Aabb>();
    camera(view, &mut cam, size, bounds);
    if STUDIO.own(view) & 64 != 0 {
        view.call("_layout", vslice![k]);
        return;
    }
    let Some(pivot) = obj(view, "_pivot").and_then(|n| n.try_cast::<Node3D>().ok()) else {
        return;
    };
    let Some(port) = obj(view, "_port") else {
        return;
    };
    let dimensions = port.get("size").to::<Vector2i>();
    let scale = size / Vector2::new(dimensions.x.max(1) as f32, dimensions.y.max(1) as f32);
    let frame = pivot.get_global_transform();
    let (mut top, mut bottom) = (f32::INFINITY, f32::NEG_INFINITY);
    for corner in bounds.corners() {
        let y = project(view, &cam, scale, frame * corner).y;
        top = top.min(y);
        bottom = bottom.max(y);
    }
    let u = size.y / 900.;
    let chip = Vector2::new(184., 52.) * u;
    let right = column(view, size).position.x - 24. * u - chip.x;
    let mut sockets = view.get("_sockets").to::<VarDictionary>();
    let mut chips = view.get("_chips").to::<VarDictionary>();
    let mut lanes = [
        view.get("_lane_top").to::<VarArray>(),
        view.get("_lane_low").to::<VarArray>(),
    ];
    for lane in &mut lanes {
        lane.clear();
    }
    sockets.clear();
    let mounts = mounts(view);
    for mount in mounts.iter_shared() {
        let Some(node) = socket(view, &mount) else {
            continue;
        };
        let pos = project(view, &cam, scale, node.get_global_position());
        sockets.set(&mount, pos);
        let upper = matches!(
            mount.to_string().as_str(),
            "optic" | "muzzle" | "side" | "warhead"
        );
        lanes[usize::from(!upper)].push(&mount.to_variant());
    }
    fit(
        view,
        &cam,
        size,
        k,
        top,
        bottom,
        chip,
        !lanes[0].is_empty(),
        !lanes[1].is_empty(),
    );
    let mut placed = view.get("_placed").to::<Array<f64>>();
    for (i, lane) in lanes.iter_mut().enumerate() {
        lane.sort_unstable_by(|a, b| {
            sockets
                .at(a)
                .to::<Vector2>()
                .x
                .total_cmp(&sockets.at(b).to::<Vector2>().x)
        });
        let y = if i == 0 {
            (top - 64. * u - chip.y).clamp(128. * u, size.y * 0.42)
        } else {
            (bottom + 56. * u).clamp(size.y * 0.36, size.y * 0.62 - chip.y)
        };
        let mut x = 40. * u;
        placed.clear();
        for m in lane.iter_shared() {
            let left = (sockets.at(&m).to::<Vector2>().x - chip.x * 0.5)
                .max(x)
                .min(right);
            placed.push(left as f64);
            x = left + chip.x + 14. * u;
        }
        let mut limit = right;
        for j in (0..lane.len()).rev() {
            let left = (placed.at(j) as f32).min(limit);
            placed.set(j, left as f64);
            limit = left - chip.x - 14. * u;
            let m = lane.at(j);
            let point = Vector2::new(left, y);
            let pos = chips
                .get(&m)
                .map_or(point, |v| v.to::<Rect2>().position.lerp(point, k as f32));
            chips.set(&m, Rect2::new(pos, chip));
        }
    }
    for m in chips.keys_array().iter_shared() {
        if !sockets.contains_key(&m) {
            chips.remove(&m);
        }
    }
    let mut x = 40. * u;
    for m in mounts.iter_shared() {
        if !chips.contains_key(&m) {
            chips.set(&m, Rect2::new(Vector2::new(x, 128. * u), chip));
            x += chip.x + 14. * u;
        }
    }
}
