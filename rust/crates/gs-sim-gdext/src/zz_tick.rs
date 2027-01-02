//! `GSSimZzTick`: Zombie Zone's server and offline world tick, whole in one call. The order is `zz_game.gd`'s; the state
//! stays the script's fields, and a script method runs only where a part is the game's or a mod's to say.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use std::cell::RefCell;

use godot::builtin::AnyArray;
use godot::classes::{Engine, ProjectSettings, ResourceLoader, Time};
use godot::prelude::*;

use crate::game_frame::{float, num, obj};

pub(crate) type Obj = Gd<Object>;

/// `ZzGame.Phase.IDLE`.
const IDLE: i64 = 0;
/// The carry rules' enum in their script's constants; its `DROP` is read there.
const OVER_LIMIT: &str = "OverLimit";

thread_local! {
    static COSTS: RefCell<Option<Option<Obj>>> = const { RefCell::new(None) };

}

pub(crate) fn as_obj(value: &Variant) -> Option<Obj> {
    let held = value.try_to::<Option<Obj>>().ok().flatten();
    held.filter(|o| o.is_instance_valid())
}
pub(crate) fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}
pub(crate) fn int(of: &Obj, name: &str) -> i64 {
    float(&of.get(name)) as i64
}
pub(crate) fn name(of: &str) -> Variant {
    StringName::from(of).to_variant()
}
pub(crate) fn rows(value: &Variant) -> Vec<Variant> {
    value
        .try_to::<AnyArray>()
        .map(|a| a.iter_shared().collect())
        .unwrap_or_default()
}
pub(crate) fn usec() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

/// The script of the project's global class `name`.
pub(crate) fn global(name: &str) -> Option<Obj> {
    let path = ProjectSettings::singleton()
        .get_global_class_list()
        .iter_shared()
        .find(|row| row.get("class").is_some_and(|c| c.stringify() == name))
        .and_then(|row| row.get("path"))?;
    ResourceLoader::singleton()
        .load(&path.stringify())
        .map(|script| script.upcast::<Object>())
}

type Kept = std::thread::LocalKey<RefCell<Option<Option<Obj>>>>;

/// [`global`], looked up once a thread.
fn kept(at: &'static Kept, name: &str) -> Option<Obj> {
    at.with(|kept| {
        kept.borrow_mut()
            .get_or_insert_with(|| global(name))
            .clone()
    })
}

/// `GSFrameCost`, or None while nobody measures: then a section costs nothing.
struct Costs(Option<Obj>);

impl Costs {
    fn read() -> Self {
        let script = kept(&COSTS, "GSFrameCost");
        Self(script.filter(|s| flag(s, "enabled")))
    }

    fn now(&self) -> i64 {
        if self.0.is_some() { usec() } else { 0 }
    }

    fn add(&mut self, system: &str, since: i64) {
        if let Some(script) = self.0.as_mut() {
            script.call("add", &[name(system), since.to_variant()]);
        }
    }
}

/// Calls `method` on `game`'s part `part` when there is one.
fn part(game: &Obj, part: &str, method: &str, with: &[Variant]) {
    if let Some(mut part) = obj(game, part) {
        part.call(method, with);
    }
}

fn open_gate(game: &Obj) {
    static GATE: crate::stock::Stock = crate::stock::Stock::new("gs_tick_gate.gd", &["open"]);
    let Some(mut gate) = obj(game, "tick_gate") else {
        return;
    };
    if !GATE.extends(&gate) || GATE.own(&gate) != 0 {
        gate.call("open", &[]);
        return;
    }
    if let Ok(queue) = gate.get("_calls").try_to::<Array<Callable>>()
        && !queue.is_empty()
    {
        gate.set("_calls", &Array::<Callable>::new().to_variant());
        for call in queue.iter_shared() {
            if call.is_valid() {
                call.call(&[]);
            }
        }
    }
    gate.emit_signal("opened", &[]);
}

fn walk_players(game: &Obj, delta: f64, bodies_only: bool) {
    #[cfg(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "hull_view",
        feature = "survivors",
        feature = "zombie",
        feature = "weapon"
    ))]
    crate::zz_roster::step_game(game, delta, bodies_only);
    #[cfg(not(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "hull_view",
        feature = "survivors",
        feature = "zombie",
        feature = "weapon"
    )))]
    part(
        game,
        "player_rows",
        "step",
        &[
            game.to_variant(),
            game.get("_tick"),
            delta.to_variant(),
            bodies_only.to_variant(),
        ],
    );
}

fn step(game: &mut Obj, delta: f64) {
    let mut costs = Costs::read();
    let tick = game.get("_tick");
    let seconds = delta.to_variant();
    let authoritative = flag(game, "authoritative");
    let mut began = costs.now();
    #[cfg(feature = "survivors")]
    if obj(game, "_rules").is_some() {
        crate::zz_rules::GSSimZzRules::advance_phase(game.clone(), delta);
    }
    #[cfg(not(feature = "survivors"))]
    part(
        game,
        "_rules",
        "advance_phase",
        &[game.to_variant(), seconds.clone()],
    );
    costs.add("zz.phase", began);
    if authoritative {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "brain",
            feature = "threat",
            feature = "seek"
        ))]
        crate::zz::bots::drive_team(game, delta);
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "brain",
            feature = "threat",
            feature = "seek"
        )))]
        part(game, "bots", "drive", std::slice::from_ref(&seconds));
    }
    pins(game, delta, true);
    began = costs.now();
    walk_players(game, delta, false);
    costs.add("zz.players", began);
    began = costs.now();
    if weapons(game) {
        costs.add("zz.weapons", began);
    }
    if let Some(mut flights) = obj(game, "ballistics").and_then(|b| obj(&b, "native")) {
        #[cfg(feature = "zombie")]
        if let Ok(native) = flights
            .clone()
            .try_cast::<crate::zz_ballistics::GSSimZzBallistics>()
        {
            native.bind().step(float(&tick));
        } else {
            flights.call("step", vslice![float(&tick)]);
        }
        #[cfg(not(feature = "zombie"))]
        flights.call("step", vslice![float(&tick)]);
    }
    if let Some(mut mechanics) = obj(game, "map").and_then(|map| obj(&map, "mechanics")) {
        began = costs.now();
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "volumes"
        ))]
        crate::zz::mechanics::tick(&mut mechanics, tick.try_to().unwrap_or_default());
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "volumes"
        )))]
        mechanics.call("step", std::slice::from_ref(&tick));
        costs.add("zz.mechanics", began);
        if authoritative {
            crate::zz_ticks::GSSimZzTicks::feed_map_uis(game.clone(), game.get("_ui_bits").to());
        }
    }
    if authoritative {
        world(game, delta, &mut costs);
    }
    if let Some(mut combat) = obj(game, "combat") {
        began = costs.now();
        static COMBAT: crate::stock::Stock =
            crate::stock::Stock::new("gs_combat_manager.gd", &["tick"]);
        if COMBAT.extends(&combat) && COMBAT.own(&combat) == 0 {
            if let Ok(healths) = combat.get("_healths").try_to() {
                crate::gs_combat::healths::tick_all(healths, int(game, "_tick"), delta);
            }
        } else {
            combat.call("tick", &[tick.clone(), seconds]);
        }
        costs.add("zz.combat", began);
    }
    spectate(game, int(game, "_tick"));
    if int(game, "phase") == IDLE && !crate::zz_asks::sides_are_playable(game) {
        return;
    }
    if let Some(matched) = obj(game, "match_node") {
        crate::match_tick::tick(&matched, tick.try_to_relaxed().unwrap_or(0));
    }
}

/// The server's half: everything but the survivors, their weapons and the map's mechanics.
fn world(game: &mut Obj, delta: f64, costs: &mut Costs) {
    let seconds = [delta.to_variant()];
    let mut began = costs.now();
    toys(game, delta);
    if let Some(mut crates) = obj(game, "crates") {
        static CRATES: crate::stock::Stock = crate::stock::Stock::new("zz_crates.gd", &["tick"]);
        if CRATES.extends(&crates) && CRATES.own(&crates) == 0 {
            let lost = crates.get("_lost_modes").try_to().unwrap_or_default();
            crate::zz_ticks::GSSimZzTicks::crates_tick(crates, delta, 0.01, lost);
        } else {
            crates.call("tick", &seconds);
        }
    }
    costs.add("zz.toys", began);
    if let Some(mut props) = obj(game, "map").and_then(|map| obj(&map, "phys_props")) {
        began = costs.now();
        let bodies = obj(game, "horde").map_or_else(Variant::nil, |h| h.get("bodies_native"));
        let bash = obj(game, "config").map_or_else(Variant::nil, |c| c.get("barricade_bash"));
        static PROPS: crate::stock::Stock = crate::stock::Stock::new("zz_phys_props.gd", &["step"]);
        if PROPS.extends(&props) && PROPS.own(&props) == 0 {
            GSSimZzTick::step_phys_props(
                props,
                delta,
                game.get("players").to(),
                as_obj(&bodies),
                float(&bash),
                obj(game, "weather"),
            );
        } else {
            props.call(
                "step",
                vslice![
                    delta,
                    game.get("players"),
                    bodies,
                    bash,
                    game.get("weather")
                ],
            );
        }
        costs.add("zz.phys_props", began);
    }
    horde(game, delta);
    began = costs.now();
    pins(game, delta, false);
    #[cfg(all(
        feature = "npc_ai_world",
        feature = "survivors",
        feature = "weapon",
        feature = "zombie",
        feature = "present"
    ))]
    crate::zz_arms::knives(game, int(game, "_tick"), delta);
    #[cfg(not(all(
        feature = "npc_ai_world",
        feature = "survivors",
        feature = "weapon",
        feature = "zombie",
        feature = "present"
    )))]
    part(
        game,
        "weapon_layer",
        "knife_tick",
        vslice![game.get("_tick"), delta],
    );
    costs.add("zz.pins", began);
    if obj(game, "hazards").is_some() {
        began = costs.now();
        hazards(game, delta);
        costs.add("zz.hazards", began);
    }
    if let Some(mut turrets) = obj(game, "turrets") {
        began = costs.now();
        static TURRETS: crate::stock::Stock = crate::stock::Stock::new("zz_turrets.gd", &["tick"]);
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors"
        ))]
        if TURRETS.extends(&turrets) && TURRETS.own(&turrets) == 0 {
            if let Ok(mut native) = turrets
                .get("_native")
                .try_to::<Gd<crate::zz::turrets::GSSimZzTurrets>>()
            {
                native.bind_mut().tick(turrets.clone(), delta);
            }
        } else {
            turrets.call("tick", &seconds);
        }
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors"
        )))]
        turrets.call("tick", &seconds);
        costs.add("zz.turrets", began);
    }
    began = costs.now();
    items(game, delta);
    costs.add("zz.items", began);
    began = costs.now();
    bodies(game, delta);
    costs.add("zz.bodies", began);
}

/// The horde's tick, or with `horde_per_frame` one longer tick a drawn frame. Ticks beyond the cap are dropped: under a
/// slow frame the crowd slows instead of spiralling.
fn horde(game: &mut Obj, delta: f64) {
    let Some(horde) = obj(game, "horde") else {
        return;
    };
    let most = obj(game, "config").map_or(0, |c| int(&c, "horde_frame_ticks"));
    if most <= 0 || !flag(game, "horde_per_frame") || flag(game, "external_tick") {
        crate::zz_horde_tick::run(horde, delta, 1);
        return;
    }
    let owed = (int(game, "_horde_owed") + 1).min(most);
    game.set("_horde_owed", &owed.to_variant());
    let frame = Engine::singleton().get_process_frames() as i64;
    if frame == int(game, "_horde_frame") {
        return;
    }
    game.set("_horde_frame", &frame.to_variant());
    let began = usec();
    crate::zz_horde_tick::run(horde, delta, owed);
    game.set("horde_frame_us", &(usec() - began).to_variant());
    game.set("_horde_owed", &0i64.to_variant());
}

/// Every survivor against the map's toys after they moved, then the toys' own tick and who they roll into.
fn toys(game: &mut Obj, delta: f64) {
    let Some(mut toys) = obj(game, "map").and_then(|map| obj(&map, "toys")) else {
        return;
    };
    static TOYS: crate::stock::Stock = crate::stock::Stock::new("gs_prop_toy_box.gd", &["count"]);
    let empty = if TOYS.extends(&toys) && TOYS.own(&toys) == 0 {
        toys.get("toys").to::<AnyArray>().is_empty()
    } else {
        float(&toys.call("count", &[])) == 0.0
    };
    if empty {
        return;
    }
    #[cfg(feature = "survivors")]
    if let (Some(walkers), Ok(players)) = (walkers(game), game.get("players").try_to()) {
        walkers.bind().push_survivors(players, toys.clone());
    }
    #[cfg(feature = "survivors")]
    move_held(game, &toys);
    crate::toy_box::advance(&mut toys, delta);
    roll_survivors(game, delta);
}

/// Whether any rolling kind of toy is past the speed that hurts; false is the usual tick.
fn moving_fast(game: &Obj, toys: &Obj) -> bool {
    let slowest = |rule: &str| obj(game, rule).map_or(f64::INFINITY, |r| num(&r, "min_speed"));
    let floor = slowest("rolling").min(slowest("rolling_zombies"));
    #[cfg(feature = "survivors")]
    if let (Some(walkers), Ok(bodies)) = (walkers(game), toys.get("toys").try_to()) {
        return walkers.bind().any_fast(bodies, floor);
    }
    false
}

fn scan(game: &Obj, rule: &str, toys: &Obj, victims: Variant, delta: f64) -> Vec<VarDictionary> {
    let Some(mut rule) = obj(game, rule) else {
        return Vec::new();
    };
    #[cfg(feature = "present")]
    if let Ok(victims) = victims.try_to::<AnyArray>() {
        return crate::toy_box::rolling_hits(&mut rule, toys, &victims, delta);
    }
    let hits = rule.call("scan", &[toys.to_variant(), victims, delta.to_variant()]);
    rows(&hits)
        .iter()
        .filter_map(|hit| hit.try_to::<VarDictionary>().ok())
        .collect()
}

/// A barrel's blow on `victim`, credited to nobody.
fn blow(game: &Obj, combat: &mut Obj, victim: Variant, amount: f64) -> Option<Obj> {
    let kind = crate::gs_combat::direct::kind(combat, "strike".into());
    let mut damage = crate::gs_combat::direct::make(0, victim.try_to().ok()?, amount, kind)?;
    damage.set("tick", &game.get("_tick"));
    damage.set("weapon_id", &name("barrel"));
    Some(damage)
}

fn read(hit: &VarDictionary, key: &str) -> Variant {
    hit.get(key).unwrap_or_default()
}

fn roll_survivors(game: &mut Obj, delta: f64) {
    let Some(toys) = obj(game, "map").and_then(|map| obj(&map, "toys")) else {
        return;
    };
    if !moving_fast(game, &toys) {
        // Still advances the cooldown clocks; no victim list for 100 players and 250 zombies a tick.
        for rule in ["rolling", "rolling_zombies"] {
            scan(game, rule, &toys, VarArray::new().to_variant(), delta);
        }
        return;
    }
    let players = game.get("players");
    #[cfg(feature = "survivors")]
    let victims = walkers(game)
        .and_then(|walkers| {
            players
                .try_to()
                .ok()
                .map(|rows| walkers.bind().survivor_victims(rows).to_variant())
        })
        .unwrap_or_default();
    #[cfg(not(feature = "survivors"))]
    let victims = Variant::nil();
    for hit in scan(game, "rolling", &toys, victims, delta) {
        let Some(player) = players
            .to::<VarDictionary>()
            .get(&read(&hit, "victim"))
            .and_then(|value| as_obj(&value))
        else {
            continue;
        };
        let amount = float(&read(&hit, "damage"));
        let Some(mut combat) = obj(game, "combat") else {
            return;
        };
        let Some(mut damage) = blow(game, &mut combat, player.get("entity_id"), amount) else {
            continue;
        };
        let mut why = VarDictionary::new();
        why.set("why", &StringName::from("hazard"));
        damage.set("context", &why.to_variant());
        crate::gs_combat::direct::apply(&mut combat, damage);
        let feet = crate::zz_survivor::feet(&player).to_variant();
        let told = [player.get("player_id"), amount.to_variant(), feet];
        game.emit_signal("player_hurt", &told);
    }
    if obj(game, "config").is_some_and(|c| flag(&c, "roll_damage_zombies")) {
        roll_zombies(game, &toys, delta);
    }
}

/// The same barrel against commons and specials, on its own cooldown clock.
fn roll_zombies(game: &mut Obj, toys: &Obj, delta: f64) {
    let Some(mut horde) = obj(game, "horde") else {
        return;
    };
    let Some(spawner) = obj(&horde, "spawner") else {
        return;
    };
    let all: VarArray = crate::gs_npc_ai::npc::living(&spawner)
        .iter()
        .map(ToGodot::to_variant)
        .collect();
    let all = all.to_variant();
    #[cfg(feature = "survivors")]
    let victims = walkers(game)
        .and_then(|walkers| {
            all.try_to()
                .ok()
                .map(|rows| walkers.bind().zombie_victims(rows).to_variant())
        })
        .unwrap_or_default();
    #[cfg(not(feature = "survivors"))]
    let victims = Variant::nil();
    for hit in scan(game, "rolling_zombies", toys, victims, delta) {
        let Some(npc) = as_obj(&read(&hit, "victim")) else {
            continue;
        };
        #[cfg(feature = "zombie")]
        let entity = crate::zz_asks::npc_id(game, &mut horde, &npc).to_variant();
        #[cfg(not(feature = "zombie"))]
        let entity = horde.call("entity_id_for", &[npc.to_variant()]);
        if float(&entity) == 0.0 {
            continue;
        }
        let Some(mut combat) = obj(game, "combat") else {
            return;
        };
        let amount = float(&read(&hit, "damage"));
        let Some(mut damage) = blow(game, &mut combat, entity, amount) else {
            continue;
        };
        damage.set("point", &crate::gs_npc_ai::npc::position(&npc).to_variant());
        damage.set("direction", &read(&hit, "direction"));
        crate::gs_combat::direct::apply(&mut combat, damage);
    }
}

/// Bleeding, limping, borrowed health, bile, burning, the rescue and the footing net; the rules are told only who died,
/// was rescued or fell out.
fn bodies(game: &mut Obj, delta: f64) {
    let Some(table) = obj(game, "bodies") else {
        return;
    };
    let nowhere = f64::NEG_INFINITY.to_variant();
    let map = obj(game, "map");
    let plane = map
        .as_ref()
        .map_or(f64::NEG_INFINITY, crate::zz_asks::floor_plane);
    let kill = map.map_or(nowhere, |map| {
        crate::zz_asks::kill_height(&map).to_variant()
    });
    let slow = obj(game, "hazards")
        .and_then(|h| obj(&h, "pool"))
        .map_or_else(|| VarDictionary::new().to_variant(), |p| p.get("_slow"));
    let now = int(game, "_tick") as f64 / int(game, "tick_rate").max(1) as f64;
    #[cfg(feature = "survivors")]
    let told = if let (Ok(mut table), Ok(slow)) = (
        table.try_cast::<crate::zz_bodies::GSSimZzBodies>(),
        slow.try_to(),
    ) {
        table
            .bind_mut()
            .advance(game.clone(), slow, now, delta, plane, float(&kill))
            .to_variant()
    } else {
        return;
    };
    #[cfg(not(feature = "survivors"))]
    let told = Variant::nil();
    for told in rows(&told).as_chunks::<3>().0 {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "volumes"
        ))]
        crate::zz::map_events::body_event(game, told);
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "volumes"
        )))]
        if game.has_method("_body_told") {
            game.call("_body_told", told);
        }
    }
}

/// Everybody's guns; false in a world without combat.
fn weapons(game: &mut Obj) -> bool {
    if obj(game, "combat").is_none() {
        return false;
    }
    carry(game);
    let held = game.get("ui_holders").call("values", &[]);
    #[cfg(all(
        feature = "npc_ai_world",
        feature = "survivors",
        feature = "weapon",
        feature = "zombie"
    ))]
    if let Some(arms) = obj(game, "arms")
        && let Ok(walk) = arms
            .get("_walk")
            .try_to::<Gd<crate::zz_arms::GSSimZzArms>>()
    {
        static ARMS: crate::stock::Stock = crate::stock::Stock::new("zz_arms.gd", &["step"]);
        if ARMS.extends(&arms)
            && ARMS.own(&arms) == 0
            && let Ok(node) = game.clone().try_cast::<Node>()
        {
            let gate = godot::tools::try_load::<godot::classes::GDScript>(
                "res://addons/gs_weapon/behaviour/gs_weapon_behaviour.gd",
            )
            .is_ok_and(|class| class.get("idle_gate").to::<i64>() != 0);
            let ui = held
                .try_to::<AnyArray>()
                .map(crate::any_dict::array)
                .unwrap_or_default();
            let resolving =
                crate::zz_arms::GSSimZzArms::step(walk, node, ui, int(game, "_tick"), gate);
            if resolving > 0
                && let Some(costs) = kept(&COSTS, "GSFrameCost")
            {
                let system = StringName::from("zz.weapons.resolve");
                crate::frame_charge::add_usec(&costs, &system, resolving, "");
            }
            return true;
        }
    }
    let with = [game.to_variant(), held, game.get("_tick")];
    part(game, "arms", "step", &with);
    true
}

/// Follows the carry rules: a player whose load or whose rules changed drops what is over the limit and is weighed.
fn carry(game: &mut Obj) {
    let Some(mut carry) = obj(game, "carry") else {
        return;
    };
    let Some(watch) = obj(&carry, "watch") else {
        return;
    };
    #[cfg(feature = "survivors")]
    let due = match watch.try_cast::<crate::zz_carry_watch::GSSimZzCarryWatch>() {
        Ok(mut native) => crate::zz_carry_watch::due(&mut native, &mut carry, game),
        // A mod's own watch comes with a carry layer that follows the rules itself.
        Err(mut watch) if carry.has_method("sync") => {
            let rules = carry.call("sync", &[game.get("config"), game.get("boxes")]);
            rows(&watch.call("due", &[game.get("players"), rules]))
        }
        Err(_) => return,
    };
    // Without the feature there is no `GSSimZzCarryWatch`, so no rules to follow.
    #[cfg(not(feature = "survivors"))]
    let due: Vec<Variant> = {
        let _ = (&watch, &mut carry);
        return;
    };
    if due.is_empty() {
        return;
    }
    let drops = obj(&carry, "carry").is_some_and(|c| flag(&c, "enabled") && drops(&c));
    for player in due {
        let Some(mut arsenal) = as_obj(&player)
            .and_then(|p| obj(&p, "weapons"))
            .and_then(|w| obj(&w, "arsenal"))
        else {
            continue;
        };
        if drops {
            for dropped in crate::gs_weapon::carry::enforce(&mut arsenal).iter_shared() {
                #[cfg(all(feature = "weapon", feature = "survivors"))]
                if let Some(who) = as_obj(&player) {
                    crate::zz_carry_watch::wire::drop_overweight(game, &who, &dropped);
                }
                #[cfg(not(all(feature = "weapon", feature = "survivors")))]
                game.call("_too_heavy", &[player.clone(), dropped.to_variant()]);
            }
        }
        #[cfg(feature = "survivors")]
        crate::zz_carry_watch::weigh(game, &carry, &player, &arsenal);
        #[cfg(not(feature = "survivors"))]
        game.call("_weigh", &[player, arsenal.to_variant()]);
    }
}

/// Whether the carry rules `carry` drop what is over the limit.
fn drops(carry: &Obj) -> bool {
    let named = crate::stock::constant(carry, OVER_LIMIT)
        .and_then(|modes| modes.try_to::<VarDictionary>().ok())
        .and_then(|modes| modes.get("DROP"));
    named.is_some_and(|drop| float(&drop) == num(carry, "over_limit"))
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzTick {}

#[godot_api]
impl GSSimZzTick {
    /// `ZzGame._physics_process`: one tick a world that counts its own ticks runs.
    #[func]
    fn physics(game: Obj, delta: f64) {
        crate::calls::hit("GSSimZzTick.physics");
        if flag(&game, "authoritative")
            && !flag(&game, "external_tick")
            && obj(&game, "match_node").is_some()
        {
            Self::counted(game, delta);
        }
    }

    /// `ZzGame.simulate`: one tick, counted by the world. Under a cover the bodies move and settle and nothing else happens.
    #[func]
    fn simulate(game: Obj, delta: f64) {
        crate::calls::hit("GSSimZzTick.simulate");
        Self::counted(game, delta);
    }

    /// `ZzGame.tick_once`: one tick, numbered by the netcode.
    #[func]
    pub(crate) fn tick_once(mut game: Obj, tick: i64) {
        crate::calls::hit("GSSimZzTick.tick_once");
        open_gate(&game);
        if obj(&game, "match_node").is_none() {
            return;
        }
        game.set("_tick", &tick.to_variant());
        let rate = int(&game, "tick_rate").max(1);
        step(&mut game, 1.0 / rate as f64);
    }

    /// The server's props, with walkers and zombies gathered before the field advances.
    #[func]
    fn step_phys_props(
        mut props: Obj,
        delta: f64,
        players: VarDictionary,
        zombies: Option<Obj>,
        bash: f64,
        weather: Option<Obj>,
    ) {
        crate::calls::hit("GSSimZzTick.step_phys_props");
        let Some(mut field) = obj(&props, "field") else {
            return;
        };
        #[cfg(all(
            feature = "prop_field",
            feature = "zombie",
            feature = "survivors",
            feature = "motor"
        ))]
        if let Ok(mut native) = field
            .get("_native")
            .try_to::<Gd<crate::prop_field::GSSimPropField>>()
        {
            let mut native = native.bind_mut();
            native.walkers(players);
            if let Some(horde) =
                zombies.and_then(|h| h.try_cast::<crate::horde_bodies::GSSimHordeBodies>().ok())
            {
                native.crowd(horde, delta, bash, 1.5);
            }
        }
        let wind = weather.map_or(Vector3::ZERO, |mut weather| {
            if let Ok(native) = weather
                .clone()
                .try_cast::<crate::match_weather::GSSimMatchWeather>()
            {
                let native = native.bind();
                return native.wind_at(native.time());
            }
            let time = weather.call("time", &[]);
            weather
                .call("wind_at", &[time])
                .try_to()
                .unwrap_or_default()
        });
        field.set("wind", &wind.to_variant());
        #[cfg(feature = "prop_field")]
        crate::prop_field::transport::step(
            &mut field,
            delta,
            PackedVector3Array::new(),
            PackedVector3Array::new(),
            PackedFloat64Array::new(),
            PackedFloat64Array::new(),
        );
        #[cfg(not(feature = "prop_field"))]
        field.call(
            "step",
            vslice![
                delta,
                PackedVector3Array::new(),
                PackedVector3Array::new(),
                PackedFloat64Array::new(),
                PackedFloat64Array::new()
            ],
        );
        let mut elapsed = num(&props, "_unsent") + delta;
        let send = elapsed >= 1. / 30.
            && props
                .get("send")
                .try_to::<Callable>()
                .is_ok_and(|send| send.is_valid());
        if send {
            elapsed %= 1. / 30.;
        }
        props.set("_unsent", &elapsed.to_variant());
        if send {
            #[cfg(feature = "prop_field")]
            crate::prop_field::transport::publish(&mut field);
            #[cfg(not(feature = "prop_field"))]
            field.call("publish", &[]);
        }
    }

    /// The map's toys alone, for a tool.
    #[func]
    fn toys(mut game: Obj, delta: f64) {
        crate::calls::hit("GSSimZzTick.toys");
        toys(&mut game, delta);
    }

    /// Who the rolling toys run into, for a tool.
    #[func]
    fn roll(mut game: Obj, delta: f64) {
        crate::calls::hit("GSSimZzTick.roll");
        roll_survivors(&mut game, delta);
    }

    /// The survivors' bodies alone, for a tool.
    #[func]
    fn bodies(mut game: Obj, delta: f64) {
        crate::calls::hit("GSSimZzTick.bodies");
        bodies(&mut game, delta);
    }

    /// The carry rules and everybody's guns alone, for a tool.
    #[func]
    fn weapons(mut game: Obj) {
        crate::calls::hit("GSSimZzTick.weapons");
        weapons(&mut game);
    }

    /// The carry rules alone, for a tool.
    #[func]
    fn carry(mut game: Obj) {
        crate::calls::hit("GSSimZzTick.carry");
        carry(&mut game);
    }
}

impl GSSimZzTick {
    fn counted(mut game: Obj, delta: f64) {
        let began = usec();
        let tick = int(&game, "_tick") + 1;
        game.set("_tick", &tick.to_variant());
        open_gate(&game);
        let held = game.get("hold_clock").try_to::<Callable>();
        if held.is_ok_and(|held| {
            if !held.is_valid() {
                return false;
            }
            if held.method_name() == Some(StringName::from("_covered"))
                && let Some(mut client) = held.object()
            {
                static CLIENT: crate::stock::Stock =
                    crate::stock::Stock::new("zz_client.gd", &["_covered"]);
                if CLIENT.extends(&client) && CLIENT.own(&client) == 0 {
                    return crate::zz_client_tick::covered(&mut client);
                }
            }
            held.call(&[]).booleanize()
        }) {
            walk_players(&game, delta, true);
        } else {
            step(&mut game, delta);
        }
        let total = int(&game, "tick_us_total") + usec() - began;
        game.set("tick_us_total", &total.to_variant());
    }
}

fn pins(game: &Obj, delta: f64, steer: bool) {
    let Some(mut pins) = obj(game, "pins") else {
        return;
    };
    static PINS: crate::stock::Stock =
        crate::stock::Stock::new("zz_pins.gd", &["steer", "advance"]);
    #[cfg(feature = "survivors")]
    if PINS.extends(&pins) && PINS.own(&pins) & (if steer { 1 } else { 2 }) == 0 {
        use crate::zz_pins::GSSimZzPins;
        if let Ok(native) = pins.get("_native").try_to::<Gd<GSSimZzPins>>()
            && !zz_pins_empty(&pins)
        {
            if steer {
                GSSimZzPins::steer(native, pins)
            } else {
                GSSimZzPins::advance(native, pins, delta)
            }
        }
        return;
    }
    pins.call(
        if steer { "steer" } else { "advance" },
        &[delta.to_variant()],
    );
}

#[cfg(feature = "survivors")]
fn zz_pins_empty(pins: &Obj) -> bool {
    pins.get("pins")
        .try_to::<godot::builtin::AnyDictionary>()
        .is_ok_and(|held| held.is_empty())
}

#[cfg(feature = "survivors")]
fn walkers(game: &Obj) -> Option<Gd<crate::zz_walkers::GSSimZzWalkers>> {
    game.get("walkers").try_to().ok()
}

#[cfg(feature = "survivors")]
fn move_held(game: &Obj, toys: &Obj) {
    crate::zz_prop_carry::move_held(game, toys, crate::zz_asks::world_mask(game));
}

fn spectate(game: &Obj, tick: i64) {
    let Some(mut host) = obj(game, "spectate") else {
        return;
    };
    static HOST: crate::stock::Stock =
        crate::stock::Stock::new("gs_spectator_host.gd", &["advance"]);
    #[cfg(all(feature = "motor", feature = "players"))]
    if HOST.extends(&host)
        && HOST.own(&host) == 0
        && let Some(manager) = obj(&host, "manager")
        && let Some(native) = obj(&manager, "native")
        && let Ok(walk) = native
            .get("_walk")
            .try_to::<Gd<crate::spectate::GSSimSpectate>>()
    {
        crate::spectate::GSSimSpectate::advance(walk, manager, tick);
        return;
    }
    host.call("advance", &[tick.to_variant()]);
}

fn items(game: &Obj, delta: f64) {
    static LOOT: crate::stock::Stock = crate::stock::Stock::new("zz_loot.gd", &["tick"]);
    static SPAWN: crate::stock::Stock = crate::stock::Stock::new("zz_spawners.gd", &["tick"]);
    if let Some(mut boxes) = obj(game, "boxes") {
        #[cfg(all(
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "hull_view",
            feature = "survivors",
            feature = "zombie",
            feature = "weapon",
            feature = "timer"
        ))]
        if stock_tick(&boxes, "boxes") {
            crate::zz_small_ticks::GSSimZzSmallTicks::boxes(boxes, delta);
        } else {
            boxes.call("tick", &[delta.to_variant()]);
        }
        #[cfg(not(all(
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "hull_view",
            feature = "survivors",
            feature = "zombie",
            feature = "weapon",
            feature = "timer"
        )))]
        boxes.call("tick", &[delta.to_variant()]);
    }
    if let Some(mut loot) = obj(game, "loot") {
        if LOOT.extends(&loot) && LOOT.own(&loot) == 0 {
            crate::zz_ticks::GSSimZzTicks::loot_tick(loot);
        } else {
            loot.call("tick", &[delta.to_variant()]);
        }
    }
    if let Some(mut spawners) = obj(game, "spawners") {
        if SPAWN.extends(&spawners) && SPAWN.own(&spawners) == 0 {
            if let Some(log) = global("GSLog") {
                crate::zz_ticks::GSSimZzTicks::spawners_tick(spawners, log);
            }
        } else {
            spawners.call("tick", &[]);
        }
    }
}

fn stock_tick(part: &Obj, kind: &str) -> bool {
    use crate::stock::Stock;
    static BOXES: Stock = Stock::new("zz_boxes.gd", &["tick"]);
    static GRENADES: Stock = Stock::new("zz_grenades.gd", &["tick"]);
    static SKY: Stock = Stock::new("zz_sky_systems.gd", &["tick"]);
    static HAZARDS: Stock = Stock::new("zz_hazards.gd", &["tick"]);
    let methods = match kind {
        "boxes" => &BOXES,
        "grenades" => &GRENADES,
        "sky" => &SKY,
        _ => &HAZARDS,
    };
    methods.extends(part) && methods.own(part) == 0
}

fn hazards(game: &Obj, delta: f64) {
    if let Some(mut hazards) = obj(game, "hazards") {
        #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
        if stock_tick(&hazards, "hazards")
            && let Some(config) = obj(game, "config")
        {
            if let Some(mut pool) = obj(&hazards, "pool") {
                #[cfg(any(feature = "motor", feature = "players"))]
                crate::effects::pool_tick(&mut pool, crate::zz_asks::now(game), delta);
                #[cfg(not(any(feature = "motor", feature = "players")))]
                pool.call("tick", vslice![crate::zz_asks::now(game), delta]);
            }
            crate::zz::hazards::GSSimZombieHazards::advance(hazards, config, 18.0, delta);
        } else {
            hazards.call("tick", &[delta.to_variant()]);
        }
        #[cfg(not(all(feature = "zombie", feature = "figure", feature = "present")))]
        hazards.call("tick", &[delta.to_variant()]);
    }
    #[cfg(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "hull_view",
        feature = "survivors",
        feature = "zombie",
        feature = "weapon",
        feature = "timer"
    ))]
    {
        use crate::zz_small_ticks::GSSimZzSmallTicks;
        if let Some(mut sky) = obj(game, "sky") {
            if stock_tick(&sky, "sky") {
                GSSimZzSmallTicks::sky(sky);
            } else {
                sky.call("tick", &[delta.to_variant()]);
            }
        }
        if let Some(mut grenades) = obj(game, "grenades") {
            if stock_tick(&grenades, "grenades") {
                GSSimZzSmallTicks::grenades(grenades);
            } else {
                grenades.call("tick", &[]);
            }
        }
    }
    #[cfg(not(all(
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "hull_view",
        feature = "survivors",
        feature = "zombie",
        feature = "weapon",
        feature = "timer"
    )))]
    {
        part(game, "sky", "tick", &[delta.to_variant()]);
        part(game, "grenades", "tick", &[]);
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimZzGameNode {
    base: Base<godot::classes::Node3D>,
}

#[godot_api]
impl godot::classes::INode3D for GSSimZzGameNode {
    fn physics_process(&mut self, delta: f64) {
        let game = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        GSSimZzTick::physics(game, delta);
    }
}

#[godot_api]
impl GSSimZzGameNode {
    #[func]
    fn simulate(&mut self, delta: f64) {
        crate::calls::hit("GSSimZzGameNode.simulate");
        let game = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        GSSimZzTick::counted(game, delta);
    }
    #[func]
    fn tick_once(&mut self, tick: i64) {
        crate::calls::hit("GSSimZzGameNode.tick_once");
        let game = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        GSSimZzTick::tick_once(game, tick);
    }
}
