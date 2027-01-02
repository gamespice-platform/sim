//! One Prop Hunt player's own turn: the command before the move, the move at an aimed gun's
//! pace, and what everybody else asks of the body: its eyes, its aim, its hull and its gun.
use super::requests::{GSSimPhPlayer, disguised, hitboxes, standing};
use super::{Obj, flag, num, obj, whole};
use crate::stock::Stock;
use godot::{classes::Node3D, prelude::*};
use std::{cell::RefCell, collections::HashMap};
/// `EYE_HEIGHT` and `BODY_HEIGHT` of the script.
const EYES: f32 = 1.6;
const TALL: f64 = 1.8;
const AIM: u32 = 1;
const EYE: u32 = 2;
static PLAYER: Stock = Stock::new(
    "ph_player.gd",
    &[
        "aim_scale",
        "eye_position",
        "before_tick",
        "step_controller",
    ],
);
static DISGUISE: Stock = Stock::new("gs_prop_disguise.gd", &["standing_size"]);
thread_local! {
    /// The slot of every weapon of the pack, by id; asked of the pack once.
    static SLOTS: RefCell<HashMap<StringName, i64>> = RefCell::default();
}

fn state(player: &Obj) -> Option<Obj> {
    obj(player, "controller").and_then(|c| obj(&c, "state"))
}

/// The load gate over this body: settling under the cover runs it with its input off.
fn gate_open(node: &Gd<Node>) -> bool {
    static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
    let mut at = Some(node.clone());
    while let Some(node) = at {
        if node.has_meta("gs_load_gate")
            && let Ok(mut gate) = node.get_meta("gs_load_gate").try_to::<Obj>()
        {
            if GATE.own(&gate) != 0 {
                return gate.call("is_open", &[]).booleanize();
            }
            return whole(&gate, "_state") == 2;
        }
        at = node.get_parent();
    }
    true
}

#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes"
))]
fn sample(sampler: Obj, delta: f64, open: bool) -> Option<Obj> {
    if open {
        crate::player_controller::sampler::sample_command(sampler, delta)
    } else {
        crate::player_controller::drive::new_command()
    }
}
#[cfg(not(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes"
)))]
fn sample(mut sampler: Obj, delta: f64, open: bool) -> Option<Obj> {
    let mut made = sampler
        .call("sample", &[delta.to_variant()])
        .try_to::<Obj>()
        .ok()?;
    if open {
        return Some(made);
    }
    made.get_script()?
        .upcast::<Object>()
        .call("new", &[])
        .try_to()
        .ok()
}

/// The command of this tick. False when the body does not move in it.
pub(crate) fn before(player: &Obj, delta: f64) -> bool {
    let Ok(node) = player.clone().try_cast::<Node>() else {
        return false;
    };
    let inside = node.is_inside_tree();
    if inside && !node.can_process() {
        return false;
    }
    if let Some(sampler) = obj(player, "sampler")
        && let Some(controller) = obj(player, "controller")
        && let Some(command) = sample(sampler, delta, !inside || gate_open(&node))
    {
        // The offline client's buttons go on after the sampling, or a fresh sample loses them.
        if let Ok(stamp) = player.get("command_stamp").try_to::<Callable>()
            && stamp.is_valid()
        {
            stamp.call(vslice![command]);
        }
        crate::controller_turn::give(&controller, &command.to_variant());
    }
    true
}

/// What an aimed gun leaves of the top speed.
fn pace(player: &Obj) -> f64 {
    if PLAYER.own(player) & AIM != 0 {
        return player.clone().call("aim_scale", &[]).to();
    }
    crate::roster_step::crew_pace(player)
}

/// The controller's tick at [`pace`]. The tunables are shared, so the speed is put back.
pub(crate) fn paced(player: &Obj, tick: i64, delta: f64) {
    let Some(controller) = obj(player, "controller") else {
        return;
    };
    let scale = pace(player);
    let change = obj(&controller, "tunables")
        .filter(|_| scale < 1.)
        .map(|mut settings| {
            let speed = num(&settings, "max_speed");
            settings.set("max_speed", &(speed * scale).to_variant());
            (settings, speed)
        });
    crate::controller_turn::tick(&controller, tick, delta);
    if let Some((mut settings, speed)) = change {
        settings.set("max_speed", &speed.to_variant());
    }
}

/// Where this player's eyes are: a person's, or the middle-top of the prop they are.
pub(crate) fn eye(player: &Obj) -> Vector3 {
    if PLAYER.own(player) & EYE != 0 {
        return player.clone().call("eye_position", &[]).to();
    }
    stock_eye(player)
}
fn stock_eye(player: &Obj) -> Vector3 {
    let mut height = EYES;
    if disguised(player)
        && let Some(mut d) = obj(player, "disguise")
    {
        let size = if DISGUISE.own(&d) != 0 {
            d.call("standing_size", &[]).to::<Vector3>()
        } else {
            standing(&d)
        };
        height = (f64::from(size.y) * 0.8).clamp(0.2, 2.0) as f32;
    }
    state(player).map_or(Vector3::ZERO, |s| s.get("position").to()) + Vector3::new(0., height, 0.)
}

fn slot_of(id: &StringName) -> Option<i64> {
    SLOTS.with_borrow_mut(|slots| {
        if slots.is_empty()
            && let Some(mut pack) = crate::zz_tick::global("ZeeWeaponPack")
        {
            for def in pack.call("weapons", &[]).to::<VarArray>().iter_shared() {
                if let Ok(def) = def.try_to::<Obj>() {
                    slots.insert(def.get("id").to(), whole(&def, "slot"));
                }
            }
        }
        slots.get(id).copied()
    })
}

/// The weapon in hand, by the rig, or by the slot the wire names when this is a mirror.
pub(crate) fn held(player: &Obj) -> StringName {
    let rig = obj(player, "weapons").or_else(|| {
        let node = player.clone().try_cast::<Node3D>().ok()?;
        node.get_node_or_null("Weapons").map(|n| n.upcast())
    });
    if let Some(arsenal) = rig.and_then(|rig| obj(&rig, "arsenal")) {
        return crate::held_slot::current_def(&arsenal)
            .try_to::<Obj>()
            .ok()
            .map_or_else(StringName::default, |def| def.get("id").to());
    }
    let slot = whole(player, "mirror_slot");
    if !flag(player, "mirrored") || slot <= 0 {
        return StringName::default();
    }
    player
        .get("dealt")
        .to::<Array<StringName>>()
        .iter_shared()
        .find(|id| slot_of(id) == Some(slot))
        .unwrap_or_default()
}

#[godot_api(secondary)]
impl GSSimPhPlayer {
    /// One tick of a body stepped alone.
    #[func(gd_self)]
    fn simulate(this: Gd<Self>, tick: i64, delta: f64) {
        let mut player = this.upcast::<Object>();
        let own = PLAYER.own(&player);
        let moves = if own & 4 != 0 {
            player
                .call("before_tick", &[delta.to_variant()])
                .booleanize()
        } else {
            before(&player, delta)
        };
        if !moves {
            return;
        }
        if own & 8 != 0 {
            player.call("step_controller", vslice![tick, delta, true]);
        } else {
            paced(&player, tick, delta);
        }
        if let Some(state) = state(&player) {
            player.set("global_position", &state.get("position"));
        }
    }
    #[func(gd_self)]
    fn before_tick(this: Gd<Self>, delta: f64) -> bool {
        before(&this.upcast(), delta)
    }
    #[func(gd_self)]
    fn step_controller(
        this: Gd<Self>,
        tick: i64,
        delta: f64,
        #[opt(default = false)] _served: bool,
    ) {
        paced(&this.upcast(), tick, delta);
    }
    #[func(gd_self)]
    fn aim_scale(this: Gd<Self>) -> f64 {
        crate::roster_step::crew_pace(&this.upcast())
    }
    #[func(gd_self)]
    fn eye_position(this: Gd<Self>) -> Vector3 {
        // An override that calls its parent lands here, so this never asks for the override.
        stock_eye(&this.upcast())
    }
    /// Which way they look, as a unit vector: from yaw and pitch, never a camera.
    #[func(gd_self)]
    fn aim_direction(this: Gd<Self>) -> Vector3 {
        let Some(state) = state(&this.upcast()) else {
            return Vector3::FORWARD;
        };
        -Basis::from_euler(
            EulerOrder::YXZ,
            Vector3::new(
                num(&state, "pitch").to_radians() as f32,
                crate::fps_state::value::<f64>(&state, "yaw").to_radians() as f32,
                0.,
            ),
        )
        .col_c()
    }
    /// The hull's height now: a prop's, or a person's.
    #[func(gd_self)]
    fn hull_height(this: Gd<Self>) -> f64 {
        obj(&this.upcast(), "controller")
            .and_then(|c| obj(&c, "tunables"))
            .map_or(TALL, |t| num(&t, "stand_height"))
    }
    /// The prop's hitbox follows the view while it is not locked.
    #[func(gd_self)]
    fn refit(this: Gd<Self>) {
        let mut player = this.upcast::<Object>();
        if disguised(&player) && obj(&player, "disguise").is_some_and(|d| !flag(&d, "locked")) {
            hitboxes(&mut player);
        }
    }
    #[func(gd_self)]
    fn held_id(this: Gd<Self>) -> StringName {
        held(&this.upcast())
    }
}
