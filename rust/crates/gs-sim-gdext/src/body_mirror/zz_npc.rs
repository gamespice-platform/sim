//! A Zombie Zone zombie (`zz_npc_net.gd`): what an NPC replicates, and how it is posed.

use godot::classes::Time;
use godot::prelude::*;

use super::Keys;
use super::pull::npc_state;
use crate::names::{held, read, write};

/// Five bits each for the animation, the flags and the last hit.
const FIVE: i64 = 31;
/// `GSNpcNetSync.LIMB_BITS`: eight.
const LIMBS: i64 = 255;

/// Nothing for a dead zombie or one without a body: the behaviour keeps what it last said.
pub(super) fn pull(k: &Keys, behaviour: &mut Gd<Object>) {
    let Some(npc) = held::<Object>(behaviour, &k.npc).filter(|npc| read::<bool>(npc, &k.alive))
    else {
        return;
    };
    let Some(body) = held::<Node3D>(behaviour, &k.body) else {
        return;
    };
    npc_state(k, &npc, behaviour);
    write(
        behaviour,
        &k.net_anim,
        read::<i64>(&body, &k.anim).clamp(0, FIVE),
    );
    write(behaviour, &k.net_flags, read::<i64>(&body, &k.flags) & FIVE);
    write(
        behaviour,
        &k.net_hit,
        read::<i64>(&body, &k.hit_code) & FIVE,
    );
    write(
        behaviour,
        &k.net_limbs,
        read::<i64>(&body, &k.limb_mask) & LIMBS,
    );
}

/// A snapshot told of it, though no value need have changed.
#[allow(clippy::cast_possible_wrap)] // milliseconds since the start
pub(super) fn heard(k: &Keys, behaviour: &mut Gd<Object>) {
    let now = Time::singleton().get_ticks_msec() as i64;
    write(behaviour, &k.state_msec, now);
}

/// Onto a client's mirror of the zombie; the server's own body is where these came from.
#[allow(clippy::cast_precision_loss)] // seven bits
pub(super) fn arrived(k: &Keys, behaviour: &Gd<Object>) {
    let theirs = held::<Object>(behaviour, &k.identity)
        .is_some_and(|identity| !read::<bool>(&identity, &k.is_authoritative));
    let Some(mut body) = held::<Node3D>(behaviour, &k.body).filter(|_| theirs) else {
        return;
    };
    write(&mut body, &k.anim, read::<i64>(behaviour, &k.net_anim));
    write(&mut body, &k.flags, read::<i64>(behaviour, &k.net_flags));
    write(&mut body, &k.hit_code, read::<i64>(behaviour, &k.net_hit));
    write(
        &mut body,
        &k.limb_mask,
        read::<i64>(behaviour, &k.net_limbs),
    );
    write(
        &mut body,
        &k.health,
        read::<i64>(behaviour, &k.net_health) as f64,
    );
}
