//! The world's systems the server ticks after the players: missiles, burning ground, props, the map's logic, effects,
//! spectators, the protection clock and the dropped things. Each reads its node's fields and calls the library's own
//! classes; a class that extends one and has a `tick` of its own is asked instead.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Engine;
use godot::prelude::*;

use super::probe::Probe;
use super::world::GSSimFcWorld;
use super::{float, horde, int, object, path, who};
use crate::fc_prop_guns::GSSimFcPropGuns;
use crate::roster_reads::GSSimRosterReads;
use crate::spectate::GSSimSpectate;
use crate::stock::Stock;

static PROJECTILES: Stock = Stock::new("fc_projectiles.gd", &["tick"]);
/// The prop spawner's `advance` is a clock and nothing else.
static SPECTATE: Stock = Stock::new(
    "fc_spectate.gd",
    &["advance_live", "advance", "_current_tick", "tick"],
);
static SPECTATORS: Stock = Stock::new("gs_spectator_manager.gd", &["advance"]);
static SPAWNER: Stock = Stock::new("gs_prop_spawner.gd", &["advance"]);
static MAP_IO: Stock = Stock::new("fc_map_io.gd", &["bodies"]);
static PROPS: Stock = Stock::new("fc_props.gd", &["tick"]);

/// Whether a class of the game's own ticks `of` itself: the stock scripts of these have no `tick`.
pub(super) fn own_tick(of: &mut Gd<Object>, args: &[Variant]) -> bool {
    let own = of.has_method("tick");
    if own {
        of.call("tick", args);
    }
    own
}

/// The ticks `GSSimFcDriver` runs that a suite also steps by itself.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcSystems {}

#[godot_api]
impl GSSimFcSystems {
    /// One tick of [param props] (fc_props.gd): the clients' asks, the spawner's clock and what the prop guns hold.
    #[func]
    fn props(&self, props: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcSystems.props");
        advance_props(&props, delta);
    }

    /// One tick of [param horde] (fc_horde.gd).
    #[func]
    fn horde(&self, horde: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcSystems.horde");
        horde::advance(&horde, delta);
    }

    /// One tick of [param stack] (fc_player_stack.gd): spawn protection, the held seats' windows and spectators.
    #[func]
    fn player_stack(&self, stack: Gd<Object>, game: Gd<Object>, tick: Variant) {
        crate::calls::hit("GSSimFcSystems.player_stack");
        player_stack(&mut stack.clone(), &game, &tick);
    }

    /// Reads the living players of [param horde]'s game into its `_living`; false while their rows are not of this tick.
    #[func]
    fn note_living(&self, horde: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFcSystems.note_living");
        object(&horde, "game").is_some_and(|game| horde::note(&mut horde.clone(), &game).is_some())
    }
}

/// `game.props`, unless its class has another `tick`.
pub(super) fn props(props: &mut Gd<Object>, delta: f64) {
    if PROPS.own(props) != 0 {
        props.call("tick", &[delta.to_variant()]);
    } else {
        advance_props(props, delta);
    }
}

fn advance_props(props: &Gd<Object>, delta: f64) {
    GSSimFcWorld {}.answer_props(props.clone());
    if let Some(mut spawner) = object(props, "spawner") {
        if SPAWNER.own(&spawner) != 0 {
            spawner.call("advance", &[delta.to_variant()]);
        } else {
            let now = float(&spawner.get("_now")) + delta;
            spawner.set("_now", &now.to_variant());
        }
    }
    let guns = |name: &str| props.get(name).try_to::<AnyDictionary>().ok();
    let (Some(game), Some(phys), Some(grav)) = (
        object(props, "game"),
        guns("_phys_guns"),
        guns("_grav_guns"),
    ) else {
        return;
    };
    if phys.is_empty() && grav.is_empty() {
        return;
    }
    let eyes = super::who::eye_height();
    GSSimFcPropGuns {}.carry(phys, grav, game, eyes, delta);
}

/// Every missile one tick on, and those that are due set off.
pub(super) fn projectiles(layer: &mut Gd<Object>, delta: f64) {
    if PROJECTILES.own(layer) != 0 {
        layer.call("tick", &[delta.to_variant()]);
    } else {
        GSSimFcWorld {}.fly(layer.clone(), delta);
    }
}

/// The burning and smoking ground.
pub(super) fn grenades(grenades: &mut Gd<Object>, delta: f64) {
    if !own_tick(grenades, &[delta.to_variant()])
        && let Some(mut zones) = object(grenades, "zones")
    {
        crate::gs_weapon::grenade_effects::tick(&mut zones, delta);
    }
}

/// The map's props pushed by the people who walk into them and by the wind.
pub(super) fn map_props(props: &mut Gd<Object>, delta: f64) {
    if own_tick(props, &[delta.to_variant()]) {
        return;
    }
    let (Some(mut field), Some(game)) = (object(props, "field"), object(props, "game")) else {
        return;
    };
    if !field.get("authoritative").booleanize() {
        return;
    }
    super::map_props::prepare(props, &game);
    // Not before the physics server has stepped the new bodies once: a push before that step goes off hundreds of times
    // too hard, so a map that loaded in a storm threw its props.
    let made = int(&props.get("_made_at"));
    if let Some(air) = object(&game, "air")
        && Engine::singleton().get_physics_frames() as i64 > made + 1
    {
        field.set("wind", &air.get("wind"));
    }
    let mut feet = PackedVector3Array::new();
    let mut going = PackedVector3Array::new();
    #[cfg(feature = "contacts")]
    if let (Some(mut gather), Ok(players)) = (
        object(props, "_gather")
            .and_then(|node| node.try_cast::<crate::contacts::GSSimBotContacts>().ok()),
        props.get("_players").try_to::<AnyArray>(),
    ) && !players.is_empty()
    {
        let size = players.len() as i64;
        let players = crate::any_dict::array(players);
        let mut gather = gather.bind_mut();
        if gather.gather(
            players,
            VarArray::new(),
            false,
            0.0,
            0.0,
            false,
            false,
            false,
        ) == size
        {
            feet = gather.positions();
            going = gather.velocities();
        }
    }
    let radii = props
        .get("_radii")
        .try_to::<PackedFloat64Array>()
        .unwrap_or_default();
    let heights = props
        .get("_heights")
        .try_to::<PackedFloat64Array>()
        .unwrap_or_default();
    #[cfg(feature = "prop_field")]
    crate::prop_field::transport::step(&mut field, delta, feet, going, radii, heights);
    #[cfg(not(feature = "prop_field"))]
    field.call("step", vslice![delta, feet, going, radii, heights]);
    if let Some(mut side) = object(props, "net_side") {
        publish_props(&mut side, &mut field, &game);
    }
}

/// Sends the props that moved, at the snapshot rate: `_wait` of the network side counts the steps down to it.
fn publish_props(side: &mut Gd<Object>, field: &mut Gd<Object>, game: &Gd<Object>) {
    let mut wait = int(&side.get("_wait")) - 1;
    if wait <= 0 {
        let config = path(side, &["bridge", "net", "config"]);
        let rate = config.map_or(1, |config| int(&config.get("snapshot_rate")).max(1));
        wait = ((float(&game.get("tick_rate")) / rate as f64).round() as i64).max(1);
        #[cfg(feature = "prop_field")]
        crate::prop_field::transport::publish(field);
        #[cfg(not(feature = "prop_field"))]
        field.call("publish", &[]);
    }
    side.set("_wait", &wait.to_variant());
}

/// The living players as the map's logic takes them (`fc_map_io.gd bodies`): the same dictionaries every tick.
fn map_bodies(io: &mut Gd<Object>, game: &mut Gd<Object>) -> Variant {
    if MAP_IO.own(io) != 0 {
        return io.call("bodies", &[]);
    }
    let Some(mut reads) = object(game, "_reads") else {
        return io.get("_nobody");
    };
    // The first reader makes the loops; `ready` counts its own pass then.
    let known = object(&reads, "_native").is_some();
    let Some(mut native) = super::bot_world::made(&mut reads)
        .and_then(|node| node.try_cast::<GSSimRosterReads>().ok())
    else {
        return io.get("_nobody");
    };
    if known {
        let passes = int(&reads.get("passes")) + 1;
        reads.set("passes", &passes.to_variant());
    }
    let records = path(game, &["match_node", "teams", "scoreboard"])
        .map_or_else(|| io.get("_no_records"), |board| board.get("_records"));
    let (ids, sides) = (who::ids(game), who::sides(game));
    let (Ok(ids), Ok(players), Ok(records), Ok(sides)) = (
        ids.try_to::<AnyArray>(),
        game.get("_players").try_to::<AnyDictionary>(),
        records.try_to::<AnyDictionary>(),
        sides.try_to::<AnyArray>(),
    ) else {
        return io.get("_nobody");
    };
    let swapped = io.get("_dod").booleanize();
    let mut native = native.bind_mut();
    native
        .map_bodies(ids, players, records, sides, swapped)
        .to_variant()
}

/// One tick of the map `world` for `living`.
fn step_world(world: &mut Gd<Object>, living: &Variant) {
    #[cfg(all(feature = "volumes", feature = "movers"))]
    crate::map_volumes::world(world, living);
    #[cfg(not(all(feature = "volumes", feature = "movers")))]
    world.call("step", std::slice::from_ref(living));
}

/// The map's logic with the living players as the bodies its movers carry, push and crush, then its bomb targets.
pub(super) fn map_io(io: &mut Gd<Object>) {
    if own_tick(io, &[]) || !io.get("is_authority").booleanize() {
        return;
    }
    let (Some(mut world), Some(mut game)) = (object(io, "world"), object(io, "game")) else {
        return;
    };
    let living = map_bodies(io, &mut game);
    step_world(&mut world, &living);
    let Some(bombs) = path(io, &["rounds", "bombs", "_native"]) else {
        return;
    };
    let (Some(clock), Some(using)) = (object(&world, "io"), object(io, "use")) else {
        return;
    };
    /// Seconds between two looks at the bots near a target.
    const EVERY_SEC: f64 = 1.0;
    let every = (float(&clock.get("rate")) * EVERY_SEC).round() as i64;
    #[cfg(feature = "volumes")]
    if let (Ok(bombs), Ok(bodies), Ok(players)) = (
        bombs.try_cast::<crate::map_bombs::GSSimMapBombs>(),
        living.try_to::<AnyArray>(),
        game.get("_players").try_to::<AnyDictionary>(),
    ) {
        crate::map_bombs::GSSimMapBombs::step(
            bombs,
            using.clone(),
            bodies,
            players,
            int(&game.get("BOT_SESSION_BASE")),
            float(&using.get("reach")),
            int(&clock.get("now")),
            every,
        );
    }
    #[cfg(not(feature = "volumes"))]
    bombs.clone().call(
        "step",
        &[
            using.to_variant(),
            living,
            game.get("_players"),
            game.get("BOT_SESSION_BASE"),
            using.get("reach"),
            clock.get("now"),
            every.to_variant(),
        ],
    );
}

/// gs-effects' clock, then the speeds it scales.
pub(super) fn effects(effects: &mut Gd<Object>, delta: f64, probe: &mut Probe) {
    if own_tick(effects, &[delta.to_variant()]) {
        return;
    }
    let (Some(mut manager), Some(mut game)) = (object(effects, "manager"), object(effects, "game"))
    else {
        return;
    };
    let lap = probe.lap_start();
    let tick = super::who::tick(&mut game).to_variant();
    static EFFECTS: Stock = Stock::new("gs_effect_manager.gd", &["advance"]);
    if EFFECTS.extends(&manager) && EFFECTS.own(&manager) == 0 {
        manager.set("_tick", &tick);
        if manager.get("authoritative").booleanize()
            && let Ok(native) = manager
                .get("_native")
                .try_to::<Gd<crate::effects::GSSimEffects>>()
        {
            native.bind().advance(manager.clone(), tick.to());
        }
    } else {
        manager.call("advance", &[tick]);
    }
    let lap = probe.lap("ef_advance", lap);
    if let Some(mut speeds) = object(effects, "_speeds") {
        let ids = super::who::ids(&mut game);
        let writes = object(effects, "FcSideLoops")
            .map_or(0.to_variant(), |loops| loops.get("speed_writes"));
        #[cfg(feature = "present")]
        if let Ok(native) = speeds
            .clone()
            .try_cast::<crate::fatal_contact::move_speed::GSSimFcMoveSpeed>()
        {
            native
                .bind()
                .apply(game, Some(manager), ids.to(), writes.to());
        } else {
            speeds.call("apply", vslice![game, manager, ids, writes]);
        }
        #[cfg(not(feature = "present"))]
        speeds.call("apply", vslice![game, manager, ids, writes]);
    }
    probe.lap("ef_move", lap);
}

/// Who watches whom. The script's `setup` says how often gs-spectate looks for a better target.
pub(super) fn spectate(spectate: &mut Gd<Object>, delta: f64) {
    if SPECTATE.own(spectate) & 8 != 0 && own_tick(spectate, &[delta.to_variant()]) {
        return;
    }
    let walk = object(spectate, "manager").and_then(|manager| {
        let native = object(&manager, "native")?;
        let walk = native.get("_walk").try_to::<Gd<GSSimSpectate>>().ok()?;
        (SPECTATORS.own(&manager) == 0).then_some((walk, manager))
    });
    match (walk, object(spectate, "game")) {
        (Some((walk, manager)), Some(mut game))
            if SPECTATE.own(spectate) == 0 && SPECTATE.extends(spectate) =>
        {
            let tick = who::tick(&mut game);
            GSSimSpectate::advance(walk, manager, tick);
        }
        _ => {
            crate::spectate_camera::host::controls::live(spectate);
        }
    }
}

/// Spawn protection and the roster's reconnect windows. Respawn timers are gs-match's.
pub(super) fn player_stack(stack: &mut Gd<Object>, game: &Gd<Object>, tick: &Variant) {
    if own_tick(stack, std::slice::from_ref(tick)) || !game.get("is_authority").booleanize() {
        return;
    }
    if let Some(mut protection) = path(stack, &["spawns", "protection"]) {
        crate::spawn_clock::protection_tick(&mut protection, int(tick));
    }
    // A held seat is minutes long, and the walk over every record finds nothing on nearly every tick.
    if int(tick) % int(&game.get("tick_rate")).max(1) == 0
        && let Some(mut roster) = object(stack, "roster")
    {
        crate::gs_player::roster_tick(&mut roster, int(tick));
    }
    if let Some(mut spectate) = object(stack, "spectate") {
        crate::spectate_camera::host::controls::step_host(&mut spectate, int(tick));
    }
}

/// Every living player over the drops, and the old ones gone. `takers` is id -> player, or a pickup's own entry.
pub(super) fn drops(drops: &mut Gd<Object>, tick: &Variant, takers: Variant) {
    if own_tick(drops, &[tick.clone(), takers.clone()])
        || !drops.get("is_authority").booleanize()
        || object(drops, "field").is_none()
    {
        return;
    }
    // Made on the first tick.
    if object(drops, "_tick_native").is_none() {
        drops.call("_native", &[]);
    }
    let (Some(native), Some(mut reads)) = (object(drops, "_tick_native"), object(drops, "_reads"))
    else {
        return;
    };
    let Some(reads) = super::bot_world::made(&mut reads) else {
        return;
    };
    if let Ok(native) = native.try_cast::<super::drops::GSSimFcDrops>() {
        native.bind().tick(drops.clone(), reads, int(tick), takers);
    }
}

/// The mode's objectives, by the native half fc_objectives.gd keeps.
pub(super) fn objectives(objectives: &mut Gd<Object>, delta: &Variant) {
    if own_tick(objectives, std::slice::from_ref(delta)) {
        return;
    }
    if let Some(mut native) = object(objectives, "_native") {
        if let Ok(driver) = native
            .clone()
            .try_cast::<super::objectives::GSSimFcObjectives>()
        {
            driver.bind().tick(objectives.clone(), delta.to::<f64>());
        } else {
            native.call("tick", &[objectives.to_variant(), delta.clone()]);
        }
    }
}
