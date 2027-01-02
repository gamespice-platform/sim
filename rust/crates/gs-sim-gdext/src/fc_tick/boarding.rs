//! The game owns its seated roster and restores the player's previous protection on exit.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod wreck;
use crate::any_dict::Opt;
use crate::fc_tick::{fleet, who};
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use crate::vehicle_ride::{enter, exit, seat_name};
use godot::builtin::AnyArray;
use godot::classes::CollisionObject3D;
use godot::prelude::*;
type Obj = Gd<Object>;
static CARS: Stock = Stock::new(
    "fc_vehicles.gd",
    &[
        "toggle",
        "board",
        "_unseat",
        "_place",
        "next_seat",
        "honk",
        "in_reach",
        "hull_distance",
    ],
);
static PEOPLE: Stock = Stock::new("fc_vehicle_people.gd", &["spare"]);
static PADS: Stock = Stock::new("gs_vehicle_pads.gd", &["refusal", "_sides"]);
static RIDE: Stock = Stock::new("gs_vehicle_instance.gd", &["is_full", "is_seat_taken"]);
fn ride(owner: &Obj) -> Option<Obj> {
    obj(&obj(owner, "spawner")?, "ride")
}
fn allow(owner: &Obj, rider: &StringName, vehicle: &Obj) -> bool {
    let Some(mut pads) = obj(owner, "pads") else {
        return true;
    };
    if !PADS.extends(&pads) || PADS.own(&pads) != 0 {
        return pads
            .call("refusal", vslice![*rider, *vehicle])
            .stringify()
            .is_empty();
    }
    let team = vehicle
        .get("meta")
        .to::<VarDictionary>()
        .get(&StringName::from("team"))
        .map(|v| v.stringify())
        .unwrap_or_default();
    let sides = pads.get("teams_on").to::<Callable>();
    let team_of = pads.get("team_of").to::<Callable>();
    if !team.is_empty()
        && (!sides.is_valid() || sides.call(&[]).booleanize())
        && team_of.is_valid()
        && team_of.call(vslice![*rider]).stringify() != team
    {
        return false;
    }
    let check = pads.get("_next_check").to::<Callable>();
    !check.is_valid() || check.call(vslice![*rider, *vehicle]).stringify().is_empty()
}
fn colliders(player: &Obj, vehicle: &Obj, add: bool) {
    let Some(mut body) =
        obj(vehicle, "node").and_then(|n| n.try_cast::<godot::classes::PhysicsBody3D>().ok())
    else {
        return;
    };
    let nodes = player
        .clone()
        .call(
            "find_children",
            vslice!["*", "CollisionObject3D", true, false],
        )
        .to::<Array<Gd<Node>>>();
    for item in nodes
        .iter_shared()
        .filter_map(|n| n.try_cast::<CollisionObject3D>().ok())
    {
        if add {
            body.add_collision_exception_with(&item);
        } else {
            body.remove_collision_exception_with(&item);
        }
    }
}
pub(crate) fn board(owner: &mut Obj, player: &Obj, vehicle: &mut Obj, id: &StringName) -> bool {
    if !CARS.extends(owner) || CARS.own(owner) & 2 != 0 {
        return owner
            .call("board", vslice![*player, *vehicle, *id])
            .booleanize();
    }
    let number = whole(player, "player_id");
    let rider = StringName::from(&number.to_string());
    if !allow(owner, &rider, vehicle) {
        return false;
    }
    let Some(mut ride) = ride(owner) else {
        return false;
    };
    let Some(mut health) = obj(player, "health") else {
        return false;
    };
    let Some(taken) = enter(&mut ride, vehicle, &rider, id) else {
        return false;
    };
    let closed = obj(vehicle, "def").is_some_and(|def| crate::vehicle_match::closed(&def));
    let invulnerable = flag(&health, "invulnerable");
    let row = vdict! {
        "vehicle" => &vehicle.get("instance_id"),
        "seat" => &taken,
        "yaw" => 0.0,
        "pitch" => 0.0,
        "closed" => closed,
        "invulnerable" => invulnerable
    };
    owner.get("seated").to::<VarDictionary>().set(number, &row);
    colliders(player, vehicle, true);
    if closed {
        health.set("invulnerable", &true.to_variant());
    }
    if let Some(mut arsenal) = obj(player, "arsenal") {
        arsenal.set("disabled", &true.to_variant());
    }
    true
}
fn place(owner: &mut Obj, player: &mut Obj, at: Vector3) {
    if CARS.own(owner) & 8 != 0 {
        owner.call("_place", vslice![*player, at]);
        return;
    }
    if let Some(mut controller) = obj(player, "controller")
        && let Some(state) = obj(&controller, "state")
    {
        crate::map_warp::teleport(
            &mut controller,
            at,
            crate::fps_state::value::<f64>(&state, "yaw"),
            0.,
        );
    }
    player.set("position", &at.to_variant());
}
pub(crate) fn unseat(owner: &mut Obj, id: i64, at: Variant) {
    if !CARS.extends(owner) || CARS.own(owner) & 4 != 0 {
        owner.call("_unseat", vslice![id, at]);
        return;
    }
    let mut seated = owner.get("seated").to::<VarDictionary>();
    let Some(info) = seated
        .remove(id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let Some(mut game) = obj(owner, "game") else {
        return;
    };
    let Some(mut player) = who::player_of(&mut game, id) else {
        return;
    };
    let mut frozen = game.get("_round_frozen_ids").to::<Dictionary<i64, bool>>();
    if frozen.contains_key(id) {
        frozen.set(id, info.at("invulnerable").booleanize());
    } else {
        if info.at("closed").booleanize()
            && let Some(mut health) = obj(&player, "health")
        {
            health.set("invulnerable", &info.at("invulnerable"));
        }
        if let Some(mut arsenal) = obj(&player, "arsenal") {
            arsenal.set("disabled", &false.to_variant());
        }
    }
    if let Some(vehicle) = fleet::find(owner, &info.at("vehicle")) {
        colliders(&player, &vehicle, false);
    }
    if let Some(mut people) = obj(owner, "people") {
        if PEOPLE.own(&people) != 0 {
            people.call("spare", vslice![id]);
        } else if let Some(run) = obj(&people, "_run_over") {
            let mut safe = run.get("_safe").to::<VarDictionary>();
            let until = safe.get(id).map_or(0., |v| crate::game_frame::float(&v));
            safe.set(id, until.max(num(&run, "_now") + 1.));
        }
    }
    if let Ok(at) = at.try_to::<Vector3>() {
        place(owner, &mut player, at);
    }
}
fn nearest(owner: &mut Obj, player: &Obj) -> Option<Obj> {
    let at = player.get("position").to::<Vector3>();
    let mut closest = None;
    let mut best = f64::INFINITY;
    let hooks = CARS.own(owner);
    let all = fleet::all(owner).try_to::<AnyArray>().ok()?;
    for mut vehicle in all.iter_shared().filter_map(|v| v.try_to::<Obj>().ok()) {
        if !crate::vehicle_people::lives(&vehicle) {
            continue;
        }
        let full = if RIDE.own(&vehicle) & 1 != 0 {
            vehicle.call("is_full", &[]).booleanize()
        } else {
            obj(&vehicle, "def").is_some_and(|def| {
                vehicle.get("occupants").to::<VarDictionary>().len()
                    >= def.get("seats").to::<AnyArray>().len()
            })
        };
        if full {
            continue;
        }
        let Some(node) = crate::vehicle_match::node_of(&vehicle) else {
            continue;
        };
        let measured = crate::vehicle_people::reach(&vehicle, &node, at);
        let distance = if hooks & 128 != 0 {
            owner
                .call("hull_distance", vslice![vehicle, at])
                .to::<f64>()
        } else {
            measured.unwrap_or_else(|| node.get_global_position().distance_to(at) as f64)
        };
        let limit = if measured.is_some() { 2.5 } else { 4. };
        let near = if hooks & 64 != 0 {
            owner
                .call("in_reach", vslice![*player, vehicle])
                .booleanize()
        } else {
            distance <= limit
        };
        if near && distance < best {
            best = distance;
            closest = Some(vehicle);
        }
    }
    closest
}
pub(crate) fn toggle(owner: &mut Obj, player: &mut Obj) {
    if !CARS.extends(owner) || CARS.own(owner) & 1 != 0 {
        owner.call("toggle", vslice![*player]);
        return;
    }
    let Some(mut ride) = ride(owner) else {
        return;
    };
    if !who::living(player) {
        return;
    }
    let id = whole(player, "player_id");
    if let Some(mut vehicle) = fleet::of_player(owner, id) {
        if exit(
            &mut ride,
            &mut vehicle,
            &StringName::from(&id.to_string()),
            false,
        ) {
            unseat(owner, id, owner.get("_put_out"));
        }
    } else if let Some(mut vehicle) = nearest(owner, player) {
        board(owner, player, &mut vehicle, &StringName::default());
    }
}
pub(crate) fn action(owner: &mut Obj, player: &mut Obj, verb: i64) {
    if verb == 0 {
        toggle(owner, player);
        return;
    }
    let honk = verb == 2;
    if !CARS.extends(owner) || CARS.own(owner) & (if honk { 32 } else { 16 }) != 0 {
        owner.call(if honk { "honk" } else { "next_seat" }, vslice![*player]);
        return;
    }
    let id = whole(player, "player_id");
    let Some(mut vehicle) = fleet::of_player(owner, id) else {
        return;
    };
    let Some(def) = obj(&vehicle, "def") else {
        return;
    };
    let rider = StringName::from(&id.to_string());
    let current = seat_name(&vehicle, &rider);
    let seats = def.get("seats").to::<AnyArray>();
    let index = seats
        .iter_shared()
        .position(|s| s.to::<Obj>().get("id") == current.to_variant())
        .unwrap_or(0);
    if honk {
        if seats.get(index).is_some_and(|s| {
            flag(&s.to(), "drives") && s.to::<Obj>().get("id") == current.to_variant()
        }) {
            let mut meta = vehicle.get("meta").to::<VarDictionary>();
            let count = meta.get("horn").map_or(0, |v| v.to::<i64>());
            meta.set("horn", (count + 1) & 255);
        }
        return;
    }
    let Some(mut ride) = ride(owner) else {
        return;
    };
    let occupants = vehicle.get("occupants").to::<VarDictionary>();
    for step in 1..seats.len() {
        let seat = seats
            .at((index + step) % seats.len())
            .to::<Obj>()
            .get("id")
            .to::<StringName>();
        if occupants.contains_key(&seat) {
            continue;
        }
        exit(&mut ride, &mut vehicle, &rider, true);
        unseat(owner, id, Variant::nil());
        if !board(owner, player, &mut vehicle, &seat)
            && let Ok(at) = owner.get("_put_out").try_to::<Vector3>()
        {
            place(owner, player, at);
        }
        return;
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFcVehicles {
    base: Base<Node>,
}
#[godot_api]
impl GSSimFcVehicles {
    #[func(gd_self)]
    fn toggle(this: Gd<Self>, mut player: Obj) {
        let _entered = crate::stock::entered(&this, "toggle");
        toggle(&mut this.upcast(), &mut player);
    }
    #[func(gd_self)]
    fn honk(this: Gd<Self>, mut player: Obj) {
        let _entered = crate::stock::entered(&this, "honk");
        action(&mut this.upcast(), &mut player, 2);
    }
    #[func(gd_self)]
    fn next_seat(this: Gd<Self>, mut player: Obj) {
        let _entered = crate::stock::entered(&this, "next_seat");
        action(&mut this.upcast(), &mut player, 1);
    }
    #[func(gd_self)]
    fn board(this: Gd<Self>, player: Obj, mut vehicle: Obj, seat_id: StringName) -> bool {
        let _entered = crate::stock::entered(&this, "board");
        board(&mut this.upcast(), &player, &mut vehicle, &seat_id)
    }
    #[func(gd_self)]
    fn _unseat(this: Gd<Self>, id: i64, #[opt(default=Opt(Variant::nil()))] at: Opt<Variant>) {
        let _entered = crate::stock::entered(&this, "_unseat");
        unseat(&mut this.upcast(), id, at.0);
    }
}
