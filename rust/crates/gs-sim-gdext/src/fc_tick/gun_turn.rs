//! The roster's weapon turns, flashlights and native shots around `GSSimWorld` (`sv_rust_tick`), one call each a tick.
//! Who is seated, the objects and the rules live on `fc_rust_tick.gd`, `fc_rust_weapons.gd` and `fc_rust_shots.gd`, which
//! are asked only when one of them changed.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use super::{float, global, int, object, path, thrown_slot};
use crate::roster_guns::GSSimRosterGuns;
use crate::stock::Stock;
#[cfg(all(feature = "world", feature = "present"))]
use crate::{
    fatal_contact::{
        gun_orders::GSSimFcGunOrders, gun_turns::GSSimFcGunTurns, shots::GSSimFcShots,
    },
    gs_weapon::{fired::GSSimWeaponFired, seat::GSSimWeaponSeat},
    world::GSSimWorld,
};

#[cfg(all(feature = "world", feature = "present", feature = "players"))]
pub(crate) mod weapon_rows;

type Obj = Gd<Object>;

/// Ticks without a usable player state before the reason is logged; a join or leave costs one.
const WAIT_TICKS: i64 = 100;
/// Columns of one order row.
const ORDER: i64 = 10;
/// The game's hooks gs-sim answers for when it also ends the turns of the spawn protected.
static GAME: Stock = Stock::new("fc_game.gd", &["_note_protected_action", "_post_outcome"]);

fn yes(value: &Variant) -> bool {
    value.booleanize()
}

fn empty(value: &Variant) -> bool {
    value.call("is_empty", &[]).booleanize()
}

fn wipe(of: &Obj, names: &[&str]) {
    for name in names {
        of.get(*name).call("clear", &[]);
    }
}

/// Before the players' turns: who has the flashlight and the weapon turn taken here this tick.
pub(super) fn begin(game: &Obj, authority: bool) -> Option<()> {
    let mut rust = object(game, "_rust_tick")?;
    let want = authority && yes(&rust.get("enabled"));
    let was = yes(&rust.get("_on"));
    if !want && !was {
        return Some(());
    }
    let mut guns = object(&rust, "guns")?;
    let on = want && (object(&rust, "_world").is_some() || yes(&rust.call("_open", &[])));
    if on != was {
        rust.set("_on", &on.to_variant());
    }
    let tick = game.get("_tick");
    if on {
        if !yes(&rust.get("_told")) {
            rust.call("tell_blockers", &[game.get("combat")]);
        }
    } else {
        stand_down(&mut guns, &tick);
        guns.set("turns_on", &false.to_variant());
    }
    let gen_now = game.get("_roster_gen");
    if gen_now != rust.get("_lamp_gen") || on != yes(&rust.get("_lamp_on")) {
        rust.set("_lamp_gen", &gen_now);
        rust.set("_lamp_on", &on.to_variant());
        super::who::mark_lamps(&mut rust, &game.get("_roster"), on);
    }
    if !on {
        return Some(());
    }
    let mut shots = object(&guns, "shots")?;
    shots.set("_game", &game.to_variant());
    #[cfg(all(feature = "world", feature = "present"))]
    object(&shots, "rust")?
        .try_cast::<GSSimFcShots>()
        .ok()?
        .bind()
        .begin(game.clone(), int(&tick));
    seat(game, &rust, &mut guns, &tick)
}

/// Seats who can be: the weapon turns wait while the player state does not hold this roster.
fn seat(game: &Obj, rust: &Obj, guns: &mut Obj, tick: &Variant) -> Option<()> {
    guns.set("armed", &false.to_variant());
    guns.set("turns_on", &false.to_variant());
    let native = object(game, "_native_tick")?;
    let state = object(&native, "state").filter(|_| {
        yes(&native.get("_state_ok")) && native.get("_state_gen") == game.get("_roster_gen")
    });
    let broken = !empty(&guns.get("_broken"));
    let Some(state) = state.filter(|_| !broken) else {
        let waited = int(&guns.get("_waited")) + 1;
        guns.set("_waited", &waited.to_variant());
        if waited == WAIT_TICKS && !broken {
            guns.call("say_waiting", &[]);
        }
        stand_down(guns, tick);
        return Some(());
    };
    guns.set("_waited", &0_i64.to_variant());
    if object(guns, "_guns").is_none() && !yes(&guns.call("_open", &[rust.get("_world")])) {
        return Some(());
    }
    if object(guns, "_state").as_ref() != Some(&state) || stale_rules(guns) {
        stand_down(guns, tick);
    }
    if object(guns, "_state").is_none() {
        #[cfg(all(feature = "world", feature = "present", feature = "players"))]
        let bound = weapon_rows::bind(guns, &state);
        #[cfg(not(all(feature = "world", feature = "present", feature = "players")))]
        let bound = yes(&guns.call("_bind", &[state.to_variant()]));
        if !bound {
            return Some(());
        }
    }
    let ids = game.get("_roster_ids");
    let roster = game.get("_roster").try_to::<AnyArray>().ok()?;
    let fresh = readers(guns)?.bind().begin(
        ids.try_to().ok()?,
        roster.clone(),
        guns.get("_tried").try_to().ok()?,
    );
    if !fresh.is_empty() {
        let known = ids.try_to::<PackedInt64Array>().ok()?;
        for &row in fresh.as_slice() {
            let row = row as usize;
            if let (Some(&id), Some(player)) = (known.as_slice().get(row), roster.get(row)) {
                #[cfg(all(feature = "world", feature = "present", feature = "players"))]
                weapon_rows::seat_player(guns, id, &player);
                #[cfg(not(all(feature = "world", feature = "present", feature = "players")))]
                guns.call("_seat", &vslice![id, player]);
            }
        }
    }
    guns.set("_bound", &ids);
    let seated = !empty(&guns.get("_players"));
    guns.set("turns_on", &seated.to_variant());
    Some(())
}

/// A paused or retired exporter must give the rig the last command and
/// trigger edge before the player can take another turn.
fn stand_down(guns: &mut Obj, tick: &Variant) {
    let seated = object(guns, "_state").is_some() || !empty(&guns.get("_players"));
    if !seated && empty(&guns.get("_tried")) {
        return;
    }
    static GUNS: Stock = Stock::new("fc_rust_weapons.gd", &["stand_down", "_forget_orders"]);
    if !GUNS.extends(guns) || GUNS.own(guns) != 0 {
        guns.call("stand_down", std::slice::from_ref(tick));
        return;
    }
    if let Some(mut orders) = object(guns, "orders") {
        #[cfg(all(feature = "world", feature = "present"))]
        if let Ok(native) = orders
            .clone()
            .try_cast::<crate::fatal_contact::gun_orders::GSSimFcGunOrders>()
        {
            native.bind().clear();
        } else {
            orders.call("clear", &[]);
        }
        #[cfg(not(all(feature = "world", feature = "present")))]
        orders.call("clear", &[]);
    }
    wipe(guns, &["_ordered", "_moves", "_tried"]);
    guns.set("_state", &Variant::nil());
    if let Some(mut readers) = readers(guns) {
        readers.bind_mut().clear();
    }
    let players = guns.get("_players").to::<AnyDictionary>();
    if players.is_empty() {
        return;
    }
    for value in players.values_array().iter_shared() {
        let Some(mut player) = super::as_object(&value) else {
            continue;
        };
        player.set("rust_turn", &false.to_variant());
        if let (Some(mut weapons), Some(arsenal), Some(command)) = (
            object(&player, "weapons"),
            object(&player, "arsenal"),
            object(&player, "_command"),
        ) {
            weapons.set("_previous_command", &crate::command_copy::of(&command));
            weapons.set("_charge_started", &arsenal.get("_charge_started"));
            weapons.set(
                "_trigger_down",
                &(int(&command.get("buttons")) & 1 != 0).to_variant(),
            );
        }
    }
    wipe(guns, &["_players"]);
    if let Some(mut host) = object(guns, "_guns") {
        static HOST: Stock = Stock::new("gs_weapon_native_world.gd", &["clear"]);
        if !HOST.extends(&host) || HOST.own(&host) != 0 {
            host.call("clear", &[]);
            return;
        }
        for id in host
            .get("_arsenals")
            .to::<AnyDictionary>()
            .keys_array()
            .iter_shared()
        {
            crate::gs_weapon::seat::unseat(&mut host, int(&id));
        }
    }
}

/// The `GSSimRosterGuns` of these guns.
fn readers(guns: &Obj) -> Option<Gd<GSSimRosterGuns>> {
    path(guns, &["_roster", "_native"])?.try_cast().ok()
}

/// Whether the numbers every seated player shares changed (a tuning console, a new tick rate): all go over again.
fn stale_rules(guns: &Obj) -> bool {
    let Ok(players) = guns.get("_players").try_to::<AnyDictionary>() else {
        return false;
    };
    let Some((_, first)) = players.iter_shared().next() else {
        return false;
    };
    let Some(first) = super::as_object(&first) else {
        return false;
    };
    let ads = object(guns, "_ads");
    first.get("_tick_rate") != guns.get("_rate")
        || object(&first, "ads_rules") != ads
        || ads.is_some_and(|ads| ads.get("revision") != guns.get("_ads_revision"))
}

/// The batched loop is about to run: the seated players' turns are left for [`flush`]. Not under
/// `FcPlayerBody.lane_verify`: a turn taken there asks no lane, so there would be none to compare.
pub(super) fn arm(guns: &mut Obj) -> bool {
    let verify = object(guns, "FcPlayerBody").is_some_and(|body| yes(&body.get("lane_verify")));
    let armed = yes(&guns.get("turns_on")) && !verify;
    guns.set("armed", &armed.to_variant());
    if armed
        && let Some(readers) = readers(guns)
        && let Ok(players) = guns.get("_players").try_to()
    {
        readers.bind().arm(players);
    }
    armed
}

fn stock_arsenal(guns: &Obj) -> Option<Callable> {
    let script = object(guns, "FcRosterGuns")?;
    Some(Callable::from_object_method(&script, "is_stock_arsenal"))
}

/// `held` and the rows of the players who hold a throwable or whose throw is still latched.
pub(super) fn with_throwers(
    guns: &Obj,
    held: Variant,
    ids: Variant,
    players: Variant,
) -> Option<PackedInt32Array> {
    Some(readers(guns)?.bind_mut().join_throwers(
        held.try_to().ok()?,
        ids.try_to().ok()?,
        players.try_to().ok()?,
        int(&thrown_slot()?),
        stock_arsenal(guns)?,
    ))
}

/// After every player has moved: all weapon turns in one call, then one step for every flashlight due.
pub(super) fn flush(game: &Obj, commands: &Variant, delta: f64) -> Option<()> {
    let mut rust = object(game, "_rust_tick")?;
    if !yes(&rust.get("_on")) {
        return Some(());
    }
    #[cfg(all(feature = "world", feature = "present"))]
    {
        let mut guns = object(&rust, "guns")?;
        let mut world = object(&rust, "_world")?.try_cast::<GSSimWorld>().ok()?;
        let queue = object(&guns, "orders")?
            .try_cast::<GSSimFcGunOrders>()
            .ok()?;
        if run(game, &mut guns, &mut world, &queue, commands, delta).is_none() {
            godot_error!("GSSimFcDriver: the weapon turns lack a part");
        }
        queue.bind().clear();
        wipe(&guns, &["_ordered", "_moves"]);
        let done = world.bind_mut().step_roster_lamps(
            game.get("_roster_ids").try_to().ok()?,
            game.get("_roster").try_to().ok()?,
            delta,
        );
        let stepped = int(&rust.get("stepped")) + done.max(0);
        rust.set("stepped", &stepped.to_variant());
    }
    Some(())
}

#[cfg(all(feature = "world", feature = "present"))]
/// This tick's orders, by order and by the exporter that knows the weapons.
struct Orders {
    rows: PackedFloat64Array,
    ids: PackedInt64Array,
    ordered: AnyArray,
    moves: AnyArray,
    flags: PackedInt32Array,
    players: AnyDictionary,
    by_script: AnyDictionary,
    outcomes: AnyDictionary,
    at: AnyDictionary,
    tick: i64,
    exporter: Obj,
    turned: Gd<GSSimFcGunTurns>,
    claims: Gd<GSSimFcShots>,
    readers: Gd<GSSimRosterGuns>,
}

#[cfg(all(feature = "world", feature = "present"))]
fn run(
    game: &Obj,
    guns: &mut Obj,
    world: &mut Gd<GSSimWorld>,
    queue: &Gd<GSSimFcGunOrders>,
    commands: &Variant,
    delta: f64,
) -> Option<()> {
    let shots = object(guns, "shots")?;
    wipe(guns, &["_ordered", "_moves", "post_moves", "post_outcomes"]);
    let ordered = guns.get("_ordered");
    let moves = guns.get("_moves");
    let rows = queue.bind().rows();
    let ids = queue.bind().ids();
    queue.bind().hand_over(ordered.clone(), moves.clone());
    queue.bind().set_roster(None);
    let claims = object(&shots, "rust")?.try_cast::<GSSimFcShots>().ok()?;
    claims.bind().forget();
    guns.set("post_ids", &PackedInt64Array::new().to_variant());
    let turned = object(guns, "_turned")?
        .try_cast::<GSSimFcGunTurns>()
        .ok()?;
    let players = guns.get("_players").try_to::<AnyDictionary>().ok()?;
    let exporter = object(guns, "_guns");
    if !yes(&guns.get("armed")) {
        if yes(&guns.get("turns_on")) {
            turned.bind().all_stale(players, exporter?)
        }
        return Some(());
    }
    guns.set("armed", &false.to_variant());
    if ids.is_empty() && players.is_empty() {
        return Some(());
    }
    wipe(guns, &["_by_script", "_outcomes", "_at"]);
    let mut t = Orders {
        rows,
        ids,
        ordered: ordered.try_to().ok()?,
        moves: moves.try_to().ok()?,
        flags: PackedInt32Array::new(),
        players,
        by_script: guns.get("_by_script").try_to().ok()?,
        outcomes: guns.get("_outcomes").try_to().ok()?,
        at: guns.get("_at").try_to().ok()?,
        tick: int(&game.get("_tick")),
        exporter: exporter?,
        turned,
        claims,
        readers: readers(guns)?,
    };
    if send(guns, &shots, world, &mut t)? {
        take_turns(guns, world, &mut t, commands, delta)?;
    } else {
        t.turned
            .bind()
            .owe(t.ids.clone(), PackedInt64Array::new(), t.by_script.clone());
    }
    end_turns(game, guns, world, &mut t)
}

#[cfg(all(feature = "world", feature = "present"))]
fn end_turns(game: &Obj, guns: &mut Obj, world: &Gd<GSSimWorld>, t: &mut Orders) -> Option<()> {
    let left = finish(game, guns, t)?;
    let ended = t.ids.len() as i64 - left.len() as i64;
    let mut roster = object(guns, "_roster")?;
    let total = int(&roster.get("ended")) + ended;
    roster.set("ended", &total.to_variant());
    let posted = varray![&guns.get("post_moves"), &guns.get("post_outcomes")];
    let lists = varray![&t.ordered.to_variant(), &t.moves.to_variant()];
    let post_ids = t.turned.bind().finish(
        left,
        t.ids.clone(),
        lists.upcast_any_array(),
        t.tick,
        t.by_script.clone(),
        t.outcomes.clone(),
        t.at.clone(),
        world.bind().fired(),
        t.exporter.clone(),
        global("GSWeaponOutcome")?,
        posted.upcast_any_array(),
    );
    guns.set("post_ids", &post_ids.to_variant());
    let turns = int(&guns.get("turns")) + ended + t.turned.bind().take_ended();
    guns.set("turns", &turns.to_variant());
    Some(())
}

#[cfg(all(feature = "world", feature = "present"))]
fn finish(game: &Obj, guns: &Obj, t: &mut Orders) -> Option<PackedInt32Array> {
    let guarded = GAME.extends(game) && !yes(&game.get("shot_debug")) && GAME.own(game) == 0;
    if !guarded {
        return Some(t.readers.bind_mut().finish(
            t.ids.clone(),
            t.ordered.clone(),
            t.tick,
            t.by_script.clone(),
            t.outcomes.clone(),
        ));
    }
    let left = t.readers.bind_mut().finish_guarded(
        t.ids.clone(),
        t.ordered.clone(),
        t.moves.clone(),
        t.tick,
        t.by_script.clone(),
        t.outcomes.clone(),
    );
    let config = object(game, "config")?;
    let reach =
        float(&config.get("spawn_protection_move_feet")) * float(&game.get("FEET_TO_METRES"));
    let over = t.readers.bind_mut().note_guarded(
        game.get("_protect_anchor").try_to().ok()?,
        t.tick,
        int(&config.get("spawn_protection_break")),
        reach,
        yes(&config.get("spawn_protection_bubble")),
    );
    let players = game.get("_players");
    for &id in over.as_slice() {
        crate::fatal_contact::posts::protection::end(game, id);
        if let Some(mut player) = super::player(&players, id)
            && let Some(health) = object(&player, "health")
        {
            let safe = int(&health.get("invulnerable_until_tick")) >= t.tick;
            player.set("invulnerable_view", &safe.to_variant());
        }
    }
    Some(left)
}

#[cfg(all(feature = "world", feature = "present"))]
fn send(guns: &mut Obj, shots: &Obj, world: &mut Gd<GSSimWorld>, t: &mut Orders) -> Option<bool> {
    t.flags = t.readers.bind_mut().look(t.ordered.clone());
    t.turned.bind().begin(t.ordered.clone(), t.flags.clone());
    let first = t.ordered.get(0).and_then(|v| super::as_object(&v));
    if let Some(first) = &first {
        if int(&guns.get("_strike")) < 0
            && let Some(mut bash) = path(first, &["weapons", "_bash"])
        {
            let kind = crate::gs_weapon::strike(&mut bash);
            let strike =
                crate::gs_weapon::definitions::type_of(&mut object(&t.exporter, "defs")?, &kind);
            guns.set("_strike", &strike.to_variant());
        }
        tell_walls(guns, first);
    }
    prepare_shots(shots)?;
    refresh(&mut t.exporter)?;
    seat_shots(guns, shots, first.as_ref())?;
    if let Some(ads) = object(guns, "_ads") {
        guns.set("_ads_revision", &ads.get("revision"));
    }
    if first.is_none() {
        return Some(true);
    }
    screen(guns, t)?;
    if !yes(&guns.get("_rules_owed")) {
        return Some(true);
    }
    guns.set("_rules_owed", &false.to_variant());
    let rules = guns.get("_rules").try_to::<Vector3>().ok()?;
    let mut table = VarDictionary::new();
    table.set("settle_slack", rules.x as i64);
    table.set("sprint_blocks_aim", false);
    table.set("sprint_blocks_fire", rules.y != 0.0);
    table.set("sprint_shot_follows_barrel", rules.z != 0.0);
    let bash = guns.get("_bash_row").try_to::<PackedFloat64Array>().ok()?;
    if let Some([a, b, c]) = bash.as_slice().first_chunk::<3>() {
        table.set(
            "bash",
            PackedFloat64Array::from(
                &[*a, *b, *c, float(&guns.get("_strike")), 22.0, 3.0, 0.8, 0.0][..],
            ),
        );
    }
    if world
        .bind_mut()
        .set_turn_rules(table.upcast_any_dictionary())
    {
        return Some(true);
    }
    guns.call("rules_refused", &[]);
    Some(false)
}

#[cfg(all(feature = "world", feature = "present"))]
fn refresh(exporter: &mut Obj) -> Option<()> {
    let seat = object(exporter, "_seat")?
        .try_cast::<GSSimWeaponSeat>()
        .ok()?;
    let epoch = object(exporter, "_Epoch")?.get("value");
    if exporter.get("_epoch") != epoch {
        exporter.set("_epoch", &epoch);
        seat.bind().resend_tuned(exporter.clone());
    }
    if !exporter
        .get("_stale")
        .try_to::<AnyDictionary>()
        .ok()?
        .is_empty()
    {
        seat.bind().refresh(exporter.clone());
    }
    Some(())
}

/// Where walls are looked for: `fc_rust_walls.gd` tells the world when the space or a switch changed.
fn tell_walls(guns: &Obj, first: &Obj) {
    let Some(mut walls) = object(guns, "_walls") else {
        return;
    };
    if object(&walls, "_world").is_none() {
        return;
    }
    let space = first
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .filter(|p| p.upcast_ref::<Node>().is_inside_tree())
        .and_then(|p| p.get_world_3d())
        .map(|space| space.upcast::<Object>());
    let bound = global("AwWallSlam").map(|slam| slam.get("bound_first"));
    if object(&walls, "_space") != space
        || bound
            .as_ref()
            .is_some_and(|bound| *bound != walls.get("_bound"))
    {
        #[cfg(all(feature = "world", feature = "arms", feature = "world_hold"))]
        if let Some(mut world) = object(&walls, "_world")
            .and_then(|world| world.try_cast::<crate::world::GSSimWorld>().ok())
        {
            let bound = bound.map_or_else(|| walls.get("_bound").booleanize(), |v| v.booleanize());
            walls.set("_space", &space.to_variant());
            walls.set("_bound", &bound.to_variant());
            world
                .bind_mut()
                .set_wall_rules(space.and_then(|world| world.try_cast().ok()), bound);
            return;
        }
        walls.call("prepare", &[first.to_variant()]);
    }
}

/// Before the exporter's refresh: gs-combat's half on this game's combat, effects and spawn guard.
fn prepare_shots(shots: &Obj) -> Option<()> {
    let Some(mut native) = object(shots, "native") else {
        return Some(());
    };
    let game = object(shots, "_game")?;
    #[cfg(all(feature = "world", feature = "present"))]
    crate::fatal_contact::shots::dispatch::bind(&mut native, game.get("combat"));
    #[cfg(not(all(feature = "world", feature = "present")))]
    native.call("bind", &[game.get("combat")]);
    let effects = object(&game, "effects");
    let adjust = effects.as_ref().map_or_else(Callable::invalid, |effects| {
        Callable::from_object_method(effects, "adjust_damage")
    });
    native.set("adjust_known", &adjust.to_variant());
    #[cfg(all(feature = "world", feature = "present"))]
    crate::fatal_contact::shots::dispatch::prepare(&mut native);
    #[cfg(not(all(feature = "world", feature = "present")))]
    native.call("prepare", &[]);
    let manager = effects.and_then(|effects| object(&effects, "manager"));
    let guard = path(&game, &["player_stack", "spawns", "protection"]);
    if manager != object(shots, "_effects_heard")
        || guard != object(shots, "_guard_heard")
        || game.get("tick_rate") != shots.get("_rate_seen")
        || game.get("loading_fn") != shots.get("_loading_heard")
    {
        #[cfg(all(feature = "world", feature = "present"))]
        crate::fatal_contact::shots::dispatch::hear(shots, manager, guard, &game);
        #[cfg(not(all(feature = "world", feature = "present")))]
        shots.clone().call("hear_standings", &[]);
    }
    Some(())
}

/// After the refresh, before the orders: every player's hit boxes and target.
fn seat_shots(guns: &Obj, shots: &Obj, first: Option<&Obj>) -> Option<()> {
    let Some(mut native) = object(shots, "native") else {
        return Some(());
    };
    if let Some(tune) = first.and_then(|first| path(first, &["controller", "tunables"])) {
        let ours = object(shots, "FcTunables")?;
        let lift = float(&ours.get("avatar_crouch_zone_lift_units")).max(0.0);
        let crouch =
            float(&tune.get("crouch_height")) + lift * float(&ours.get("avatar_unit_metres"));
        let ratio = (crouch / float(&tune.get("stand_height")).max(0.01)).clamp(0.0, 1.0);
        native.set("crouch_ratio", &ratio.to_variant());
    }
    #[cfg(all(feature = "world", feature = "present"))]
    crate::fatal_contact::shots::dispatch::seat(&mut native, guns.get("_bound"));
    #[cfg(not(all(feature = "world", feature = "present")))]
    native.call("seat", &[guns.get("_bound")]);
    Some(())
}

/// Leaves the turns gs-sim cannot take to script: unseated players, those with other sprint rules than the first, and a
/// grenade in hand (`FcGrenadeCook` cooks it, its freeze included, so script keeps the arsenal).
#[cfg(all(feature = "world", feature = "present"))]
fn screen(guns: &mut Obj, t: &mut Orders) -> Option<()> {
    let rules = t.readers.bind().rules().to_variant();
    if rules != guns.get("_rules") {
        guns.set("_rules", &rules);
        guns.set("_rules_owed", &true.to_variant());
    }
    let gone = t
        .readers
        .bind()
        .unseated(t.ids.clone(), guns.get("_seated").try_to().ok()?);
    let held = t.readers.bind_mut().throwers(
        t.ordered.clone(),
        int(&thrown_slot()?),
        stock_arsenal(guns)?,
    );
    if t.turned.bind().screen(
        t.ids.clone(),
        t.flags.clone(),
        gone,
        held,
        t.by_script.clone(),
    ) && !yes(&guns.get("_told_sprint"))
    {
        guns.call("say_sprint", &[]);
    }
    Some(())
}

#[cfg(all(feature = "world", feature = "present"))]
fn take_turns(
    guns: &Obj,
    world: &mut Gd<GSSimWorld>,
    t: &mut Orders,
    commands: &Variant,
    delta: f64,
) -> Option<()> {
    let rows = t.claims.bind().claims(
        std::mem::take(&mut t.rows),
        ORDER,
        commands.try_to().ok()?,
        t.tick,
    );
    world.bind_mut().set_orders(rows);
    let out = t
        .readers
        .bind()
        .left_out(t.players.clone(), t.ids.clone(), t.by_script.clone());
    if !out.is_empty() {
        world.bind_mut().sit_out(out);
    }
    let roles = object(guns, "FcWeaponRoles")?;
    let wire = super::roles::wire_ids(&roles)?;
    t.turned.bind().settle(
        world.clone().upcast::<Object>(),
        t.ids.clone(),
        t.ordered.clone(),
        t.flags.clone(),
        guns.get("_numbers").try_to().ok()?,
        wire,
    );
    let owed = world.bind_mut().turns(t.tick, delta);
    let healed = world.bind().healed();
    t.turned.bind().undo_regen(healed, t.players.clone());
    let seat = object(&t.exporter, "_seat")?
        .try_cast::<GSSimWeaponSeat>()
        .ok()?;
    seat.bind().read_back(t.exporter.clone());
    let arsenals = t.exporter.get("_arsenals").try_to::<AnyDictionary>().ok()?;
    let defs = object(&t.exporter, "defs")?;
    GSSimWorld::raise_events(
        world.clone(),
        arsenals.clone(),
        defs.get("pools").try_to().ok()?,
    );
    let fired = world.bind().fired();
    let native = if let Some(fired) = object(&t.exporter, "_fired") {
        fired.try_cast::<GSSimWeaponFired>().ok()?
    } else {
        let mut native = GSSimWeaponFired::new_gd();
        native.bind_mut().setup(
            global("GSWeaponOutcome")?,
            global("GSShot")?,
            global("GSWeaponSpawn")?,
        );
        t.exporter.set("_fired", &native.to_variant());
        native
    };
    native.bind().outcomes(
        fired,
        world.bind().rays(),
        world.bind().stopped(),
        arsenals,
        defs.get("defs").try_to().ok()?,
        defs.get("types").try_to().ok()?,
        defs.get("projectiles").try_to().ok()?,
        t.outcomes.clone(),
        t.at.clone(),
    );
    let scripted = world.bind().scripted();
    t.turned.bind().owe(owed, scripted, t.by_script.clone());
    t.claims
        .bind()
        .fired(t.outcomes.clone(), t.at.clone(), t.by_script.clone());
    t.readers.bind().sights(
        world.bind().sights(),
        t.players.clone(),
        t.by_script.clone(),
    );
    Some(())
}

/// Projectiles emitted by one outcome. The Flying class is the layer's own.
pub(crate) fn launches(layer: &mut Obj, outcome: &Obj) {
    static PROJECTILES: Stock = Stock::new("fc_projectiles.gd", &["accept"]);
    if !PROJECTILES.extends(layer) || PROJECTILES.own(layer) != 0 {
        layer.call("accept", &vslice![outcome]);
        return;
    }
    let Ok(spawns) = outcome.get("spawns").try_to::<AnyArray>() else {
        return;
    };
    if spawns.is_empty() {
        return;
    }
    let Some(mut script) = layer.get_script() else {
        return;
    };
    let mut flying = loop {
        if let Some(class) = script
            .get_script_constant_map()
            .get("Flying")
            .and_then(|v| v.try_to::<Obj>().ok())
        {
            break class;
        }
        let Some(base) = script.get_base_script() else {
            return;
        };
        script = base;
    };
    for mut spawn in spawns.iter_shared().filter_map(|v| super::as_object(&v)) {
        if let Some(mut row) = super::as_object(&flying.call("new", &[])) {
            super::launch::launch(layer, &mut spawn, &mut row);
        }
    }
}
