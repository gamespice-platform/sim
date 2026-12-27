//! A bot's intent into the presses its command carries: stick, view and button maps, a grenade's draw, cook and
//! release, the gun it wants, and the limits a command is held to. What Fatal Contact's `think_act` does in script
//! after a brain answers, in the same order and precision; [`crate::table::BotTable::decide`] runs it for every
//! bot that thought and closes the think in the same call.

use gs_sim_brain::finish;
use gs_sim_brain::num::{Vec2, wrapf};

use crate::table::{ENGAGED, RECOILS};

/// Intent bit of the throw (gs-bot's `GSBotIntentTable.THROW`).
pub const WANTS_THROW: i64 = 32;

/// The bot is alive with an arsenal.
pub const ABLE: i64 = 1024;
/// It holds a throwable it can pay for.
pub const ARMED: i64 = 2048;
/// Its arsenal is between two weapons.
pub const SWITCHING: i64 = 4096;
/// The slot it held before the throw still has a weapon.
pub const HAS_BACK: i64 = 8192;

/// Stages of a throw; 0 is none.
pub const DRAW: i64 = 1;
pub const COOK: i64 = 2;
pub const RELEASE: i64 = 3;
pub const BACK: i64 = 4;

/// Highest weapon slot a command may name.
const MAX_SLOT: i64 = 16;
/// Steepest pitch a command may hold.
const PITCH: f64 = 89.0;
const MOVE_BITS: i64 = (1 << 8) - 1;
const FIRE_BITS: i64 = (1 << 13) - 1;

/// A throw under way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Throw {
    pub stage: i64,
    /// Where the brain lobbed it (yaw, pitch); held until it is gone.
    pub view: (f32, f32),
    /// The slot to draw again after it.
    pub back: i64,
    /// Tick it began, and tick the trigger went down.
    pub at: i64,
    pub cook_from: i64,
}

impl Throw {
    /// Whether the throw owns the bot's view: from the draw until the grenade leaves.
    pub fn holds_view(&self) -> bool {
        (DRAW..=RELEASE).contains(&self.stage)
    }
}

/// The game's side of a decision: which command bits an intent bit sets, and how a throw is timed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub move_map: [i32; finish::BITS],
    pub fire_map: [i32; finish::BITS],
    pub attack: i64,
    /// Buttons a tiered coast repeats (moves, fires).
    pub held: (i64, i64),
    /// The move button a calm moving bot holds (a game whose plain run is slower than its sprint); 0 for none.
    pub sprint: i64,
    pub cook_sec: f64,
    pub give_up_sec: f64,
}

/// What one brain answered, with what its arsenal says.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Want {
    pub yaw: f64,
    pub pitch: f64,
    pub stick: (f32, f32),
    pub bits: i64,
    /// [`ABLE`], [`ARMED`], [`SWITCHING`], [`HAS_BACK`].
    pub flags: i64,
    /// The slot in hand.
    pub slot: i64,
    /// The gun the game would draw now, 0 for no change.
    pub gun: i64,
}

/// The two commands of one decision.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Presses {
    pub stick: (f32, f32),
    pub yaw: f64,
    pub pitch: f64,
    pub buttons: i64,
    pub slot: i64,
    pub fire_buttons: i64,
    pub fire_yaw: f64,
    pub fire_pitch: f64,
}

/// The presses of `w` at `tick`, moving `throw` on. `thrown` is the slot throwables are in.
pub fn presses(
    w: &Want,
    throw: &mut Throw,
    rules: &Rules,
    tick: i64,
    rate: f64,
    thrown: i64,
) -> Presses {
    let stick = Vec2::new(w.stick.0, w.stick.1);
    let (stick, buttons, fire) =
        finish::row(stick, w.bits as i32, &rules.move_map, &rules.fire_map);
    let mut p = Presses {
        stick: (stick.x, stick.y),
        yaw: w.yaw,
        pitch: w.pitch,
        buttons: buttons as i64,
        slot: 0,
        fire_buttons: fire as i64,
        fire_yaw: w.yaw,
        fire_pitch: w.pitch,
    };
    step(w, throw, rules, tick, rate, thrown, &mut p);
    if throw.stage == 0 && p.slot == 0 && w.gun > 0 {
        p.slot = w.gun;
    }
    limit(&mut p);
    if runs(w, throw) {
        p.buttons |= rules.sprint & MOVE_BITS;
    }
    p
}

/// Whether `w` is a bot with nothing to do but get somewhere: its stick is over half way, it neither walks, shoots
/// nor throws, and no person has its attention. A crouch keeps the sprint held, which is what makes it a slide.
fn runs(w: &Want, throw: &Throw) -> bool {
    // The intent bits of fire and walk (crouch is 2).
    const HOLDS: i64 = 1 | 8 | WANTS_THROW;
    let (x, y) = w.stick;
    x * x + y * y > 0.25
        && w.bits & HOLDS == 0
        && w.flags & (ENGAGED | RECOILS) == 0
        && throw.stage == 0
}

/// One tick of a throw. While it is under way it owns the trigger, the slot and the view.
fn step(
    w: &Want,
    t: &mut Throw,
    rules: &Rules,
    tick: i64,
    rate: f64,
    thrown: i64,
    p: &mut Presses,
) {
    if w.flags & ABLE == 0 {
        t.stage = 0;
        return;
    }
    let mut has_back = w.flags & HAS_BACK != 0;
    if t.stage == 0 {
        if w.bits & WANTS_THROW == 0 || w.flags & ARMED == 0 {
            return;
        }
        t.stage = DRAW;
        t.view = (w.yaw as f32, w.pitch as f32);
        t.back = w.slot;
        t.at = tick;
        has_back = true;
    }
    let give_up = (rules.give_up_sec * rate) as i64;
    if tick - t.at > give_up && t.stage < RELEASE {
        t.stage = if t.stage == COOK { RELEASE } else { BACK };
    }
    p.fire_buttons &= !rules.attack;
    match t.stage {
        DRAW => {
            p.slot = thrown;
            if w.slot == thrown && w.flags & SWITCHING == 0 {
                t.stage = COOK;
                t.cook_from = tick;
                p.fire_buttons |= rules.attack;
            }
        }
        COOK => {
            p.fire_buttons |= rules.attack;
            if tick - t.cook_from >= ((rules.cook_sec * rate) as i64).max(1) {
                t.stage = RELEASE;
            }
        }
        // The trigger up on this tick is the throw.
        RELEASE => t.stage = BACK,
        BACK => {
            let back = if t.back > 0 && t.back != thrown && has_back {
                t.back
            } else {
                0
            };
            if back > 0 && w.slot != back {
                p.slot = back;
            }
            if back == 0 || w.slot == back || tick - t.at > give_up * 2 {
                t.stage = 0;
            }
        }
        _ => {}
    }
    if t.holds_view() {
        (p.yaw, p.pitch) = (t.view.0 as f64, t.view.1 as f64);
        (p.fire_yaw, p.fire_pitch) = (p.yaw, p.pitch);
    }
}

/// Both commands' `sanitise`.
fn limit(p: &mut Presses) {
    if !(p.stick.0.is_finite() && p.stick.1.is_finite()) {
        p.stick = (0.0, 0.0);
    }
    let stick = Vec2::new(p.stick.0, p.stick.1).limit_length(1.0);
    p.stick = (stick.x, stick.y);
    p.yaw = if p.yaw.is_finite() {
        wrapf(p.yaw, -180.0, 180.0)
    } else {
        0.0
    };
    p.pitch = if p.pitch.is_finite() {
        p.pitch.clamp(-PITCH, PITCH)
    } else {
        0.0
    };
    p.buttons &= MOVE_BITS;
    p.slot = p.slot.clamp(0, MAX_SLOT);
    p.fire_buttons &= FIRE_BITS;
    p.fire_yaw = wrapf(p.fire_yaw, -180.0, 180.0);
    p.fire_pitch = p.fire_pitch.clamp(-PITCH, PITCH);
    if p.fire_yaw.is_nan() {
        p.fire_yaw = 0.0;
    }
    if p.fire_pitch.is_nan() {
        p.fire_pitch = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THROWN: i64 = 4;

    fn rules() -> Rules {
        Rules {
            move_map: [0, 2, 1, 8, 32, 0, 0, 0],
            fire_map: [1, 0, 0, 0, 0, 0, 8, 0],
            attack: 1,
            held: (14, 257),
            sprint: 0,
            cook_sec: 0.3,
            give_up_sec: 2.5,
        }
    }

    fn want(bits: i64, slot: i64) -> Want {
        Want {
            yaw: 190.0,
            pitch: 95.0,
            stick: (3.0, 4.0),
            bits,
            flags: ABLE | ARMED | HAS_BACK,
            slot,
            gun: 0,
        }
    }

    #[test]
    fn a_calm_moving_bot_sprints_and_a_busy_one_does_not() {
        let mut r = rules();
        r.sprint = 4;
        let go = |bits: i64, flags: i64, stick| {
            let mut w = want(bits, 1);
            (w.flags, w.stick) = (w.flags | flags, stick);
            presses(&w, &mut Throw::default(), &r, 5, 60.0, THROWN).buttons & 4
        };
        assert_eq!(go(0, 0, (0.0, -1.0)), 4);
        assert_eq!(go(4, 0, (0.0, -1.0)), 4);
        assert_eq!(go(2, 0, (0.0, -1.0)), 4, "a crouch on the run is a slide");
        for bits in [1, 8, WANTS_THROW] {
            assert_eq!(go(bits, 0, (0.0, -1.0)), 0, "bits {bits}");
        }
        assert_eq!(go(0, ENGAGED, (0.0, -1.0)), 0);
        assert_eq!(go(0, RECOILS, (0.0, -1.0)), 0);
        assert_eq!(go(0, 0, (0.1, 0.0)), 0);
    }

    #[test]
    fn an_intent_is_held_to_a_commands_limits() {
        let mut t = Throw::default();
        let p = presses(&want(1 | 2, 1), &mut t, &rules(), 5, 60.0, THROWN);
        assert_eq!((p.yaw, p.pitch, p.stick), (-170.0, 89.0, (0.6, 0.8)));
        assert_eq!((p.buttons, p.fire_buttons, p.slot), (2, 1, 0));
        let mut w = want(0, 1);
        (w.yaw, w.pitch, w.stick) = (f64::NAN, f64::INFINITY, (f32::NAN, 1.0));
        w.gun = 2;
        let p = presses(&w, &mut t, &rules(), 5, 60.0, THROWN);
        assert_eq!((p.yaw, p.pitch, p.stick, p.slot), (0.0, 0.0, (0.0, 0.0), 2));
        assert_eq!((p.fire_yaw, p.fire_pitch), (0.0, 89.0));
    }

    #[test]
    fn a_throw_draws_cooks_lets_go_and_draws_the_gun_again() {
        let (r, mut t) = (rules(), Throw::default());
        let mut go = |tick, bits, slot| {
            let p = presses(&want(bits, slot), &mut t, &r, tick, 10.0, THROWN);
            (t.stage, p.slot, p.fire_buttons)
        };
        // The trigger the brain holds is the throw's from the draw on.
        assert_eq!(go(0, WANTS_THROW | 1, 1), (DRAW, THROWN, 0));
        assert_eq!(go(1, 1, THROWN), (COOK, THROWN, 1));
        assert_eq!(go(2, 0, THROWN), (COOK, 0, 1));
        assert_eq!(go(4, 0, THROWN), (RELEASE, 0, 1));
        assert_eq!(go(5, 0, THROWN), (BACK, 0, 0));
        assert_eq!(go(6, 0, THROWN), (BACK, 1, 0));
        assert_eq!(go(7, 0, 1), (0, 0, 0));
    }

    #[test]
    fn a_throw_that_cannot_draw_gives_up_and_death_ends_it() {
        let (r, mut t) = (rules(), Throw::default());
        let w = want(WANTS_THROW, 1);
        presses(&w, &mut t, &r, 0, 10.0, THROWN);
        presses(&want(0, 1), &mut t, &r, 25, 10.0, THROWN);
        assert_eq!(t.stage, DRAW);
        presses(&want(0, 2), &mut t, &r, 26, 10.0, THROWN);
        assert_eq!(t.stage, BACK);
        let mut dead = want(0, 1);
        dead.flags = 0;
        presses(&dead, &mut t, &r, 27, 10.0, THROWN);
        assert_eq!(t.stage, 0);
    }
}
