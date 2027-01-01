//! What Playlot's mod hooks do on the tick: `pg_timer`'s `post_move_fn` and `pg_natural_disasters`' `bodies_fn`,
//! `players_fn` and `player_push_fn`.

use std::collections::HashSet;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node, RigidBody3D};
use godot::obj::InstanceId;
use godot::prelude::*;

use super::after_move::Feet;
use super::{child, flag, number, object, vector};
use crate::movement_modifiers;
use crate::ragdoll::bodies::live;
use crate::stock::Stock;
use crate::zones::GSSimZoneIndex;

type Obj = Gd<Object>;

/// `GSTimerZone.Kind`.
const START: i64 = 0;
const SPEED_LIMIT: i64 = 6;
const GRAVITY: i64 = 13;
const PUSH: i64 = 14;
/// `GSFpsState.Mode.GROUND`.
const MODE_GROUND: i64 = 0;
/// `GSFpsAdminModifiers.SPEED_STEPS` and `GRAVITY_STEPS`.
const SPEED_STEPS: &[f64] = &[0.25, 0.5, 0.75, 1.5, 2.0, 3.0];
const GRAVITY_STEPS: &[f64] = &[0.25, 0.5, 0.75, 1.5, 2.0];
const CHANNEL: &str = "pg.timer";
/// The disaster addon's own group: bodies outside the world node that a storm may throw.
const EXTRA_GROUP: &str = "disaster_bodies";

static TIMER: Stock = Stock::new("gs_timer.gd", &["effect", "in_zone"]);
const TIMER_EFFECT: u32 = 1;
const TIMER_IN_ZONE: u32 = 2;
static INDEX: Stock = Stock::new("gs_timer_zone_index.gd", &["zones_at"]);
static DOLL: Stock = Stock::new("gs_player_ragdoll.gd", &["part_nodes"]);
static PLAYER: Stock = Stock::new("playlot_player_base.gd", &[]);
static CONTROLLER: Stock = Stock::new(
    "gs_fps_controller_signals.gd",
    &["apply_external_velocity"],
);

fn whole(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to_relaxed().unwrap_or(0)
}

/// Whether an admin's noclip, speed or gravity is on this player.
fn helped(controller: &mut Obj) -> bool {
    let off = |scale: f64| (scale - 1.0).abs() > 1e-5;
    movement_modifiers::has(controller, &StringName::from("admin_noclip"))
        || off(movement_modifiers::step(controller, SPEED_STEPS, true))
        || off(movement_modifiers::step(controller, GRAVITY_STEPS, false))
}

/// `GSTimer.in_zone`: in a zone of `kind` on the run's own track.
fn in_zone(timer: &mut Obj, kind: i64) -> bool {
    if TIMER.own(timer) & TIMER_IN_ZONE != 0 {
        return timer.call("in_zone", &[kind.to_variant()]).booleanize();
    }
    let Ok(inside) = timer.get("_inside").try_to::<AnyDictionary>() else {
        return false;
    };
    let track = whole(timer, "track");
    inside.iter_shared().any(|(_, zone)| {
        super::object(&zone)
            .is_some_and(|zone| whole(&zone, "kind") == kind && whole(&zone, "track") == track)
    })
}

/// `GSTimer.effect`: the effect zone of `kind` in force.
fn effect(timer: &mut Obj, kind: i64) -> Option<Obj> {
    if TIMER.own(timer) & TIMER_EFFECT != 0 {
        return super::object(&timer.call("effect", &[kind.to_variant()]));
    }
    let effects = timer.get("_effects").try_to::<AnyDictionary>().ok()?;
    super::object(&effects.get(kind)?)
}

/// `GSTimerZoneIndex.zones_at`.
fn zones_at(timer: &Obj, at: Vector3) -> Vec<Obj> {
    let Some(mut index) = child(timer, "index") else {
        return Vec::new();
    };
    if INDEX.own(&index) == 0
        && let Ok(native) = index.get("_native").try_to::<Gd<GSSimZoneIndex>>()
    {
        if child(&index, "zone_set").is_none() {
            return Vec::new();
        }
        let found = native.bind().zones_at(at);
        if found.is_empty() {
            return Vec::new();
        }
        let Ok(rows) = index.get("_rows").try_to::<AnyArray>() else {
            return Vec::new();
        };
        return found
            .as_slice()
            .iter()
            .filter_map(|&row| super::object(&rows.get(usize::try_from(row).ok()?)?))
            .collect();
    }
    // A zone or index script of the game's own decides what a zone holds. `_first_at_found` is the index's typed scratch.
    let found = index.get("_first_at_found");
    index.call("zones_at", &[at.to_variant(), found.clone()]);
    found
        .try_to::<AnyArray>()
        .map(|zones| {
            zones
                .iter_shared()
                .filter_map(|z| super::object(&z))
                .collect()
        })
        .unwrap_or_default()
}

/// `GSTimerRules.clamp_prespeed`: horizontal speed held to `limit`, 0 for none.
#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn clamp(velocity: Vector3, limit: f64) -> Vector3 {
    let speed = f64::from(Vector2::new(velocity.x, velocity.z).length());
    if limit <= 0.0 || speed <= limit || speed <= 0.0 {
        return velocity;
    }
    let scale = limit / speed;
    Vector3::new(
        (f64::from(velocity.x) * scale) as f32,
        velocity.y,
        (f64::from(velocity.z) * scale) as f32,
    )
}

/// An admin's help came on or went off: said once, since "my time was not filed" is what an admin is asked about.
fn say(helped: bool, id: &Variant) {
    let Some(mut log) = crate::zz_tick::global("GSLog") else {
        return;
    };
    let (level, text) = if helped {
        (
            "info",
            "admin help is on: this player's runs are assisted and will not be filed",
        )
    } else {
        ("debug", "admin help is off")
    };
    let mut more = VarDictionary::new();
    more.set("player", &id.stringify());
    log.call(
        level,
        &[CHANNEL.to_variant(), text.to_variant(), more.to_variant()],
    );
}

fn collect(node: &Gd<Node>, seen: &mut HashSet<InstanceId>, out: &mut Array<Gd<RigidBody3D>>) {
    for child in node.get_children().iter_shared() {
        add(&child, seen, out);
        collect(&child, seen, out);
    }
}

fn add(node: &Gd<Node>, seen: &mut HashSet<InstanceId>, out: &mut Array<Gd<RigidBody3D>>) {
    if let Ok(body) = node.clone().try_cast::<RigidBody3D>()
        && seen.insert(body.instance_id())
    {
        out.push(&body);
    }
}

/// The live ragdolls' rigid parts.
fn doll_parts(
    yard: &mut Obj,
    seen: &mut HashSet<InstanceId>,
    out: &mut Array<Gd<RigidBody3D>>,
) {
    let dolls = if live::stock(yard) {
        live::live(yard)
    } else {
        yard.call("live", &[])
            .try_to::<AnyArray>()
            .unwrap_or_else(|_| crate::any_dict::no_array())
    };
    for doll in dolls.iter_shared() {
        let Some(mut doll) = super::object(&doll) else {
            continue;
        };
        if DOLL.own(&doll) == 0 {
            for part in live::nodes(&doll).iter_shared() {
                add(&part.upcast(), seen, out);
            }
        } else if let Ok(parts) = doll.call("part_nodes", &[]).try_to::<AnyArray>() {
            for part in parts.iter_shared() {
                if let Ok(part) = part.try_to::<Gd<Node>>() {
                    add(&part, seen, out);
                }
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotHooks {}

#[godot_api]
impl GSSimPlaylotHooks {
    /// `pg_timer`'s `post_move_fn`, [param assisted] bound to it: after the move on every end that simulates the player, a
    /// prediction replay included. The timer decides and this acts: gs-timer never moves a player.
    /// [param assisted] holds who was helped last tick, by player id.
    #[func]
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // a Vector3's width, a tick rate
    fn post_move(
        &self,
        player: Option<Gd<Object>>,
        state: Option<Gd<Object>>,
        assisted: AnyDictionary,
    ) {
        crate::calls::hit("GSSimPlaylotHooks.post_move");
        let (Some(player), Some(mut state)) = (player, state) else {
            return;
        };
        let (Some(mut timer), Some(mut controller)) =
            (child(&player, "timer"), child(&player, "controller"))
        else {
            return;
        };

        // Every tick it is on, so a run begun with the help already on carries the mark too.
        let helped = helped(&mut controller);
        if helped {
            timer.call("taint", &[]);
        }
        let id = player.get("player_id");
        if helped != assisted.get(&id).is_some_and(|was| was.booleanize()) {
            assisted
                .to_variant()
                .call("set", &[id.clone(), helped.to_variant()]);
            say(helped, &id);
        }

        let Some(feet) = Feet::of(&state) else {
            return;
        };
        let mut velocity = feet.velocity;

        // Inside the simulation, because clamping speed changes where the player ends up.
        let limit = child(&player, "movement_style")
            .and_then(|style| number(&style.get("prespeed_limit")))
            .unwrap_or(0.0);
        if limit > 0.0 && in_zone(&mut timer, START) {
            velocity = clamp(velocity, limit);
        }
        if let Some(zone) = effect(&mut timer, SPEED_LIMIT) {
            velocity = clamp(velocity, number(&zone.get("number")).unwrap_or(0.0));
        }

        // Read where the player IS, not from the timer's effects: a predicting client replays ticks with the timer standing
        // at the newest sample. The last zone of a kind wins, as the timer's own effects resolve.
        let step = 1.0 / whole(&controller, "tick_rate").max(1) as f64;
        let mut push = None;
        let mut gravity = None;
        for zone in zones_at(&timer, feet.at) {
            match whole(&zone, "kind") {
                PUSH => push = Some(zone),
                GRAVITY => gravity = Some(zone),
                _ => {}
            }
        }
        if let Some(zone) = push {
            velocity += vector(&zone, "direction") * step as f32;
        }
        // Air only: on the ground gravity is what holds a player to the floor.
        if let Some(zone) = gravity
            && feet.mode != MODE_GROUND
            && let Some(tunables) = child(&controller, "tunables")
        {
            let pull = number(&tunables.get("gravity")).unwrap_or(0.0);
            let scale = number(&zone.get("number")).unwrap_or(0.0);
            velocity.y = (f64::from(velocity.y) + pull * (1.0 - scale) * step) as f32;
        }
        if velocity != feet.velocity {
            state.set("velocity", &velocity.to_variant());
        }
    }

    /// `pg_natural_disasters`' `bodies_fn`: every rigid body under [param host]'s world, and with `disaster_fling_extra` the
    /// group's bodies and the live ragdolls' parts of [param ragdoll_host], each once.
    #[func]
    fn bodies(
        &self,
        host: Option<Gd<Node>>,
        ragdoll_host: Option<Gd<Object>>,
    ) -> Array<Gd<RigidBody3D>> {
        crate::calls::hit("GSSimPlaylotHooks.bodies");
        let mut out = Array::new();
        let Some(host) = host else {
            return out;
        };
        let mut seen = HashSet::new();
        let object = host.clone().upcast::<Object>();
        if let Some(world) = child(&object, "world").and_then(|w| w.try_cast::<Node>().ok()) {
            collect(&world, &mut seen, &mut out);
        }
        let extra =
            child(&object, "config").is_none_or(|config| flag(&config, "disaster_fling_extra"));
        if !extra || !host.is_inside_tree() {
            return out;
        }
        for node in host
            .get_tree()
            .get_nodes_in_group(EXTRA_GROUP)
            .iter_shared()
        {
            add(&node, &mut seen, &mut out);
        }
        if let Some(mut yard) = ragdoll_host.and_then(|host| child(&host, "ragdolls")) {
            doll_parts(&mut yard, &mut seen, &mut out);
        }
        out
    }

    /// `pg_natural_disasters`' `players_fn`: every live player of [param host], in the order they joined.
    #[func]
    fn players(&self, host: Option<Gd<Node>>) -> Array<Gd<Node3D>> {
        crate::calls::hit("GSSimPlaylotHooks.players");
        let mut out = Array::new();
        let players = host.and_then(|host| host.get("players").try_to::<AnyDictionary>().ok());
        for (_, player) in players.iter().flat_map(|players| players.iter_shared()) {
            if let Some(player) = object(&player).and_then(|p| p.try_cast::<Node3D>().ok()) {
                out.push(&player);
            }
        }
        out
    }

    /// `pg_natural_disasters`' `player_push_fn`: a disaster throws a player. Queued on the controller, which would overwrite
    /// a plain velocity write on its next tick; a controller with its own `apply_external_velocity` is asked.
    #[func]
    fn push(&self, player: Option<Gd<Object>>, dv: Vector3, _event: Variant) {
        crate::calls::hit("GSSimPlaylotHooks.push");
        let Some(player) = player.filter(|player| PLAYER.extends(player)) else {
            return;
        };
        let Some(mut controller) = child(&player, "controller") else {
            return;
        };
        if CONTROLLER.extends(&controller) && CONTROLLER.own(&controller) == 0 {
            let sum = vector(&controller, "_external_velocity") + dv;
            controller.set("_external_velocity", &sum.to_variant());
        } else {
            controller.call("apply_external_velocity", &[dv.to_variant()]);
        }
    }
}
