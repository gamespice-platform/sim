//! How a Zombie Zone zombie steers: `GSNpcAiBrain`'s moves over its body's `wish`, the horde's crowd grid and the turn
//! state the horde keeps. `gs_npc_ai::motion` asks here first; `false` sends it on to the stock move.

use godot::prelude::*;
use gs_sim_zombie::steer::Watch;

use super::brains::{KEYS, Z, claims};
use crate::crowd::GSSimCrowdGrid;
use crate::gs_npc::director;
use crate::gs_npc_ai::{motion, npc};
use crate::names::{held, read, write};
use crate::zombie::{GSSimZombieBrains, Walk, gv, pose, v3};

/// How long a stuck zombie leaves its path's corners for a straight walk (s).
const ROUGH_SECONDS: f64 = 4.0;

/// Straight at `to`, without the crowd.
pub(crate) fn toward(b: &Gd<Object>, to: Vector3, speed: f64) -> bool {
    if !claims(b) {
        return false;
    }
    KEYS.with(|k| {
        let Some(z) = Z::of(k, b).filter(|z| npc::is_alive(&z.npc)) else {
            return true;
        };
        let way = to - z.here();
        let flat = Vector3::new(way.x, 0.0, way.z);
        let (Some(mut body), true) = (z.body.clone(), flat.length() >= 0.001) else {
            return true;
        };
        let direction = flat.normalized();
        write(&mut body, &k.wish, direction * speed as f32);
        motion::face(b, direction);
        true
    })
}

/// Toward `to` along the path, keeping `spacing` from the crowd.
pub(crate) fn spacing(b: &Gd<Object>, to: Vector3, speed: f64, spacing: f64) -> bool {
    if !claims(b) {
        return false;
    }
    KEYS.with(|k| walk(&Z::of(k, b)?, to, speed, spacing))
        .is_some()
}

/// `None`: something the walk needs is missing, so the stock steering has it.
fn walk(z: &Z, to: Vector3, speed: f64, spacing: f64) -> Option<()> {
    let k = z.k;
    let mut body = z.body.clone()?;
    let grid = held::<GSSimCrowdGrid>(z.horde.as_ref()?, &k.crowd)?;
    let mut brains = z.brains()?;
    let character = held::<Object>(&z.b, &k.character)?;
    let context = held::<Object>(&z.b, &k.context)?;
    if !npc::is_alive(&z.npc) || motion::avoider_of(&z.b).is_some() {
        return None;
    }
    let own = grid
        .bind()
        .grid
        .index_of(read::<i64>(&z.npc, &k.instance_id));
    if own < 0 {
        return None;
    }
    let mut b = z.b.clone();
    let goal = motion::goal_for(&z.b, to);
    if goal == director::NOWHERE {
        write(&mut b, &k.cruise_dest, to);
        return Some(());
    }
    let (here, facing) = pose(&body);
    let direction = grid
        .bind()
        .grid
        .spaced_direction(own, here, v3(goal), spacing, facing)?;
    let now = motion::world_now(&z.b);
    let path = held::<Object>(&z.b, &k.path).filter(|path| path.has_method(&k.go_rough));
    let step = Walk {
        here,
        facing,
        facing_at_tick: read(&z.b, &k.facing_at_tick),
        direction,
        to: goal,
        speed,
        delta: read(&context, &k.delta),
        now,
    };
    let out = brains.bind_mut().walk(
        z.b.instance_id().to_i64(),
        &character,
        read(&z.b, &k.stuck_seconds),
        &step,
        path.is_some(),
    )?;
    if !out.steered {
        return Some(());
    }
    if let Some(wish) = out.wish {
        write(&mut body, &k.wish, gv(wish));
    }
    if let Some(look) = out.look {
        body.look_at(gv(look));
    }
    write(&mut b, &k.cruise_to, goal);
    write(&mut b, &k.cruise_dest, to);
    if let (Watch::Stuck, Some(path)) = (out.watch, path) {
        director::go_rough(&path, now + ROUGH_SECONDS);
    }
    Some(())
}

/// Turns toward `direction` at the pace of the zombie's character.
pub(crate) fn face(b: &Gd<Object>, direction: Vector3) -> bool {
    if !claims(b) {
        return false;
    }
    KEYS.with(|k| {
        let z = Z::of(k, b).filter(|z| npc::is_alive(&z.npc))?;
        let mut body = z.body.clone()?;
        let mut brains: Gd<GSSimZombieBrains> = z.brains()?;
        let character = held::<Object>(b, &k.character)?;
        let delta: f64 = read(&held::<Object>(b, &k.context)?, &k.delta);
        if delta <= 0.0 {
            return None;
        }
        let look = brains.bind_mut().face(
            b.instance_id().to_i64(),
            &character,
            read(b, &k.stuck_seconds),
            pose(&body),
            read(b, &k.facing_at_tick),
            direction,
            delta,
        )?;
        if let Some(look) = look {
            body.look_at(gv(look));
        }
        Some(())
    })
    .is_some()
}

/// Stands still.
pub(crate) fn halt(b: &Gd<Object>) -> bool {
    if !claims(b) {
        return false;
    }
    KEYS.with(|k| {
        let mut body = Z::of(k, b)?.body?;
        write(&mut body, &k.wish, Vector3::ZERO);
        Some(())
    })
    .is_some()
}

/// The horde's own grid, which its zombies keep clear of one another by.
pub(crate) fn crowd(b: &Gd<Object>) -> Option<Gd<GSSimCrowdGrid>> {
    if !claims(b) {
        return None;
    }
    KEYS.with(|k| held(&Z::of(k, b)?.horde?, &k.crowd))
}
