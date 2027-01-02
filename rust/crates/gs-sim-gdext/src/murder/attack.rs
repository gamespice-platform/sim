//! The weapon and the gun: the draw, the stab, the shot, what lies between two people, and where somebody was when
//! the attacker saw them. A method a subclass declares again is called instead of the one here.
use super::body;
use super::tick::GSSimMurderTick;
use super::world::{GSSimMmGame, flag, native, now, players, sides, whole};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use crate::unlag::GSSimUnlagRing;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
type Obj = Gd<Object>;

/// `MmGame.MURDERERS` and `MmGame.Phase.PLAY`.
const MURDERERS: i64 = 2;
const PLAY: i64 = 2;
/// Where a shot is drawn to on the body it hits.
const CHEST: Vector3 = Vector3::new(0.0, 1.2, 0.0);
/// `MmGame.DIED_STABBED`, `DIED_SHOT` and `DIED_SLAIN`.
const STABBED: &str = "stabbed";
const SHOT: &str = "shot";
const SLAIN: &str = "slain";

static GAME: Stock = Stock::new(
    "mm_game.gd",
    &[
        "weapon_id",
        "weapon_name",
        "melee_reach",
        "melee_cooldown",
        "set_weapon_drawn",
        "attack_now",
        "_stab",
        "_shoot",
        "stab_target",
        "shot_target",
        "_wall_along",
        "_kill",
        "unlag_tick_for",
        "body_position",
    ],
);
const ID: u32 = 1;
const NAME: u32 = 1 << 1;
const REACH: u32 = 1 << 2;
const COOLDOWN: u32 = 1 << 3;
const DRAW: u32 = 1 << 4;
const ATTACK: u32 = 1 << 5;
const STAB: u32 = 1 << 6;
const SHOOT: u32 = 1 << 7;
const STAB_TARGET: u32 = 1 << 8;
const SHOT_TARGET: u32 = 1 << 9;
const WALL: u32 = 1 << 10;
const KILL: u32 = 1 << 11;
const UNLAG: u32 = 1 << 12;
const BODY: u32 = 1 << 13;

fn owns(game: &Obj, hook: u32) -> bool {
    GAME.own(game) & hook != 0
}

fn config(game: &Obj, name: &str) -> f64 {
    obj(game, "config").map_or(0.0, |config| num(&config, name))
}

fn rule(game: &Obj, name: &str) -> bool {
    obj(game, "config").is_some_and(|config| flag(&config, name))
}

fn person(game: &Obj, id: &Variant) -> Option<Obj> {
    players(game).get(id)?.try_to::<Obj>().ok()
}

fn team(game: &Obj, id: &Variant) -> i64 {
    sides(game)
        .get(id)
        .and_then(|side| side.try_to_relaxed::<i64>().ok())
        .unwrap_or(0)
}

fn state(player: &Obj) -> Option<Obj> {
    obj(player, "controller").and_then(|c| obj(&c, "state"))
}

fn feet(player: &Obj) -> Vector3 {
    state(player).map_or(Vector3::ZERO, |s| s.get("position").to())
}

/// Their eye and the way they look.
fn sight(player: &mut Obj) -> Option<(Vector3, Vector3)> {
    let state = state(player)?;
    let at = state.get("position").to::<Vector3>();
    let height = body::eye_height(player, &state) as f32;
    Some((
        at + Vector3::new(0.0, height, 0.0),
        body::aim(player, &state),
    ))
}

// The weapon.

fn table(game: &Obj) -> AnyDictionary {
    game.get("weapon_table").to::<AnyDictionary>()
}

fn stock_weapon_id(game: &Obj) -> StringName {
    let chosen = obj(game, "config")
        .map(|c| StringName::from(&c.get("murderer_weapon").stringify().to_string()))
        .filter(|id| table(game).contains_key(&id.to_variant()));
    chosen.unwrap_or_else(|| StringName::from("knife"))
}

fn weapon_id(game: &mut Obj) -> StringName {
    if owns(game, ID) {
        return game.call("weapon_id", &[]).to();
    }
    stock_weapon_id(game)
}

/// `name`, `reach` or `cooldown` of the weapon carried.
fn weapon(game: &mut Obj, key: &str) -> Variant {
    let id = weapon_id(game).to_variant();
    let all = table(game);
    all.get(&id)
        .or_else(|| all.get(&StringName::from("knife").to_variant()))
        .and_then(|row| row.try_to::<AnyDictionary>().ok())
        .and_then(|row| row.get(&key.to_variant()))
        .unwrap_or_default()
}

fn stock_measure(game: &mut Obj, setting: &str, key: &str) -> f64 {
    let set = config(game, setting);
    if set > 0.0 {
        return set;
    }
    crate::game_frame::float(&weapon(game, key))
}

fn melee_reach(game: &mut Obj) -> f64 {
    if owns(game, REACH) {
        return game.call("melee_reach", &[]).to();
    }
    stock_measure(game, "melee_range", "reach")
}

fn melee_cooldown(game: &mut Obj) -> f64 {
    if owns(game, COOLDOWN) {
        return game.call("melee_cooldown", &[]).to();
    }
    stock_measure(game, "melee_cooldown", "cooldown")
}

/// The murderer's weapon by name; a game that overrides `weapon_name` has its own called.
pub(crate) fn weapon_name(game: &mut Obj) -> GString {
    if owns(game, NAME) {
        game.call("weapon_name", &[]).stringify()
    } else {
        weapon(game, "name").stringify()
    }
}

/// Draws or holsters `id`'s weapon. Refused in the grace, and for anybody but a murderer.
fn stock_draw(game: &mut Obj, id: &Variant, drawn: bool) -> bool {
    let Some(mut player) = person(game, id) else {
        return false;
    };
    if team(game, id) != MURDERERS || !body::alive(&mut player) || flag(&player, "watching") {
        return false;
    }
    if drawn && whole(game, "phase") != PLAY {
        let line = format!(
            "You cannot draw your {} yet.",
            weapon_name(game).to_string().to_lowercase()
        );
        game.emit_signal("refused", &[id.clone(), line.to_variant()]);
        return false;
    }
    if flag(&player, "weapon_drawn") == drawn {
        return true;
    }
    let since = if drawn { now(game) } else { -1.0 };
    player.set("weapon_drawn", &drawn.to_variant());
    player.set("drawn_at", &since.to_variant());
    game.emit_signal("weapon_changed", &[id.clone(), drawn.to_variant()]);
    true
}

pub(super) fn draw(game: &mut Obj, id: &Variant, drawn: bool) {
    if owns(game, DRAW) {
        game.call("set_weapon_drawn", &[id.clone(), drawn.to_variant()]);
    } else {
        stock_draw(game, id, drawn);
    }
}

// The attack.

pub(super) fn attack(game: &mut Obj, id: &Variant) {
    if owns(game, ATTACK) {
        game.call("attack_now", std::slice::from_ref(id));
    } else {
        stock_attack(game, id);
    }
}

/// A stab for a murderer with the weapon out, a shot for whoever holds the gun.
fn stock_attack(game: &mut Obj, id: &Variant) -> bool {
    let Some(mut player) = person(game, id) else {
        return false;
    };
    if !body::alive(&mut player) || flag(&player, "watching") || whole(game, "phase") != PLAY {
        return false;
    }
    let now = now(game);
    if now < num(&player, "ready_at") {
        return false;
    }
    if flag(&player, "has_gun") {
        if owns(game, SHOOT) {
            game.call("_shoot", vslice![player]);
        } else {
            shoot(game, player);
        }
        return true;
    }
    if team(game, id) == MURDERERS
        && flag(&player, "weapon_drawn")
        && now - num(&player, "drawn_at") >= config(game, "draw_seconds")
    {
        if owns(game, STAB) {
            game.call("_stab", vslice![player]);
        } else {
            stab(game, player);
        }
        return true;
    }
    false
}

/// The attack counted, and when the next may come.
fn spend(game: &Obj, by: &mut Obj, cooldown: f64) {
    let now = now(game);
    by.set("ready_at", &(now + cooldown).to_variant());
    by.set("attacked_at", &now.to_variant());
    let attacks = whole(by, "attacks") + 1;
    by.set("attacks", &attacks.to_variant());
}

/// Everybody else goes back to where `by` saw them until the target is chosen.
fn rewind(game: &mut Obj, by: &Obj) {
    let at = if owns(game, UNLAG) {
        game.call("unlag_tick_for", vslice![*by]).to::<f64>()
    } else {
        unlag_tick(game, by)
    };
    game.set("_rewind_to", &at.to_variant());
}

fn present(game: &mut Obj) {
    game.set("_rewind_to", &(-1.0_f64).to_variant());
}

/// The nearest living somebody within reach of the murderer's eye, inside the cone, with nothing solid between. A swing at
/// nobody still costs the cooldown and is still seen.
fn stab(game: &mut Obj, mut by: Obj) {
    let cooldown = melee_cooldown(game);
    spend(game, &mut by, cooldown);
    rewind(game, &by);
    let victim = if owns(game, STAB_TARGET) {
        game.call("stab_target", vslice![by]).try_to::<Obj>().ok()
    } else {
        stab_target(game, &by)
    };
    present(game);
    game.emit_signal("struck", &[by.get("player_id")]);
    if let Some(victim) = victim {
        kill(game, victim, Some(&by), STABBED);
    }
}

/// Who a blow can meet: everybody, their sides, where they were, and this game's two rules.
fn people(game: &Obj) -> VarArray {
    let mut out = VarArray::new();
    out.push(&game.get("players"));
    out.push(&game.get("sides"));
    out.push(&game.get("_trail_ring"));
    out.push(&game.get("_rewind_to"));
    out.push(&Callable::from_object_method(game, "can_be_harmed").to_variant());
    out.push(&Callable::from_object_method(game, "_clear_between").to_variant());
    out
}

fn stab_target(game: &mut Obj, by: &Obj) -> Option<Obj> {
    let all: Gd<GSSimMurderTick> = native(game)?;
    let (eye, aim) = sight(&mut by.clone())?;
    let cone = config(game, "melee_cone").to_radians().cos();
    let cut = Vector2::new(melee_reach(game) as f32, cone as f32);
    let found = all.bind().stabbed(people(game), by.clone(), eye, aim, cut);
    found.try_to().ok()
}

fn shot_target(game: &Obj, by: &Obj, from: Vector3, aim: Vector3, limit: f64) -> Option<Obj> {
    let all: Gd<GSSimMurderTick> = native(game)?;
    let size = Vector2::new(
        config(game, "hit_height") as f32,
        config(game, "hit_radius") as f32,
    );
    let found = all
        .bind()
        .shot(people(game), by.clone(), from, aim, limit, size);
    found.try_to().ok()
}

static PROGRESS: Stock = Stock::new(
    "mm_progress.gd",
    &["on_shot", "on_missed", "on_hero", "on_innocent"],
);
/// What a shot files: the hook a progress script may declare, and `MmProgress`'s stat (none for the outcome).
const RESULTS: [(&str, &str); 4] = [
    ("on_shot", ""),
    ("on_missed", "mm.misses"),
    ("on_hero", "mm.heroics"),
    ("on_innocent", "mm.innocents_shot"),
];
const MISSED: usize = 1;
const HERO: usize = 2;
const INNOCENT: usize = 3;

/// One stat of a shot, or the progress script's own hook for it.
fn tally(game: &Obj, what: usize, id: &Variant) {
    let Some(mut progress) = obj(game, "progress") else {
        return;
    };
    let (method, stat) = RESULTS[what];
    if PROGRESS.own(&progress) & (1 << what) != 0 {
        progress.call(method, std::slice::from_ref(id));
    } else if PROGRESS.extends(&progress) {
        #[cfg(feature = "rank")]
        if filed(&progress, id, &StringName::from(stat)) {
            return;
        }
        progress.call("record", vslice![*id, StringName::from(stat)]);
    }
}

/// `GSStatsPlayerProgress.record` and `MmProgress._after_record` for a player whose session is open. False leaves it to
/// the script: an override, or the player's first number, which opens the session.
#[cfg(feature = "rank")]
fn filed(progress: &Obj, id: &Variant, stat: &StringName) -> bool {
    static FILED: Stock = Stock::new(
        "mm_progress.gd",
        &["record", "_body", "_key", "_begin", "_after_record"],
    );
    if FILED.own(progress) != 0 {
        return false;
    }
    let Some(mut stats) = obj(progress, "stats") else {
        return true;
    };
    let player = crate::zz_asks::dict(progress, "players")
        .get(id)
        .and_then(|p| p.try_to::<Obj>().ok());
    if player.is_none_or(|p| flag(&p, "is_bot")) {
        return true;
    }
    let Some(key) = crate::zz_asks::dict(progress, "_keys")
        .get(id)
        .map(|k| k.to::<StringName>())
    else {
        return false;
    };
    if !crate::zz_asks::dict(&stats, "_players").contains_key(&key) {
        return false;
    }
    let none = VarDictionary::new();
    let Some(said) = crate::stat_tally::tracker::record(&mut stats, &key, stat, 1., &none) else {
        return false;
    };
    if let Err(why) = said {
        godot_warn!("murder: the reading {stat} of {id} was refused: {why}");
        return true;
    }
    let Some(mut rank) = obj(progress, "rank") else {
        return true;
    };
    let term = rank.get("terms").try_to::<AnyArray>().is_ok_and(|terms| {
        terms.iter_shared().any(|t| {
            t.try_to::<AnyDictionary>()
                .ok()
                .and_then(|t| t.get("stat"))
                .is_some_and(|s| s.to_string() == stat.to_string())
        })
    });
    if term && let Some(session) = crate::stat_tally::tracker::session(&mut stats, &key) {
        let schema = obj(&stats, "schema");
        if crate::stat_tally::rank::publish(&mut rank, id, &session, schema).is_none() {
            let values = stats.call("session_values", vslice![key]);
            rank.call(
                "publish_lifetime",
                vslice![*id, values, stats.get("schema")],
            );
        }
    }
    true
}

/// One gun shot for Accuracy: the gun is a hitscan of this game's own, so no gs-combat `shot_resolved` carries it.
fn outcome(game: &Obj, id: &Variant, landed: bool) {
    let Some(mut progress) = obj(game, "progress") else {
        return;
    };
    if PROGRESS.own(&progress) & 1 != 0 {
        progress.call(RESULTS[0].0, vslice![*id, landed]);
    } else if PROGRESS.extends(&progress)
        && let Some(mut feed) = obj(&progress, "feed").and_then(|feed| obj(&feed, "native"))
    {
        feed.call("outcome", vslice![*id, "gun", landed]);
    }
}

/// The gun falls at the shooter's feet and is not theirs again this round.
fn lose_gun(game: &mut Obj, by: &mut Obj) {
    game.call("_drop_gun", vslice![*by, feet(by)]);
    by.set("gun_banned", &true.to_variant());
}

/// From the gunner's eye along their aim: the first body it passes through before a wall or a piece of furniture. A miss
/// drops the gun; so does an innocent, by default.
fn shoot(game: &mut Obj, mut by: Obj) {
    let cooldown = config(game, "gun_cooldown");
    spend(game, &mut by, cooldown);
    let Some((from, aim)) = sight(&mut by) else {
        return;
    };
    let range = config(game, "gun_range");
    let wall = if owns(game, WALL) {
        game.call("_wall_along", vslice![from, aim, range]).to()
    } else {
        wall_along(game, from, aim, range)
    };
    rewind(game, &by);
    let hit = if owns(game, SHOT_TARGET) {
        game.call("shot_target", vslice![by, from, aim, wall])
            .try_to::<Obj>()
            .ok()
    } else {
        shot_target(game, &by, from, aim, wall)
    };
    let to = match &hit {
        Some(hit) if owns(game, BODY) => {
            game.call("body_position", vslice![*hit]).to::<Vector3>() + CHEST
        }
        Some(hit) => body_position(game, hit) + CHEST,
        None => from + aim * wall as f32,
    };
    present(game);
    let id = by.get("player_id");
    let struck = hit.as_ref().map_or_else(
        || StringName::default().to_variant(),
        |h| h.get("player_id"),
    );
    game.emit_signal(
        "shot",
        &[
            id.clone(),
            from.to_variant(),
            to.to_variant(),
            struck.clone(),
        ],
    );
    outcome(game, &id, hit.is_some());
    let Some(hit) = hit else {
        tally(game, MISSED, &id);
        if rule(game, "drop_on_miss") {
            lose_gun(game, &mut by);
        }
        return;
    };
    let innocent = team(game, &struck) != MURDERERS;
    kill(game, hit, Some(&by), SHOT);
    if !innocent {
        let points =
            whole(&by, "points") + obj(game, "config").map_or(0, |c| whole(&c, "hero_points"));
        by.set("points", &points.to_variant());
        tally(game, HERO, &id);
        return;
    }
    tally(game, INNOCENT, &id);
    if rule(game, "drop_on_innocent") && flag(&by, "has_gun") {
        lose_gun(game, &mut by);
    }
    if rule(game, "innocent_kills_shooter") && body::alive(&mut by) {
        kill(game, by, None, SLAIN);
    }
}

fn kill(game: &mut Obj, victim: Obj, by: Option<&Obj>, how: &str) {
    if owns(game, KILL) {
        let by = by.map_or_else(Variant::nil, ToGodot::to_variant);
        game.call("_kill", vslice![victim, by, StringName::from(how)]);
    } else {
        stock_kill(game, victim, by, &StringName::from(how));
    }
}

/// `victim` killed by `by`, or by nobody, as damage through gs-combat.
fn stock_kill(game: &Obj, mut victim: Obj, by: Option<&Obj>, how: &StringName) {
    let Some(mut combat) = obj(game, "combat") else {
        return;
    };
    if !body::alive(&mut victim) {
        return;
    }
    let most = obj(&victim, "health").map_or(0.0, |health| num(&health, "max_health"));
    let from = by.map_or(0, |by| whole(by, "entity_id"));
    let Some(mut hit) = crate::gs_combat::direct::make(
        from,
        whole(&victim, "entity_id"),
        most * 10.0,
        Variant::nil(),
    ) else {
        return;
    };
    let mut context = VarDictionary::new();
    context.set("why", how);
    hit.set("tick", &game.get("_tick"));
    hit.set("context", &context.to_variant());
    if let Some(by) = by {
        let way = (feet(&victim) - feet(by)).normalized_or_zero();
        hit.set("direction", &way.to_variant());
    }
    crate::gs_combat::direct::apply(&mut combat, hit);
}

// What is between.

/// `GSPhysicsLayout.layer_mask`.
fn layer(layout: &mut Obj, id: &str) -> i64 {
    static LAYOUT: Stock = Stock::new("gs_physics_layout.gd", &["layer_mask"]);
    let id = StringName::from(id).to_variant();
    if !LAYOUT.extends(layout) || LAYOUT.own(layout) != 0 || !flag(layout, "_built") {
        return layout.call("layer_mask", &[id]).to();
    }
    layout
        .get("_by_id")
        .to::<AnyDictionary>()
        .get(&id)
        .and_then(|layer| layer.try_to::<Obj>().ok())
        .and_then(|layer| 1_i64.checked_shl(whole(&layer, "bit") as u32))
        .unwrap_or(0)
}

/// The walls, and with `furniture` the props and the toys: somebody crouched behind a barrel or the roundabout is behind
/// something.
fn solid(game: &Obj, furniture: bool) -> u32 {
    let Some(mut layout) = obj(game, "physics") else {
        return 1;
    };
    let mut mask = layer(&mut layout, "world");
    if furniture {
        mask |= layer(&mut layout, "prop") | layer(&mut layout, "toy");
    }
    mask as u32
}

/// Where the line from `from` to `to` first meets something of `mask`.
fn meets(game: &Obj, from: Vector3, to: Vector3, mask: u32) -> Option<Vector3> {
    let world = game.clone().try_cast::<Node3D>().ok()?.get_world_3d()?;
    let mut space = world.get_direct_space_state()?;
    let mut query = PhysicsRayQueryParameters3D::create(from, to)?;
    query.set_collision_mask(mask);
    space
        .intersect_ray(&query)
        .get("position")?
        .try_to::<Vector3>()
        .ok()
}

fn wall_along(game: &Obj, from: Vector3, aim: Vector3, limit: f64) -> f64 {
    meets(game, from, from + aim * limit as f32, solid(game, true))
        .map_or(limit, |at| f64::from(from.distance_to(at)))
}

// Where they were.

/// The tick an attack by `by` is judged at: the present less the lag their client reported, capped; -1 for the present.
fn unlag_tick(game: &Obj, by: &Obj) -> f64 {
    let most = num(game, "max_unlag_ms");
    let lag = num(by, "view_lag");
    if most <= 0.0 || lag < 0.0 {
        return -1.0;
    }
    whole(game, "_tick") as f64 - lag.min(most * 0.001 * whole(game, "tick_rate") as f64)
}

fn trail(game: &Obj, player: &Obj, at: f64) -> Option<Vector3> {
    let ring = game
        .get("_trail_ring")
        .try_to::<Gd<GSSimUnlagRing>>()
        .ok()?;
    let then = ring
        .bind()
        .rings
        .position_at(whole(player, "entity_id"), at)?;
    Some(Vector3::new(then[0], then[1], then[2]))
}

/// Where somebody is for the attack being judged: where they were while the game is rewound and the trail reaches.
fn body_position(game: &Obj, other: &Obj) -> Vector3 {
    let at = num(game, "_rewind_to");
    if at >= 0.0
        && let Some(then) = trail(game, other, at)
    {
        return then;
    }
    feet(other)
}

// An override that calls its parent lands in one of these, so none of them asks for its own override.
#[godot_api(secondary)]
impl GSSimMmGame {
    /// The murderer's weapon this server carries: the configured id, or the knife.
    #[func(gd_self)]
    fn weapon_id(this: Gd<Self>) -> StringName {
        stock_weapon_id(&this.upcast())
    }

    #[func(gd_self)]
    fn weapon_name(this: Gd<Self>) -> GString {
        weapon(&mut this.upcast(), "name").stringify()
    }

    #[func(gd_self)]
    fn melee_reach(this: Gd<Self>) -> f64 {
        stock_measure(&mut this.upcast(), "melee_range", "reach")
    }

    #[func(gd_self)]
    fn melee_cooldown(this: Gd<Self>) -> f64 {
        stock_measure(&mut this.upcast(), "melee_cooldown", "cooldown")
    }

    /// Simulated seconds.
    #[func(gd_self)]
    fn _now(this: Gd<Self>) -> f64 {
        now(&this.upcast())
    }

    /// Draws or holsters a weapon. Refused in the grace, and for anybody but a murderer.
    #[func(gd_self)]
    fn set_weapon_drawn(this: Gd<Self>, id: StringName, drawn: bool) -> bool {
        stock_draw(&mut this.upcast(), &id.to_variant(), drawn)
    }

    /// The attack key, on the server; what a suite calls directly too.
    #[func(gd_self)]
    fn attack_now(this: Gd<Self>, id: StringName) -> bool {
        stock_attack(&mut this.upcast(), &id.to_variant())
    }

    #[func(gd_self)]
    fn _stab(this: Gd<Self>, murderer: Obj) {
        stab(&mut this.upcast(), murderer);
    }

    #[func(gd_self)]
    fn _shoot(this: Gd<Self>, gunner: Obj) {
        shoot(&mut this.upcast(), gunner);
    }

    /// Who a stab would land on now, or null.
    #[func(gd_self)]
    fn stab_target(this: Gd<Self>, murderer: Obj) -> Option<Obj> {
        stab_target(&mut this.upcast(), &murderer)
    }

    /// The first living body a shot meets before `limit` metres, or null.
    #[func(gd_self)]
    fn shot_target(
        this: Gd<Self>,
        gunner: Obj,
        from: Vector3,
        aim: Vector3,
        limit: f64,
    ) -> Option<Obj> {
        shot_target(&this.upcast(), &gunner, from, aim, limit)
    }

    #[func(gd_self)]
    fn _kill(this: Gd<Self>, victim: Obj, by: Option<Obj>, how: StringName) {
        stock_kill(&this.upcast(), victim, by.as_ref(), &how);
    }

    /// Whether nothing solid is between two points: the walls, and with `furniture` the props and toys as well.
    #[func(gd_self)]
    fn _clear_between(
        this: Gd<Self>,
        from: Vector3,
        to: Vector3,
        #[opt(default = false)] furniture: bool,
    ) -> bool {
        let game = this.upcast::<Object>();
        meets(&game, from, to, solid(&game, furniture)).is_none()
    }

    /// How far a shot goes before something solid.
    #[func(gd_self)]
    fn _wall_along(this: Gd<Self>, from: Vector3, aim: Vector3, limit: f64) -> f64 {
        wall_along(&this.upcast(), from, aim, limit)
    }

    /// Where somebody was at a fractional tick, or null when the trail does not reach.
    #[func(gd_self)]
    fn unlag_position_at(this: Gd<Self>, id: StringName, at: f64) -> Variant {
        let game = this.upcast::<Object>();
        person(&game, &id.to_variant())
            .and_then(|player| trail(&game, &player, at))
            .map_or_else(Variant::nil, |at| at.to_variant())
    }

    #[func(gd_self)]
    fn unlag_tick_for(this: Gd<Self>, shooter: Obj) -> f64 {
        unlag_tick(&this.upcast(), &shooter)
    }

    #[func(gd_self)]
    fn body_position(this: Gd<Self>, other: Obj) -> Vector3 {
        body_position(&this.upcast(), &other)
    }
}
