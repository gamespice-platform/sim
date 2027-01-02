//! `GSSimBodyMirror`: replicated bodies (props, vehicles, NPCs) read into their behaviours before a snapshot and drawn
//! from them on a client, a whole table a call.
//!
//! A game's net behaviour names its shape once, from `_register_net_vars`: `bind(self, "bfh_bus_net.gd", "bus")`. From
//! then on every place that would call its `_net_state_applied` or `_net_interpolated` draws it here, and `pull_all`
//! reads it here. A script that extends the named one and overrides `_net_state_applied`, `_net_interpolated`, `_draw`
//! or `pull` still has that method called; it can call `draw(self)` or `pull(self)` for what the stock one does.

mod draw;
mod plain;
pub(crate) mod platform;
pub(crate) mod playlot_prop;
mod pull;
mod toy;
mod zz_npc;

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Script;
use godot::prelude::*;

use crate::names::names;

pub(crate) use draw::place_vehicle;
pub(crate) use pull::{steering_byte, vehicle_state};

names!(Keys {
    alive,
    anim,
    body,
    chassis,
    def,
    flags,
    health,
    hit_code,
    id,
    identity,
    is_authoritative,
    limb_mask,
    max_health,
    mirror_speed = "_mirror_speed",
    mirror_steering = "_mirror_steering",
    mirrored = "_mirrored",
    net_anim,
    net_flags,
    net_health,
    net_hit,
    net_limbs,
    net_occupancy,
    net_orientation,
    net_position,
    net_rotation,
    net_speed,
    net_state,
    net_steering,
    net_x,
    net_y,
    net_yaw,
    net_z,
    node,
    npc,
    occupants,
    prop,
    seats,
    state_msec,
    steering,
    target_id,
    vehicle,
    wheels = "_wheels",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// What a behaviour replicates and what it is drawn onto.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// `net_position` and `net_rotation` of `prop`.
    Prop,
    /// `GSVehicleNetSync`'s fields of `vehicle`, drawn on `prop`.
    Vehicle,
    /// A vehicle whose body lists its physics wheels in `_wheels`: the steering is written to those that steer.
    Wheeled,
    /// A vehicle whose body turns its own art from `_mirror_steering` and `_mirror_speed`.
    Bus,
    /// `GSNpcNetSync`'s fields of `npc`, drawn on `body`.
    Npc,
    /// A Zombie Zone zombie: `Npc` with its animation, flags, last hit and limbs (`zz_npc_net.gd`).
    ZzNpc,
    /// A map's toy: its moving part, `on` and `count`.
    Toy,
    /// A falling floor of `platforms.decks`.
    Platform,
    /// A Playlot body with its size, paint and ropes.
    PlaylotProp,
    /// The same with a weapon in its hands.
    PlaylotNpc,
    /// `net_position` and `net_rotation` of `body`.
    Body,
    /// `Body` for a `VehicleBody3D`, with its steering and signed speed (`dd_truck_net.gd`).
    Truck,
    /// Somebody on foot: `net_position` and `net_yaw` in degrees of `body`.
    Walker,
}

const APPLIED: u8 = 1;
const INTERPOLATED: u8 = 2;
const DRAW: u8 = 4;
const PULL: u8 = 8;
const HOOKS: [(&str, u8); 4] = [
    ("_net_state_applied", APPLIED),
    ("_net_interpolated", INTERPOLATED),
    ("_draw", DRAW),
    ("pull", PULL),
];

#[derive(Clone, Copy)]
struct Entry {
    shape: Shape,
    /// The hooks a script above the stock one overrides.
    own: u8,
}

/// Script instance id to its entry. Shared: a hosted server's tick may run on another thread than the drawing.
static BOUND: LazyLock<Mutex<HashMap<i64, Entry>>> = LazyLock::new(Mutex::default);

fn entry(behaviour: &Gd<Object>) -> Option<Entry> {
    {
        let bound = BOUND.lock().unwrap_or_else(PoisonError::into_inner);
        if bound.is_empty() {
            return None;
        }
    }
    let script = behaviour.get_script()?.instance_id().to_i64();
    BOUND
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&script)
        .copied()
}

/// How often each hook is declared by `script` and its bases, in the order of `HOOKS`.
fn declared(script: &Gd<Script>) -> [usize; 4] {
    let mut counts = [0; 4];
    for method in script.clone().get_script_method_list().iter_shared() {
        let name = method.get("name").map(|n| n.stringify().to_string());
        if let Some(i) = HOOKS
            .iter()
            .position(|(hook, _)| name.as_deref() == Some(*hook))
        {
            counts[i] += 1;
        }
    }
    counts
}

/// Whether a snapshot has to reach `behaviour` although its script has no `_net_state_applied`.
pub(crate) fn listens(behaviour: &Gd<Object>) -> bool {
    #[cfg(all(
        any(feature = "snapshot", feature = "predict"),
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::gs_net::seat_behaviour::arena_listens(behaviour) {
        return true;
    }
    #[cfg(all(
        feature = "net_core",
        feature = "net_bits",
        feature = "snapshot",
        feature = "coin_grab"
    ))]
    if crate::gs_net::template::listens(behaviour) {
        return true;
    }

    #[cfg(all(
        feature = "witches",
        feature = "net_core",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::lm_port::net::listens(behaviour) {
        return true;
    }
    #[cfg(all(
        feature = "brain",
        feature = "doors",
        feature = "crowd",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::murder::net::events::listens(behaviour) {
        return true;
    }
    #[cfg(all(
        feature = "deathrun",
        feature = "doors",
        feature = "crowd",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::hide_seek_port::net::events::listens(behaviour) {
        return true;
    }
    #[cfg(all(feature = "seek", feature = "brain", feature = "net_bits"))]
    if crate::gs_net::prop_hunt::events::listens(behaviour) {
        return true;
    }
    #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
    if crate::gs_net::hungry::listens(behaviour) {
        return true;
    }
    #[cfg(all(
        feature = "airdrift",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::gs_net::airdrift::player_listens(behaviour) {
        return true;
    }
    #[cfg(all(
        feature = "playlot",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::gs_net::playlot::player_listens(behaviour) {
        return true;
    }
    #[cfg(all(
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::zz_ticks::net::player_listens(behaviour) {
        return true;
    }
    #[cfg(feature = "vehicle")]
    if crate::gs_net::vehicle::handles(behaviour) {
        return true;
    }
    entry(behaviour).is_some()
}

/// `behaviour._net_state_applied(tick)`, done here for a bound one.
pub(crate) fn applied(behaviour: &mut Gd<Object>, tick: &Variant) {
    #[cfg(all(
        any(feature = "snapshot", feature = "predict"),
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::gs_net::seat_behaviour::arena(behaviour, tick.try_to_relaxed().unwrap_or(-1), 1) {
        return;
    }
    #[cfg(all(
        feature = "net_core",
        feature = "net_bits",
        feature = "snapshot",
        feature = "coin_grab"
    ))]
    if crate::gs_net::template::update(behaviour, false) {
        return;
    }

    #[cfg(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank",
        feature = "net_bits",
        feature = "net_core",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::buses_port::net::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 1) {
        return;
    }
    #[cfg(all(
        feature = "witches",
        feature = "net_core",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::lm_port::net::update(behaviour, tick.try_to_relaxed().unwrap_or(-1), false) {
        return;
    }
    #[cfg(all(
        feature = "brain",
        feature = "doors",
        feature = "crowd",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::murder::net::events::update(behaviour, tick.try_to_relaxed().unwrap_or(-1), false) {
        return;
    }
    #[cfg(all(
        feature = "deathrun",
        feature = "doors",
        feature = "crowd",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::hide_seek_port::net::events::update(
        behaviour,
        tick.try_to_relaxed().unwrap_or(-1),
        false,
    ) {
        return;
    }
    #[cfg(all(feature = "seek", feature = "brain", feature = "net_bits"))]
    if crate::gs_net::prop_hunt::events::update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 1) {
        return;
    }
    #[cfg(all(
        feature = "brain",
        feature = "decks",
        feature = "motor",
        feature = "volumes",
        feature = "players",
        feature = "weapon",
        feature = "killview",
        feature = "events",
        feature = "present",
        feature = "hull_view",
        feature = "rank",
        feature = "doors",
        feature = "crowd",
        feature = "net_core",
        feature = "net_bits",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net",
        feature = "interp"
    ))]
    if crate::smash::net::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 1) {
        return;
    }
    #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
    if crate::gs_net::hungry::update(behaviour, tick.try_to_relaxed().unwrap_or(-1), false) {
        return;
    }
    #[cfg(all(
        feature = "airdrift",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::gs_net::airdrift::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 1) {
        return;
    }
    #[cfg(all(
        feature = "playlot",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::gs_net::playlot::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 1) {
        return;
    }
    #[cfg(all(
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::zz_ticks::net::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 1) {
        return;
    }
    #[cfg(all(
        feature = "course",
        feature = "hazards",
        feature = "net_bits",
        feature = "snapshot",
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::wipeout::net::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 1) {
        return;
    }
    match entry(behaviour) {
        Some(e) if e.own & APPLIED == 0 || from_super(behaviour, "_net_state_applied") => {
            arrived(e, behaviour, tick)
        }
        _ => {
            #[cfg(all(feature = "motor", feature = "present"))]
            if crate::fc_tick::player_net::applied(behaviour, tick) {
                return;
            }
            #[cfg(feature = "vehicle")]
            if crate::gs_net::vehicle::draw(behaviour, false) {
                return;
            }
            static HOOK: crate::stock::Stock =
                crate::stock::Stock::new("gs_net_behaviour.gd", &["_net_state_applied"]);
            if !HOOK.extends(behaviour) || HOOK.own(behaviour) != 0 {
                behaviour.call("_net_state_applied", std::slice::from_ref(tick));
            }
        }
    }
}

/// `behaviour._net_interpolated(tick)`, done here for a bound one.
pub(crate) fn interpolated(behaviour: &mut Gd<Object>, tick: &Variant) {
    #[cfg(all(
        any(feature = "snapshot", feature = "predict"),
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::gs_net::seat_behaviour::arena(behaviour, tick.try_to_relaxed().unwrap_or(-1), 2) {
        return;
    }
    #[cfg(all(
        feature = "net_core",
        feature = "net_bits",
        feature = "snapshot",
        feature = "coin_grab"
    ))]
    if crate::gs_net::template::update(behaviour, true) {
        return;
    }

    #[cfg(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank",
        feature = "net_bits",
        feature = "net_core",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::buses_port::net::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 2) {
        return;
    }
    #[cfg(all(
        feature = "witches",
        feature = "net_core",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::lm_port::net::update(behaviour, tick.try_to_relaxed().unwrap_or(-1), true) {
        return;
    }
    #[cfg(all(
        feature = "brain",
        feature = "doors",
        feature = "crowd",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::murder::net::events::update(behaviour, tick.try_to_relaxed().unwrap_or(-1), true) {
        return;
    }
    #[cfg(all(
        feature = "deathrun",
        feature = "doors",
        feature = "crowd",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::hide_seek_port::net::events::update(
        behaviour,
        tick.try_to_relaxed().unwrap_or(-1),
        true,
    ) {
        return;
    }
    #[cfg(all(feature = "seek", feature = "brain", feature = "net_bits"))]
    if crate::gs_net::prop_hunt::events::update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 2) {
        return;
    }
    #[cfg(all(
        feature = "brain",
        feature = "decks",
        feature = "motor",
        feature = "volumes",
        feature = "players",
        feature = "weapon",
        feature = "killview",
        feature = "events",
        feature = "present",
        feature = "hull_view",
        feature = "rank",
        feature = "doors",
        feature = "crowd",
        feature = "net_core",
        feature = "net_bits",
        feature = "snapshot",
        feature = "net_pack",
        feature = "weapon_net",
        feature = "interp"
    ))]
    if crate::smash::net::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 2) {
        return;
    }
    #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
    if crate::gs_net::hungry::update(behaviour, tick.try_to_relaxed().unwrap_or(-1), true) {
        return;
    }
    #[cfg(all(
        feature = "airdrift",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::gs_net::airdrift::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 2) {
        return;
    }
    #[cfg(all(
        feature = "playlot",
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::gs_net::playlot::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 2) {
        return;
    }
    #[cfg(all(
        feature = "net_bits",
        feature = "motor",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::zz_ticks::net::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 2) {
        return;
    }
    #[cfg(all(
        feature = "course",
        feature = "hazards",
        feature = "net_bits",
        feature = "snapshot",
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "net_pack",
        feature = "weapon_net"
    ))]
    if crate::wipeout::net::player_update(behaviour, tick.try_to_relaxed().unwrap_or(-1), 2) {
        return;
    }
    match entry(behaviour) {
        Some(e) if e.own & INTERPOLATED == 0 || from_super(behaviour, "_net_interpolated") => {
            shown(e, behaviour)
        }
        _ => {
            #[cfg(feature = "motor")]
            if crate::fc_tick::player_net::interpolated(behaviour) {
                return;
            }
            #[cfg(feature = "vehicle")]
            if crate::gs_net::vehicle::draw(behaviour, true) {
                return;
            }
            static HOOK: crate::stock::Stock =
                crate::stock::Stock::new("gs_net_behaviour.gd", &["_net_interpolated"]);
            if !HOOK.extends(behaviour) || HOOK.own(behaviour) != 0 {
                behaviour.call("_net_interpolated", std::slice::from_ref(tick));
            }
        }
    }
}

/// True while `hook`'s stock body runs for the override's `super`: the override must not be asked again.
fn from_super(behaviour: &Gd<Object>, hook: &str) -> bool {
    crate::stock::is_entered(behaviour.instance_id().to_i64(), hook)
}

/// Notes a new state, then draws it.
fn arrived(e: Entry, behaviour: &mut Gd<Object>, tick: &Variant) {
    let at = tick.try_to_relaxed::<i64>().unwrap_or(-1);
    match e.shape {
        Shape::Toy => toy::arrived(behaviour),
        Shape::PlaylotProp | Shape::PlaylotNpc => playlot_prop::arrived(behaviour, at),
        Shape::ZzNpc => KEYS.with(|k| zz_npc::heard(k, behaviour)),
        _ => {}
    }
    shown(e, behaviour);
    if e.shape == Shape::PlaylotNpc {
        playlot_prop::weapon_arrived(behaviour);
    } else if e.shape == Shape::ZzNpc {
        KEYS.with(|k| zz_npc::arrived(k, behaviour));
    }
}

fn shown(e: Entry, behaviour: &mut Gd<Object>) {
    if e.own & DRAW == 0 {
        KEYS.with(|k| draw::draw(k, e.shape, behaviour));
    } else {
        behaviour.call("_draw", &[]);
    }
}

/// Reads one behaviour's body into it; false for one nothing here knows.
pub(crate) fn pull_one(behaviour: &mut Gd<Object>) -> bool {
    let Some(e) = entry(behaviour) else {
        return false;
    };
    if e.own & PULL == 0 || from_super(behaviour, "pull") {
        KEYS.with(|k| pull::pull(k, e.shape, behaviour));
    } else {
        behaviour.call("pull", &[]);
    }
    true
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBodyMirror {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimBodyMirror {
    /// What an override of `_net_state_applied` gets from `super`.
    #[func]
    fn applied(&self, behaviour: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimBodyMirror.applied");
        if let Some(e) = entry(&behaviour) {
            arrived(e, &mut behaviour.clone(), &tick.to_variant());
        }
    }

    /// The mirror of net id `id` is built: every rope of `nets` (id -> behaviour) tied to it finds its end.
    #[func]
    pub(crate) fn peer_came(&self, nets: AnyDictionary, id: i64) {
        crate::calls::hit("GSSimBodyMirror.peer_came");
        for (_, net) in nets.iter_shared() {
            let Ok(net) = net.try_to::<Gd<Object>>() else {
                continue;
            };
            if entry(&net)
                .is_some_and(|e| matches!(e.shape, Shape::PlaylotProp | Shape::PlaylotNpc))
            {
                playlot_prop::peer_came(&net, id);
            }
        }
    }

    /// Names the shape of `behaviour`'s script ("prop", "vehicle", "wheeled", "bus", "npc", "toy", "platform",
    /// "playlot_prop", "playlot_npc", "body", "truck" or "walker"). `stock` is the file name of
    /// the script that declares it: what extends that one keeps its overrides. False for an unknown shape or a script
    /// that is not `stock` nor extends it.
    #[func]
    pub(crate) fn bind(&self, behaviour: Gd<Object>, stock: GString, shape: GString) -> bool {
        crate::calls::hit("GSSimBodyMirror.bind");
        let shape = match shape.to_string().as_str() {
            "prop" => Shape::Prop,
            "vehicle" => Shape::Vehicle,
            "wheeled" => Shape::Wheeled,
            "bus" => Shape::Bus,
            "npc" => Shape::Npc,
            "zz_npc" => Shape::ZzNpc,
            "toy" => Shape::Toy,
            "platform" => Shape::Platform,
            "playlot_prop" => Shape::PlaylotProp,
            "playlot_npc" => Shape::PlaylotNpc,
            "body" => Shape::Body,
            "truck" => Shape::Truck,
            "walker" => Shape::Walker,
            _ => {
                godot_error!("GSSimBodyMirror: no shape called {shape}");
                return false;
            }
        };
        let Some(script) = behaviour.get_script() else {
            return false;
        };
        let id = script.instance_id().to_i64();
        if BOUND
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&id)
        {
            return true;
        }
        let stock = stock.to_string();
        let mut at = Some(script.clone());
        while let Some(s) = &at {
            if s.get_path().to_string().rsplit('/').next() == Some(stock.as_str()) {
                break;
            }
            at = s.get_base_script();
        }
        let Some(at) = at else {
            godot_error!(
                "GSSimBodyMirror: {} does not extend {stock}",
                script.get_path()
            );
            return false;
        };
        let (mine, theirs) = (declared(&script), declared(&at));
        let own = HOOKS
            .iter()
            .enumerate()
            .filter(|(i, _)| mine[*i] > theirs[*i])
            .fold(0, |bits, (_, (_, bit))| bits | bit);
        BOUND
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, Entry { shape, own });
        true
    }

    /// Reads every body in `nets` (its values are the behaviours) into its behaviour. One nothing is bound for pulls
    /// itself. The number read.
    #[func]
    pub(crate) fn pull_all(&self, nets: AnyDictionary) -> i64 {
        crate::calls::hit("GSSimBodyMirror.pull_all");
        let list: Vec<Variant> = nets.iter_shared().map(|(_, net)| net).collect();
        Self::pull_rows(list)
    }

    /// `pull_all` for a list.
    #[func]
    pub(crate) fn pull_list(&self, nets: AnyArray) -> i64 {
        crate::calls::hit("GSSimBodyMirror.pull_list");
        let list: Vec<Variant> = nets.iter_shared().collect();
        Self::pull_rows(list)
    }

    /// Reads one body as the stock script does, whatever its script overrides: for a spawn, and for an override's super.
    #[func]
    fn pull(&self, behaviour: Gd<Object>) {
        crate::calls::hit("GSSimBodyMirror.pull");
        if let Some(e) = entry(&behaviour) {
            KEYS.with(|k| pull::pull(k, e.shape, &mut behaviour.clone()));
        }
    }

    /// Draws one body as the stock script does, for an override's super.
    #[func]
    pub(crate) fn draw(&self, behaviour: Gd<Object>) {
        crate::calls::hit("GSSimBodyMirror.draw");
        if let Some(e) = entry(&behaviour) {
            KEYS.with(|k| draw::draw(k, e.shape, &mut behaviour.clone()));
        }
    }
}

impl GSSimBodyMirror {
    fn pull_rows(list: Vec<Variant>) -> i64 {
        let mut pulled = 0;
        for net in list {
            let Ok(mut net) = net.try_to::<Gd<Object>>() else {
                continue;
            };
            if !net.is_instance_valid() {
                continue;
            }
            if !pull_one(&mut net) {
                net.call("pull", &[]);
            }
            pulled += 1;
        }
        pulled
    }
}

/// A number held as a float or an int; 0 for anything else.
#[allow(clippy::cast_precision_loss)] // what `float(int)` does
pub(super) fn number(from: &Gd<Object>, name: &StringName) -> f64 {
    let v = from.get(name);
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .unwrap_or(0.0)
}
