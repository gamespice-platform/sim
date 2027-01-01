//! `HungryPieceNet`: a piece to and from the fields that replicate it, with its monster's flags and its node.

use godot::builtin::AnyDictionary;
use godot::classes::{Node2D, Object};
use godot::prelude::*;

use super::net;
use crate::names::{names, read, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

names!(Keys {
    piece, bridge, world, identity, entity, state, position, owner_id, monster_for, roster = "_monsters", mass_rules, tunables, adopt_flags, flags, blinded,
    beacon, net_blind, net_beacon, net_flags, is_authoritative, is_predicted, always_relevant, last_state_tick,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static WORLD: Stock = Stock::new("hungry_world.gd", &["monster_for"]);
static BRIDGE: Stock = Stock::new("hungry_net_bridge.gd", &["mass_rules"]);
static MONSTER: Stock = Stock::new("hungry_monster.gd", &["adopt_flags"]);

fn child(of: &Obj, name: &StringName) -> Option<Obj> {
    // A freed object does not convert.
    of.get(name).try_to::<Obj>().ok()
}

/// Whose piece it is.
fn monster(k: &Keys, behaviour: &Obj, piece: &Obj) -> Option<Obj> {
    let mut world = child(&child(behaviour, &k.bridge)?, &k.world)?;
    let owner = piece.get(&k.owner_id);
    let found = if WORLD.own(&world) == 0 {
        let monsters = world.get(&k.roster).try_to::<AnyDictionary>().ok()?;
        monsters.get(&owner)?
    } else {
        world.call(&k.monster_for, &[owner])
    };
    found.try_to::<Obj>().ok()
}

fn node_of(k: &Keys, identity: Option<&Obj>) -> Option<Gd<Node2D>> {
    child(identity?, &k.entity)?.try_cast::<Node2D>().ok()
}

fn place(k: &Keys, identity: Option<&Obj>, state: &Obj) {
    if let Some(mut node) = node_of(k, identity) {
        node.set_position(read::<Vector2>(state, &k.position));
    }
}

fn push(k: &Keys, behaviour: &Obj, state: &Obj) {
    let rules = child(behaviour, &k.bridge).and_then(|mut bridge| {
        if BRIDGE.own(&bridge) == 0 {
            let world = child(&bridge, &k.world)?;
            return child(&child(&world, &k.tunables)?, &k.mass_rules);
        }
        bridge.call(&k.mass_rules, &[]).try_to::<Obj>().ok()
    });
    net::push(behaviour, state.clone(), rules.as_ref());
}

/// Every piece's behaviour, one object for all of them.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHungryPieceSeat {
    /// The flags that are a monster's effects and not the piece's.
    effects: i64,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimHungryPieceSeat {
    /// `effects` is `HungryContent.EFFECT_MASK`.
    #[func]
    fn setup(&mut self, effects: i64) {
        crate::calls::hit("GSSimHungryPieceSeat.setup");
        self.effects = effects;
    }

    /// The simulation into the replicated properties, and onto the node. A beaconed monster is relevant to everybody,
    /// which only the authority decides.
    #[func]
    pub(crate) fn pull(&self, mut behaviour: Obj, _timer_scale: Variant) {
        crate::calls::hit("GSSimHungryPieceSeat.pull");
        KEYS.with(|k| {
            let Some(piece) = child(&behaviour, &k.piece) else {
                return;
            };
            let Some(state) = child(&piece, &k.state) else {
                return;
            };
            net::pull(&state, behaviour.clone());
            let mut identity = child(&behaviour, &k.identity);
            if let Some(monster) = monster(k, &behaviour, &piece) {
                let beacon = monster.get(&k.beacon);
                behaviour.set(&k.net_blind, &monster.get(&k.blinded));
                behaviour.set(&k.net_beacon, &beacon);
                if let Some(identity) = identity.as_mut()
                    && read::<bool>(identity, &k.is_authoritative)
                {
                    identity.set(&k.always_relevant, &beacon);
                }
            }
            place(k, identity.as_ref(), &state);
        });
    }

    /// A snapshot onto the piece and its monster. The node of a predicted piece stays where the prediction drew it.
    #[func]
    pub(crate) fn applied(&self, mut behaviour: Obj, tick: i64) {
        crate::calls::hit("GSSimHungryPieceSeat.applied");
        KEYS.with(|k| {
            let Some(piece) = child(&behaviour, &k.piece) else {
                return;
            };
            let Some(state) = child(&piece, &k.state) else {
                return;
            };
            write(&mut behaviour, &k.last_state_tick, tick);
            push(k, &behaviour, &state);
            if let Some(mut monster) = monster(k, &behaviour, &piece) {
                let flags = behaviour.get(&k.net_flags);
                if MONSTER.own(&monster) == 0 {
                    let flags = flags.try_to_relaxed::<i64>().unwrap_or(0) & self.effects;
                    write(&mut monster, &k.flags, flags);
                } else {
                    monster.call(&k.adopt_flags, &[flags]);
                }
                monster.set(&k.blinded, &behaviour.get(&k.net_blind));
                monster.set(&k.beacon, &behaviour.get(&k.net_beacon));
            }
            let mut identity = child(&behaviour, &k.identity);
            let predicted = identity
                .as_mut()
                .is_some_and(|identity| identity.call(&k.is_predicted, &[]).booleanize());
            if !predicted {
                place(k, identity.as_ref(), &state);
            }
        });
    }

    /// A frame between snapshots, onto a remote piece.
    #[func]
    pub(crate) fn interpolated(&self, behaviour: Obj) {
        crate::calls::hit("GSSimHungryPieceSeat.interpolated");
        KEYS.with(|k| {
            let Some(state) = child(&behaviour, &k.piece).and_then(|piece| child(&piece, &k.state))
            else {
                return;
            };
            push(k, &behaviour, &state);
            place(k, child(&behaviour, &k.identity).as_ref(), &state);
        });
    }
}
