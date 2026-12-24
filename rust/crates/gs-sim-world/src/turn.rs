//! Every living player's turn, after the moves and before any shot is resolved.

use crate::aim::{Handling, WallGun, along, upright};
use crate::limit;
use crate::player::Player;
use crate::shots::Combat;
use crate::systems::Systems;
use gs_sim_arsenal::{Bash, CLOCKS, Command, Context, Def, Event, Kind, Turn, Use, button};
use gs_sim_math::Vec3;
use gs_sim_players::state::{ALIVE, EYE_HEIGHT, HEALTH, LAST_HURT, PITCH, States};
use gs_sim_weapon::aim::{AIRBORNE, CROUCHES, SLIDES, WALL_RUNS, aim};
use gs_sim_weapon::bullet::{V3, Xform};
use gs_sim_weapon::{Frame, Posture};

/// The motor's yaw column (`GSFpsStateColumns`).
/// Where [`gs_sim_arsenal::Arsenal::clocks`] has the ticks the trigger was held.
const HELD_TICKS: usize = 12;
const YAW: usize = 12;
/// The motor's columns, `GSFpsStateColumns.STRIDE`.
const MOTOR: usize = 32;

/// Where the players stand: the motor's rows and the world around them.
pub trait Site {
    /// The motor's columns of the player in table slot `slot`.
    fn cols(&self, slot: usize) -> Option<&[f64]>;

    /// The root of the player's hitboxes with the feet at `feet`; a body that turns its hitboxes says so here.
    fn root(&self, _slot: usize, feet: V3) -> Xform {
        Xform {
            o: feet,
            ..Xform::IDENTITY
        }
    }

    /// Where a wall turns the barrel of a player looking along `direction`, in the view's space; `None` = no wall.
    fn barrel(&self, _slot: usize, _stance: &Stance) -> Option<Vec3> {
        None
    }
}

/// What a wall in front of a barrel is asked with.
#[derive(Clone, Copy, Debug)]
pub struct Stance {
    /// Index into [`World::defs`].
    pub def: usize,
    pub origin: Vec3,
    pub direction: Vec3,
    pub speed: f64,
    /// How far up the sights were after the last tick.
    pub sights: f64,
    pub strafe: f64,
    /// [`crate::Handling::wall`] of the weapon.
    pub wall: Option<WallGun>,
}

/// Rules one game sets for every player.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rules {
    /// Ticks a fired weapon's switch may still owe and be ended anyway.
    pub settle_slack: i64,
    pub sprint_blocks_aim: bool,
    pub sprint_blocks_fire: bool,
    pub sprint_shot_follows_barrel: bool,
    /// `None`: nobody can hit with the weapon in hand.
    pub bash: Option<Bash>,
}

/// One use, waiting for its rays to be walked.
#[derive(Clone, Copy, Debug)]
pub struct Fired {
    /// The player's slot in the player table.
    pub player: usize,
    pub used: Use,
    /// First and one past the last of its rays in [`World::rays`].
    pub rays: (usize, usize),
    /// How far up the sights were; 0 for anything but a shot.
    pub sights: f64,
    pub quickscope: bool,
    /// How many ticks ago the client fired it.
    pub behind: i64,
}

/// The players' turns, and what the last tick of them answered.
#[derive(Debug, Default)]
pub struct World {
    pub defs: Vec<Def>,
    /// One per [`Def`]; a missing one is the default.
    pub handling: Vec<Handling>,
    pub frame: Frame,
    pub rules: Rules,
    /// Hitboxes, damage rules and what the shots did.
    pub combat: Combat,
    /// What follows the shots.
    pub systems: Systems,
    /// In turn order.
    pub fired: Vec<Fired>,
    pub rays: Vec<Vec3>,
    /// Table slot and what happened to its weapons, in turn order.
    pub events: Vec<(usize, Event)>,
    /// Table slots that let go of a beam.
    pub stopped: Vec<usize>,
    /// Table slots left to the script, with the [`Def`] that needs it.
    pub scripted: Vec<(usize, usize)>,
    /// Switches ended for a weapon the client had already fired, since the start.
    pub settled: u64,
    /// Players whose clocks, magazine or pools moved in the last [`World::turns`]; the count of ticks a trigger was
    /// held alone is no change.
    pub changed: Vec<usize>,
    /// Players whose sights moved in the last [`World::turns`]: the ramp or the walking speed it allows.
    pub sighted: Vec<usize>,
    /// Who healed on their own in the last `turns`, with the health they have now.
    pub healed: Vec<(usize, f64)>,
    players: Vec<Option<Player>>,
    order: Vec<usize>,
    turn: Turn,
}

impl World {
    /// Puts a player in table slot `slot`, in place of whoever was there.
    pub fn put(&mut self, slot: usize, player: Player) {
        if self.players.len() <= slot {
            self.players.resize_with(slot + 1, || None);
        }
        self.players[slot] = Some(player);
    }

    pub fn remove(&mut self, slot: usize) -> Option<Player> {
        self.players.get_mut(slot)?.take()
    }

    pub fn player(&self, slot: usize) -> Option<&Player> {
        self.players.get(slot)?.as_ref()
    }

    pub fn player_mut(&mut self, slot: usize) -> Option<&mut Player> {
        self.players.get_mut(slot)?.as_mut()
    }

    /// One tick of every player on the roster. The dead take no turn and keep the buttons they had.
    pub fn turns(&mut self, states: &mut States, site: &impl Site, tick: i64, delta: f64) {
        self.fired.clear();
        self.rays.clear();
        self.events.clear();
        self.stopped.clear();
        self.scripted.clear();
        self.changed.clear();
        self.sighted.clear();
        self.healed.clear();
        let mut order = std::mem::take(&mut self.order);
        order.clear();
        order.extend_from_slice(states.roster());
        for &slot in &order {
            let before = self.player(slot).map(clocks_of);
            let sights = self.player(slot).map(|p| (p.ads_progress, p.ads_move));
            let (used, told) = (self.fired.len(), self.events.len());
            self.turn(states, site, slot, tick, delta);
            let moved = self.fired.len() != used
                || self.events.len() != told
                || self.player(slot).map(clocks_of) != before;
            if self.player(slot).map(|p| (p.ads_progress, p.ads_move)) != sights {
                self.sighted.push(slot);
            }
            if moved {
                self.changed.push(slot);
            }
        }
        self.order = order;
    }

    fn turn(&mut self, states: &mut States, site: &impl Site, slot: usize, tick: i64, delta: f64) {
        let Some(player) = self.players.get_mut(slot).and_then(Option::as_mut) else {
            return;
        };
        if std::mem::take(&mut player.sits_out) {
            return;
        }
        let Some(&row) = states.cols(slot) else {
            return;
        };
        let Some(cols) = site.cols(slot).filter(|c| c.len() >= MOTOR) else {
            return;
        };
        if row[ALIVE] == 0.0 {
            return;
        }
        if let Some(def) = player.arsenal.scripted(&self.defs) {
            self.scripted.push((slot, def));
            return;
        }
        let turn = &mut self.turn;
        turn.clear();

        let mut order = player.order;
        let late_aim = player.late_aim.take();
        let behind = std::mem::take(&mut player.late_behind);
        player.note_switch(tick);
        if player.settle_fired(
            &self.defs,
            &order,
            tick,
            self.rules.settle_slack,
            &mut turn.events,
        ) {
            self.settled += 1;
        }
        self.events.extend(turn.events.drain(..).map(|e| (slot, e)));
        if !player.allowed.is_empty() {
            limit::hold_to(
                &player.allowed,
                &player.arsenal,
                &mut order.buttons,
                &mut order.slot,
            );
        }
        let health = states.step_regen(slot, tick, delta);
        if health > row[HEALTH] {
            self.healed.push((slot, health));
        }

        let Some(stance) = aim(cols, row[PITCH], row[EYE_HEIGHT]) else {
            return;
        };
        let mut direction = stance.direction;
        if let Some((yaw, pitch)) = late_aim {
            let mut turned = [0.0; MOTOR];
            turned.copy_from_slice(&cols[..MOTOR]);
            turned[YAW] = yaw;
            if let Some(late) = aim(&turned, pitch, row[EYE_HEIGHT]) {
                direction = late.direction;
            }
        }
        let has = |bit: i64| stance.flags & bit != 0;
        let mut ctx = Context {
            entity: player.entity,
            origin: stance.muzzle,
            direction,
            posture: Posture {
                speed: f64::from(stance.speed),
                airborne: has(AIRBORNE),
                crouched: has(CROUCHES),
                aiming: false,
                sliding: has(SLIDES),
                sprinting: order.sprinting,
                wall_running: has(WALL_RUNS),
                tick,
                hurt_tick: if row[LAST_HURT] >= 0.0 {
                    row[LAST_HURT] as i64
                } else {
                    -1
                },
            },
            sprint_blocks_aim: self.rules.sprint_blocks_aim,
            sprint_blocks_fire: self.rules.sprint_blocks_fire,
            posed: None,
        };
        let mut command = Command {
            buttons: order.buttons,
            previous: player.previous,
            slot: order.slot,
        };

        let held = player.arsenal.slot(player.arsenal.current()).map(|s| s.def);
        let handling = held
            .and_then(|d| self.handling.get(d))
            .copied()
            .unwrap_or_default();
        if let Some(barrel) = handling.sprint_barrel
            && order.sprinting
            && self.rules.sprint_shot_follows_barrel
            && upright(ctx.direction)
        {
            ctx.direction = along(ctx.direction, barrel);
        }
        if let Some(def) = held
            && handling.wall_barrel
        {
            // Between two shots nothing reads the aim, so the wall is not asked.
            let unread = order.buttons & (button::AIM | button::ALT) == 0
                && player.arsenal.is_cooling_for(&self.defs, &command, &ctx);
            let ask = Stance {
                def,
                origin: ctx.origin,
                direction: ctx.direction,
                speed: f64::from(stance.speed),
                sights: player.ads_progress,
                strafe: f64::from(stance.strafe),
                wall: handling.wall,
            };
            if !unread && let Some(barrel) = site.barrel(slot, &ask) {
                ctx.direction = along(ctx.direction, barrel);
            }
        }

        player.ads_move = 1.0;
        player.ads_progress = 0.0;
        let sights = handling.ads.filter(|_| {
            order.buttons & button::AIM != 0
                && !(order.sprinting && self.rules.sprint_blocks_aim)
                && !player.arsenal.disabled
                && !player.arsenal.is_switching()
                && !player.arsenal.is_reloading()
        });
        if let Some(ads) = sights
            && let Some(def) = held.and_then(|d| self.defs.get(d))
        {
            player.aim_ticks += 1;
            let ramp = ads.ramp(player.aim_ticks, self.frame.rate);
            player.ads_move = ads.move_speed;
            player.ads_progress = ramp;
            if ramp < ads.fire_min {
                command.buttons &= !button::ATTACK;
            }
            ctx.posed = Some(ads.pose(def, ramp));
        } else {
            player.aim_ticks = 0;
        }
        player
            .arsenal
            .simulate(&self.defs, &command, &ctx, &self.frame, turn);
        if let Some(used) = &turn.used {
            player.fire_seq += 1;
            player.fire_kind = number_of(used.kind);
        }
        let mut shot = turn.used.is_some_and(|u| u.kind == Kind::Shot);

        if let Some(bash) = self.rules.bash.filter(|_| {
            order.buttons & button::ALT != 0
                && player.previous & button::ALT == 0
                && !player.arsenal.is_switching()
                && tick >= player.bash_ready
        }) {
            // The weapon in hand after its own turn, which may have emptied the hand.
            let number = player.arsenal.current();
            let at = player.arsenal.slot(number).map(|s| s.def);
            if let Some(at) = at
                && self.handling.get(at).is_some_and(|h| h.can_bash)
                && let Some(def) = self.defs.get(at)
            {
                player.arsenal.cancel_reload();
                let index = player.arsenal.claim_index();
                let mut used = bash.swing(at, &ctx, index, &mut turn.rays);
                used.slot = number;
                turn.used = Some(used);
                turn.beam_stopped = false;
                shot = false;
                player.bash_ready = tick + def.ticks(bash.cooldown_ticks, self.frame.rate).max(1);
                player.fire_seq += 1;
                player.fire_kind = number_of(used.kind);
            }
        }
        player.previous = order.buttons;

        if behind > 0 && turn.used.is_some() {
            player.arsenal.rebase_next_use(-behind);
        }
        self.events.extend(turn.events.drain(..).map(|e| (slot, e)));
        if turn.beam_stopped {
            self.stopped.push(slot);
        }
        if let Some(used) = turn.used.take() {
            let from = self.rays.len();
            self.rays.extend_from_slice(&turn.rays);
            let sights = if shot { player.ads_progress } else { 0.0 };
            self.fired.push(Fired {
                player: slot,
                used,
                rays: (from, self.rays.len()),
                sights,
                quickscope: shot
                    && player.aim_ticks > 0
                    && handling.ads.is_some_and(|a| a.scoped)
                    && sights < 1.0,
                behind,
            });
        }
    }
}

/// `AwWeaponNet.kind_number`.
/// The arsenal's clocks without the ticks the trigger was held, which move every tick.
fn clocks_of(player: &Player) -> [f64; CLOCKS] {
    let mut row = player.arsenal.clocks();
    row[HELD_TICKS] = 0.0;
    row
}

fn number_of(kind: Kind) -> i64 {
    match kind {
        Kind::None => 0,
        Kind::Shot | Kind::Script => 1,
        Kind::Swing => 2,
        Kind::Spawn => 3,
        Kind::Beam => 4,
        Kind::Throw => 5,
    }
}
