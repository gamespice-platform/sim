//! The roster's weapon turns, flashlights and native shots around `GSSimWorld` (`sv_rust_tick`), one call each a tick.
//! Who is seated, the objects and the rules live on `fc_rust_tick.gd`, `fc_rust_weapons.gd` and `fc_rust_shots.gd`, which
//! are asked only when one of them changed.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use super::{float, global, int, object, path};
use crate::stock::Stock;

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
        guns.call("stand_down", std::slice::from_ref(&tick));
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
    object(&shots, "rust")?.call("begin", &[game.to_variant(), tick.clone()]);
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
    if object(guns, "_state").is_none() && !yes(&guns.call("_bind", &[state.to_variant()])) {
        return Some(());
    }
    let ids = game.get("_roster_ids");
    let roster = game.get("_roster").try_to::<AnyArray>().ok()?;
    let fresh = readers(guns)?.call(
        "begin",
        &[ids.clone(), roster.to_variant(), guns.get("_tried")],
    );
    let fresh = fresh.try_to::<PackedInt32Array>().unwrap_or_default();
    if !fresh.is_empty() {
        let known = ids.try_to::<PackedInt64Array>().ok()?;
        for &row in fresh.as_slice() {
            let row = row as usize;
            if let (Some(&id), Some(player)) = (known.as_slice().get(row), roster.get(row)) {
                guns.call("_seat", &[id.to_variant(), player]);
            }
        }
    }
    guns.set("_bound", &ids);
    let seated = !empty(&guns.get("_players"));
    guns.set("turns_on", &seated.to_variant());
    Some(())
}

/// Hands every seated player back to the script, once.
fn stand_down(guns: &mut Obj, tick: &Variant) {
    let seated = object(guns, "_state").is_some() || !empty(&guns.get("_players"));
    if seated || !empty(&guns.get("_tried")) {
        guns.call("stand_down", std::slice::from_ref(tick));
    }
}

/// The `GSSimRosterGuns` of these guns.
fn readers(guns: &Obj) -> Option<Obj> {
    path(guns, &["_roster", "_native"])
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
    if armed && let Some(mut readers) = readers(guns) {
        readers.call("arm", &[guns.get("_players")]);
    }
    armed
}

fn stock_arsenal(guns: &Obj) -> Option<Variant> {
    let script = object(guns, "FcRosterGuns")?;
    Some(Callable::from_object_method(&script, "is_stock_arsenal").to_variant())
}

pub(super) fn thrown_slot() -> Option<Variant> {
    Some(global("AwWeaponIds")?.call("thrown_slot", &[]))
}

/// `held` and the rows of the players who hold a throwable or whose throw is still latched.
pub(super) fn with_throwers(
    guns: &Obj,
    held: Variant,
    ids: Variant,
    players: Variant,
) -> Option<PackedInt32Array> {
    let args = [held, ids, players, thrown_slot()?, stock_arsenal(guns)?];
    readers(guns)?
        .call("join_throwers", &args)
        .try_to::<PackedInt32Array>()
        .ok()
}

/// After every player has moved: all weapon turns in one call, then one step for every flashlight due.
pub(super) fn flush(game: &Obj, commands: &Variant, delta: f64) -> Option<()> {
    let mut rust = object(game, "_rust_tick")?;
    if !yes(&rust.get("_on")) {
        return Some(());
    }
    let mut guns = object(&rust, "guns")?;
    let mut world = object(&rust, "_world")?;
    if run(game, &mut guns, &mut world, commands, delta).is_none() {
        godot_error!("GSSimFcDriver: the weapon turns lack a part");
    }
    object(&guns, "orders")?.call("clear", &[]);
    wipe(&guns, &["_ordered", "_moves"]);
    let done = world.call(
        "step_roster_lamps",
        &[
            game.get("_roster_ids"),
            game.get("_roster"),
            delta.to_variant(),
        ],
    );
    let stepped = int(&rust.get("stepped")) + int(&done).max(0);
    rust.set("stepped", &stepped.to_variant());
    Some(())
}

/// This tick's orders, by order and by the exporter that knows the weapons.
struct Orders {
    rows: Variant,
    ids: Variant,
    ordered: Variant,
    moves: Variant,
    flags: Variant,
    players: Variant,
    by_script: Variant,
    outcomes: Variant,
    at: Variant,
    tick: Variant,
    exporter: Variant,
    turned: Obj,
}

fn run(game: &Obj, guns: &mut Obj, world: &mut Obj, commands: &Variant, delta: f64) -> Option<()> {
    let mut queue = object(guns, "orders")?;
    let shots = object(guns, "shots")?;
    wipe(guns, &["_ordered", "_moves", "post_moves", "post_outcomes"]);
    let mut t = Orders {
        rows: queue.call("rows", &[]),
        ids: queue.call("ids", &[]),
        ordered: guns.get("_ordered"),
        moves: guns.get("_moves"),
        flags: PackedInt32Array::new().to_variant(),
        players: guns.get("_players"),
        by_script: guns.get("_by_script"),
        outcomes: guns.get("_outcomes"),
        at: guns.get("_at"),
        tick: game.get("_tick"),
        exporter: guns.get("_guns"),
        turned: object(guns, "_turned")?,
    };
    queue.call("hand_over", &[t.ordered.clone(), t.moves.clone()]);
    queue.call("set_roster", &[Variant::nil()]);
    object(&shots, "rust")?.call("forget", &[]);
    guns.set("post_ids", &PackedInt64Array::new().to_variant());
    if !yes(&guns.get("armed")) {
        // The loop ran unbatched, so the script took every turn.
        if yes(&guns.get("turns_on")) {
            t.turned
                .call("all_stale", &[t.players.clone(), t.exporter.clone()]);
        }
        return Some(());
    }
    guns.set("armed", &false.to_variant());
    if empty(&t.ids) && empty(&t.players) {
        return Some(());
    }
    wipe(guns, &["_by_script", "_outcomes", "_at"]);
    if send(guns, &shots, world, &mut t)? {
        take_turns(guns, &shots, world, &mut t, commands, delta)?;
    } else {
        let none = PackedInt64Array::new().to_variant();
        t.turned
            .call("owe", &[t.ids.clone(), none, t.by_script.clone()]);
    }
    end_turns(game, guns, world, &mut t)?;
    Some(())
}

/// Ends the unused turns and lists what is left for the game to post.
fn end_turns(game: &Obj, guns: &mut Obj, world: &mut Obj, t: &mut Orders) -> Option<()> {
    let left = finish(game, guns, t)?;
    let ended = int(&t.ids.call("size", &[])) - left.len() as i64;
    let mut roster = object(guns, "_roster")?;
    let total = int(&roster.get("ended")) + ended;
    roster.set("ended", &total.to_variant());
    let posted = varray![&guns.get("post_moves"), &guns.get("post_outcomes")];
    let post_ids = t.turned.call(
        "finish",
        &[
            left.to_variant(),
            t.ids.clone(),
            varray![&t.ordered, &t.moves].to_variant(),
            t.tick.clone(),
            t.by_script.clone(),
            t.outcomes.clone(),
            t.at.clone(),
            world.call("fired", &[]),
            t.exporter.clone(),
            global("GSWeaponOutcome")?.to_variant(),
            posted.to_variant(),
        ],
    );
    guns.set("post_ids", &post_ids);
    let turns = int(&guns.get("turns")) + ended + int(&t.turned.call("take_ended", &[]));
    guns.set("turns", &turns.to_variant());
    Some(())
}

/// Ends the unused turns and answers the rows a script has to end. With the stock game rules the spawn protected are
/// among them and their protection is noted, as the game's own two hooks do.
fn finish(game: &Obj, guns: &Obj, t: &Orders) -> Option<PackedInt32Array> {
    let mut native = readers(guns)?;
    let guarded = GAME.extends(game) && !yes(&game.get("shot_debug")) && GAME.own(game) == 0;
    if !guarded {
        let args = [
            t.ids.clone(),
            t.ordered.clone(),
            t.tick.clone(),
            t.by_script.clone(),
            t.outcomes.clone(),
        ];
        return native.call("finish", &args).try_to().ok();
    }
    let args = [
        t.ids.clone(),
        t.ordered.clone(),
        t.moves.clone(),
        t.tick.clone(),
        t.by_script.clone(),
        t.outcomes.clone(),
    ];
    let left = native.call("finish_guarded", &args).try_to().ok()?;
    let config = object(game, "config")?;
    let reach =
        float(&config.get("spawn_protection_move_feet")) * float(&game.get("FEET_TO_METRES"));
    let over = native.call(
        "note_guarded",
        &[
            game.get("_protect_anchor"),
            t.tick.clone(),
            config.get("spawn_protection_break"),
            reach.to_variant(),
            config.get("spawn_protection_bubble"),
        ],
    );
    let players = game.get("_players");
    for &id in over.try_to::<PackedInt64Array>().ok()?.as_slice() {
        game.clone()
            .call("end_spawn_protection", &[id.to_variant()]);
        if let Some(mut player) = super::player(&players, id)
            && let Some(mut health) = object(&player, "health")
        {
            let safe = health.call("is_protected", std::slice::from_ref(&t.tick));
            player.set("invulnerable_view", &safe);
        }
    }
    Some(left)
}

/// Everything the turns read that changed since the last tick. False: `GSSimWorld` refused the rules.
fn send(guns: &mut Obj, shots: &Obj, world: &mut Obj, t: &mut Orders) -> Option<bool> {
    let mut native = readers(guns)?;
    t.flags = native.call("look", std::slice::from_ref(&t.ordered));
    t.turned
        .call("begin", &[t.ordered.clone(), t.flags.clone()]);
    let mut exporter = super::as_object(&t.exporter)?;
    let first = t
        .ordered
        .try_to::<AnyArray>()
        .ok()?
        .get(0)
        .and_then(|first| super::as_object(&first));
    if let Some(first) = &first {
        // The exporter has to know the strike's damage type before it sends its tables.
        if int(&guns.get("_strike")) < 0
            && let Some(mut bash) = path(first, &["weapons", "_bash"])
        {
            let kind = bash.call("_strike_type", &[]);
            let strike = object(&exporter, "defs")?.call("type_of", &[kind]);
            guns.set("_strike", &strike);
        }
        tell_walls(guns, first);
    }
    prepare_shots(shots)?;
    exporter.call("refresh", &[]);
    seat_shots(guns, shots, first.as_ref())?;
    if let Some(ads) = object(guns, "_ads") {
        guns.set("_ads_revision", &ads.get("revision"));
    }
    if first.is_none() {
        return Some(true);
    }
    screen(guns, &mut native, t)?;
    if !yes(&guns.get("_rules_owed")) {
        return Some(true);
    }
    guns.set("_rules_owed", &false.to_variant());
    let strike = guns.get("_strike");
    let rules = guns.call("_turn_rules", &[strike]);
    if yes(&world.call("set_turn_rules", &[rules])) {
        return Some(true);
    }
    guns.call("rules_refused", &[]);
    Some(false)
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
    if object(&walls, "_space") != space || bound.is_some_and(|bound| bound != walls.get("_bound"))
    {
        walls.call("prepare", &[first.to_variant()]);
    }
}

/// Before the exporter's refresh: gs-combat's half on this game's combat, effects and spawn guard.
fn prepare_shots(shots: &Obj) -> Option<()> {
    let Some(mut native) = object(shots, "native") else {
        return Some(());
    };
    let game = object(shots, "_game")?;
    native.call("bind", &[game.get("combat")]);
    let effects = object(&game, "effects");
    let adjust = effects.as_ref().map_or_else(Callable::invalid, |effects| {
        Callable::from_object_method(effects, "adjust_damage")
    });
    native.set("adjust_known", &adjust.to_variant());
    native.call("prepare", &[]);
    let manager = effects.and_then(|effects| object(&effects, "manager"));
    let guard = path(&game, &["player_stack", "spawns", "protection"]);
    if manager != object(shots, "_effects_heard")
        || guard != object(shots, "_guard_heard")
        || game.get("tick_rate") != shots.get("_rate_seen")
        || game.get("loading_fn") != shots.get("_loading_heard")
    {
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
    native.call("seat", &[guns.get("_bound")]);
    Some(())
}

/// Leaves the turns gs-sim cannot take to script: unseated players, those with other sprint rules than the first, and a
/// grenade in hand (`FcGrenadeCook` cooks it, its freeze included, so script keeps the arsenal).
fn screen(guns: &mut Obj, native: &mut Obj, t: &mut Orders) -> Option<()> {
    let rules = native.call("rules", &[]);
    if rules != guns.get("_rules") {
        guns.set("_rules", &rules);
        guns.set("_rules_owed", &true.to_variant());
    }
    let gone = native.call("unseated", &[t.ids.clone(), guns.get("_seated")]);
    let held = native.call(
        "throwers",
        &[t.ordered.clone(), thrown_slot()?, stock_arsenal(guns)?],
    );
    let args = [
        t.ids.clone(),
        t.flags.clone(),
        gone,
        held,
        t.by_script.clone(),
    ];
    if yes(&t.turned.call("screen", &args)) && !yes(&guns.get("_told_sprint")) {
        guns.call("say_sprint", &[]);
    }
    Some(())
}

fn take_turns(
    guns: &Obj,
    shots: &Obj,
    world: &mut Obj,
    t: &mut Orders,
    commands: &Variant,
    delta: f64,
) -> Option<()> {
    let mut native = readers(guns)?;
    let mut exporter = super::as_object(&t.exporter)?;
    let mut claims = object(shots, "rust")?;
    let rows = claims.call(
        "claims",
        &[
            t.rows.clone(),
            ORDER.to_variant(),
            commands.clone(),
            t.tick.clone(),
        ],
    );
    world.call("set_orders", &[rows]);
    let out = native.call(
        "left_out",
        &[t.players.clone(), t.ids.clone(), t.by_script.clone()],
    );
    if !empty(&out) {
        world.call("sit_out", &[out]);
    }
    let wire = object(guns, "FcWeaponRoles")?.call("wire_ids", &[]);
    t.turned.call(
        "settle",
        &[
            world.to_variant(),
            t.ids.clone(),
            t.ordered.clone(),
            t.flags.clone(),
            guns.get("_numbers"),
            wire,
        ],
    );
    let owed = world.call("turns", &[t.tick.clone(), delta.to_variant()]);
    let healed = world.call("healed", &[]);
    t.turned.call("undo_regen", &[healed, t.players.clone()]);
    exporter.call("read_back", &[]);
    exporter.call("raise_events", &[]);
    let fired = world.call("fired", &[]);
    exporter.call("outcomes", &[fired, t.outcomes.clone(), t.at.clone()]);
    let scripted = world.call("scripted", &[]);
    t.turned.call("owe", &[owed, scripted, t.by_script.clone()]);
    claims.call(
        "fired",
        &[t.outcomes.clone(), t.at.clone(), t.by_script.clone()],
    );
    let sights = world.call("sights", &[]);
    native.call("sights", &[sights, t.players.clone(), t.by_script.clone()]);
    Some(())
}
