//! `GSSimBotMind`'s whole fight step with its state at home (`GSBotBrain._fight`): the profile is
//! pushed when it changes and the standoff clock lives here. No engine calls: worker-safe.

use crate::brain::{GSSimBotMind, aim_profile, v3};
use crate::brain_solver::asked;
use godot::prelude::*;
use gs_sim_brain::aim::{Solver, View};
use gs_sim_brain::fight::{FightOut, FirstShot, RETREAT_HEALTH, Standoff};
use gs_sim_brain::num::{Stream, Vec2};
use gs_sim_brain::{FightIn, FightProfile, Strafe, fight};

/// How many values [`GSSimBotMind::set_fight`] takes, and [`GSSimBotMind::fight_act`]'s `io`.
const PROFILE_LEN: usize = 17;
const IO_LEN: usize = 15;

/// [`GSSimBotMind::fight_act`]'s flags.
mod flag {
    pub const STOP: i64 = 1;
    pub const CROUCH: i64 = 2;
    pub const COVER: i64 = 4;
}

/// What the mind keeps between fight steps.
#[derive(Clone, Copy, Default)]
pub(crate) struct Fighting {
    profile: FightProfile,
    standoff: Standoff,
}

impl GSSimBotMind {
    /// The standoff's clock, then the fight, from `i` without its `push`: the answer and the
    /// brain stream's counter after it.
    pub(crate) fn fight_step(
        &mut self,
        mut i: FightIn,
        view: &mut View,
        first: &mut FirstShot,
        strafe: &mut Strafe,
        counter: i64,
    ) -> (FightOut, i64) {
        let dist = Vec2::of(
            i.c_pos.x as f64 - i.me_pos.x as f64,
            i.c_pos.z as f64 - i.me_pos.z as f64,
        )
        .length() as f64;
        let stale = self.fighting.standoff.step(i.me_pos, dist, i.now);
        i.push = stale && !(i.roll_cover && i.health < RETREAT_HEALTH);
        let mut rng = Stream::new(self.brain_key, counter);
        let profile = &self.fighting.profile;
        let solver = asked(&self.solver);
        let o = fight(
            &mut self.aim,
            view,
            first,
            strafe,
            &mut rng,
            &i,
            solver.as_ref().map(|f| f as Solver),
            profile,
        );
        (o, rng.counter)
    }
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// The profile [`Self::fight_act`] fights with; call it when a value changed. The aim's 12
    /// (`GSBotAim._pack_profile`), then range, strafe, strafe_jitter, strafe_time, jump.
    #[func]
    pub(crate) fn set_fight(&mut self, profile: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimBotMind.set_fight");
        let a = profile.as_slice();
        if a.len() != PROFILE_LEN {
            godot_error!("GSSimBotMind.set_fight: {} of {PROFILE_LEN}", a.len());
            return false;
        }
        self.fighting.profile = FightProfile {
            aim: aim_profile(&a[..12]),
            range: a[12],
            strafe: a[13],
            strafe_jitter: a[14],
            strafe_time: a[15],
            jump: a[16],
        };
        true
    }

    /// `GSBotBrain._fight`. `flags`: the engagement's rolls, 1 stops to shoot, 2 crouches, 4
    /// backs off hurt. `io`: yaw, pitch, react_at, engaged_at, first_shot_at, first_shot_error,
    /// the brain stream's counter, now, dt, projectile speed, health, hesitate_until, strafe,
    /// strafe_until, strafe_eased. Returns [`Self::fight`]'s 15 values, then the sidestep (2) a
    /// body on its way somewhere adds to that way instead of taking the move. Empty for a short
    /// `io`, with nothing changed.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn fight_act(
        &mut self,
        flags: i64,
        eye: Vector3,
        point: Vector3,
        velocity: Vector3,
        me_pos: Vector3,
        c_pos: Vector3,
        io: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.fight_act");
        let &[
            yaw,
            pitch,
            react_at,
            engaged_at,
            first_at,
            first_error,
            counter,
            now,
            dt,
            projectile_speed,
            health,
            hesitate_until,
            side,
            until,
            eased,
        ] = io.as_slice()
        else {
            godot_error!("GSSimBotMind.fight_act: {} of {IO_LEN}", io.len());
            return PackedFloat64Array::new();
        };
        let i = FightIn {
            eye: v3(eye),
            point: v3(point),
            velocity: v3(velocity),
            me_pos: v3(me_pos),
            c_pos: v3(c_pos),
            now,
            dt,
            projectile_speed,
            health,
            react_at,
            engaged_at,
            roll_stop: flags & flag::STOP != 0,
            roll_crouch: flags & flag::CROUCH != 0,
            roll_cover: flags & flag::COVER != 0,
            hesitate_until,
            push: false,
        };
        let mut view = View { yaw, pitch };
        let mut first = FirstShot {
            at: first_at,
            error: first_error,
        };
        let mut strafe = Strafe { side, until, eased };
        let (o, counter) = self.fight_step(i, &mut view, &mut first, &mut strafe, counter as i64);
        let b = |x: bool| if x { 1.0 } else { 0.0 };
        PackedFloat64Array::from(
            &[
                view.yaw,
                view.pitch,
                first.at,
                first.error,
                counter as f64,
                b(o.fire),
                b(o.crouch),
                b(o.jump),
                o.move_.x as f64,
                o.move_.y as f64,
                o.scene as f64,
                b(o.retreat),
                strafe.side,
                strafe.until,
                strafe.eased,
                o.sidestep.x as f64,
                o.sidestep.y as f64,
            ][..],
        )
    }
}
