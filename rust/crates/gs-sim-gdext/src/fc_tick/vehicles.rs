//! The vehicles' tick: seat asks, the ride and crew pass, the strays, the run-over, the bots' walk to a seat and its
//! route. Seating itself (`toggle`, `next_seat`, `honk`) stays the game's rule.

use godot::builtin::AnyArray;
use godot::classes::ClassDb;
use godot::prelude::*;

use super::{alive, as_object, fleet, float, int, object, player, vec3};
#[cfg(feature = "figure")]
use crate::fc_vehicles::on_foot::GSSimFcVehicleFoot;
use crate::vehicle_match::GSSimVehicleMatch;
use crate::vehicle_people::GSSimVehicleRunOver;

const WALK_SECONDS: f64 = 15.0;
const REST_SECONDS: f64 = 20.0;

/// Fatal Contact's vehicle tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcTickVehicles {}

#[godot_api]
impl GSSimFcTickVehicles {
    /// Answers the asks, seats and drives the riders, gives the riding bots their minds and walks the others to seats.
    #[func]
    pub(super) fn before_players(
        &self,
        mut owner: Gd<Object>,
        commands: Variant,
        chores: Variant,
        command_script: Variant,
        launch: Callable,
    ) {
        crate::calls::hit("GSSimFcTickVehicles.before_players");
        let Some(mut game) = object(&owner, "game") else {
            return;
        };
        let Some(spawner) = object(&owner, "spawner") else {
            return;
        };
        let Some(rides) =
            object(&owner, "_rides").and_then(|r| r.try_cast::<GSSimVehicleMatch>().ok())
        else {
            return;
        };
        if !game.get("is_authority").booleanize() {
            return;
        }
        answer_asks(&mut owner, &mut game);
        let seated = owner.get("seated");
        let mounts = owner.get("mounts");
        let players = super::who::players(&mut game);
        let vehicles = fleet::all(&mut owner);
        let (Ok(seated), Ok(mounts), Ok(players), Ok(vehicles), Ok(pairs)) = (
            seated.try_to(),
            mounts.try_to::<AnyDictionary>(),
            players.try_to(),
            vehicles.try_to(),
            commands.try_to::<VarDictionary>(),
        ) else {
            return;
        };
        let out = GSSimVehicleMatch::ride(
            rides.clone(),
            spawner.clone(),
            seated,
            pairs.clone(),
            mounts.clone(),
            players,
            vehicles,
            int(&game.get("BOT_SESSION_BASE")),
            launch.clone(),
        );
        if let Some(left) = out.get(0).and_then(|v| v.try_to::<PackedInt64Array>().ok()) {
            for &id in left.as_slice() {
                if let Some(mut vehicle) = fleet::of_player(&mut owner, id)
                    && let Some(mut ride) = object(&spawner, "ride")
                {
                    let name = StringName::from(&id.to_string());
                    crate::vehicle_ride::exit(&mut ride, &mut vehicle, &name, true);
                }
                super::boarding::unseat(&mut owner, id, Variant::nil());
            }
        }
        if let (Ok(chores), Ok(command), Some(bots)) = (
            chores.try_to::<Gd<crate::fc_server::chores::GSSimFcChores>>(),
            command_script.try_to::<Gd<Object>>(),
            out.get(1).and_then(|v| v.try_to::<PackedInt64Array>().ok()),
        ) && !bots.is_empty()
        {
            let rows = chores.bind().crew(owner.clone(), bots, command);
            GSSimVehicleMatch::crew(rides, rows.upcast_any_array(), pairs, mounts, launch);
        }
        #[cfg(feature = "figure")]
        if let Some(mut people) = object(&owner, "people") {
            walk_bots(&mut people, &mut owner, &mut game, commands);
        }
    }

    /// Takes down the vehicles that left the map and the players who fell from it.
    #[func]
    pub(super) fn lose_the_strays(
        &self,
        mut owner: Gd<Object>,
        damage_script: Variant,
        damage_world: Variant,
    ) {
        crate::calls::hit("GSSimFcTickVehicles.lose_the_strays");
        let (Some(mut game), Some(mut spawner), Some(_rides), Some(air)) = (
            object(&owner, "game"),
            object(&owner, "spawner"),
            object(&owner, "_rides"),
            object(&owner, "_air"),
        ) else {
            return;
        };
        let vehicles = fleet::all(&mut owner);
        let players = super::who::players(&mut game);
        let (Ok(vehicles), Ok(players), Ok(seated), Ok(area)) = (
            vehicles.try_to(),
            players.try_to(),
            owner.get("seated").try_to(),
            air.get("area").try_to(),
        ) else {
            return;
        };
        let lost = GSSimVehicleMatch::strays(vehicles, players, seated, area);
        if lost.len() < 2 {
            return;
        }
        // `strays` answers packed arrays, which a strict read as a plain array refuses.
        if let Ok(gone) = lost.at(0).try_to::<PackedInt64Array>() {
            for &instance in gone.as_slice() {
                crate::vehicle_fleet::damage(&mut spawner, instance, 100000.0, "0".into());
            }
        }
        if let Ok(fallen) = lost.at(1).try_to::<PackedInt64Array>() {
            for &id in fallen.as_slice() {
                hurt(
                    &mut game,
                    &damage_script,
                    [
                        0.to_variant(),
                        id.to_variant(),
                        10000.0_f64.to_variant(),
                    ],
                    &damage_world,
                    None,
                );
            }
        }
    }

    /// The fast vehicles against the players on foot.
    #[func]
    pub(super) fn run_over(
        &self,
        mut people: Gd<Object>,
        delta: f64,
        damage_script: Variant,
        damage_world: Variant,
    ) {
        crate::calls::hit("GSSimFcTickVehicles.run_over");
        let Some(mut run) = object(&people, "_run_over") else {
            return;
        };
        let Some(mut owner) = object(&people, "owner") else {
            return;
        };
        let Some(mut solver) =
            object(&run, "_solver").and_then(|s| s.try_cast::<GSSimVehicleRunOver>().ok())
        else {
            return;
        };
        let Ok(vehicles) = fleet::all(&mut owner).try_to::<AnyArray>() else {
            return;
        };
        let fast = solver.bind_mut().turn(&mut run, vehicles, delta);
        if fast.is_empty() {
            return;
        }
        let Some(mut game) = object(&owner, "game") else {
            return;
        };
        if !people.get("_crowd_probed").booleanize() {
            people.set("_crowd_probed", &true.to_variant());
            let class = StringName::from("GSSimVehicleCrowd");
            if ClassDb::singleton().class_exists(&class) {
                people.set("_crowd", &ClassDb::singleton().instantiate(&class));
            }
        }
        if object(&people, "_crowd").is_none() {
            return;
        }
        let (Ok(players), Ok(seated)) = (
            super::who::players(&mut game).try_to(),
            owner.get("seated").try_to(),
        ) else {
            return;
        };
        let pair = crate::vehicle_game::GSSimVehicleCrowd::on_foot(players, seated);
        if pair.len() < 2 {
            return;
        }
        let (Ok(ids), Ok(feet)) = (pair.at(0).try_to(), pair.at(1).try_to()) else {
            return;
        };
        let fast = fast.upcast_any_array();
        if GSSimVehicleRunOver::step_for(solver, run.clone(), fast, ids, feet, delta) == 0 {
            return;
        }
        let ids: PackedInt64Array = run.get("hit_ids").try_to().unwrap_or_default();
        let hulls: PackedInt64Array = run.get("hit_vehicles").try_to().unwrap_or_default();
        let damage: PackedFloat32Array = run.get("hit_damage").try_to().unwrap_or_default();
        let hits = ids.as_slice().iter().zip(hulls.as_slice());
        for ((id, instance), amount) in hits.zip(damage.as_slice()) {
            let instance = instance.to_variant();
            let Some(mut vehicle) = fleet::find(&mut owner, &instance) else {
                continue;
            };
            let driver = crate::vehicle_mind::driver(&mut vehicle);
            let driver: i64 = driver.parse().unwrap_or(0);
            let weapon = object(&vehicle, "def").map(|def| def.get("id"));
            hurt(
                &mut game,
                &damage_script,
                [driver.to_variant(), id.to_variant(), amount.to_variant()],
                &damage_world,
                weapon,
            );
        }
    }

    /// The tick's shots against the hulls.
    #[func]
    fn blast(&self, at: Vector3, spawn: Option<Gd<Object>>, owner: Gd<Object>) {
        if let Some(spawn) = spawn {
            super::vehicles_after::blast(owner, at, spawn);
        }
    }

    #[func]
    fn shoot(&self, owner: Gd<Object>, shots: Variant) {
        crate::calls::hit("GSSimFcTickVehicles.shoot");
        super::vehicles_after::shoot(&owner, shots);
    }

    /// The bots' route to a seat: `null` to ask again later, empty when only a surf ride or a ladder leads there.
    #[func]
    fn route(
        &self,
        from: Vector3,
        to: Vector3,
        owner: Gd<Object>,
        mut bots: Gd<Object>,
    ) -> Variant {
        crate::calls::hit("GSSimFcTickVehicles.route");
        let game = owner.get("game");
        let Some(mut world) = as_object(&game)
            .and_then(|held| super::world_of(&held, || bots.call("world_for", &[game.clone()])))
        else {
            return PackedVector3Array::new().to_variant();
        };
        let detail = if let Ok(ways) = world
            .get("_ways")
            .try_to::<Gd<super::bot_nav::GSSimFcBotNav>>()
            && world
                .get_script()
                .is_some_and(|s| s.get_path().to_string().ends_with("/fc_bots_world.gd"))
        {
            ways.bind().route_detail_as(world.clone(), from, to, 0)
        } else {
            world.call("route_detail", &[from.to_variant(), to.to_variant()])
        };
        let Ok(detail) = detail.try_to::<VarDictionary>() else {
            return PackedVector3Array::new().to_variant();
        };
        if detail.get("later").is_some_and(|later| later.booleanize()) {
            return Variant::nil();
        }
        let rides = detail
            .get("rides")
            .and_then(|v| v.try_to::<PackedInt32Array>().ok())
            .unwrap_or_default();
        if rides.as_slice().iter().any(|id| *id != -1) {
            return PackedVector3Array::new().to_variant();
        }
        detail.get("points").unwrap_or_default()
    }
}

/// A held player neither gets in nor out: the hold and a closed seat both keep `invulnerable`.
fn answer_asks(owner: &mut Gd<Object>, game: &mut Gd<Object>) {
    let Ok(mut asks) = owner.get("asks").try_to::<VarArray>() else {
        return;
    };
    if asks.is_empty() {
        return;
    }
    if super::asks::frozen(game) {
        asks.clear();
        return;
    }
    for one in asks.iter_shared() {
        let Ok(one) = one.try_to::<AnyArray>() else {
            continue;
        };
        if one.len() < 2 {
            continue;
        }
        let Some(mut who) = super::who::player_of(game, int(&one.at(0))) else {
            continue;
        };
        if !super::who::living(&mut who) {
            continue;
        }
        super::boarding::action(owner, &mut who, int(&one.at(1)));
    }
    asks.clear();
}

fn hurt(
    game: &mut Gd<Object>,
    _damage_script: &Variant,
    by_to_amount: [Variant; 3],
    kind: &Variant,
    weapon: Option<Variant>,
) {
    let Some(mut combat) = object(game, "combat") else {
        return;
    };
    let [by, to, amount] = by_to_amount;
    let kind = crate::gs_combat::direct::kind(
        &mut combat,
        kind.try_to_relaxed().unwrap_or_default(),
    );
    let Some(mut damage) = crate::gs_combat::direct::make(int(&by), int(&to), float(&amount), kind)
    else {
        return;
    };
    if let Some(weapon) = weapon {
        damage.set("weapon_id", &weapon);
    }
    let tick = super::who::tick(game).to_variant();
    damage.set("tick", &tick);
    crate::gs_combat::direct::apply(&mut combat, damage);
}

/// One bot a tick picks a seat, and every bot on its way to one walks.
#[cfg(feature = "figure")]
fn walk_bots(
    people: &mut Gd<Object>,
    owner: &mut Gd<Object>,
    game: &mut Gd<Object>,
    commands: Variant,
) {
    let crew = object(owner, "crew");
    let (Some(mut crew), Some(mut foot)) = (
        crew,
        object(people, "_foot").and_then(|f| f.try_cast::<GSSimFcVehicleFoot>().ok()),
    ) else {
        return;
    };
    let drive = game.get("bot_vehicle_drive").booleanize();
    let ride = game.get("bot_vehicle_ride").booleanize();
    if !(ride || drive) || super::asks::frozen(game) {
        return;
    }
    let vehicles = fleet::all(owner);
    let Ok(ids) = super::who::ids(game).try_to::<AnyArray>() else {
        return;
    };
    if ids.is_empty() || vehicles.call("is_empty", &[]).booleanize() {
        return;
    }
    let turn = (int(&people.get("_turn")) + 1) % ids.len() as i64;
    people.set("_turn", &turn.to_variant());
    let id = int(&ids.at(turn as usize));
    let rate = float(&game.get("tick_rate")).max(1.0);
    let tick = super::who::tick(game);

    // The one bot whose turn it is.
    let chooses = fleet::is_bot(owner, game, id)
        && !owner
            .get("seated")
            .call("has", &[id.to_variant()])
            .booleanize()
        && !foot.bind().busy(id, tick);
    let players = game.get("_players");
    if let Some(bot) = player(&players, id).filter(|bot| chooses && alive(bot)) {
        let side = super::who::side(game, id);
        let team = if side > 0 {
            side.to_string()
        } else {
            String::new()
        };
        let at = vec3(&bot.get("position"));
        let mut choose = |person: Variant| {
            !fleet::is_bot(owner, game, person.stringify().to_string().parse().unwrap_or_default())
        };
        if let Ok(vehicles) = vehicles.try_to::<AnyArray>()
            && let Some((vehicle, seat)) =
                crate::vehicle_mind::board(&mut crew, at, &team, vehicles, drive, ride, &mut choose)
        {
            foot.bind_mut().send(
                id,
                int(&vehicle.get("instance_id")),
                seat,
                tick + (WALK_SECONDS * rate).round() as i64,
            );
        }
    }
    foot.set(
        "rest_ticks",
        &((REST_SECONDS * rate).round() as i64).to_variant(),
    );
    if let (Ok(players), Ok(commands)) = (players.try_to(), commands.try_to()) {
        GSSimFcVehicleFoot::walk(foot, owner.clone(), players, commands, tick, 1.0 / rate);
    }
}
