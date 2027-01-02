//! game-zombie-zone's pins (`zz_pins.gd`), a tick at a time: where a special takes the survivor it holds, where it
//! sits on them, what that costs them, and how to release the hold.

use godot::classes::Node3D;
use godot::prelude::*;

use crate::gs_npc_ai::npc;
use crate::zz_own::says_again;
use crate::zz_survivor::{self, motor_state, object, read};

/// `ZzPlayer.Life.DOWN`.
const DOWN: i64 = 1;
/// How close a choked survivor ends up to the strangler, in metres.
const CHOKE_GAP: f64 = 1.2;
/// How far from the special a carried or grabbed survivor is.
const REACH: f32 = 0.9;
/// How hard a carried survivor is pulled to where they should be.
const PULL: f32 = 8.0;
/// Damage is dealt once this much is owed.
const DEAL_AT: f64 = 2.0;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzPins;

/// One hold: `ZzPins.pins[victim]` and who is in it.
struct Hold {
    held: VarDictionary,
    kind: String,
    npc: Option<Gd<Object>>,
    player: Option<Gd<Object>>,
}

impl Hold {
    fn of(pins: &Gd<Object>, game: &Gd<Object>, victim: &Variant) -> Option<Self> {
        let pinned: VarDictionary = pins.get("pins").try_to().ok()?;
        let held: VarDictionary = pinned.get(victim)?.try_to().ok()?;
        let player = if says_again(game, &["player_by_id"]) {
            object(
                game.clone()
                    .call("player_by_id", std::slice::from_ref(victim)),
            )
        } else {
            let players: VarDictionary = game.get("players").try_to().unwrap_or_default();
            players.get(victim).and_then(object)
        };
        Some(Self {
            kind: held
                .get("kind")
                .map(|kind| kind.to_string())
                .unwrap_or_default(),
            npc: held.get("npc").and_then(object).filter(npc::is_alive),
            player,
            held,
        })
    }

    fn number(&self, name: &str) -> f64 {
        self.held
            .get(name)
            .map_or(0.0, |value| float(&value).unwrap_or(0.0))
    }
}

fn float(value: &Variant) -> Option<f64> {
    value
        .try_to::<f64>()
        .ok()
        .or_else(|| value.try_to::<i64>().ok().map(|whole| whole as f64))
}

/// The monster's own numbers (`npc.def.meta`).
fn meta(npc: &Gd<Object>) -> VarDictionary {
    object(npc.get("def"))
        .map(|def| read(&def, "meta"))
        .unwrap_or_default()
}

fn tuned(meta: &VarDictionary, name: &str, otherwise: f64) -> f64 {
    meta.get(name)
        .and_then(|value| float(&value))
        .unwrap_or(otherwise)
}

fn flat(v: Vector3) -> Vector3 {
    Vector3::new(v.x, 0.0, v.z)
}

fn ids(pins: &Gd<Object>) -> Vec<Variant> {
    let pinned: VarDictionary = pins.get("pins").try_to().unwrap_or_default();
    pinned.keys_array().iter_shared().collect()
}

static BIND: crate::stock::Stock =
    crate::stock::Stock::new("zz_pins.gd", &["pin", "victim_of", "release_by"]);
pub(crate) fn victim_of(pins: &mut Gd<Object>, entity: i64) -> StringName {
    if !BIND.extends(pins) || BIND.own(pins) & 2 != 0 {
        return pins.call("victim_of", vslice![entity]).to();
    }
    let rows = read::<VarDictionary>(pins, "pins");
    for (id, held) in rows.iter_shared() {
        if crate::any_dict::element(&held)
            .get("entity")
            .is_some_and(|value| value.to::<i64>() == entity)
        {
            return id.to();
        }
    }
    StringName::default()
}

pub(crate) fn release_by(pins: &mut Gd<Object>, entity: i64, why: &str) {
    if BIND.own(pins) & 4 != 0 {
        pins.call("release_by", vslice![entity, StringName::from(why)]);
        return;
    }
    let victim = victim_of(pins, entity);
    if !victim.is_empty() {
        release(pins, &victim.to_variant(), why);
    }
}

pub(crate) fn pin(
    pins: &mut Gd<Object>,
    entity: i64,
    npc: &Gd<Object>,
    victim: &StringName,
    kind: &StringName,
) -> bool {
    if !BIND.extends(pins) || BIND.own(pins) & 1 != 0 {
        return pins
            .call("pin", vslice![entity, *npc, *victim, *kind])
            .booleanize();
    }
    let Some(mut game) = object(pins.get("game")) else {
        return false;
    };
    let mut player = if says_again(&game, &["player_by_id"]) {
        object(game.call("player_by_id", vslice![*victim]))
    } else {
        crate::zz_asks::player(&game, &victim.to_variant())
    };
    let Some(mut player) = player.take() else {
        return false;
    };
    let pinned = if says_again(&player, &["is_pinned"]) {
        player.call("is_pinned", &[]).booleanize()
    } else {
        zz_survivor::is_pinned(&player)
    };
    if !alive(&player) || pinned || player.get("watching").booleanize() {
        return false;
    }
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "volumes"
    ))]
    if !crate::zz::volume_contacts::vulnerable(&mut game, &mut player) {
        return false;
    }
    #[cfg(not(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "volumes"
    )))]
    if !game.call("can_be_harmed", vslice![victim]).booleanize() {
        return false;
    }
    if !victim_of(pins, entity).is_empty()
        || (down(&player) && !matches!(kind.to_string().as_str(), "choke" | "carry" | "eat"))
    {
        return false;
    }
    let mut rows = read::<VarDictionary>(pins, "pins");
    rows.set(victim,&vdict!{"npc"=>npc,"entity"=>entity,"kind"=>kind,"since"=>crate::zz_asks::now(&game),"dealt"=>0.0f64});
    player.set("pinned_by", &entity.to_variant());
    player.set("pin_kind", &kind.to_variant());
    if let Some(controller) = object(player.get("controller")) {
        crate::zz_modifiers::ZzModifiers::default().change(&controller, "zz_pinned", true);
    }
    player.set("using", &StringName::default().to_variant());
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "volumes"
    ))]
    crate::zz::life::cancel(&mut game, &mut player);
    #[cfg(not(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "volumes"
    )))]
    game.call("cancel_use", vslice![player]);
    pins.emit_signal("pinned", vslice![*victim, *kind, entity]);
    true
}

#[godot_api(secondary)]
impl GSSimZzPins {
    #[func]
    fn pin(
        mut pins: Gd<Object>,
        entity: i64,
        npc: Gd<Object>,
        victim: StringName,
        kind: StringName,
    ) -> bool {
        crate::calls::hit("GSSimZzPins.pin");
        let _entered = crate::stock::entered(&pins, "pin");
        pin(&mut pins, entity, &npc, &victim, &kind)
    }
    #[func]
    fn victim_of(mut pins: Gd<Object>, entity: i64) -> StringName {
        crate::calls::hit("GSSimZzPins.victim_of");
        let _entered = crate::stock::entered(&pins, "victim_of");
        victim_of(&mut pins, entity)
    }
    #[func]
    fn release_by(mut pins: Gd<Object>, entity: i64, why: StringName) {
        crate::calls::hit("GSSimZzPins.release_by");
        let _entered = crate::stock::entered(&pins, "release_by");
        release_by(&mut pins, entity, &why.to_string())
    }
}

pub(crate) fn release(pins: &mut Gd<Object>, victim: &Variant, why: &str) {
    static PINS: crate::stock::Stock = crate::stock::Stock::new("zz_pins.gd", &["release"]);
    let why = StringName::from(why);
    if !PINS.extends(pins) || PINS.own(pins) != 0 {
        pins.call("release", vslice![*victim, why]);
        return;
    }
    let mut pinned: VarDictionary = read(pins, "pins");
    let Some(held) = pinned
        .remove(victim)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    if let Some(mut game) = object(pins.get("game")) {
        let player = if says_again(&game, &["player_by_id"]) {
            object(game.call("player_by_id", vslice![*victim]))
        } else {
            read::<VarDictionary>(&game, "players")
                .get(victim)
                .and_then(object)
        };
        if let Some(mut player) = player {
            player.set("pinned_by", &0i64.to_variant());
            player.set("pin_kind", &StringName::default().to_variant());
            if let Some(controller) = object(player.get("controller")) {
                crate::zz_modifiers::ZzModifiers::default().change(&controller, "zz_pinned", false);
            }
        }
    }
    if let Some(npc) = held.get("npc").and_then(object) {
        static BODY: crate::stock::Stock = crate::stock::Stock::new("zz_zombie_body.gd", &["leap"]);
        if let Some(mut node) = object(npc.get("node"))
            && node.is_instance_valid()
            && BODY.extends(&node)
        {
            node.set("anchored", &false.to_variant());
        }
        if npc::is_alive(&npc)
            && let Some(mut brain) = object(npc.get("brain"))
            && brain.has_method("pin_released")
        {
            brain.call("pin_released", vslice![*victim, why]);
        }
    }
    pins.emit_signal(
        "released",
        vslice![*victim, held.get("kind").unwrap_or_default(), why],
    );
}

/// How far above the monster's feet its victim is held: rises through the lift, stays up after.
fn eat_lift(elapsed: f64, meta: &VarDictionary) -> f64 {
    let grab = tuned(meta, "eat_grab_seconds", 0.6);
    let lift = tuned(meta, "eat_lift_seconds", 0.8);
    tuned(meta, "eat_lift_height", 1.4) * ((elapsed - grab) / lift.max(0.001)).clamp(0.0, 1.0)
}

/// Damage a second per kind of hold, on normal, for a monster without a `pin_dps` of its own.
fn damage_per_second(kind: &str) -> f64 {
    match kind {
        "pounce" => 10.0,
        "carry" => 13.0,
        "ride" => 4.0,
        "grab" => 6.0,
        "hold" | "eat" => 0.0,
        _ => 5.0,
    }
}

fn alive(player: &Gd<Object>) -> bool {
    if says_again(player, &["is_alive"]) {
        player.clone().call("is_alive", &[]).booleanize()
    } else {
        zz_survivor::is_alive(player)
    }
}

fn down(player: &Gd<Object>) -> bool {
    if says_again(player, &["is_down"]) {
        player.clone().call("is_down", &[]).booleanize()
    } else {
        read::<i64>(player, "life") == DOWN
    }
}

/// The velocity that takes a survivor at `from`, falling at `fall`, where the special wants them.
fn pull(hold: &Hold, npc: &Gd<Object>, from: Vector3, fall: f32, now: f64) -> Vector3 {
    let special = npc::position(npc);
    let falling = |v: Vector3| Vector3::new(v.x, fall.min(0.0), v.z);
    let body = |name: &str| {
        object(npc.get("node"))
            .map(|node| read::<Vector3>(&node, name))
            .unwrap_or_default()
    };
    match hold.kind.as_str() {
        "choke" => {
            let to = flat(special - from);
            if f64::from(to.length()) <= CHOKE_GAP {
                return falling(Vector3::ZERO);
            }
            falling(to.normalized() * tuned(&meta(npc), "pull_speed", 3.2) as f32)
        }
        // Held in front of the ram, at its speed.
        "carry" => flat(body("velocity")) + flat(special + npc::facing(npc) * REACH - from) * PULL,
        // Held up at the mouth: the lift is the pin's own height, the rest follows the monster.
        "eat" => {
            let meta = meta(npc);
            let mouth = special + npc::facing(npc) * tuned(&meta, "eat_hold_gap", 1.1) as f32;
            let lift = eat_lift(now - hold.number("since"), &meta);
            let height = (f64::from(special.y) + lift) as f32;
            (Vector3::new(mouth.x, height, mouth.z) - from) * PULL
        }
        "ride" => falling(body("wish")),
        _ => falling(Vector3::ZERO),
    }
}

/// Puts the special on, or at the feet of, the survivor at `at`.
fn sit(kind: &str, npc: &Gd<Object>, at: Vector3) {
    let Some(mut node) = object(npc.get("node")) else {
        return;
    };
    if let Ok(mut body) = node.clone().try_cast::<Node3D>() {
        match kind {
            "pounce" => body
                .set_global_position(at + Vector3::new(0.0, 0.25, 0.0) - npc::facing(npc) * 0.35),
            "ride" => body.set_global_position(at + Vector3::new(0.0, 1.05, 0.0)),
            "grab" | "hold" => {
                let toward = flat(at - body.get_global_position());
                if f64::from(toward.length()) > 0.9 {
                    body.set_global_position(at - toward.normalized() * REACH);
                }
            }
            _ => {}
        }
    }
    if matches!(kind, "pounce" | "ride" | "grab" | "hold" | "eat") {
        node.set("anchored", &true.to_variant());
    }
}

#[godot_api]
impl GSSimZzPins {
    /// Before the survivors move: the velocity of everybody held in [param pins] (`ZzPins`), towards where they are
    /// being taken.
    #[func(gd_self)]
    pub(crate) fn steer(_this: Gd<Self>, mut pins: Gd<Object>) {
        crate::calls::hit("GSSimZzPins.steer");
        let victims = ids(&pins);
        if victims.is_empty() {
            return;
        }
        let Some(game) = object(pins.get("game")) else {
            return;
        };
        let now = crate::zz_asks::now(&game);
        for victim in &victims {
            let Some(hold) = Hold::of(&pins, &game, victim) else {
                continue;
            };
            let (Some(player), Some(npc)) = (&hold.player, &hold.npc) else {
                release(&mut pins, victim, "killed");
                continue;
            };
            let Some(mut state) = object(player.get("controller")).and_then(|c| motor_state(&c))
            else {
                continue;
            };
            let fall = crate::fps_state::value::<Vector3>(&state, "velocity").y;
            let velocity = pull(
                &hold,
                npc,
                crate::fps_state::value(&state, "position"),
                fall,
                now,
            );
            state.set("velocity", &velocity.to_variant());
        }
    }

    /// After they moved: every special sits where it should on its victim, and does its damage.
    #[func(gd_self)]
    pub(crate) fn advance(_this: Gd<Self>, mut pins: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimZzPins.advance");
        let victims = ids(&pins);
        if victims.is_empty() {
            return;
        }
        let Some(mut game) = object(pins.get("game")) else {
            return;
        };
        for victim in &victims {
            let Some(mut hold) = Hold::of(&pins, &game, victim) else {
                continue;
            };
            // Down, they have no hands to shove a hold off with: it lets go.
            let Some(player) = hold
                .player
                .clone()
                .filter(|p| alive(p) && !(hold.kind == "hold" && down(p)))
            else {
                release(&mut pins, victim, "died");
                continue;
            };
            let Some(npc) = hold.npc.clone() else {
                release(&mut pins, victim, "killed");
                continue;
            };
            let Some(state) = object(player.get("controller")).and_then(|c| motor_state(&c)) else {
                continue;
            };
            sit(
                &hold.kind,
                &npc,
                crate::fps_state::value(&state, "position"),
            );

            let meta = meta(&npc);
            let rate = if hold.kind == "eat" {
                tuned(&meta, "eat_victim_dps", 6.0)
            } else {
                tuned(&meta, "pin_dps", damage_per_second(&hold.kind))
            };
            let owed = hold.number("dealt") + rate * delta;
            // Whole points, a few a second: a stream of 0.15 hits would be a kill feed and a hurt flash every tick.
            let amount = if owed >= DEAL_AT { owed.floor() } else { 0.0 };
            hold.held.set("dealt", owed - amount);
            if amount > 0.0 {
                let kind = hold.held.get("kind").unwrap_or_default();
                let entity = hold.held.get("entity").unwrap_or_default();
                game.call(
                    "pin_damage",
                    &[
                        npc.to_variant(),
                        entity,
                        victim.clone(),
                        amount.to_variant(),
                        kind,
                    ],
                );
            }
        }
    }
}
