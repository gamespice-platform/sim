//! `GSSimFcNetApply`: Fatal Contact's `FcPlayerNet._net_state_applied`, a received snapshot copied onto the player it is
//! about, in one call. One object per net: it remembers what the last snapshot left. The script is called on an event only:
//! a change of weapon, carry, fitting or fire mode, a death, a respawn, the first snapshot.

use crate::fitting_code::{self, FittingNames};
use crate::gs_weapon::carry;
use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, VarDictionary};
use godot::prelude::*;
use gs_sim_motor::cols::STRIDE;
use gs_sim_motor::net_pack::{EXACT_FLOATS, unpack, unpack_exact};

type Obj = Gd<Object>;

/// `GSFpsNetSync.MODIFIER_BITS`.
const MODIFIER_BITS: i32 = 48;
/// `FcPlayerNet.GROUP_*`, as masks.
const FPS: i64 = 1;
const COMBAT: i64 = 1 << 1;
const WEAPONS: i64 = 1 << 2;
const MISC: i64 = 1 << 3;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    player, identity, controller, state, health, hitboxes, arsenal, last_state_tick, predicted, is_authoritative,
    _changed_groups, _no_state_mirror, _state_bind_queued, _was_dead, _bind_state_mirror, first_state_applied,
    _f, position, pitch, crouch_fraction, crouch_held, stamina, stamina_exhausted, stamina_delay_left, modifiers,
    batch_dirty, global_position, enabled, disabled, armour, alive, note_respawn, make_dead,
    net_position, net_velocity, net_yaw, net_pitch, net_crouch, net_flags, net_modifiers, net_timers2, net_exact,
    net_health, net_armour, net_alive,
    net_slot, net_fire_mode, net_fitted, net_magazine, net_reserve, net_weapon, net_carry, net_carry_hi,
    net_fire_seq, net_fire_kind, net_switching, net_charge, net_reloading,
    _current, _slots, _ammo, _revision_box, attachments, fitting, fire_mode_index, magazine, def, ammo_type,
    empty_hand, fm_mismatch,
    mirrored, mirror_weapon, mirror_fire_seq, mirror_fire_kind, mirror_switching, mirror_charge, windup,
    mirror_reloading, mirror_fitted, mirror_mode_click,
    net_blind, blinded, net_challenge, challenge, net_challenge_value, challenge_value, net_app_points_on,
    app_points_on, net_app_points, app_points, net_chute, chute_worn, net_beacon, beacon, net_flashlight,
    flashlight, net_protected, protected_view, net_invulnerable, invulnerable_view,
}

/// What a push of a remote arsenal read and wrote: the snapshot's slot, mode and fitting code, and the held slot, its
/// mode and its fitting by identity.
#[derive(PartialEq, Clone, Copy)]
struct Pushed {
    held: InstanceId,
    slot: i64,
    mode: i64,
    fitted: i64,
    index: i64,
    fitting: Option<InstanceId>,
}

/// The received snapshots of one player.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcNetApply {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = FittingNames::new())]
    fittings: FittingNames,
    #[init(val = Callable::invalid())]
    push: Callable,
    #[init(val = Callable::invalid())]
    mode_changes: Callable,
    #[init(val = Callable::invalid())]
    correct_mode: Callable,
    #[init(val = Callable::invalid())]
    apply_carry: Callable,
    #[init(val = 1.0)]
    charge_max: f64,
    /// `None` after a push that could not land (a slot the arsenal lacks): that one is always pushed again.
    pushed: Option<Pushed>,
    /// `FcContent.apply_carry_memo`'s memory: arsenal id, revision and the two words.
    memo: VarArray,
    /// The slot the server last said the owner holds.
    slot_was: i64,
}

fn copy(from: &Obj, a: &StringName, to: &mut Obj, b: &StringName) {
    to.set(b, &from.get(a));
}

fn int(of: &Obj, name: &StringName) -> i64 {
    field(of, name).unwrap_or(0)
}

fn truth(of: &Obj, name: &StringName) -> bool {
    field(of, name).unwrap_or(false)
}

#[godot_api]
impl GSSimFcNetApply {
    /// [param push], [param mode_changes] and [param correct_mode] are `GSWeaponNetSync.push`, `fire_mode_will_change`
    /// and `correct_fire_mode`; [param apply_carry] is `FcContent.apply_carry_memo`; [param charge_max] is the wire's
    /// full charge.
    #[func]
    fn setup(
        &mut self,
        push: Callable,
        mode_changes: Callable,
        correct_mode: Callable,
        apply_carry: Callable,
        charge_max: f64,
    ) {
        crate::calls::hit("GSSimFcNetApply.setup");
        self.push = push;
        self.mode_changes = mode_changes;
        self.correct_mode = correct_mode;
        self.apply_carry = apply_carry;
        self.charge_max = charge_max;
    }

    /// Copies [param net]'s received fields onto its player. [param by_group]: only the groups the snapshot changed, for
    /// a remote player after its first. [param mirror]: ask for the state mirror when only movement changed. [param ids]:
    /// the wire's weapon table. Answers 1 when a group was skipped, else 0.
    #[func]
    pub(crate) fn run(
        &mut self,
        net: Gd<Object>,
        tick: i64,
        by_group: bool,
        mirror: bool,
        ids: Array<StringName>,
        timer_scale: f64,
    ) -> i64 {
        crate::calls::hit("GSSimFcNetApply.run");
        self.apply(net, tick, by_group, mirror, &ids, timer_scale)
            .unwrap_or(0)
    }

    /// The weapon half of [method run] alone.
    #[func]
    fn weapons(&mut self, net: Gd<Object>, ids: Array<StringName>) {
        crate::calls::hit("GSSimFcNetApply.weapons");
        if let Some(mut player) = field::<Obj>(&net, &self.k.player) {
            let _ = self.weapon_group(&net, &mut player, &ids);
        }
    }
}

impl GSSimFcNetApply {
    fn apply(
        &mut self,
        mut net: Obj,
        tick: i64,
        by_group: bool,
        mirror: bool,
        ids: &Array<StringName>,
        timer_scale: f64,
    ) -> Option<i64> {
        let k = &self.k;
        let mut player: Obj = field(&net, &k.player)?;
        let first = int(&net, &k.last_state_tick) < 0;
        put(&mut net, &k.last_state_tick, tick);
        let identity: Option<Obj> = field(&net, &k.identity);
        // The predicted player and a rewind take every group.
        let predicted = identity.as_ref().is_some_and(|i| truth(i, &k.predicted));
        let authority = identity
            .as_ref()
            .is_some_and(|i| truth(i, &k.is_authoritative));
        let mut health: Obj = field(&player, &k.health)?;
        let mut state: Obj = field(&field::<Obj>(&player, &k.controller)?, &k.state)?;
        let mut groups = -1;
        let mut skipped = 0;
        if by_group && !first && identity.is_some() && !predicted {
            groups = field(&net, &k._changed_groups).unwrap_or(-1);
            if groups != -1 && groups & (FPS | COMBAT | WEAPONS) != FPS | COMBAT | WEAPONS {
                skipped = 1;
            }
            let waits = [&k._no_state_mirror, &k._state_bind_queued, &k._was_dead];
            if groups == FPS
                && mirror
                && !waits.iter().any(|w| truth(&net, w))
                && truth(&health, &k.alive)
            {
                // Deferred: the batch that is calling this takes the binding once it is done.
                put(&mut net, &k._state_bind_queued, true);
                net.call_deferred(&k._bind_state_mirror, &[]);
            }
        }

        if groups & FPS != 0 {
            // The fine slide and wall-run timers go to the owner alone; anybody else holds a 0, which would read "not
            // sliding, not on a wall" and undo the flags. Negative is "not sent", here and in the state mirror.
            if identity.is_some() && !predicted && !authority {
                put(&mut net, &k.net_timers2, -1_i64);
            }
            self.movement(&net, &mut state, timer_scale)?;
        }
        let k = &self.k;
        if groups & COMBAT != 0 {
            for (from, to) in [(&k.net_health, &k.health), (&k.net_armour, &k.armour)] {
                put(&mut health, to, number(&net, from));
            }
            copy(&net, &k.net_alive, &mut health, &k.alive);
        }
        if groups & WEAPONS != 0 && !authority {
            self.weapon_group(&net, &mut player, ids)?;
        }
        let k = &self.k;
        if groups & MISC != 0 {
            for (from, to) in [
                (&k.net_blind, &k.blinded),
                (&k.net_challenge_value, &k.challenge_value),
                (&k.net_app_points_on, &k.app_points_on),
                (&k.net_app_points, &k.app_points),
                (&k.net_chute, &k.chute_worn),
                (&k.net_beacon, &k.beacon),
                (&k.net_flashlight, &k.flashlight),
                (&k.net_protected, &k.protected_view),
                (&k.net_invulnerable, &k.invulnerable_view),
            ] {
                copy(&net, from, &mut player, to);
            }
            put(&mut player, &k.challenge, int(&net, &k.net_challenge) - 1);
        }

        // Never on the predicted player: reconcile reads the shown node first to measure its correction, and would then
        // measure the whole replay distance.
        if !predicted {
            copy(&state, &k.position, &mut player, &k.global_position);
        }
        if first {
            net.emit_signal(&k.first_state_applied, &[]);
        }

        let alive = truth(&health, &k.alive);
        if !predicted {
            // Alive again: the drawn body is delayed and has not reached the spawn yet.
            if !alive {
                put(&mut net, &k._was_dead, true);
            } else if truth(&net, &k._was_dead) {
                put(&mut net, &k._was_dead, false);
                player.call(&k.note_respawn, &[net.get(&k.net_position)]);
            }
        }
        let mut hitboxes: Obj = field(&player, &k.hitboxes)?;
        let solid = truth(&hitboxes, &k.enabled);
        if !alive && solid {
            // A client must not draw hits on a corpse the server has removed.
            player.call(&k.make_dead, &[]);
        } else if alive && !solid {
            put(&mut hitboxes, &k.enabled, true);
            put(&mut field::<Obj>(&player, &k.arsenal)?, &k.disabled, false);
        }
        Some(skipped)
    }

    /// `GSFpsNetSync.push` for this net: the quantised fields, the owner's exact copy over them, pitch, crouch and the
    /// modifier list.
    fn movement(&self, net: &Obj, state: &mut Obj, timer_scale: f64) -> Option<()> {
        let k = &self.k;
        let position: Vector3 = field(net, &k.net_position)?;
        let velocity: Vector3 = field(net, &k.net_velocity)?;
        let exact: PackedFloat32Array = field(net, &k.net_exact)?;
        let mut cols: PackedFloat64Array = field(state, &k._f)?;
        if cols.len() < STRIDE {
            return None;
        }
        let slice = cols.as_mut_slice();
        let held = unpack(
            slice,
            [position.x, position.y, position.z],
            [velocity.x, velocity.y, velocity.z],
            number(net, &k.net_yaw),
            int(net, &k.net_flags),
            Some(int(net, &k.net_timers2)).filter(|&code| code >= 0),
            timer_scale,
        );
        let copied = unpack_exact(slice, exact.as_slice());
        put(state, &k._f, cols);
        if copied {
            let e = exact.as_slice();
            put(state, &k.crouch_fraction, f64::from(e[6]));
            put(state, &k.stamina, f64::from(e[11]));
            put(state, &k.stamina_exhausted, e[12] > 0.5);
            put(state, &k.stamina_delay_left, f64::from(e[13]));
        }
        if !truth(state, &k.batch_dirty) {
            #[cfg(feature = "motor")]
            crate::map_warp::stale(state);
            #[cfg(not(feature = "motor"))]
            state.call("mark_dirty", &[]);
        }
        put(state, &k.crouch_held, held);
        copy(net, &k.net_pitch, state, &k.pitch);
        if exact.len() != EXACT_FLOATS {
            copy(net, &k.net_crouch, state, &k.crouch_fraction);
        }
        let mask = int(net, &k.net_modifiers);
        let list = state.get(&k.modifiers);
        if mask != 0 || !list.try_to::<AnyArray>().ok()?.is_empty() {
            list.call("clear", &[]);
            for index in (0..MODIFIER_BITS).filter(|i| mask & (1 << i) != 0) {
                list.call("append", &[Vector2i::new(index, -1).to_variant()]);
            }
        }
        Some(())
    }

    /// The owner's arsenal is made to carry what the server says and its counts corrected before the predictor replays on
    /// top; anybody else's is drawn from the mirror fields, not simulated.
    fn weapon_group(&mut self, net: &Obj, player: &mut Obj, ids: &Array<StringName>) -> Option<()> {
        let identity: Option<Obj> = field(net, &self.k.identity);
        let owned = identity.is_some_and(|i| truth(&i, &self.k.predicted));
        let arsenal: Obj = field(player, &self.k.arsenal)?;
        if owned {
            self.own_weapon(net, arsenal)?;
            put(player, &self.k.mirrored, false);
            return Some(());
        }
        let clicks = self.remote_weapon(net, &arsenal)?;
        let k = &self.k;
        put(player, &k.mirrored, true);
        let code = int(net, &k.net_weapon);
        let weapon = usize::try_from(code - 1)
            .ok()
            .and_then(|at| ids.get(at))
            .unwrap_or_default();
        let raw = int(net, &k.net_charge);
        let charge = raw as f64 / self.charge_max;
        let knife = raw > 0 && weapon == "knife";
        put(player, &k.mirror_weapon, weapon);
        for (from, to) in [
            (&k.net_fire_seq, &k.mirror_fire_seq),
            (&k.net_fire_kind, &k.mirror_fire_kind),
            (&k.net_switching, &k.mirror_switching),
            (&k.net_reloading, &k.mirror_reloading),
            (&k.net_fitted, &k.mirror_fitted),
        ] {
            copy(net, from, player, to);
        }
        put(player, &k.mirror_charge, charge);
        put(player, &k.windup, if knife { charge } else { -1.0 });
        if clicks {
            player.call(&k.mirror_mode_click, &[]);
        }
        Some(())
    }

    fn own_weapon(&mut self, net: &Obj, mut arsenal: Obj) -> Option<()> {
        let slot = int(net, &self.k.net_slot);
        let changed = self.carry(net, &arsenal);
        let k = &self.k;

        // The server emptied the hand (a thrower waits for the catch bare-handed), where the carry's take alone would draw
        // the next weapon. Only as it happens, so a draw the owner predicts from an empty hand stands.
        let was = std::mem::replace(&mut self.slot_was, slot);
        if slot == 0
            && (changed || was > 0)
            && int(&arsenal, &k._current) != 0
            && arsenal.has_method(&k.empty_hand)
        {
            arsenal.call(&k.empty_hand, &[]);
        }

        let slots: VarDictionary = field(&arsenal, &k._slots)?;
        let current = int(&arsenal, &k._current);
        let selects = slot > 0 && slot != current && slots.contains_key(slot);
        let refits = || {
            let Some(held) = in_hand(&slots, current) else {
                return false;
            };
            if field::<Obj>(&arsenal, &k.attachments).is_none() {
                return false;
            }
            let code = match field::<Obj>(&held, &k.fitting) {
                Some(_) => fitting_code::code(&self.fittings, &arsenal, &held),
                None => Some(0),
            };
            code != Some(int(net, &k.net_fitted))
        };
        if selects || refits() {
            self.push
                .call(&[net.to_variant(), arsenal.to_variant(), false.to_variant()]);
        }

        // The counts are the slot the server held; over a predicted switch that is the other gun.
        let current = int(&arsenal, &k._current);
        let slots: VarDictionary = field(&arsenal, &k._slots)?;
        let Some(mut held) = in_hand(&slots, current) else {
            return Some(());
        };
        if slot == current {
            copy(net, &k.net_magazine, &mut held, &k.magazine);
            let kind = field::<Obj>(&held, &k.def)?.get(&k.ammo_type);
            if !kind.try_to_relaxed::<StringName>().ok()?.is_empty() {
                let mut pools: Obj = field(&arsenal, &k._ammo)?;
                let reserve = int(net, &k.net_reserve);
                if carry::pool_count(&mut pools, &kind) != reserve {
                    carry::set_pool(&mut pools, &kind, reserve, false);
                }
            }
        }
        let agrees = (slot > 0 && slot != current)
            || int(net, &k.net_fire_mode) == int(&held, &k.fire_mode_index);
        if !agrees {
            self.correct_mode
                .call(&[net.to_variant(), arsenal.to_variant()]);
        } else if arsenal.has_meta(&k.fm_mismatch) {
            arsenal.remove_meta(&k.fm_mismatch);
        }
        Some(())
    }

    /// `FcContent.apply_carry_memo`, asked only when the arsenal, its revision or a word is not the remembered one.
    /// Whether anything was given or taken.
    fn carry(&self, net: &Obj, arsenal: &Obj) -> bool {
        let k = &self.k;
        let (mask, high) = (net.get(&k.net_carry), net.get(&k.net_carry_hi));
        let revision = field::<VarArray>(arsenal, &k._revision_box).and_then(|r| r.get(0));
        if let Some(revision) = revision {
            let now = [
                arsenal.instance_id().to_i64().to_variant(),
                revision,
                mask.clone(),
                high.clone(),
            ];
            if self.memo.len() == now.len() && self.memo.iter_shared().eq(now) {
                return false;
            }
        }
        let args = [arsenal.to_variant(), mask, self.memo.to_variant(), high];
        self.apply_carry
            .call(&args)
            .try_to_relaxed::<i64>()
            .unwrap_or(0)
            > 0
    }

    /// Adopts the server's slot, mode and fitting on a remote copy, unless they are what the last push left. Whether the
    /// selector clicks.
    fn remote_weapon(&mut self, net: &Obj, arsenal: &Obj) -> Option<bool> {
        let k = &self.k;
        let slot = int(net, &k.net_slot);
        let slots: VarDictionary = field(arsenal, &k._slots)?;
        // Holds nothing and is not told to hold a slot it has: every remote player where a client gives them no guns.
        let bare = in_hand(&slots, int(arsenal, &k._current)).is_none();
        if bare && (slot <= 0 || !slots.contains_key(slot)) {
            return Some(false);
        }
        if self.pushed.is_some() && self.pushed == self.seen(net, arsenal) {
            return Some(false);
        }
        let (source, target) = (net.to_variant(), arsenal.to_variant());
        let clicks = self
            .mode_changes
            .call(&[source.clone(), target.clone()])
            .try_to_relaxed()
            .unwrap_or(false);
        self.push.call(&[source, target, true.to_variant()]);
        self.pushed = self.seen(net, arsenal);
        Some(clicks)
    }

    /// `None` when the hand is empty or is not the server's slot.
    fn seen(&self, net: &Obj, arsenal: &Obj) -> Option<Pushed> {
        let k = &self.k;
        let current = int(arsenal, &k._current);
        let held = in_hand(&field(arsenal, &k._slots)?, current)?;
        let slot = int(net, &k.net_slot);
        (slot <= 0 || slot == current).then(|| Pushed {
            held: held.instance_id(),
            slot,
            mode: int(net, &k.net_fire_mode),
            fitted: int(net, &k.net_fitted),
            index: int(&held, &k.fire_mode_index),
            fitting: field::<Obj>(&held, &k.fitting).map(|f| f.instance_id()),
        })
    }
}

fn in_hand(slots: &VarDictionary, current: i64) -> Option<Obj> {
    slots.get(current)?.try_to().ok()
}

/// A script number, whole or not.
fn number(of: &Obj, name: &StringName) -> f64 {
    let v = of.get(name);
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .unwrap_or(0.0)
}
