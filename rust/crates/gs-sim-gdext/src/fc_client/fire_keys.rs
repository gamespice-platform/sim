//! `GSSimFcFireKeys`: the keys Fatal Contact's client holds, written into the tick's movement and fire commands
//! (`game/fc_client_setup.gd`): the trigger, the aim, the taps kept alive for a few ticks, the slot asked for, the
//! quick-grenade key's whole throw, a spent throwable put away, and Space let go after a death. The client keeps the
//! members other scripts read. Nothing is bound across a script call.

use crate::names::{held, names, read, write};
use godot::classes::{Input, InputMap, Time};
use godot::prelude::*;
use std::cell::Cell;

type Obj = Gd<Object>;

/// `GSWeaponCommand`'s buttons; the flashlight and the aim are its user bits 1 and 0.
const ATTACK: i64 = 1;
const ALT: i64 = 1 << 1;
const RELOAD: i64 = 1 << 2;
const USE: i64 = 1 << 3;
const DROP: i64 = 1 << 7;
const AIM: i64 = 1 << 8;
const FLASHLIGHT: i64 = 1 << 9;
const FIRE_MODE: i64 = 1 << 12;
/// `GSFpsCommand`'s: the jump, the launch (user bit 0) and the aim the motor slows for (user bit 1).
const MOVE_JUMP: i64 = 1;
const MOVE_LAUNCH: i64 = 1 << 5;
const MOVE_AIM: i64 = 1 << 6;
/// `GSWeaponDef.Fire.CHARGE`.
const CHARGE: i64 = 3;
/// Ticks to wait for the throwable to come up, or for the pin to come out, before giving up (about 2 s at 64 Hz).
const PATIENCE_TICKS: i64 = 128;

names!(Keys {
    // The client.
    player, _map_edit, _touch, _aim_break, _sampler, _hurt_sway, _fire, _flash_ticks, _use_ticks, _held_slot,
    _last_slot, _wanted_slot,
    // What it holds.
    _until, look_scale, stun, look, aim_held, _aim_fov_scale, arsenal,
    // The commands.
    buttons, slot, move_ = "move",
    // The arsenal, its slots, the weapon and the ammunition.
    _current, _slots, _switch_done_tick, _charge_started, _ammo, _pools, def, ammo_type, cost_per_use,
    magazine, infinite_reserve, use_interval_ticks, fire_mode, params, fuse_ticks,
    // The touch overlay's buttons.
    fire, reload,
    // The actions.
    arena_fire, arena_aim, arena_bash, arena_reload, arena_fire_mode, arena_weapon_drop, arena_use,
    arena_quick_grenade,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn ask<T: FromGodot + Default>(of: &mut Obj, method: &StringName, args: &[Variant]) -> T {
    of.call(method, args).try_to_relaxed().unwrap_or_default()
}

/// `GSGameMapEditMode.is_active`: the map editor is open on the game's points or on other addons' objects.
fn map_editing(edit: &Obj) -> bool {
    use crate::game_frame::obj;
    static EDIT: crate::stock::Stock =
        crate::stock::Stock::new("gs_game_map_edit_mode.gd", &["is_active"]);
    if !EDIT.extends(edit) || EDIT.own(edit) != 0 {
        return ask(&mut edit.clone(), &"is_active".into(), &[]);
    }
    obj(edit, "editor").is_some()
        || (obj(edit, "shell").is_some() && obj(edit, "world_editor").is_none())
}

static TOUCH: crate::stock::Stock =
    crate::stock::Stock::new("fc_touch.gd", &["active", "is_held"]);

/// `FcTouch.active`: the touch overlay is up.
fn touch_active(touch: &Obj) -> bool {
    if !TOUCH.extends(touch) || TOUCH.own(touch) & 1 != 0 {
        return ask(&mut touch.clone(), &"active".into(), &[]);
    }
    crate::game_frame::obj(touch, "controls").is_some_and(|c| c.get("touch").booleanize())
}

/// `FcTouch.is_held`: a declared button held by a thumb, or Fire held by auto-fire.
fn touch_held(touch: &Obj, id: &StringName) -> bool {
    if !TOUCH.extends(touch) || TOUCH.own(touch) & 2 != 0 {
        return ask(&mut touch.clone(), &"is_held".into(), &[id.to_variant()]);
    }
    crate::game_frame::obj(touch, "controls")
        .is_some_and(|mut c| crate::gs_mobile::controls::held(&mut c, id))
}

/// Whether an action is held; false for one the `InputMap` does not have (a suite's client, built with no
/// presentation, has applied no table).
fn down(action: &StringName) -> bool {
    InputMap::singleton().has_action(action) && Input::singleton().is_action_pressed(action)
}

fn bit(buttons: i64, bit: i64, on: bool) -> i64 {
    if on { buttons | bit } else { buttons & !bit }
}

/// The weapon in slot `at` of an arsenal, or `None` when the slot is empty.
fn weapon_at(k: &Keys, arsenal: &Obj, at: i64) -> Option<Obj> {
    let slots: VarDictionary = read(arsenal, &k._slots);
    let slot = slots.get(at)?.try_to::<Obj>().ok()?;
    held(&slot, &k.def)
}

fn has_slot(k: &Keys, arsenal: &Obj, at: i64) -> bool {
    let slots: VarDictionary = read(arsenal, &k._slots);
    slots.get(at).is_some_and(|slot| !slot.is_nil())
}

fn uses_ammo(k: &Keys, def: &Obj) -> bool {
    !read::<StringName>(def, &k.ammo_type).is_empty() && read::<i64>(def, &k.cost_per_use) > 0
}

/// The arsenal has less in the weapon's pool than one use costs.
fn is_short(k: &Keys, arsenal: &Obj, def: &Obj) -> bool {
    let pools: VarDictionary =
        held::<Object>(arsenal, &k._ammo).map_or_else(VarDictionary::new, |a| read(&a, &k._pools));
    let left = pools
        .get(&read::<StringName>(def, &k.ammo_type))
        .and_then(|n| n.try_to_relaxed::<i64>().ok())
        .unwrap_or(0);
    left < read::<i64>(def, &k.cost_per_use)
}

/// Half the weapon's use interval at the arsenal's tick rate, at least a tick.
fn half_interval(k: &Keys, arsenal: &mut Obj, def: &Obj) -> i64 {
    let interval: i64 = read(def, &k.use_interval_ticks);
    (crate::gs_weapon::carry::ticks_for(arsenal, def, interval) >> 1).max(1)
}

/// The pin of the throwable in hand is out (`fc_grenade_cook.gd`).
fn pin_is_out(k: &Keys, arsenal: &Obj, thrown: i64) -> bool {
    if read::<i64>(arsenal, &k._charge_started) < 0 {
        return false;
    }
    let Some(def) = weapon_at(k, arsenal, read(arsenal, &k._current)) else {
        return false;
    };
    read::<i64>(&def, &k.slot) == thrown
        && read::<i64>(&def, &k.fire_mode) == CHARGE
        && read::<VarDictionary>(&def, &k.params).contains_key(&k.fuse_ticks)
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Step {
    #[default]
    Idle,
    Select,
    Throw,
    Back,
}

/// One quick throw: the throwable comes out, is thrown, and the weapon from before comes back. Held, it cooks. It asks
/// for slots and presses fire in the command, as a player would, so the server needs nothing new.
#[derive(Clone, Copy, Default)]
struct Quick {
    step: Step,
    /// The slot to ask for this tick (0 for none) and whether fire is down.
    slot: i64,
    attack: bool,
    /// The slot the throw returns to, and the "last weapon" from before it, so the last-weapon key is not left on the
    /// grenade.
    back: i64,
    keep_last: i64,
    ticks: i64,
    pinned: bool,
}

impl Quick {
    /// Ends the run and leaves the slot to be read.
    fn end(&mut self) {
        self.step = Step::Idle;
        self.attack = false;
    }

    fn cancel(&mut self) {
        self.slot = 0;
        self.keep_last = 0;
        self.end();
    }

    /// One tick: `key` is whether the key is still down.
    fn run(&mut self, k: &Keys, player: &mut Obj, thrown: i64, key: bool) {
        self.slot = 0;
        self.attack = false;
        let arsenal = held::<Object>(player, &k.arsenal);
        let (Some(mut arsenal), true) = (arsenal, crate::fc_tick::who::living(player)) else {
            self.cancel();
            return;
        };
        self.ticks += 1;
        if self.step == Step::Select {
            if read::<i64>(&arsenal, &k._current) == thrown
                && read::<i64>(&arsenal, &k._switch_done_tick) < 0
            {
                self.step = Step::Throw;
                self.ticks = 0;
            } else {
                self.slot = thrown;
            }
        }
        if self.step == Step::Throw {
            if pin_is_out(k, &arsenal, thrown) {
                self.pinned = true;
                self.attack = key;
            } else if self.pinned {
                self.step = Step::Back;
                self.ticks = 0;
            } else {
                // The charge starts on a press, so a press that came too soon is let go and made again.
                self.attack = self.ticks % 2 == 1;
            }
        }
        if self.step == Step::Back {
            let def = weapon_at(k, &arsenal, read(&arsenal, &k._current));
            if def.is_some_and(|def| self.ticks < half_interval(k, &mut arsenal, &def)) {
                return;
            }
            // Asked every tick until it is in hand: one request the server never took left the throwable out.
            if self.back <= 0
                || !has_slot(k, &arsenal, self.back)
                || read::<i64>(&arsenal, &k._current) == self.back
                || self.ticks > PATIENCE_TICKS
            {
                self.end();
            } else {
                self.slot = self.back;
            }
        } else if self.ticks > PATIENCE_TICKS && !self.pinned {
            // Never came up, or never pulled (a sprint that blocks fire): put the weapon from before back.
            self.slot = if self.back > 0 && has_slot(k, &arsenal, self.back) {
                self.back
            } else {
                0
            };
            self.end();
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcFireKeys {
    quick: Cell<Quick>,
    /// Ticks the throwable in hand has been spent.
    spent: Cell<i64>,
    /// Space is swallowed until a command arrives with it up.
    gated: Cell<bool>,
}

impl GSSimFcFireKeys {
    /// The slot to ask for this tick (0 for none) once a spent throwable's follow-through is over: `last`, or the first
    /// other slot carried. The arsenal only leaves an empty weapon on the next press of fire, so the view drew up one
    /// more grenade that was not there. A request, like a key press, asked again each wait while it is not answered.
    fn put_away(&self, k: &Keys, arsenal: &mut Obj, last: i64, thrown: i64) -> i64 {
        let now: i64 = read(arsenal, &k._current);
        let spent = (now == thrown)
            .then(|| weapon_at(k, arsenal, now))
            .flatten()
            .filter(|def| {
                uses_ammo(k, def)
                    && read::<i64>(def, &k.magazine) <= 0
                    && !read::<bool>(def, &k.infinite_reserve)
                    && is_short(k, arsenal, def)
            });
        let Some(def) = spent else {
            self.spent.set(0);
            return 0;
        };
        self.spent.set(self.spent.get() + 1);
        if self.spent.get() < half_interval(k, arsenal, &def) {
            return 0;
        }
        self.spent.set(0);
        if last != now && has_slot(k, arsenal, last) {
            return last;
        }
        let slots: VarDictionary = read(arsenal, &k._slots);
        slots
            .keys_array()
            .iter_shared()
            .filter_map(|s| s.try_to::<i64>().ok())
            .filter(|s| *s != now)
            .min()
            .unwrap_or(0)
    }

    /// Remembers the slot before the one in hand, for the last-weapon key, and answers the slot to ask for.
    fn note_slot(&self, k: &Keys, client: &mut Obj, player: Option<&mut Obj>, thrown: i64) -> i64 {
        let wanted: i64 = read(client, &k._wanted_slot);
        let Some(player) = player else {
            return wanted;
        };
        let Some(mut arsenal) = held::<Object>(player, &k.arsenal) else {
            return wanted;
        };
        let now: i64 = read(&arsenal, &k._current);
        let was: i64 = read(client, &k._held_slot);
        let mut last: i64 = read(client, &k._last_slot);
        if now != was {
            if was > 0 {
                last = was;
            }
            // A quick throw is not a switch of the player's, so the last weapon stays the one from before it.
            let mut quick = self.quick.get();
            if quick.keep_last > 0 && now == quick.back && last == thrown {
                last = quick.keep_last;
                quick.keep_last = 0;
                self.quick.set(quick);
            }
            write(client, &k._held_slot, now);
            write(client, &k._last_slot, last);
        }
        if wanted == 0 && crate::fc_tick::who::living(player) {
            return self.put_away(k, &mut arsenal, last, thrown);
        }
        wanted
    }

    fn fill(&self, k: &Keys, client: &mut Obj, command: &mut Obj, rules: &Rules) {
        let Some(mut fire) = held::<Object>(client, &k._fire) else {
            return;
        };
        let mut player = held::<Object>(client, &k.player);
        let touch = held::<Object>(client, &k._touch);
        let editing = held::<Object>(client, &k._map_edit)
            .is_some_and(|e| map_editing(&e));
        let driven = rules.driven;
        // With the touch overlay up Godot turns every touch into a left click too, which must not read as the Fire key.
        let firing = !editing
            && driven
            && ((down(&k.arena_fire)
                && !touch.as_ref().is_some_and(touch_active))
                || touch.as_ref().is_some_and(|t| touch_held(t, &k.fire)));
        let now = Time::singleton().get_ticks_msec() as f64 * 0.001;
        let right = driven
            && down(&k.arena_aim)
            && !held::<Object>(client, &k._aim_break)
                .is_some_and(|b| now < read::<f64>(&b, &k._until));
        let aims = rules.mouse_aims && !rules.props;
        let bash = (right && !aims) || (!rules.props && driven && down(&k.arena_bash));
        let flash: i64 = read(client, &k._flash_ticks);
        let using: i64 = read(client, &k._use_ticks);

        if let Some(player) = player.as_mut() {
            write(player, &k.aim_held, right && aims);
        }
        if let Some(mut sampler) = held::<Object>(client, &k._sampler) {
            let zoom = player
                .as_ref()
                .map_or(1.0, |p| read::<f64>(p, &k._aim_fov_scale));
            let stun = held::<Object>(client, &k._hurt_sway)
                .and_then(|sway| held::<Object>(&sway, &k.stun))
                .map_or(1.0, |stun| read::<f64>(&stun, &k.look));
            write(&mut sampler, &k.look_scale, zoom * stun);
        }
        // On the move command the motor slows an aimed player, the same in prediction and on the server.
        let moves: i64 = read(command, &k.buttons);
        write(
            command,
            &k.buttons,
            bit(moves, MOVE_AIM, right && aims && !rules.roaming),
        );

        let mut buttons: i64 = read(&fire, &k.buttons);
        buttons = bit(buttons, ATTACK, firing);
        buttons = bit(buttons, ALT, bash);
        buttons = bit(buttons, FLASHLIGHT, flash > 0);
        // For the server's No Scope medal; nothing simulated reads it.
        buttons = bit(buttons, AIM, right && aims);
        let reload = down(&k.arena_reload)
            || touch.as_ref().is_some_and(|t| touch_held(t, &k.reload));
        buttons = bit(buttons, RELOAD, driven && reload);
        buttons = bit(buttons, FIRE_MODE, driven && down(&k.arena_fire_mode));
        buttons = bit(buttons, DROP, driven && down(&k.arena_weapon_drop));
        buttons = bit(buttons, USE, driven && (down(&k.arena_use) || using > 0));
        write(client, &k._flash_ticks, (flash - 1).max(0));
        write(client, &k._use_ticks, (using - 1).max(0));

        let wanted = self.note_slot(k, client, player.as_mut(), rules.thrown);
        // The arsenal reads a slot over 0 as "switch to this" and 0 as "leave it alone", so this is a request that is
        // cleared once made rather than a mirror of the current slot.
        write(client, &k._wanted_slot, 0i64);
        let mut slot = if editing { 0 } else { wanted };

        let mut quick = self.quick.get();
        if let (true, Some(player)) = (quick.step != Step::Idle, player.as_mut()) {
            // A slot the player asks for themselves ends the quick throw, unless the pin is already out. Asking for
            // the throwable is not a change of mind.
            let pinned = || {
                held::<Object>(player, &k.arsenal).is_some_and(|a| pin_is_out(k, &a, rules.thrown))
            };
            if editing || (slot > 0 && slot != rules.thrown && !pinned()) {
                quick.cancel();
            } else {
                quick.run(
                    k,
                    player,
                    rules.thrown,
                    driven && down(&k.arena_quick_grenade),
                );
                buttons = bit(buttons, ATTACK, quick.attack);
                slot = quick.slot;
            }
            self.quick.set(quick);
        }
        write(&mut fire, &k.buttons, buttons);
        // The view's angles, and while aimed the offset of the reticle the view model drew.
        crate::shot_aim::measure_into(&mut fire, player, command, right && aims);
        write(&mut fire, &k.slot, slot);
    }

    fn swallow(&self, k: &Keys, command: &mut Obj, away: bool, on: bool) {
        if !on {
            self.gated.set(false);
            return;
        }
        if away {
            self.gated.set(true);
        }
        if !self.gated.get() {
            return;
        }
        let buttons: i64 = read(command, &k.buttons);
        if buttons & MOVE_JUMP != 0 {
            write(command, &k.buttons, buttons & !MOVE_JUMP);
        } else if !away {
            self.gated.set(false);
        }
    }
}

/// What the game's rules and the player's settings say about the keys this tick.
struct Rules {
    driven: bool,
    mouse_aims: bool,
    props: bool,
    roaming: bool,
    thrown: i64,
}

#[godot_api]
impl GSSimFcFireKeys {
    /// Space that closed a kill view, or was held through a death, must not become a jump on the respawn. While `away`
    /// (dead, or a kill view plays) the gate is armed; once the player is back it strips the jump from every command
    /// until one arrives without it. Off (`cl_respawn_jump_gate 0`), no command is touched.
    #[func]
    fn gate(&self, mut command: Obj, away: bool, on: bool) {
        crate::calls::hit("GSSimFcFireKeys.gate");
        KEYS.with(|k| self.swallow(k, &mut command, away, on));
    }

    /// The launch key's bit, and a roaming spectator's empty command: it flies a camera and does not walk the dead
    /// player about.
    #[func]
    pub(super) fn launch(&self, mut command: Obj, action: StringName, driven: bool, roaming: bool) {
        crate::calls::hit("GSSimFcFireKeys.launch");
        KEYS.with(|k| {
            if roaming {
                write(&mut command, &k.move_, Vector2::ZERO);
                write(&mut command, &k.buttons, 0i64);
                return;
            }
            let buttons: i64 = read(&command, &k.buttons);
            write(
                &mut command,
                &k.buttons,
                bit(buttons, MOVE_LAUNCH, driven && down(&action)),
            );
        });
    }

    /// The fire command of `client`, from the keyboard, the mouse and the touch overlay, and the aim on its movement
    /// command. `driven`: the pointer turns the view. `mouse_aims`: the Aim key aims down the sights instead of
    /// bashing. `props`: the mode gives the players a prop tool on the same keys. `thrown`: the throwables' slot.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn read(
        &self,
        mut client: Obj,
        mut command: Obj,
        driven: bool,
        mouse_aims: bool,
        props: bool,
        roaming: bool,
        thrown: i64,
    ) {
        crate::calls::hit("GSSimFcFireKeys.read");
        let rules = Rules {
            driven,
            mouse_aims,
            props,
            roaming,
            thrown,
        };
        KEYS.with(|k| self.fill(k, &mut client, &mut command, &rules));
    }

    /// The quick-grenade key went down. Nothing without a throwable to throw, or while one is already on its way.
    /// `last` is the slot held before, for a press with the grenade already in hand.
    #[func]
    pub(super) fn press(&self, arsenal: Option<Obj>, last: i64, thrown: i64) {
        crate::calls::hit("GSSimFcFireKeys.press");
        let Some(arsenal) = arsenal.filter(|_| self.quick.get().step == Step::Idle) else {
            return;
        };
        KEYS.with(|k| {
            let Some(def) = weapon_at(k, &arsenal, thrown) else {
                return;
            };
            if uses_ammo(k, &def)
                && !read::<bool>(&def, &k.infinite_reserve)
                && is_short(k, &arsenal, &def)
            {
                return;
            }
            let now: i64 = read(&arsenal, &k._current);
            let in_hand = now == thrown;
            self.quick.set(Quick {
                step: Step::Select,
                back: if in_hand { last } else { now },
                keep_last: if in_hand { 0 } else { last },
                ..Quick::default()
            });
        });
    }
}
