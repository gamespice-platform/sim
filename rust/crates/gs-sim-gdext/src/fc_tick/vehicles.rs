//! The vehicles' tick: seat asks, the ride and crew pass, the strays, the run-over, the bots' walk to a seat and its
//! route. Seating itself (`toggle`, `next_seat`, `honk`) stays the game's rule.

use godot::builtin::AnyArray;
use godot::classes::ClassDb;
use godot::prelude::*;

use super::{alive, as_object, float, int, object, player, vec3};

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
        let Some(mut rides) = object(&owner, "_rides") else {
            return;
        };
        if !game.get("is_authority").booleanize() {
            return;
        }
        answer_asks(&mut owner, &mut game);
        let seated = owner.get("seated");
        let mounts = owner.get("mounts");
        let players = game.call("players", &[]);
        let vehicles = owner.call("all_vehicles", &[]);
        let out = rides.call(
            "ride",
            &[
                spawner.to_variant(),
                seated,
                commands.clone(),
                mounts.clone(),
                players,
                vehicles,
                game.get("BOT_SESSION_BASE"),
                launch.to_variant(),
            ],
        );
        let Ok(out) = out.try_to::<AnyArray>() else {
            return;
        };
        if out.len() < 2 {
            return;
        }
        if let Ok(left) = out.at(0).try_to::<AnyArray>() {
            for id in left.iter_shared() {
                if let Some(vehicle) =
                    as_object(&owner.call("vehicle_of_player", std::slice::from_ref(&id)))
                    && let Some(mut ride) = object(&spawner, "ride")
                {
                    let name = StringName::from(int(&id).to_string().as_str());
                    ride.call(
                        "exit",
                        &[vehicle.to_variant(), name.to_variant(), true.to_variant()],
                    );
                }
                owner.call("_unseat", &[id]);
            }
        }
        // The crew's minds for the riding bots, asked in one call.
        let rows = match as_object(&chores) {
            Some(mut chores) => {
                chores.call("crew", &[owner.to_variant(), out.at(1), command_script])
            }
            None => VarArray::new().to_variant(),
        };
        rides.call(
            "crew",
            &[rows, commands.clone(), mounts, launch.to_variant()],
        );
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
        let (Some(mut game), Some(mut spawner), Some(mut rides), Some(air)) = (
            object(&owner, "game"),
            object(&owner, "spawner"),
            object(&owner, "_rides"),
            object(&owner, "_air"),
        ) else {
            return;
        };
        let vehicles = owner.call("all_vehicles", &[]);
        let players = game.call("players", &[]);
        let lost = rides.call(
            "strays",
            &[vehicles, players, owner.get("seated"), air.get("area")],
        );
        let Ok(lost) = lost.try_to::<AnyArray>() else {
            return;
        };
        if lost.len() < 2 {
            return;
        }
        if let Ok(gone) = lost.at(0).try_to::<AnyArray>() {
            for instance in gone.iter_shared() {
                spawner.call(
                    "damage",
                    &[
                        instance,
                        100000.0_f64.to_variant(),
                        StringName::from("0").to_variant(),
                    ],
                );
            }
        }
        if let Ok(fallen) = lost.at(1).try_to::<AnyArray>() {
            for id in fallen.iter_shared() {
                hurt(
                    &mut game,
                    &damage_script,
                    [0.to_variant(), id, 10000.0_f64.to_variant()],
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
        run.call("advance", &[delta.to_variant()]);
        let vehicles = owner.call("all_vehicles", &[]);
        let fast = run.call("moving", &[vehicles]);
        if fast.call("is_empty", &[]).booleanize() {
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
        let Some(mut crowd) = object(&people, "_crowd") else {
            return;
        };
        let players = game.call("players", &[]);
        let pair = crowd.call("on_foot", &[players, owner.get("seated")]);
        let Ok(pair) = pair.try_to::<AnyArray>() else {
            return;
        };
        if pair.len() < 2 {
            return;
        }
        let hits = int(&run.call("step", &[fast, pair.at(0), pair.at(1), delta.to_variant()]));
        for i in 0..hits {
            let at = i.to_variant();
            let instance = run
                .get("hit_vehicles")
                .call("get", std::slice::from_ref(&at));
            let Some(mut vehicle) = as_object(&owner.call("find", &[instance])) else {
                continue;
            };
            let driver = vehicle.call("driver", &[]).to_string();
            let driver: i64 = driver.parse().unwrap_or(0);
            let id = run.get("hit_ids").call("get", std::slice::from_ref(&at));
            let amount = run.get("hit_damage").call("get", std::slice::from_ref(&at));
            let weapon = object(&vehicle, "def").map(|def| def.get("id"));
            hurt(
                &mut game,
                &damage_script,
                [driver.to_variant(), id, amount],
                &damage_world,
                weapon,
            );
        }
    }

    /// The tick's shots against the hulls.
    #[func]
    fn shoot(&self, owner: Gd<Object>, shots: Variant) {
        crate::calls::hit("GSSimFcTickVehicles.shoot");
        super::vehicles_after::shoot(&owner, shots);
    }

    /// Whether an aircraft is out of the sky box, told to the owner when it changes.
    #[func]
    fn watch_sky(&self, mut owner: Gd<Object>) {
        crate::calls::hit("GSSimFcTickVehicles.watch_sky");
        super::vehicles_after::watch_sky(&mut owner);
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
        let Some(mut world) = as_object(&bots.call("world_for", &[game])) else {
            return PackedVector3Array::new().to_variant();
        };
        let detail = world.call("route_detail", &[from.to_variant(), to.to_variant()]);
        let Ok(detail) = detail.try_to::<VarDictionary>() else {
            return PackedVector3Array::new().to_variant();
        };
        if detail.get("later").is_some_and(|later| later.booleanize()) {
            return Variant::nil();
        }
        let rides = detail.get("rides").unwrap_or_default();
        let count = int(&rides.call("size", &[]));
        if (0..count).any(|i| int(&rides.call("get", &[i.to_variant()])) != -1) {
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
    if game.call("round_frozen", &[]).booleanize() {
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
        let Some(mut who) = as_object(&game.call("player_for", &[one.at(0)])) else {
            continue;
        };
        if !who.call("is_alive", &[]).booleanize() {
            continue;
        }
        let verb = match int(&one.at(1)) {
            0 => "toggle",
            2 => "honk",
            _ => "next_seat",
        };
        owner.call(verb, &[who.to_variant()]);
    }
    asks.clear();
}

fn hurt(
    game: &mut Gd<Object>,
    damage_script: &Variant,
    by_to_amount: [Variant; 3],
    kind: &Variant,
    weapon: Option<Variant>,
) {
    let Some(mut combat) = object(game, "combat") else {
        return;
    };
    let Some(mut script) = as_object(damage_script) else {
        return;
    };
    let kind = combat.call("damage_type", std::slice::from_ref(kind));
    let [by, to, amount] = by_to_amount;
    let Some(mut damage) = as_object(&script.call("make", &[by, to, amount, kind])) else {
        return;
    };
    if let Some(weapon) = weapon {
        damage.set("weapon_id", &weapon);
    }
    let tick = game.call("current_tick", &[]);
    damage.set("tick", &tick);
    combat.call("apply_damage", &[damage.to_variant()]);
}

/// One bot a tick picks a seat, and every bot on its way to one walks.
fn walk_bots(
    people: &mut Gd<Object>,
    owner: &mut Gd<Object>,
    game: &mut Gd<Object>,
    commands: Variant,
) {
    let crew = object(owner, "crew");
    let (Some(mut crew), Some(mut foot)) = (crew, object(people, "_foot")) else {
        return;
    };
    let drive = game.get("bot_vehicle_drive").booleanize();
    let ride = game.get("bot_vehicle_ride").booleanize();
    if !(ride || drive) || game.call("round_frozen", &[]).booleanize() {
        return;
    }
    let vehicles = owner.call("all_vehicles", &[]);
    let Ok(ids) = game.call("player_ids", &[]).try_to::<AnyArray>() else {
        return;
    };
    if ids.is_empty() || vehicles.call("is_empty", &[]).booleanize() {
        return;
    }
    let turn = (int(&people.get("_turn")) + 1) % ids.len() as i64;
    people.set("_turn", &turn.to_variant());
    let id = int(&ids.at(turn as usize));
    let rate = float(&game.get("tick_rate")).max(1.0);
    let tick = int(&game.call("current_tick", &[]));

    // The one bot whose turn it is.
    let chooses = owner.call("is_bot", &[id.to_variant()]).booleanize()
        && !owner
            .get("seated")
            .call("has", &[id.to_variant()])
            .booleanize()
        && !foot
            .call("busy", &[id.to_variant(), tick.to_variant()])
            .booleanize();
    let players = game.get("_players");
    if let Some(bot) = player(&players, id).filter(|bot| chooses && alive(bot)) {
        let side = int(&game.call("team_of", &[id.to_variant()]));
        let team = if side > 0 {
            side.to_string()
        } else {
            String::new()
        };
        let found = crew.call(
            "board",
            &[
                vec3(&bot.get("position")).to_variant(),
                team.to_variant(),
                vehicles,
                drive.to_variant(),
                ride.to_variant(),
            ],
        );
        if let Ok(found) = found.try_to::<VarDictionary>()
            && let (Some(vehicle), Some(seat)) = (
                found.get("vehicle").and_then(|v| as_object(&v)),
                found.get("seat"),
            )
        {
            foot.call(
                "send",
                &[
                    id.to_variant(),
                    vehicle.get("instance_id"),
                    seat,
                    (tick + (WALK_SECONDS * rate).round() as i64).to_variant(),
                ],
            );
        }
    }
    foot.set(
        "rest_ticks",
        &((REST_SECONDS * rate).round() as i64).to_variant(),
    );
    foot.call(
        "walk",
        &[
            owner.to_variant(),
            players,
            commands,
            tick.to_variant(),
            (1.0 / rate).to_variant(),
        ],
    );
}
