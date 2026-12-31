//! What the limbs a body lost do to it (`GSNpcLimbs.speed_scale`, `attack_scale`), and a hit by point.

use godot::builtin::AnyDictionary;
use godot::classes::Node;
use godot::prelude::*;

use crate::names::{names, read_dict};
use crate::npc_limbs::{GSSimNpcLimbs, hit};

names!(Keys {
    attack,
    defs,
    gone = "_gone",
    slow,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The slowest lost limbs leave a body.
const SLOWEST: f64 = 0.2;

/// The product of `key` over the lost limbs, 1 for a limb without one.
fn product(k: &Keys, limbs: &Gd<Node>, key: &StringName) -> f64 {
    let gone = read_dict(limbs, &k.gone);
    if gone.is_empty() {
        return 1.0;
    }
    let defs = read_dict(limbs, &k.defs);
    let key = key.to_variant();
    gone.keys_array()
        .iter_shared()
        .filter_map(|limb| defs.get(&limb)?.try_to::<AnyDictionary>().ok())
        .filter_map(|def| def.get(&key)?.try_to_relaxed::<f64>().ok())
        .product()
}

#[godot_api(secondary)]
impl GSSimNpcLimbs {
    /// `GSNpcLimbs.hit`: hurts the limb at `point`; the limb it severed, or empty.
    #[func]
    fn hit_at(
        &self,
        mut limbs: Gd<Node>,
        point: Vector3,
        damage: f64,
        impulse: Vector3,
    ) -> StringName {
        crate::calls::hit("GSSimNpcLimbs.hit_at");
        let key = self.limb_at(limbs.clone(), point);
        hit(&mut limbs, &key, point, damage, impulse)
    }

    #[func]
    fn speed_scale(limbs: Gd<Node>) -> f64 {
        crate::calls::hit("GSSimNpcLimbs.speed_scale");
        KEYS.with(|k| product(k, &limbs, &k.slow).max(SLOWEST))
    }

    #[func]
    fn attack_scale(limbs: Gd<Node>) -> f64 {
        crate::calls::hit("GSSimNpcLimbs.attack_scale");
        KEYS.with(|k| product(k, &limbs, &k.attack))
    }
}
