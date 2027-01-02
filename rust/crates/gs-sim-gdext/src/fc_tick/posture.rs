//! `GSSimFcPosture`: what an idle weapon tick asks a player's arsenal (`GSWeaponArsenal.idle_posture` and `idle_still`),
//! read from the simulated state the full weapon context uses, so an idle tick's spread matches a full tick's.

use godot::prelude::*;
use gs_sim_players::{Config, OUT, PostIn, idle_row};

use super::{float, global};
use crate::names::{held, names, read, write};

names!(Names {
    controller,
    state,
    sprinting,
    health,
    last_damage_tick,
    arsenal,
    authority,
    tick_rate,
    _posture_tick,
    tick,
    speed,
    airborne,
    crouched,
    sliding,
    wall_running,
    hurt_tick,
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;

fn config() -> Config {
    let flinch = global("GSWeaponAccuracyClass").map(|class| float(&class.get("FLINCH_SEC")));
    Config {
        ground_mode: GROUND,
        flinch_sec: flinch.unwrap_or(0.4),
    }
}

/// The posture row of `player`'s tick with the still flag last, and whether it is still. `None` without a controller.
pub(crate) fn row(player: &Gd<Object>) -> Option<([f64; OUT], bool)> {
    NAMES.with(|k| {
        let controller: Gd<Object> = held(player, &k.controller)?;
        let state: Gd<Object> = held(&controller, &k.state)?;
        let velocity: Vector3 = crate::fps_state::get(&state, "velocity")
            .try_to()
            .unwrap_or_default();
        let health: Option<Gd<Object>> = held(player, &k.health);
        let arsenal: Option<Gd<Object>> = held(player, &k.arsenal);
        let seen = PostIn {
            vel_x: velocity.x,
            vel_z: velocity.z,
            mode: crate::fps_state::get(&state, "mode")
                .try_to()
                .unwrap_or_default(),
            crouch_fraction: float(&crate::fps_state::get(&state, "crouch_fraction")),
            slide_time: float(&crate::fps_state::get(&state, "slide_time")),
            wall_run_time: float(&crate::fps_state::get(&state, "wall_run_time")),
            sprinting: read(&state, &k.sprinting),
            tick: read(player, &k._posture_tick),
            last_hurt: health.map_or(-1, |health| read(&health, &k.last_damage_tick)),
            rate: arsenal.map_or(0, |arsenal| read(&arsenal, &k.tick_rate)),
        };
        let mut out = [0.0; OUT];
        let still = idle_row(&seen, &config(), &mut out);
        out[OUT - 1] = f64::from(u8::from(still));
        Some((out, still))
    })
}

/// A configured `GSSimPlayerPost` for the batched loop, which fills every idle player's row in one call.
pub(super) fn batch_post() -> Variant {
    #[cfg(feature = "players")]
    {
        let mut made = crate::players::GSSimPlayerPost::new_gd();
        let set = config();
        made.bind_mut().configure(set.ground_mode, set.flinch_sec);
        made.to_variant()
    }
    #[cfg(not(feature = "players"))]
    Variant::nil()
}

/// One player's answers to its arsenal. The player holds it: a callable does not.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcPosture {
    player: Option<InstanceId>,
    /// Refilled each idle tick; a behaviour's tick only reads it.
    context: Option<Gd<Object>>,
}

impl GSSimFcPosture {
    fn player(&self) -> Option<Gd<Object>> {
        Gd::try_from_instance_id(self.player?).ok()
    }
}

#[godot_api]
impl GSSimFcPosture {
    /// Answers for `player` from now on, in `context` (a new `GSWeaponContext`).
    #[func]
    fn fit(&mut self, player: Gd<Object>, context: Gd<Object>) {
        crate::calls::hit("GSSimFcPosture.fit");
        self.player = Some(player.instance_id());
        self.context = Some(context);
    }

    /// The posture fields of the full context.
    #[func]
    fn context(&self) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimFcPosture.context");
        let mut ctx = self.context.clone()?;
        let Some(player) = self.player() else {
            return Some(ctx);
        };
        NAMES.with(|k| {
            let tick: i64 = read(&player, &k._posture_tick);
            write(&mut ctx, &k.tick, tick);
            let authority = held::<Object>(&player, &k.arsenal)
                .is_some_and(|arsenal| read(&arsenal, &k.authority));
            write(&mut ctx, &k.authority, authority);
            let Some((row, _)) = row(&player) else {
                return;
            };
            write(&mut ctx, &k.speed, row[0]);
            write(&mut ctx, &k.airborne, row[1] != 0.0);
            write(&mut ctx, &k.crouched, row[2] != 0.0);
            write(&mut ctx, &k.sliding, row[4] != 0.0);
            write(&mut ctx, &k.sprinting, row[5] != 0.0);
            write(&mut ctx, &k.wall_running, row[6] != 0.0);
            write(&mut ctx, &k.hurt_tick, row[8] as i64);
        });
        Some(ctx)
    }

    /// Whether that posture is the settled one (still, grounded, standing, no flinch left), so a weapon with nothing to
    /// recover skips its tick.
    #[func]
    fn still(&self) -> bool {
        crate::calls::hit("GSSimFcPosture.still");
        self.player()
            .and_then(|player| row(&player))
            .is_none_or(|(_, still)| still)
    }
}
