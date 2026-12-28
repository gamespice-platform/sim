//! One player's weapon tick: `GSWeaponArsenal.simulate_tick`, in its order.

use crate::act::{Kind, Use, act};
use crate::arsenal::{Arsenal, Event};
use crate::def::{Action, Def, Mode, RecoilRow};
use gs_sim_math::Vec3;
use gs_sim_weapon::{Frame, Posture, Tuning};

/// `GSWeaponCommand`'s button bits the arsenal reads.
pub mod button {
    pub const ATTACK: i64 = 1;
    pub const ALT: i64 = 2;
    pub const RELOAD: i64 = 4;
    pub const NEXT: i64 = 16;
    pub const PREVIOUS: i64 = 32;
    pub const LAST: i64 = 64;
    pub const AIM: i64 = 256;
    pub const FIRE_MODE: i64 = 4096;
}

/// What the player asks for this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Command {
    pub buttons: i64,
    /// The buttons of the player's previous command; 0 with none.
    pub previous: i64,
    /// A slot asked for by number; 0 = none.
    pub slot: i64,
}

impl Command {
    /// The same asks with nothing that fires or reloads.
    fn without_fire(&self) -> Self {
        let fire = button::ATTACK | button::ALT | button::RELOAD;
        Self {
            buttons: self.buttons & !fire,
            previous: self.previous & !fire,
            slot: self.slot,
        }
    }

    fn down(&self, bit: i64) -> bool {
        self.buttons & bit != 0
    }

    fn was_down(&self, bit: i64) -> bool {
        self.previous & bit != 0
    }
}

/// Where the player stands and looks. `posture.aiming` is worked out here from the command.
#[derive(Clone, Copy, Debug)]
pub struct Context {
    pub entity: i64,
    pub origin: Vec3,
    pub direction: Vec3,
    pub posture: Posture,
    pub sprint_blocks_aim: bool,
    pub sprint_blocks_fire: bool,
    /// The held weapon's cone and kick while this tick's stance changes them; `None`: its [`Def`]'s own.
    pub posed: Option<Posed>,
}

/// A weapon's cone and kick as one tick has them, in place of its [`Def`]'s: a script raises its sights by writing
/// the shared ballistics for the length of a tick, which many players' turns over one list cannot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Posed {
    pub tuning: Tuning,
    pub recoil: Option<RecoilRow>,
}

/// What a tick answered. Keep one and reuse it: the lists keep their room.
#[derive(Clone, Debug, Default)]
pub struct Turn {
    /// The use of this tick, if there was one.
    pub used: Option<Use>,
    /// A beam was let go of this tick.
    pub beam_stopped: bool,
    /// The use's ray directions.
    pub rays: Vec<Vec3>,
    /// In the order they happened; the use, when there is one, comes after them all.
    pub events: Vec<Event>,
}

impl Turn {
    pub fn clear(&mut self) {
        self.used = None;
        self.beam_stopped = false;
        self.rays.clear();
        self.events.clear();
    }
}

/// How an attempted use ended, as far as a burst cares.
#[derive(PartialEq, Eq)]
enum Tried {
    Waiting,
    Refused,
    Used,
}

impl Arsenal {
    /// The first carried weapon whose behaviour only a script knows. A player holding one must be run whole by the
    /// script arsenal: a subclass may answer any of the behaviour's calls, not only its use.
    pub fn scripted(&self, defs: &[Def]) -> Option<usize> {
        self.carried()
            .map(|(_, s)| s.def)
            .find(|d| defs.get(*d).is_none_or(|d| d.action == Action::Script))
    }

    /// One tick. `frame` is the server's spread rules and rate; `out` is cleared first.
    pub fn simulate(
        &mut self,
        defs: &[Def],
        command: &Command,
        ctx: &Context,
        frame: &Frame,
        out: &mut Turn,
    ) {
        out.clear();
        let mut ctx = *ctx;
        let tick = ctx.posture.tick;
        let sprint_blocked = ctx.posture.sprinting && ctx.sprint_blocks_aim;
        ctx.posture.aiming = command.down(button::AIM) && !sprint_blocked;
        if self.disabled {
            return;
        }
        let held;
        let command = if self.holds_fire {
            held = command.without_fire();
            &held
        } else {
            command
        };
        self.advance_switch(defs, tick, &mut out.events);
        self.advance_reload(defs, tick, &mut out.events);
        let number = self.current;
        let Some(at) = self.slot(number).map(|s| s.def) else {
            return;
        };
        let Some(def) = defs.get(at) else {
            return;
        };
        if command.slot > 0 {
            self.select(defs, command.slot, tick);
        } else if command.down(button::NEXT) {
            self.select_step(defs, 1, tick);
        } else if command.down(button::PREVIOUS) {
            self.select_step(defs, -1, tick);
        } else if command.down(button::LAST) {
            self.select_last(defs, tick);
        }
        if command.down(button::FIRE_MODE) && !command.was_down(button::FIRE_MODE) {
            self.cycle_fire_mode(defs, &mut out.events);
        }
        let tuning = ctx.posed.as_ref().map_or(&def.tuning, |p| &p.tuning);
        self.settle(def, tuning, number, Some(&ctx.posture), frame);
        if self.is_switching() {
            return;
        }
        if command.down(button::RELOAD) && !sprint_blocked {
            self.begin_reload(defs, tick, &mut out.events);
        }
        self.advance_use(defs, def, number, command, &ctx, frame, out);
    }

    /// The tick of a player who asks for nothing and has no clock running: only the cone settles.
    pub fn idle(&mut self, defs: &[Def], posture: Option<&Posture>, frame: &Frame) {
        self.held_ticks = 0;
        let number = self.current;
        if let Some(def) = self.def_of(defs, number) {
            self.settle(def, &def.tuning, number, posture, frame);
        }
    }

    /// The behaviour's own tick; only a hitscan weapon has one.
    fn settle(
        &mut self,
        def: &Def,
        tuning: &Tuning,
        number: i64,
        posture: Option<&Posture>,
        frame: &Frame,
    ) {
        if def.action == Action::Hitscan
            && let Some(slot) = self.slot_mut(number)
        {
            gs_sim_weapon::tick(tuning, posture, frame, &mut slot.spread);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn advance_use(
        &mut self,
        defs: &[Def],
        def: &Def,
        number: i64,
        command: &Command,
        ctx: &Context,
        frame: &Frame,
        out: &mut Turn,
    ) {
        let tick = ctx.posture.tick;
        let rate = self.rules.rate;
        let down =
            command.down(button::ATTACK) && !(ctx.posture.sprinting && ctx.sprint_blocks_fire);
        let was_down = command.was_down(button::ATTACK);
        self.held_ticks = if down { self.held_ticks + 1 } else { 0 };
        if self.buffer_until >= 0 && tick > self.buffer_until {
            self.buffer_until = -1;
        }
        let released = was_down && !down && matches!(def.action, Action::Beam { .. });
        let mode = self.slot(number).map_or(def.mode, |s| def.mode_at(s.mode));
        match mode {
            Mode::Charge => {
                if down && !was_down {
                    if !self.can_pay(defs, number) {
                        self.dry(defs, def, ctx, out);
                        return;
                    }
                    self.charge_started = tick;
                    self.charge_announced = false;
                    return;
                }
                if down {
                    if !self.charge_announced
                        && self.charge_started >= 0
                        && tick - self.charge_started >= def.ticks(def.charge_ticks, rate)
                    {
                        self.charge_announced = true;
                        out.events.push(Event::ChargeFull(self.current));
                    }
                    let limit = def.max_hold(rate);
                    if limit <= 0 || self.charge_started < 0 || tick - self.charge_started < limit {
                        return;
                    }
                } else if !was_down || self.charge_started < 0 {
                    return;
                }
                let charge = def.charge_at(tick - self.charge_started, rate);
                self.charge_started = -1;
                self.charge_announced = false;
                if def.charge_requires_min && charge < def.min_charge {
                    return;
                }
                self.try_use(defs, def, number, ctx, charge, frame, out);
            }
            Mode::Burst => {
                if down && !was_down && self.burst_left <= 0 {
                    self.burst_left = def.burst_count;
                }
                if self.burst_left <= 0 {
                    return;
                }
                match self.try_use(defs, def, number, ctx, 1.0, frame, out) {
                    Tried::Used => {
                        self.burst_left -= 1;
                        if self.burst_left > 0 {
                            self.next_use = tick + def.ticks(def.burst_interval_ticks, rate).max(1);
                        }
                    }
                    Tried::Refused => self.burst_left = 0,
                    Tried::Waiting => {}
                }
            }
            Mode::Auto | Mode::Hold => {
                if down {
                    self.try_use(defs, def, number, ctx, 1.0, frame, out);
                } else {
                    out.beam_stopped = released;
                }
            }
            Mode::Semi => {
                if down && !was_down {
                    if tick < self.next_use && self.arm_buffer(def, tick) {
                        return;
                    }
                    self.buffer_until = -1;
                    self.try_use(defs, def, number, ctx, 1.0, frame, out);
                } else if self.buffer_until >= tick && tick >= self.next_use {
                    self.buffer_until = -1;
                    self.try_use(defs, def, number, ctx, 1.0, frame, out);
                } else {
                    out.beam_stopped = released;
                }
            }
        }
    }

    /// A pull with nothing to spend: said, then a reload, or a switch off the empty weapon.
    fn dry(&mut self, defs: &[Def], def: &Def, ctx: &Context, out: &mut Turn) {
        let tick = ctx.posture.tick;
        out.events.push(Event::DryUsed(self.current));
        if (def.auto_reload || self.rules.reload_dry_magazine) && def.uses_magazine() {
            if !(ctx.posture.sprinting && ctx.sprint_blocks_aim) {
                self.begin_reload(defs, tick, &mut out.events);
            }
        } else if self.rules.auto_switch_on_empty {
            let other = self
                .order()
                .into_iter()
                .find(|n| *n != self.current && self.can_pay(defs, *n));
            if let Some(other) = other {
                self.select(defs, other, tick);
            }
        }
    }

    fn arm_buffer(&mut self, def: &Def, tick: i64) -> bool {
        let seconds = if def.fire_buffer_seconds > -2.0 {
            def.fire_buffer_seconds
        } else {
            self.rules.fire_buffer_seconds
        };
        if seconds == 0.0 {
            return false;
        }
        self.buffer_until = if seconds < 0.0 {
            0x7fff_ffff
        } else {
            tick + (seconds * self.rules.rate as f64).ceil() as i64
        };
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn try_use(
        &mut self,
        defs: &[Def],
        def: &Def,
        number: i64,
        ctx: &Context,
        charge: f64,
        frame: &Frame,
        out: &mut Turn,
    ) -> Tried {
        let tick = ctx.posture.tick;
        if tick < self.next_use {
            return Tried::Waiting;
        }
        if !self.can_pay(defs, number) {
            self.dry(defs, def, ctx, out);
            return Tried::Refused;
        }
        if self.reloading {
            self.cancel_reload();
        }
        let index = self.use_index;
        let held_ticks = self.held_ticks;
        let Some(slot) = self.slot_mut(number) else {
            return Tried::Refused;
        };
        let used = act(
            def,
            slot.def,
            number,
            slot,
            ctx,
            charge,
            index,
            held_ticks,
            frame,
            &mut out.rays,
        );
        out.used = Some(used);
        if used.kind == Kind::Script {
            return Tried::Refused;
        }
        self.use_index += 1;
        self.spend(def, number, None, None, tick, &mut out.events);
        Tried::Used
    }

    /// `_spend`: pays for a use and starts its cooldown. `cost` and `cooldown` (authored ticks) are the outcome's own
    /// when it names them, else the weapon's.
    pub fn spend(
        &mut self,
        def: &Def,
        number: i64,
        cost: Option<i64>,
        cooldown: Option<i64>,
        tick: i64,
        events: &mut Vec<Event>,
    ) {
        let cost = if def.uses_ammo() {
            cost.unwrap_or(def.cost)
        } else {
            0
        };
        let cadence = def.ticks(cooldown.unwrap_or(def.use_interval_ticks), self.rules.rate);
        if cost > 0 {
            if def.uses_magazine() {
                if let Some(slot) = self.slot_mut(number) {
                    slot.magazine = (slot.magazine - cost).max(0);
                }
            } else if !def.infinite_reserve {
                self.pools.take(def.ammo, cost);
                events.push(Event::Ammo(def.ammo, self.pools.count(def.ammo)));
            }
        }
        self.next_use = tick + cadence.max(1);
    }

    /// The next use's number, for a use the arsenal does not make itself (a [`crate::Bash`]).
    pub fn claim_index(&mut self) -> i64 {
        let index = self.use_index;
        self.use_index += 1;
        index
    }
}
