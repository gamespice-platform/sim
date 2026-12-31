//! One tick of a `GSWeaponArsenal`: switching, reloading, the trigger's modes, paying and the clocks after a use.
//! The arsenal's fields stay its own; they are read and written here by name, so its setters keep its lane row current.
//! Script runs only for a weapon's behaviour, a listener, and the event methods (select, begin_reload, cycle_fire_mode).

use super::outcome;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::prelude::*;

pub(super) const ATTACK: i64 = 1;
const ALT: i64 = 2;
const RELOAD: i64 = 4;
const NEXT: i64 = 16;
const PREVIOUS: i64 = 32;
const LAST: i64 = 64;
const AIM: i64 = 256;
pub(super) const FIRE_MODE: i64 = 4096;

pub(super) const AUTO: i64 = 1;
pub(super) const BURST: i64 = 2;
pub(super) const CHARGE: i64 = 3;
pub(super) const HOLD: i64 = 4;

/// A buffered press that never runs out.
const FOREVER: i64 = 0x7fff_ffff;
const DRY: &str = "Nothing to spend.";

/// What an arsenal's own class may define anew; a call that would change nothing is skipped only when it does not.
static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &["select", "begin_reload", "simulate_tick"],
);
const OWN_SELECT: u32 = 1;
const OWN_RELOAD: u32 = 2;
const OWN_TICK: u32 = 4;
static DEFINITION: Stock = Stock::new("gs_weapon_def.gd", &["fire_mode_at", "allowed_fire_modes"]);
static SLOT: Stock = Stock::new("gs_weapon_slot.gd", &["fire_mode"]);

/// A behaviour that never refuses is not asked.
static BEHAVIOUR: Stock = Stock::new("gs_weapon_behaviour.gd", &["can_use", "_can_use"]);

names!(Keys {
    // the arsenal
    _ready_for_use, _replaying, authority, disabled, holds_fire, tick_rate, spread_rules, crosshair_cone, fire_buffer_seconds,
    auto_switch_on_empty, _slots, _ammo, _revision_box, _current, _previous, _buffer_until, _next_use_tick, _switch_to,
    _switch_done_tick, _holstering, _reload_done_tick, _reloading, _burst_left, _charge_started, _charge_announced,
    _held_ticks, _use_index,
    select, select_next, select_previous, select_last, cycle_fire_mode, begin_reload, cancel_reload, slots,
    used, dry_used, reload_finished, charge_full, switched, ammo_changed,
    // the command and the context
    buttons, slot, tick, replayed, sprinting, sprint_blocks_aim, sprint_blocks_fire, aiming, charge, held_ticks, index,
    // a slot
    def, behaviour, magazine, fire_mode_index,
    // a definition
    fire_mode, fire_modes, ammo_type, cost_per_use, infinite_reserve, auto_reload, burst_count,
    burst_interval_ticks, use_interval_ticks, authored_tick_rate, charge_ticks, charge_requires_min, min_charge, params,
    charge_max_hold_sec, reload_per_round, reload_ticks, deploy_ticks,
    // the ammunition
    _pools, take,
    // a behaviour
    tick_framed, holster, deploy, can_use, use_ = "use", release, reloaded,
    // an outcome and a result
    ammo_used, cooldown_ticks, ok, error, message,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `authored` ticks counted at `from` a second, as a count at `rate` a second (`GSWeaponDef.ticks_at`).
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)] // tick counts
pub(super) fn scaled(authored: i64, from: i64, rate: i64) -> i64 {
    if authored <= 0 || from <= 0 || rate <= 0 || from == rate {
        return authored;
    }
    ((authored as f64 * rate as f64 / from as f64).round() as i64).max(1)
}

/// The weapon in hand.
pub(super) struct Hand {
    pub(super) slot: Gd<Object>,
    pub(super) def: Gd<Object>,
    pub(super) behaviour: Gd<Object>,
}

/// One arsenal while its turn runs.
pub(super) struct Turn<'a> {
    pub(super) a: Gd<Object>,
    k: &'a Keys,
    rate: i64,
}

type Out = Option<Gd<Object>>;

/// Whether the arsenal's class has a `simulate_tick` of its own.
pub(super) fn ticks_itself(arsenal: &Gd<Object>) -> bool {
    ARSENAL.own(arsenal) & OWN_TICK != 0
}

/// Runs `act` on the arsenal's turn.
pub(super) fn with<R>(arsenal: Gd<Object>, act: impl FnOnce(&mut Turn) -> R) -> R {
    KEYS.with(|k| {
        let rate = read(&arsenal, &k.tick_rate);
        act(&mut Turn {
            a: arsenal,
            k,
            rate,
        })
    })
}

impl Turn<'_> {
    pub(super) fn int(&self, name: impl Fn(&Keys) -> &StringName) -> i64 {
        read(&self.a, name(self.k))
    }

    pub(super) fn flag(&self, name: impl Fn(&Keys) -> &StringName) -> bool {
        read(&self.a, name(self.k))
    }

    fn put(&mut self, name: impl Fn(&Keys) -> &StringName, value: impl ToGodot) {
        write(&mut self.a, name(self.k), value);
    }

    fn emit(&mut self, name: impl Fn(&Keys) -> &StringName, args: &[Variant]) {
        self.a.emit_signal(name(self.k), args);
    }

    fn slot_at(&self, number: i64) -> Option<Hand> {
        let slots = read::<VarDictionary>(&self.a, &self.k._slots);
        let slot = slots.get(number)?.try_to::<Gd<Object>>().ok()?;
        let def = held::<Object>(&slot, &self.k.def)?;
        let behaviour = held::<Object>(&slot, &self.k.behaviour)?;
        Some(Hand {
            slot,
            def,
            behaviour,
        })
    }

    pub(super) fn hand(&self) -> Option<Hand> {
        self.slot_at(self.current())
    }

    pub(super) fn current(&self) -> i64 {
        self.int(|k| &k._current)
    }

    /// `authored` ticks of `def` at this arsenal's rate (`GSWeaponArsenal.ticks_for`).
    pub(super) fn ticks(&self, def: &Gd<Object>, authored: i64) -> i64 {
        scaled(authored, read(def, &self.k.authored_tick_rate), self.rate)
    }

    fn ticks_of(&self, def: &Gd<Object>, name: impl Fn(&Keys) -> &StringName) -> i64 {
        self.ticks(def, read(def, name(self.k)))
    }

    /// The mode the slot is set to; a weapon without a selector has its definition's.
    pub(super) fn mode(&self, hand: &Hand) -> i64 {
        if SLOT.own(&hand.slot) != 0 {
            return hand.slot.clone().call("fire_mode", &[]).to();
        }
        let named = read::<PackedStringArray>(&hand.def, &self.k.fire_modes);
        let index = read::<i64>(&hand.slot, &self.k.fire_mode_index);
        if DEFINITION.own(&hand.def) != 0 {
            return hand
                .def
                .clone()
                .call("fire_mode_at", &[index.to_variant()])
                .to();
        }
        if named.is_empty() {
            return read(&hand.def, &self.k.fire_mode);
        }
        let cached = hand.def.get("_modes_cache").to::<Array<i64>>();
        if !cached.is_empty()
            && hand.def.get("_modes_from_fire") == hand.def.get("fire_mode")
            && hand.def.get("_modes_from") == named.to_variant()
        {
            return cached.at((index.max(0) as usize).min(cached.len() - 1));
        }
        let mut modes = [0; 3];
        let mut count = 0;
        for name in named.as_slice() {
            let mode = match name.to_string().to_ascii_lowercase().as_str() {
                "semi" => 0,
                "auto" => AUTO,
                "burst" => BURST,
                _ => continue,
            };
            if !modes[..count].contains(&mode) {
                modes[count] = mode;
                count += 1;
            }
        }
        if count == 0 {
            return read(&hand.def, &self.k.fire_mode);
        }
        let mut def = hand.def.clone();
        let kept = Array::<i64>::from(&modes[..count]);
        def.set("_modes_cache", &kept.to_variant());
        def.set("_modes_from", &named.to_variant());
        def.set("_modes_from_fire", &def.get("fire_mode"));
        modes[(index.max(0) as usize).min(count - 1)]
    }

    pub(super) fn reserve(&self, pool: &StringName) -> i64 {
        held::<Object>(&self.a, &self.k._ammo)
            .map(|ammo| read::<VarDictionary>(&ammo, &self.k._pools))
            .and_then(|pools| pools.get(&pool.clone()))
            .and_then(|count| count.try_to().ok())
            .unwrap_or(0)
    }

    fn take(&mut self, pool: &StringName, amount: i64) {
        if let Some(mut ammo) = held::<Object>(&self.a, &self.k._ammo) {
            ammo.call(&self.k.take, &[pool.to_variant(), amount.to_variant()]);
        }
    }

    fn tell_ammo(&mut self, pool: &StringName) {
        let left = self.reserve(pool);
        self.emit(|k| &k.ammo_changed, &[pool.to_variant(), left.to_variant()]);
    }

    pub(super) fn can_pay(&self, hand: &Hand) -> bool {
        let cost: i64 = read(&hand.def, &self.k.cost_per_use);
        let pool: StringName = read(&hand.def, &self.k.ammo_type);
        if pool.is_empty() || cost <= 0 {
            return true;
        }
        if read::<i64>(&hand.def, &self.k.magazine) > 0 {
            return read::<i64>(&hand.slot, &self.k.magazine) >= cost;
        }
        read(&hand.def, &self.k.infinite_reserve) || self.reserve(&pool) >= cost
    }

    pub(super) fn charge_at(&self, def: &Gd<Object>, ticks: i64) -> f64 {
        let full = self.ticks_of(def, |k| &k.charge_ticks);
        if full <= 0 {
            return 1.0;
        }
        #[allow(clippy::cast_precision_loss)] // tick counts
        let share = ticks as f64 / full as f64;
        share.clamp(0.0, 1.0)
    }

    /// Ticks after which a held charge fires itself; 0 for no limit.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)] // tick counts
    pub(super) fn max_hold(&self, def: &Gd<Object>) -> i64 {
        if read::<i64>(def, &self.k.fire_mode) != CHARGE {
            return 0;
        }
        let Some(limit) =
            read::<VarDictionary>(def, &self.k.params).get(&self.k.charge_max_hold_sec.clone())
        else {
            return 0;
        };
        let seconds = limit.try_to_relaxed::<f64>().unwrap_or(0.0);
        if !seconds.is_finite() || seconds <= 0.0 {
            return 0;
        }
        let ticks = ((seconds * self.rate as f64).ceil() as i64).max(1);
        if !read::<bool>(def, &self.k.charge_requires_min) {
            return ticks;
        }
        let draw = self.ticks_of(def, |k| &k.charge_ticks) as f64;
        ticks.max((read::<f64>(def, &self.k.min_charge) * draw - 0.001).ceil() as i64)
    }

    pub(super) fn idle(&mut self) -> Out {
        outcome::idle(&mut self.a)
    }

    pub(super) fn refuse(&self, reason: &str) -> Out {
        outcome::refused(&self.a, reason)
    }

    pub(super) fn dry(&mut self) -> Out {
        let current = self.current();
        self.emit(|k| &k.dry_used, &[current.to_variant()]);
        self.refuse(DRY)
    }

    // --- the clocks ---

    pub(super) fn advance_switch(&mut self, ctx: &Gd<Object>, tick: i64) {
        let due = self.int(|k| &k._switch_done_tick);
        if due < 0 || tick < due {
            return;
        }
        if self.flag(|k| &k._holstering) {
            if let Some(mut from) = self.hand() {
                from.behaviour.call(&self.k.holster, &[ctx.to_variant()]);
            }
            let from = self.current();
            let to = self.int(|k| &k._switch_to);
            self.put(|k| &k._previous, from);
            self.put(|k| &k._current, to);
            self.put(|k| &k._holstering, false);
            let up = self
                .hand()
                .map_or(0, |h| self.ticks_of(&h.def, |k| &k.deploy_ticks).max(0));
            self.put(|k| &k._switch_done_tick, tick + up);
            let now = self.current();
            self.emit(|k| &k.switched, &[from.to_variant(), now.to_variant()]);
            return;
        }
        self.put(|k| &k._switch_done_tick, -1_i64);
        if let Some(mut up) = self.hand() {
            up.behaviour.call(&self.k.deploy, &[ctx.to_variant()]);
            let next = self.int(|k| &k._next_use_tick).max(tick);
            self.put(|k| &k._next_use_tick, next);
        }
    }

    /// Whether a reload's clock ends on `tick`.
    pub(super) fn reload_due(&self, tick: i64) -> bool {
        self.flag(|k| &k._reloading) && {
            let due = self.int(|k| &k._reload_done_tick);
            due >= 0 && tick >= due
        }
    }

    fn stop_reload(&mut self) {
        self.put(|k| &k._reloading, false);
        self.put(|k| &k._reload_done_tick, -1_i64);
    }

    /// Puts in what a reload's clock ending on `tick` loads, and starts the next round's.
    pub(super) fn advance_reload(&mut self, tick: i64) {
        if !self.reload_due(tick) {
            return;
        }
        let Some(mut hand) = self.hand() else {
            self.put(|k| &k._reloading, false);
            return;
        };
        let k = self.k;
        let pool: StringName = read(&hand.def, &k.ammo_type);
        let endless = pool.is_empty() || read::<bool>(&hand.def, &k.infinite_reserve);
        let single: bool = read(&hand.def, &k.reload_per_round);
        let had: i64 = read(&hand.slot, &k.magazine);
        let want = if single {
            1
        } else {
            read::<i64>(&hand.def, &k.magazine) - had
        };
        let took = if endless {
            want
        } else {
            want.min(self.reserve(&pool))
        };
        if took <= 0 {
            self.stop_reload();
            return;
        }
        if !endless {
            self.take(&pool, took);
        }
        write(&mut hand.slot, &k.magazine, had + took);
        hand.behaviour.call(&k.reloaded, &[took.to_variant()]);
        if !pool.is_empty() {
            self.tell_ammo(&pool);
        }
        // Read again: a listener may have written to the weapon or its ammunition.
        let now: i64 = read(&hand.slot, &k.magazine);
        if single
            && now < read::<i64>(&hand.def, &k.magazine)
            && (endless || self.reserve(&pool) >= 1)
        {
            let next = tick + self.ticks_of(&hand.def, |k| &k.reload_ticks);
            self.put(|k| &k._reload_done_tick, next);
            return;
        }
        self.stop_reload();
        let current = self.current();
        self.emit(
            |k| &k.reload_finished,
            &[current.to_variant(), now.to_variant()],
        );
    }

    // --- the turn ---

    pub(super) fn run(
        &mut self,
        command: &Gd<Object>,
        ctx: &mut Gd<Object>,
        previous: Out,
        framed: Framed,
    ) -> Out {
        if !self.flag(|k| &k._ready_for_use) {
            return self.refuse("setup() has not been called.");
        }
        let k = self.k;
        // A held trigger (a round's freeze): everything but firing and reloading goes on.
        let held = self.a.get(&k.holds_fire).try_to::<bool>().unwrap_or(false);
        let fire = if held { ATTACK | ALT | RELOAD } else { 0 };
        let buttons = read::<i64>(command, &k.buttons) & !fire;
        let before: i64 = previous.map_or(0, |p| read::<i64>(&p, &k.buttons) & !fire);
        let sprinting: bool = read(ctx, &k.sprinting);
        let no_aim = sprinting && read::<bool>(ctx, &k.sprint_blocks_aim);
        write(ctx, &k.replayed, self.flag(|k| &k._replaying));
        write(ctx, &k.authority, self.flag(|k| &k.authority));
        write(ctx, &k.aiming, buttons & AIM != 0 && !no_aim);
        if self.flag(|k| &k.disabled) {
            return self.refuse("The arsenal is disabled.");
        }

        let mut lap = framed.clock.start();
        let tick: i64 = read(ctx, &k.tick);
        self.advance_switch(ctx, tick);
        self.advance_reload(tick);
        let Some(mut hand) = self.hand() else {
            return self.refuse("Nothing in hand.");
        };
        self.slot_request(buttons, read(command, &k.slot), tick);
        if buttons & FIRE_MODE != 0 && before & FIRE_MODE == 0 {
            self.a.call(&k.cycle_fire_mode, &[]);
        }
        framed.clock.lap(0, &mut lap);
        self.behave(&mut hand, ctx, tick, framed.gate);
        framed.clock.lap(1, &mut lap);
        framed.clock.count(0);

        if self.int(|k| &k._switch_done_tick) >= 0 {
            return self.refuse("Switching.");
        }
        if buttons & RELOAD != 0 && !no_aim {
            self.ask_reload(&hand, tick);
        }
        let down =
            buttons & ATTACK != 0 && !(sprinting && read::<bool>(ctx, &k.sprint_blocks_fire));
        let out = self.advance_use(
            &mut hand,
            ctx,
            tick,
            Trigger {
                down,
                was: before & ATTACK != 0,
                no_aim,
            },
        );
        framed.clock.lap(2, &mut lap);
        out
    }

    fn slot_request(&mut self, buttons: i64, slot: i64, tick: i64) {
        let k = self.k;
        let at = tick.to_variant();
        if slot > 0 {
            // Asking for the slot already in hand changes nothing.
            if slot != self.current() || ARSENAL.own(&self.a) & OWN_SELECT != 0 {
                self.a.call(&k.select, &[slot.to_variant(), at]);
            }
        } else if buttons & NEXT != 0 {
            self.a.call(&k.select_next, &[at]);
        } else if buttons & PREVIOUS != 0 {
            self.a.call(&k.select_previous, &[at]);
        } else if buttons & LAST != 0 {
            self.a.call(&k.select_last, &[at]);
        }
    }

    /// Starts a reload; a held button on a full or already loading weapon asks for nothing.
    fn ask_reload(&mut self, hand: &Hand, tick: i64) {
        let k = self.k;
        let size: i64 = read(&hand.def, &k.magazine);
        let pointless = self.flag(|k| &k._reloading)
            || size <= 0
            || read::<i64>(&hand.slot, &k.magazine) >= size;
        if !pointless || ARSENAL.own(&self.a) & OWN_RELOAD != 0 {
            self.a.call(&k.begin_reload, &[tick.to_variant()]);
        }
    }

    /// The weapon's own tick, with what the arsenal knows of the charge and the hold.
    pub(super) fn behave(&mut self, hand: &mut Hand, ctx: &mut Gd<Object>, tick: i64, gate: bool) {
        let k = self.k;
        let started = self.int(|k| &k._charge_started);
        let charge = if started < 0 || read::<i64>(&hand.def, &k.fire_mode) != CHARGE {
            1.0
        } else {
            self.charge_at(&hand.def, tick - started)
        };
        write(ctx, &k.charge, charge);
        write(ctx, &k.held_ticks, self.int(|k| &k._held_ticks));
        if gate {
            let rules = held::<Object>(&self.a, &k.spread_rules);
            let cone: bool = read(&self.a, &k.crosshair_cone);
            if !super::spread::framed_tick(&mut hand.behaviour, ctx, rules.clone(), cone) {
                let args = [
                    ctx.to_variant(),
                    rules.to_variant(),
                    cone.to_variant(),
                    self.rate.to_variant(),
                ];
                hand.behaviour.call(&k.tick_framed, &args);
            }
        } else {
            hand.behaviour.call(&k.tick, &[ctx.to_variant()]);
        }
    }

    pub(super) fn expire_buffer(&mut self, tick: i64) {
        let until = self.int(|k| &k._buffer_until);
        if until >= 0 && tick > until {
            self.put(|k| &k._buffer_until, -1_i64);
        }
    }

    pub(super) fn hold(&mut self, by: i64) {
        let held = self.int(|k| &k._held_ticks) + by;
        self.put(|k| &k._held_ticks, held);
    }

    pub(super) fn let_go(&mut self) {
        self.put(|k| &k._held_ticks, 0_i64);
    }

    fn advance_use(
        &mut self,
        hand: &mut Hand,
        ctx: &mut Gd<Object>,
        tick: i64,
        trigger: Trigger,
    ) -> Out {
        if trigger.down {
            self.hold(1);
        } else {
            self.let_go();
        }
        self.expire_buffer(tick);
        match self.mode(hand) {
            CHARGE => self.advance_charge(hand, ctx, tick, trigger),
            BURST => self.advance_burst(hand, ctx, tick, trigger),
            AUTO | HOLD => {
                if trigger.down {
                    self.try_use(hand, ctx, tick, trigger)
                } else if trigger.was {
                    self.release(hand, ctx)
                } else {
                    self.idle()
                }
            }
            _ => self.advance_semi(hand, ctx, tick, trigger),
        }
    }

    fn release(&mut self, hand: &mut Hand, ctx: &Gd<Object>) -> Out {
        hand.behaviour
            .call(&self.k.release, &[ctx.to_variant()])
            .try_to()
            .ok()
    }

    fn advance_semi(
        &mut self,
        hand: &mut Hand,
        ctx: &mut Gd<Object>,
        tick: i64,
        trigger: Trigger,
    ) -> Out {
        let cooled = tick >= self.int(|k| &k._next_use_tick);
        if trigger.down && !trigger.was {
            if !cooled && self.arm_buffer(&hand.def, tick) {
                return self.idle();
            }
            self.put(|k| &k._buffer_until, -1_i64);
            return self.try_use(hand, ctx, tick, trigger);
        }
        if cooled && self.int(|k| &k._buffer_until) >= tick {
            self.put(|k| &k._buffer_until, -1_i64);
            return self.try_use(hand, ctx, tick, trigger);
        }
        if trigger.was && !trigger.down {
            self.release(hand, ctx)
        } else {
            self.idle()
        }
    }

    /// Remembers a press made inside the cooldown, so it fires when that ends; false when the weapon keeps none.
    fn arm_buffer(&mut self, def: &Gd<Object>, tick: i64) -> bool {
        let own: f64 = read(def, &self.k.fire_buffer_seconds);
        let seconds = if own > -2.0 {
            own
        } else {
            read(&self.a, &self.k.fire_buffer_seconds)
        };
        if seconds == 0.0 {
            return false;
        }
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)] // a tick count
        let window = (seconds * self.rate as f64).ceil() as i64;
        self.put(
            |k| &k._buffer_until,
            if seconds < 0.0 {
                FOREVER
            } else {
                tick + window
            },
        );
        true
    }

    fn advance_charge(
        &mut self,
        hand: &mut Hand,
        ctx: &mut Gd<Object>,
        tick: i64,
        trigger: Trigger,
    ) -> Out {
        if trigger.down && !trigger.was {
            // Refused here, not at the release: a draw that then does nothing reads as a broken bow.
            if !self.can_pay(hand) {
                return self.dry();
            }
            self.put(|k| &k._charge_started, tick);
            self.put(|k| &k._charge_announced, false);
            return self.idle();
        }
        let started = self.int(|k| &k._charge_started);
        if trigger.down {
            let full = self.ticks_of(&hand.def, |k| &k.charge_ticks);
            if started >= 0 && tick - started >= full && !self.flag(|k| &k._charge_announced) {
                self.put(|k| &k._charge_announced, true);
                let current = self.current();
                self.emit(|k| &k.charge_full, &[current.to_variant()]);
            }
            let limit = self.max_hold(&hand.def);
            // Read again: a listener may have dropped the draw.
            let started = self.int(|k| &k._charge_started);
            if limit <= 0 || started < 0 || tick - started < limit {
                return self.idle();
            }
            return self.loose(hand, ctx, tick, trigger);
        }
        if !trigger.was || started < 0 {
            return self.idle();
        }
        self.loose(hand, ctx, tick, trigger)
    }

    /// Lets a charge go: the use, unless it is not drawn far enough.
    fn loose(&mut self, hand: &mut Hand, ctx: &mut Gd<Object>, tick: i64, trigger: Trigger) -> Out {
        let charge = self.charge_at(&hand.def, tick - self.int(|k| &k._charge_started));
        self.put(|k| &k._charge_started, -1_i64);
        self.put(|k| &k._charge_announced, false);
        let k = self.k;
        if read::<bool>(&hand.def, &k.charge_requires_min)
            && charge < read::<f64>(&hand.def, &k.min_charge)
        {
            return self.refuse("Not drawn far enough.");
        }
        write(ctx, &k.charge, charge);
        self.try_use(hand, ctx, tick, trigger)
    }

    fn advance_burst(
        &mut self,
        hand: &mut Hand,
        ctx: &mut Gd<Object>,
        tick: i64,
        trigger: Trigger,
    ) -> Out {
        let mut left = self.int(|k| &k._burst_left);
        if trigger.down && !trigger.was && left <= 0 {
            left = read(&hand.def, &self.k.burst_count);
            self.put(|k| &k._burst_left, left);
        }
        if left <= 0 {
            return self.idle();
        }
        let out = self.try_use(hand, ctx, tick, trigger)?;
        let (used, refused) = outcome::verdict(&out);
        if used {
            let left = self.int(|k| &k._burst_left) - 1;
            self.put(|k| &k._burst_left, left);
            if left > 0 {
                // The gap inside a burst is its own; one interval for both makes a burst look automatic.
                let gap = self.ticks_of(&hand.def, |k| &k.burst_interval_ticks).max(1);
                self.put(|k| &k._next_use_tick, tick + gap);
            }
        } else if refused {
            self.put(|k| &k._burst_left, 0_i64);
        }
        Some(out)
    }

    fn try_use(
        &mut self,
        hand: &mut Hand,
        ctx: &mut Gd<Object>,
        tick: i64,
        trigger: Trigger,
    ) -> Out {
        let k = self.k;
        if tick < self.int(|k| &k._next_use_tick) {
            return self.idle();
        }
        if !self.can_pay(hand) {
            let out = self.dry();
            if read::<bool>(&hand.def, &k.auto_reload) && read::<i64>(&hand.def, &k.magazine) > 0 {
                if !trigger.no_aim {
                    self.ask_reload(hand, tick);
                }
            } else if self.flag(|k| &k.auto_switch_on_empty) {
                self.switch_off_empty(tick);
            }
            return out;
        }
        // Asked after paying: a trigger held on an empty weapon would cancel its own reload every cadence.
        if self.flag(|k| &k._reloading) {
            self.a.call(&k.cancel_reload, &[]);
        }
        let args = [ctx.to_variant()];
        if BEHAVIOUR.own(&hand.behaviour) != 0
            && let Ok(allowed) = hand
                .behaviour
                .call(&k.can_use, &args)
                .try_to::<Gd<Object>>()
            && !read::<bool>(&allowed, &k.ok)
        {
            let why = held::<Object>(&allowed, &k.error).map(|e| read::<GString>(&e, &k.message));
            return self.refuse(&why.unwrap_or_default().to_string());
        }
        let index = self.int(|k| &k._use_index);
        write(ctx, &k.index, index);
        self.put(|k| &k._use_index, index + 1);
        let out = hand
            .behaviour
            .call(&k.use_, &args)
            .try_to::<Gd<Object>>()
            .ok()?;
        if outcome::verdict(&out).0 {
            self.spend(hand, &out, tick);
            self.emit(|k| &k.used, &[out.to_variant()]);
        }
        Some(out)
    }

    /// Pays for the use `out` and says when the next may come.
    fn spend(&mut self, hand: &mut Hand, out: &Gd<Object>, tick: i64) {
        let k = self.k;
        let pool: StringName = read(&hand.def, &k.ammo_type);
        let price: i64 = read(&hand.def, &k.cost_per_use);
        let said: i64 = read(out, &k.ammo_used);
        let cost = if pool.is_empty() || price <= 0 {
            0
        } else if said >= 0 {
            said
        } else {
            price
        };
        // An outcome's own cooldown counts in the definition's ticks, like the interval it stands in for.
        let own: i64 = read(out, &k.cooldown_ticks);
        let cadence = if own >= 0 {
            self.ticks(&hand.def, own)
        } else {
            self.ticks_of(&hand.def, |k| &k.use_interval_ticks)
        };
        if cost > 0 {
            if read::<i64>(&hand.def, &k.magazine) > 0 {
                let left = (read::<i64>(&hand.slot, &k.magazine) - cost).max(0);
                write(&mut hand.slot, &k.magazine, left);
            } else if !read::<bool>(&hand.def, &k.infinite_reserve) {
                self.take(&pool, cost);
                self.tell_ammo(&pool);
            }
        }
        self.put(|k| &k._next_use_tick, tick + cadence.max(1));
    }

    fn switch_off_empty(&mut self, tick: i64) {
        let current = self.current();
        let numbers = self
            .a
            .call(&self.k.slots, &[])
            .try_to::<Array<i64>>()
            .unwrap_or_default();
        for number in numbers.iter_shared() {
            if number != current
                && self
                    .slot_at(number)
                    .is_some_and(|other| self.can_pay(&other))
            {
                self.a
                    .call(&self.k.select, &[number.to_variant(), tick.to_variant()]);
                return;
            }
        }
    }

    /// The end of a tick inside the cadence: past it, only a dry held AUTO or HOLD trigger cools, and it clicks.
    pub(super) fn cooled_out(&mut self, tick: i64) -> Out {
        if tick >= self.int(|k| &k._next_use_tick)
            && let Some(hand) = self.hand()
            && matches!(self.mode(&hand), AUTO | HOLD)
        {
            return self.dry();
        }
        self.idle()
    }
}

/// The trigger this tick and the last, and whether sprinting keeps the weapon off the eye.
#[derive(Clone, Copy)]
struct Trigger {
    down: bool,
    was: bool,
    no_aim: bool,
}

/// What a turn is told besides the command: whether behaviours take the framed tick, and the profiler's clock.
pub(super) struct Framed<'a> {
    pub(super) gate: bool,
    pub(super) clock: &'a super::arsenal::Phases,
}
