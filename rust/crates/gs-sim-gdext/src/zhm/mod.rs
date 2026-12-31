//! The brains of zz-historical-monsters and npc-bugged-up: what their states ask and do every think.
//!
//! The scripts build the state machine out of the methods here and keep the events (entering a
//! state, dying, a limb lost). One native object per brain, which it knows by its instance id.

mod bug;
pub(crate) mod monster;

use std::cell::{Cell, RefCell};

use godot::prelude::*;

use crate::any_dict::element;
use crate::gs_npc_ai::{motion, npc, tactics, think};
use crate::names::{held, names, read};

names!(Keys {
    action,
    context,
    delta,
    entered_at = "_entered_at",
    host,
    host_of = "_host",
    id,
    landed = "_landed",
    machine,
    node,
    npc,
    position,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Beyond this a hunter runs, metres.
const RUN_FROM: f64 = 8.0;
/// How much faster than a walk it closes in when nearer.
const CLOSING: f64 = 1.4;
/// The part of a windup during which an attacker still turns after its target.
const TRACKING: f64 = 0.8;

/// A brain and its settings.
#[derive(Default)]
struct Link {
    brain: Cell<Option<InstanceId>>,
    cfg: RefCell<VarDictionary>,
}

/// One think of a brain: its npc and where that stands.
struct Mind {
    b: Gd<Object>,
    npc: Gd<Object>,
    at: Vector3,
}

/// Somebody an attack may reach.
struct Victim {
    id: StringName,
    at: Vector3,
}

/// A number of the settings, whole or not.
fn number(d: &VarDictionary, key: &str, fallback: f64) -> f64 {
    d.get(key)
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(fallback)
}

impl Link {
    fn bind(&self, brain: &Gd<Object>, cfg: VarDictionary) {
        self.brain.set(Some(brain.instance_id()));
        *self.cfg.borrow_mut() = cfg;
    }

    /// The brain with its npc, while both are there.
    fn mind(&self) -> Option<Mind> {
        let b = Gd::<Object>::try_from_instance_id(self.brain.get()?).ok()?;
        let npc = KEYS.with(|k| held::<Object>(&b, &k.npc))?;
        let at = npc::position(&npc);
        Some(Mind { b, npc, at })
    }

    /// One group of the settings (`bite`, `charge`), empty when there is none.
    fn group(&self, name: &str) -> VarDictionary {
        self.cfg
            .borrow()
            .get(name)
            .map(|v| element(&v))
            .unwrap_or_default()
    }

    fn setting(&self, key: &str, fallback: f64) -> f64 {
        number(&self.cfg.borrow(), key, fallback)
    }
}

impl Mind {
    fn now(&self) -> f64 {
        think::clock(&self.b)
    }

    fn delta(&self) -> f64 {
        KEYS.with(|k| held::<Object>(&self.b, &k.context).map_or(0.0, |c| read(&c, &k.delta)))
    }

    /// Seconds in the state it is in.
    fn elapsed(&self) -> f64 {
        KEYS.with(|k| {
            held::<Object>(&self.b, &k.machine)
                .map_or(0.0, |m| self.now() - read::<f64>(&m, &k.entered_at))
        })
    }

    fn target(&self) -> Vector3 {
        think::target_position(&self.b, self.at)
    }

    /// How far its target is over the floor.
    fn distance(&self) -> f64 {
        motion::flat_length(self.target() - self.at)
    }

    fn node(&self) -> Option<Gd<Node>> {
        KEYS.with(|k| held::<Node>(&self.npc, &k.node))
    }

    /// The way it looks, as its body stands.
    fn forward(&self) -> Vector3 {
        self.node()
            .and_then(|n| n.try_cast::<Node3D>().ok())
            .map_or(Vector3::FORWARD, |n| {
                -n.get_global_transform().basis.col_c()
            })
    }

    /// The flat way to its target, or the way it looks when it stands on it.
    fn toward_target(&self) -> Vector3 {
        let way = flat(self.target() - self.at);
        if way.length() < 0.01 {
            self.forward()
        } else {
            way.normalized()
        }
    }

    fn face_target(&self) {
        motion::face(&self.b, self.toward_target());
    }

    /// Nobody to hunt: back to where the target was last known, else stand.
    fn go_back(&self, speed: f64) {
        let to = tactics::last_known_position(&self.b);
        if to.x.is_finite() {
            motion::steer_along_path(&self.b, to, speed, self.delta());
        } else {
            motion::halt(&self.b);
        }
    }

    /// After the target, running while it is far.
    fn chase(&self, walk: f64, run: f64, scale: f64) {
        let speed = if self.distance() > RUN_FROM {
            run
        } else {
            walk * CLOSING
        };
        motion::steer_along_path(&self.b, self.target(), speed * scale, self.delta());
    }

    /// The object the attacks go out through: the brain's `host`, which its `_host()` finds or makes.
    fn host(&self, overridden: bool) -> Option<Gd<Object>> {
        KEYS.with(|k| {
            let known = if overridden {
                None
            } else {
                held::<Object>(&self.b, &k.host)
            };
            known.or_else(|| {
                self.b
                    .clone()
                    .call(&k.host_of, &[])
                    .try_to::<Option<Gd<Object>>>()
                    .ok()
                    .flatten()
            })
        })
    }
}

fn flat(v: Vector3) -> Vector3 {
    Vector3::new(v.x, 0.0, v.z)
}

/// The `{id, position}` rows a host answers with.
fn victims(rows: &VarArray) -> Vec<Victim> {
    KEYS.with(|k| {
        rows.iter_shared()
            .filter_map(|row| {
                let row = element(&row);
                Some(Victim {
                    id: row.get(&k.id)?.try_to_relaxed().ok()?,
                    at: row.get(&k.position)?.try_to().ok()?,
                })
            })
            .collect()
    })
}
