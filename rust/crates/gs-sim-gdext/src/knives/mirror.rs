//! The mirror keeps the same knife object across a bounce and resets a stuck knife's
//! holder search only when the server changes its victim or the rider disappears.
use super::{FLY, GONE, Names, Obj, SEEK_SECONDS, STUCK, events, lives, player_for};
use crate::runtime_nodes::GSSimWeaponKnivesNode;
use crate::stock::Stock;
use godot::prelude::*;

static MIRRORS: Stock = Stock::new(
    "gs_weapon_knives.gd",
    &[
        "mirror",
        "entries",
        "glides",
        "turn_of",
        "_drop_view",
        "_rider",
    ],
);

fn table(layer: &Obj) -> VarDictionary {
    layer.get("_knives").to()
}
fn knife(layer: &Obj, id: i64) -> Option<Obj> {
    table(layer).get(id)?.try_to().ok()
}
pub(crate) fn entries(layer: &mut Obj) -> VarArray {
    if !MIRRORS.extends(layer) || MIRRORS.own(layer) & 2 != 0 {
        layer.call("entries", &[]).to()
    } else {
        table(layer).values_array()
    }
}
pub(crate) fn turn(layer: &mut Obj, id: i64) -> (bool, Vector3) {
    let hooks = MIRRORS.own(layer);
    let current = knife(layer, id);
    let glides = if hooks & 4 != 0 {
        layer.call("glides", &[id.to_variant()]).booleanize()
    } else {
        current
            .as_ref()
            .is_some_and(|k| k.get("glide").booleanize())
    };
    if !glides {
        return (false, Vector3::ZERO);
    }
    let turn = if hooks & 8 != 0 {
        layer.call("turn_of", &[id.to_variant()]).to()
    } else {
        current.map_or(Vector3::ZERO, |k| k.get("turn").to())
    };
    (true, turn)
}
fn rider(layer: &mut Obj, id: i64) -> Option<Obj> {
    if MIRRORS.own(layer) & 32 != 0 {
        return layer.call("_rider", &[id.to_variant()]).try_to().ok();
    }
    let call = layer.get("player_for").try_to::<Callable>().ok()?;
    if !call.is_valid() || id == 0 {
        return None;
    }
    let mut player = player_for(&call, id)?;
    lives(&mut player).then_some(player)
}
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn mirror(
    layer: &mut Obj,
    id: i64,
    owner: i64,
    phase: i64,
    victim: i64,
    at: Vector3,
    motion: Vector3,
    glide: bool,
    turn: Vector3,
) {
    if layer.get("is_authority").booleanize() {
        return;
    }
    let mut knives = table(layer);
    let current = knife(layer, id);
    if phase == GONE {
        if let Some(mut knife) = current {
            if MIRRORS.own(layer) & 16 != 0 {
                layer.call("_drop_view", &[knife.to_variant()]);
            } else {
                events::drop_view(&mut knife, &Names::new());
            }
            knives.remove(id);
        }
        return;
    }
    let mut knife = if let Some(knife) = current {
        knife
    } else {
        let Ok(mut factory) = layer.get("_knife_factory").try_to::<Obj>() else {
            return;
        };
        let Ok(mut knife) = factory.call("new", &[]).try_to::<Obj>() else {
            return;
        };
        knife.set("id", &id.to_variant());
        knives.set(id, &knife);
        knife
    };
    let was = knife.get("phase").to::<i64>();
    knife.set("owner", &owner.to_variant());
    knife.set("phase", &phase.to_variant());
    knife.set("victim", &victim.to_variant());
    knife.set("at", &at.to_variant());
    knife.set(
        "velocity",
        &if phase == FLY { motion } else { Vector3::ZERO }.to_variant(),
    );
    let flying = glide && phase == FLY;
    knife.set("glide", &flying.to_variant());
    knife.set(
        "turn",
        &if flying { turn } else { Vector3::ZERO }.to_variant(),
    );
    if motion.length() > 0.01 {
        knife.set("facing", &motion.normalized().to_variant());
    }
    if phase == FLY
        && was == FLY
        && knife.get("bounces").to::<i64>() == 0
        && knife.get("age").to::<f64>() > 0.
        && !glide
    {
        knife.set("bounces", &1.to_variant());
    }
    if phase != STUCK {
        return;
    }
    let rider = rider(layer, victim);
    if was != STUCK
        || knife.get("holder").is_nil()
        || (knife.get("riding").booleanize() && rider.is_none())
    {
        knife.set("seek", &SEEK_SECONDS.to_variant());
        knife.set("part", &Variant::nil());
    }
    knife.set("riding", &rider.is_some().to_variant());
    if let Some(player) = rider
        && let Some(state) = crate::game_frame::obj(&player, "controller")
            .and_then(|c| crate::game_frame::obj(&c, "state"))
    {
        knife.set(
            "offset",
            &(at - state.get("position").to::<Vector3>()).to_variant(),
        );
    }
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(crate) fn receive(
    layer: &mut Obj,
    id: i64,
    owner: i64,
    phase: i64,
    victim: i64,
    at: Vector3,
    motion: Vector3,
    glide: bool,
    turn: Vector3,
) {
    if !MIRRORS.extends(layer) || MIRRORS.own(layer) & 1 != 0 {
        layer.call(
            "mirror",
            vslice![id, owner, phase, victim, at, motion, glide, turn],
        );
    } else {
        mirror(layer, id, owner, phase, victim, at, motion, glide, turn);
    }
}
#[godot_api(secondary)]
impl GSSimWeaponKnivesNode {
    #[func(gd_self)]
    fn entries(this: Gd<Self>) -> VarArray {
        table(&this.upcast()).values_array()
    }
    #[func(gd_self)]
    fn glides(this: Gd<Self>, id: i64) -> bool {
        knife(&this.upcast(), id).is_some_and(|k| k.get("glide").booleanize())
    }
    #[func(gd_self)]
    fn turn_of(this: Gd<Self>, id: i64) -> Vector3 {
        knife(&this.upcast(), id)
            .filter(|k| k.get("glide").booleanize())
            .map_or(Vector3::ZERO, |k| k.get("turn").to())
    }
    #[func(gd_self)]
    fn _rider(this: Gd<Self>, id: i64) -> Option<Obj> {
        let layer = this.upcast::<Object>();
        let call = layer.get("player_for").try_to::<Callable>().ok()?;
        if id == 0 || !call.is_valid() {
            return None;
        }
        let mut player = player_for(&call, id)?;
        lives(&mut player).then_some(player)
    }
    #[func(gd_self)]
    fn bind_view(this: Gd<Self>, ragdoll_layer: Option<Gd<Node>>, blood_layer: Option<Gd<Node>>) {
        let mut layer = this.upcast::<Object>();
        layer.set("ragdolls", &ragdoll_layer.to_variant());
        layer.set("blood", &blood_layer.to_variant());
    }
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn mirror(
        this: Gd<Self>,
        id: i64,
        owner: i64,
        phase: i64,
        victim: i64,
        at: Vector3,
        motion: Vector3,
        #[opt(default = false)] glide: bool,
        #[opt(default=Vector3::ZERO)] turn: Vector3,
    ) {
        mirror(
            &mut this.upcast(),
            id,
            owner,
            phase,
            victim,
            at,
            motion,
            glide,
            turn,
        );
    }
}
