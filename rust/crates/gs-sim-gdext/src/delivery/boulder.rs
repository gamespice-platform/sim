//! A boulder enters the world once, above the cliff when the road
//! has one on that side. Its life and bounds belong to the world tick.
use crate::any_dict::AnySet as _;
use super::game::{dict, int};
use super::tick::GSSimDeliveryTick;
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{
    CollisionShape3D, MeshInstance3D, RigidBody3D, SphereMesh, SphereShape3D, StandardMaterial3D,
};
use godot::prelude::*;
type Obj = Gd<Object>;

static GAME: Stock = Stock::new("dd_game.gd", &["_drop_boulder"]);
static ROAD: Stock = Stock::new(
    "dd_route_base.gd",
    &["segment_at", "width_at", "lowest_point"],
);

pub(super) fn drop(game: &mut Obj, route: &Variant, road: &mut Obj, site: &Variant, lead: f64) {
    if !GAME.extends(game) || GAME.own(game) != 0 {
        game.call("_drop_boulder", vslice![*route, *road, *site, lead]);
        return;
    }
    let Ok(site) = site.try_to::<VarDictionary>() else {
        return;
    };
    let Some(config) = obj(game, "config") else {
        return;
    };
    let Some(mut tree) = game.clone().try_cast::<Node3D>().ok() else {
        return;
    };
    let d = float(&site.at("d"));
    let side = float(&site.at("side"));
    let i = super::trip::index(road, d);
    let points = road.get("points").to::<PackedVector3Array>();
    let yaws = road.get("yaws").to::<PackedFloat32Array>();
    let (Some(point), Some(yaw)) = (points.as_slice().get(i), yaws.as_slice().get(i)) else {
        return;
    };
    let across = Vector3::new(yaw.cos(), 0., -yaw.sin()) * (-side as f32);
    let own = ROAD.own(road);
    let segment = if !ROAD.extends(road) || own & 1 != 0 {
        road.call("segment_at", vslice![d]).to::<VarDictionary>()
    } else {
        let segments = road.get("segment_of").to::<PackedInt32Array>();
        let Some(index) = segments.as_slice().get(i) else {
            return;
        };
        let Some(row) = dict(road, "doc")
            .get("segments")
            .and_then(|v| v.try_to::<AnyArray>().ok())
            .and_then(|rows| rows.get(*index as usize))
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            return;
        };
        row
    };
    let width = if own & 2 != 0 {
        float(&road.call("width_at", vslice![d]))
    } else {
        float(&segment.at("width"))
    };
    let wall = segment.at("wall").stringify().to_string();
    let cliff = wall == "both" || (wall == "left" && side < 0.) || (wall == "right" && side > 0.);
    let radius = num(&config, "boulder_radius") as f32;
    let up = if cliff { 17. + radius } else { 7. };
    let origin = road.get("position").to::<Vector3>();
    let at = *point + origin - across * (width as f32 * 0.5 + 2.) + Vector3::UP * up;
    let mut body = RigidBody3D::new_alloc();
    body.set_name("Boulder");
    body.set_mass(num(&config, "boulder_mass") as f32);
    body.set_use_continuous_collision_detection(true);
    let mut shape = SphereShape3D::new_gd();
    shape.set_radius(radius);
    let mut collider = CollisionShape3D::new_alloc();
    collider.set_shape(&shape);
    body.add_child(&collider);
    if game.get("draws").booleanize() {
        let mut mesh = MeshInstance3D::new_alloc();
        let mut sphere = SphereMesh::new_gd();
        sphere.set_radius(radius);
        sphere.set_height(radius * 2.);
        sphere.set_radial_segments(10);
        sphere.set_rings(6);
        mesh.set_mesh(&sphere);
        let mut material = StandardMaterial3D::new_gd();
        material.set_albedo(Color::from_rgb(0.45, 0.4, 0.36));
        mesh.set_material_override(&material);
        body.add_child(&mesh);
    }
    tree.add_child(&body);
    body.set_global_position(at);
    let speed = num(&config, "boulder_speed") * (2.5 / lead.max(0.5)).clamp(0.6, 1.4);
    body.set_linear_velocity(across * speed as f32);
    let lowest = if own & 4 != 0 {
        float(&road.call("lowest_point", &[]))
    } else {
        num(road, "_lowest_y")
    };
    let floor = f64::from(origin.y) + lowest - 80.;
    dict(game, "boulders").set(
        &body.to_variant(),
        &vdict! {"route"=>route,"born"=>num(game,"_now"),"floor"=>floor}.to_variant(),
    );
    game.emit_signal("boulder_made", vslice![body]);
    for driver in dict(game, "drivers")
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
    {
        if obj(&driver, "truck").is_none() {
            continue;
        }
        if let Some(mut trip) = obj(&driver, "trip")
            && trip.get("route_id") == *route
            && (num(&trip, "distance") - d).abs() < 90.
        {
            let count = int(&trip, "boulders") + 1;
            trip.set("boulders", &count.to_variant());
            let index = site.get("index").map_or(0, |v| v.to::<i64>());
            let key = GString::from(&format!("rock|{index}"));
            let mut met = trip.get("met").to::<VarDictionary>();
            if !met.contains_key(&key) {
                met.set(&key, true);
                let chaos = num(&trip, "chaos_units") + num(&config, "boulder_chaos");
                trip.set("chaos_units", &chaos.to_variant());
            }
        }
    }
    game.emit_signal("boulder_dropped", vslice![*route, at]);
}

#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn drop_boulder(
        mut game: Obj,
        route: StringName,
        mut road: Obj,
        site: VarDictionary,
        lead: f64,
    ) {
        let _entered = crate::stock::entered(&game, "_drop_boulder");
        drop(
            &mut game,
            &route.to_variant(),
            &mut road,
            &site.to_variant(),
            lead,
        );
    }
}
