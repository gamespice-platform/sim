//! One tick of a `GSWeaponArsenal`: switching, reloading, the trigger's modes, paying and the clocks after a use.
//! The arsenal's fields stay its own; they are read and written here by name, so its setters keep its lane row current.
//! Script runs only for a weapon's behaviour, a listener, and the event methods (select, begin_reload, cycle_fire_mode).

pub(crate) use super::arsenal::GSSimArsenalTurn;
use super::{behaviour, outcome};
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
    &[
        "select",
        "begin_reload",
        "simulate_tick",
        "select_next",
        "select_previous",
        "select_last",
        "slots",
        "cycle_fire_mode",
        "set_fire_mode",
        "cancel_reload",
        "ticks_for",
    ],
);
const OWN_SELECT: u32 = 1;
const OWN_RELOAD: u32 = 2;
const OWN_TICK: u32 = 4;
const OWN_NEXT: u32 = 8;
const OWN_PREVIOUS: u32 = 16;
const OWN_LAST: u32 = 32;
const OWN_SLOTS: u32 = 64;
const OWN_CYCLE: u32 = 128;
const OWN_MODE: u32 = 256;
const OWN_CANCEL: u32 = 512;
const OWN_TICKS: u32 = 1024;
static AMMO: Stock = Stock::new("gs_weapon_ammo.gd", &["take", "_bump", "count"]);
static DEFINITION: Stock = Stock::new("gs_weapon_def.gd", &["fire_mode_at", "allowed_fire_modes"]);
static SLOT: Stock = Stock::new("gs_weapon_slot.gd", &["fire_mode"]);

/// A behaviour that never refuses is not asked.
static BEHAVIOUR: Stock = Stock::new("gs_weapon_behaviour.gd", &["can_use", "_can_use"]);

names!(Keys {
    // the arsenal
    _ready_for_use,
    _replaying,
    authority,
    disabled,
    holds_fire,
    tick_rate,
    spread_rules,
    crosshair_cone,
    fire_buffer_seconds,
    auto_switch_on_empty,
    _slots,
    _ammo,
    _revision_box,
    _current,
    _previous,
    _buffer_until,
    _next_use_tick,
    _switch_to,
    _switch_done_tick,
    _holstering,
    _reload_done_tick,
    _reloading,
    _burst_left,
    _charge_started,
    _charge_announced,
    _held_ticks,
    _use_index,
    select,
    select_next,
    select_previous,
    select_last,
    cycle_fire_mode,
    begin_reload,
    cancel_reload,
    slots,
    used,
    dry_used,
    reload_finished,
    charge_full,
    switched,
    ammo_changed,
    // the command and the context
    buttons,
    slot,
    tick,
    replayed,
    sprinting,
    sprint_blocks_aim,
    sprint_blocks_fire,
    aiming,
    charge,
    held_ticks,
    index,
    // a slot
    def,
    behaviour,
    magazine,
    fire_mode_index,
    // a definition
    fire_mode,
    fire_modes,
    ammo_type,
    cost_per_use,
    infinite_reserve,
    auto_reload,
    burst_count,
    burst_interval_ticks,
    use_interval_ticks,
    authored_tick_rate,
    charge_ticks,
    charge_requires_min,
    min_charge,
    params,
    charge_max_hold_sec,
    reload_per_round,
    reload_ticks,
    deploy_ticks,
    // the ammunition
    _pools,
    take,
    // a behaviour
    holster,
    deploy,
    can_use,
    reloaded,
    // an outcome and a result
    ammo_used,
    cooldown_ticks,
    ok,
    error,
    message,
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
pub(super) fn cancel_reload(arsenal: &mut Gd<Object>) {
    if ARSENAL.own(arsenal) & OWN_CANCEL != 0 {
        arsenal.call("cancel_reload", &[]);
    } else {
        with(arsenal.clone(), |turn| turn.stop_reload())
    }
}

pub(super) fn ticks_itself(arsenal: &Gd<Object>) -> bool {
    ARSENAL.own(arsenal) & OWN_TICK != 0
}

/// Runs `act` on the arsenal's turn.
static SELECTOR: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &["fire_mode", "fire_modes_available"],
);

/// Switches the fire mode for a Rust caller: a script's own `set_fire_mode` is asked.
#[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
pub(crate) fn switch_fire_mode(arsenal: &Gd<Object>, mode: i64) -> bool {
    with(arsenal.clone(), |turn| turn.set_mode(mode))
}

pub(crate) fn fire_mode(arsenal: &Gd<Object>) -> i64 {
    if !SELECTOR.extends(arsenal) || SELECTOR.own(arsenal) & 1 != 0 {
        return arsenal.clone().call("fire_mode", &[]).to();
    }
    with(arsenal.clone(), |turn| {
        turn.hand().map_or(-1, |hand| turn.mode(&hand))
    })
}

pub(crate) fn fire_modes_available(arsenal: &Gd<Object>) -> Array<i64> {
    if !SELECTOR.extends(arsenal) || SELECTOR.own(arsenal) & 2 != 0 {
        return arsenal.clone().call("fire_modes_available", &[]).to();
    }
    with(arsenal.clone(), |turn| {
        turn.hand()
            .map_or_else(Array::new, |hand| turn.modes(&hand.def).duplicate_shallow())
    })
}

pub(crate) fn select(arsenal: Gd<Object>, number: i64, tick: i64) -> bool {
    with(arsenal, |turn| turn.select(number, tick))
}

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
        if ARSENAL.own(&self.a) & OWN_TICKS != 0 {
            return self
                .a
                .clone()
                .call("ticks_for", vslice![*def, authored])
                .to();
        }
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
        let index = read::<i64>(&hand.slot, &self.k.fire_mode_index);
        if DEFINITION.own(&hand.def) != 0 {
            return hand
                .def
                .clone()
                .call("fire_mode_at", &[index.to_variant()])
                .to();
        }
        let modes = self.modes(&hand.def);
        modes.at((index.max(0) as usize).min(modes.len() - 1))
    }

    pub(super) fn modes(&self, def: &Gd<Object>) -> Array<i64> {
        if DEFINITION.own(def) & 2 != 0 {
            return def.clone().call("allowed_fire_modes", &[]).to();
        }
        let named = read::<PackedStringArray>(def, &self.k.fire_modes);
        if named.is_empty() {
            return Array::from(&[read(def, &self.k.fire_mode)]);
        }
        let cached = def.get("_modes_cache").to::<Array<i64>>();
        if !cached.is_empty()
            && def.get("_modes_from_fire") == def.get("fire_mode")
            && def.get("_modes_from") == named.to_variant()
        {
            return cached;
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
            return Array::from(&[read(def, &self.k.fire_mode)]);
        }
        let mut def = def.clone();
        let kept = Array::<i64>::from(&modes[..count]);
        def.set("_modes_cache", &kept.to_variant());
        def.set("_modes_from", &named.to_variant());
        let modes_from_fire = def.get("fire_mode");
        def.set("_modes_from_fire", &modes_from_fire);
        kept
    }

    pub(super) fn reserve(&self, pool: &StringName) -> i64 {
        held::<Object>(&self.a, &self.k._ammo)
            .map(|ammo| read::<VarDictionary>(&ammo, &self.k._pools))
            .and_then(|pools| pools.get(&pool.clone()))
            .and_then(|count| count.try_to_relaxed().ok())
            .unwrap_or(0)
    }

    fn take(&mut self, pool: &StringName, amount: i64) {
        if let Some(mut ammo) = held::<Object>(&self.a, &self.k._ammo) {
            if AMMO.own(&ammo) != 0 {
                ammo.call(&self.k.take, &[pool.to_variant(), amount.to_variant()]);
                return;
            }
            let mut pools = read::<VarDictionary>(&ammo, &self.k._pools);
            let have = pools
                .get(pool)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or(0);
            let took = have.min(amount);
            pools.set(pool, have - took);
            if took != 0 {
                super::lanes::bump(ammo.get("revision_box").to());
            }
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
            if let Some(mut from) = self.hand()
                && behaviour::own(&from.behaviour, behaviour::HOLSTER)
            {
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
            if behaviour::own(&up.behaviour, behaviour::DEPLOY) {
                up.behaviour.call(&self.k.deploy, &[ctx.to_variant()]);
            }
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
        if behaviour::own(&hand.behaviour, behaviour::RELOADED) {
            hand.behaviour.call(&k.reloaded, &[took.to_variant()]);
        }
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
        let held = self
            .a
            .get(&k.holds_fire)
            .try_to_relaxed::<bool>()
            .unwrap_or(false);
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
            if ARSENAL.own(&self.a) & OWN_CYCLE != 0 {
                self.a.call(&k.cycle_fire_mode, &[]);
            } else {
                self.cycle();
            }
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

    fn slots(&mut self) -> Array<i64> {
        if ARSENAL.own(&self.a) & OWN_SLOTS != 0 {
            return self.a.call(&self.k.slots, &[]).to();
        }
        let slots = read::<VarDictionary>(&self.a, &self.k._slots);
        let mut keys = slots
            .keys_array()
            .iter_shared()
            .filter_map(|v| v.try_to::<i64>().ok())
            .collect::<Array<i64>>();
        keys.sort_unstable_by(|a, b| a.cmp(&b));
        keys
    }

    pub(super) fn select(&mut self, number: i64, tick: i64) -> bool {
        if ARSENAL.own(&self.a) & OWN_SELECT != 0 {
            return self
                .a
                .call(&self.k.select, vslice![number, tick])
                .booleanize();
        }
        self.select_stock(number, tick)
    }

    fn select_stock(&mut self, number: i64, tick: i64) -> bool {
        let slots = read::<VarDictionary>(&self.a, &self.k._slots);
        if self.flag(|k| &k.disabled)
            || number == self.current()
            || !slots.contains_key(number)
            || self.int(|k| &k._switch_done_tick) >= 0 && self.int(|k| &k._switch_to) == number
        {
            return false;
        }
        let holster = self.hand().map_or(0, |h| {
            self.ticks(&h.def, read(&h.def, &StringName::from("holster_ticks")))
        });
        self.put(|k| &k._switch_to, number);
        self.put(|k| &k._holstering, true);
        self.put(|k| &k._switch_done_tick, tick + holster);
        super::carry::cancel(&mut self.a);
        true
    }

    fn relative(&mut self, direction: i64, tick: i64) -> bool {
        if direction == 0 {
            let prev = self.int(|k| &k._previous);
            if !read::<VarDictionary>(&self.a, &self.k._slots).contains_key(prev) {
                return false;
            }
            return self.select(prev, tick);
        }
        let slots = self.slots();
        if slots.len() < 2 {
            return false;
        }
        let count = slots.len() as i64;
        let at = slots.find(self.current(), None).map_or(-1, |i| i as i64);
        self.select(slots.at((at + direction).rem_euclid(count) as usize), tick)
    }

    fn slot_request(&mut self, buttons: i64, slot: i64, tick: i64) {
        if slot > 0 {
            if slot != self.current() || ARSENAL.own(&self.a) & OWN_SELECT != 0 {
                self.select(slot, tick);
            }
            return;
        }
        let k = self.k;
        let (direction, method, bit) = if buttons & NEXT != 0 {
            (1, &k.select_next, OWN_NEXT)
        } else if buttons & PREVIOUS != 0 {
            (-1, &k.select_previous, OWN_PREVIOUS)
        } else if buttons & LAST != 0 {
            (0, &k.select_last, OWN_LAST)
        } else {
            return;
        };
        if ARSENAL.own(&self.a) & bit != 0 {
            self.a.call(method, &[tick.to_variant()]);
        } else {
            self.relative(direction, tick);
        }
    }

    pub(super) fn set_mode(&mut self, mode: i64) -> bool {
        if ARSENAL.own(&self.a) & OWN_MODE != 0 {
            return self.a.call("set_fire_mode", vslice![mode]).booleanize();
        }
        let Some(mut hand) = self.hand() else {
            return false;
        };
        if self.int(|k| &k._burst_left) > 0 || self.int(|k| &k._charge_started) >= 0 {
            return false;
        }
        let Some(index) = self.modes(&hand.def).find(mode, None) else {
            return false;
        };
        let index = index as i64;
        if index != read::<i64>(&hand.slot, &self.k.fire_mode_index) {
            write(&mut hand.slot, &self.k.fire_mode_index, index);
            let current = self.current();
            self.a
                .emit_signal("fire_mode_changed", vslice![current, mode]);
        }
        true
    }

    fn cycle(&mut self) -> bool {
        let Some(hand) = self.hand() else {
            return false;
        };
        let modes = self.modes(&hand.def);
        if modes.len() < 2 {
            return false;
        }
        let index =
            read::<i64>(&hand.slot, &self.k.fire_mode_index).clamp(0, modes.len() as i64 - 1);
        let next = modes.at((index as usize + 1) % modes.len());
        if ARSENAL.own(&self.a) & OWN_MODE != 0 {
            return self
                .a
                .call("set_fire_mode", &[next.to_variant()])
                .booleanize();
        }
        self.set_mode(next)
    }

    fn begin_reload(&mut self, tick: i64) -> bool {
        let Some(hand) = self.hand() else {
            return false;
        };
        let k = self.k;
        if self.flag(|k| &k.disabled)
            || self.flag(|k| &k._reloading)
            || self.int(|k| &k._switch_done_tick) >= 0
        {
            return false;
        }
        let size = read::<i64>(&hand.def, &k.magazine);
        if size <= 0 || read::<i64>(&hand.slot, &k.magazine) >= size {
            return false;
        }
        let pool = read::<StringName>(&hand.def, &k.ammo_type);
        if !pool.is_empty() && self.reserve(&pool) < 1 {
            return false;
        }
        let span = if read::<bool>(&hand.def, &k.reload_per_round) {
            self.ticks(
                &hand.def,
                read(&hand.def, &StringName::from("reload_start_ticks")),
            )
        } else {
            self.ticks_of(&hand.def, |k| &k.reload_ticks)
        };
        self.put(|k| &k._reloading, true);
        self.put(|k| &k._reload_done_tick, tick + span);
        let current = self.current();
        self.a
            .emit_signal("reload_started", &[current.to_variant()]);
        true
    }

    fn ask_reload(&mut self, hand: &Hand, tick: i64) {
        if ARSENAL.own(&self.a) & OWN_RELOAD != 0 {
            self.a.call(&self.k.begin_reload, &[tick.to_variant()]);
            return;
        }
        let size = read::<i64>(&hand.def, &self.k.magazine);
        if !self.flag(|k| &k._reloading)
            && size > 0
            && read::<i64>(&hand.slot, &self.k.magazine) < size
        {
            self.begin_reload(tick);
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
        let framed = gate.then(|| {
            (
                held::<Object>(&self.a, &k.spread_rules),
                read(&self.a, &k.crosshair_cone),
                self.rate,
            )
        });
        behaviour::tick(&mut hand.behaviour, Some(ctx.clone()), framed);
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
        behaviour::release(&self.a, &mut hand.behaviour, ctx)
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
            if ARSENAL.own(&self.a) & OWN_CANCEL != 0 {
                self.a.call(&k.cancel_reload, &[]);
            } else {
                self.stop_reload();
            }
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
        let out = behaviour::use_weapon(&mut hand.behaviour, ctx)?;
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
        let numbers = self.slots();
        for number in numbers.iter_shared() {
            if number != current
                && self
                    .slot_at(number)
                    .is_some_and(|other| self.can_pay(&other))
            {
                self.select(number, tick);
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

#[godot_api(secondary)]
impl GSSimArsenalTurn {
    #[func]
    fn select_slot(arsenal: Gd<Object>, slot: i64, tick: i64) -> bool {
        with(arsenal, |t| t.select_stock(slot, tick))
    }
    #[func]
    fn select_relative(arsenal: Gd<Object>, direction: i64, tick: i64) -> bool {
        with(arsenal, |t| t.relative(direction, tick))
    }
    #[func]
    fn begin_reload(arsenal: Gd<Object>, tick: i64) -> bool {
        with(arsenal, |t| t.begin_reload(tick))
    }
    #[func]
    fn cancel_reload(arsenal: Gd<Object>) {
        with(arsenal, |t| t.stop_reload());
    }
    #[func]
    pub(crate) fn cycle_fire_mode(arsenal: Gd<Object>) -> bool {
        with(arsenal, |t| t.cycle())
    }
    #[func]
    fn current_fire_mode(arsenal: Gd<Object>) -> i64 {
        with(arsenal, |turn| {
            turn.hand().map_or(-1, |hand| turn.mode(&hand))
        })
    }
    #[func]
    fn available_fire_modes(arsenal: Gd<Object>) -> Array<i64> {
        with(arsenal, |turn| {
            turn.hand()
                .map_or_else(Array::new, |hand| turn.modes(&hand.def).duplicate_shallow())
        })
    }
    #[func]
    fn set_fire_mode(arsenal: Gd<Object>, mode: i64) -> bool {
        let _entered = crate::stock::entered(&arsenal, "set_fire_mode");
        with(arsenal, |t| t.set_mode(mode))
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
