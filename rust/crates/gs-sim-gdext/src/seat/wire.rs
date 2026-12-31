//! `GSSimSeatWire`: the replicated half of every seated player. The server's commands go onto the controllers and
//! the world's answer goes onto the behaviours in one call each a tick; a client's snapshot goes the other way.
//!
//! The movement and the weapon fields are the same in every game and are code here (`GSFpsNetSync` and
//! `ZeeWeaponNet` are their scripts); what is a game's own is its tables (see `rows.rs`).

use super::rows::{Row, number, table, whole};
use crate::roster_tick::{field, packed, put, vec3};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_math::{clampf, wrapf};
use gs_sim_motor::net_pack::{self, Extra};
use gs_sim_motor::weapon_net::{self, FIRE_SEQ_WRAP, WeaponIn};
use std::cell::OnceCell;

type Obj = Gd<Object>;

const YAW: usize = 12;
const CROUCH: usize = 30;
const CROUCH_HELD: usize = 31;
/// Bits in `net_modifiers`.
const MODIFIERS: i32 = 48;
/// `GSFpsCommand.BUTTON_BITS`.
const BUTTONS: i64 = (1 << 8) - 1;
/// `GSWeaponNetSync.FITTED_BITS`.
const FITTED: i64 = 32;

/// Which of the optional fields a game's behaviours declare; asked of the first one seen.
struct Declared {
    timers: bool,
    stamina: bool,
    fire_mode: bool,
    fitted: bool,
}

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        struct Names { $($n: StringName),* }
        impl Default for Names {
            fn default() -> Self {
                Self { $($n: StringName::from(stringify!($n).trim_start_matches("r#"))),* }
            }
        }
    };
}

names! {
    // A behaviour.
    player, bridge, identity, last_move, last_state_tick, weapon_used, net_position, net_velocity,
    net_yaw, net_pitch, net_crouch, net_flags, net_modifiers, net_timers, net_warp, net_slot, net_magazine,
    net_reserve, net_fire_seq, net_fire_kind, net_reloading, net_switching, _seen_warp,
    _seen_fire_seq,
    // An identity and the net it is in.
    is_authoritative, owner_peer_id, is_predicted, net_id, net, interpolator, forget,
    // A controller, its state and a command.
    controller, state, tunables, pitch_min, pitch_max, style, filter_command, current_command, new, r#move, yaw,
    pitch, buttons, _f, modifiers, crouch_held, stamina, stamina_exhausted, stamina_delay_left, batch_dirty, mark_dirty,
    // A rig.
    weapons, arsenal, _current, _slots, _switch_done_tick, _reloading, _ammo, _pools, def, ammo_type, magazine,
    fire_mode_index, fire_seq, fire_kind, mirrored, mirror_slot, mirror_switching, mirror_fired, mirror_fire_kind,
    // A body.
    global_position,
    // What only some games replicate, and a gun's fitted parts.
    net_stamina, net_fire_mode, net_fitted, attachments, fitting, catalogue, get_def, id, code_bits, encode,
}

/// One table set, made once per bridge. Nothing here is written after `setup`, so a hook that comes back in finds it
/// free.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSeatWire {
    names: Names,
    pulls: Vec<Row>,
    server_pulls: Vec<Row>,
    adopts: Vec<Row>,
    commands: Vec<Row>,
    weapons: bool,
    declared: OnceCell<Declared>,
    /// `[property, value, method]`: the player's `method` when a snapshot moves `property` onto or off `value`.
    on_change: Option<(StringName, i64, StringName)>,
    /// `[rig, method]`: the player's `method` with the owner's own counts, on the end that has a `rig`.
    on_counts: Option<(StringName, StringName)>,
}

fn live(v: &Variant) -> Option<Obj> {
    v.try_to::<Obj>().ok().filter(|o| o.is_instance_valid())
}

fn has(obj: &Obj, name: &StringName) -> bool {
    obj.get_property_list().iter_shared().any(|row| {
        row.get("name")
            .is_some_and(|n| n.stringify() == GString::from(name))
    })
}

#[godot_api]
impl GSSimSeatWire {
    /// The game's tables: what a behaviour says of its player, what only the server says, what a client takes from
    /// a snapshot, and what a command puts on the player beside its movement. `weapons` for a game whose behaviours
    /// carry `ZeeWeaponNet.all_specs()`.
    #[func]
    fn setup(
        &mut self,
        pulls: AnyArray,
        server_pulls: AnyArray,
        adopts: AnyArray,
        commands: AnyArray,
        weapons: bool,
    ) {
        self.pulls = table(&pulls);
        self.server_pulls = table(&server_pulls);
        self.adopts = table(&adopts);
        self.commands = table(&commands);
        self.weapons = weapons;
    }

    /// The player methods a snapshot calls: `changed` when it moves `property` onto or off `value`; `counted` with
    /// the server's magazine, reserve, slot and whether it is busy with the gun, on a player that has a `rig`.
    #[func]
    fn call_back(
        &mut self,
        property: StringName,
        value: i64,
        changed: StringName,
        rig: StringName,
        counted: StringName,
    ) {
        self.on_change = Some((property, value, changed));
        self.on_counts = Some((rig, counted));
    }

    /// What each peer last sent, onto its player's controller. A seat without a peer is driven by the game itself.
    /// A mirrored use is announced on the game's bridge with the owning session prepended.
    #[func]
    fn weapon_used(&self, times: i64, kind: i64, mut bridge: Obj, session_id: i64) {
        bridge.emit_signal("weapon_used_by", &vslice![session_id, times, kind]);
    }

    #[func]
    pub(crate) fn commands(&self, behaviours: AnyDictionary) {
        crate::calls::hit("GSSimSeatWire.commands");
        for v in behaviours.values_shared() {
            let Some(net) = live(&v) else { continue };
            let Some(player) = self.player_of(&net) else {
                continue;
            };
            let peer = field::<Obj>(&net, &self.names.identity)
                .and_then(|i| field::<i64>(&i, &self.names.owner_peer_id));
            if peer.unwrap_or(0) <= 0 {
                continue;
            }
            self.command(&net, &player);
            for row in &self.commands {
                row.run(&net, &player);
            }
        }
    }

    /// Every player's state onto its behaviour, after the world has moved and before the snapshot.
    #[func]
    pub(crate) fn pull_all(&self, behaviours: AnyDictionary, timer_scale: f64) {
        crate::calls::hit("GSSimSeatWire.pull_all");
        for v in behaviours.values_shared() {
            if let Some(mut net) = live(&v) {
                self.say(&mut net, timer_scale);
            }
        }
    }

    /// One player's state onto its behaviour: a client's prediction, or a seat that has only just been filled.
    #[func]
    pub(crate) fn pull(&self, mut net: Obj, timer_scale: f64) {
        crate::calls::hit("GSSimSeatWire.pull");
        self.say(&mut net, timer_scale);
    }

    /// A snapshot landed on `net`. A predicted entity's node is not moved: the predictor reads it as what the
    /// client is showing. `carried` moves it all the same (a player riding something the snapshot places).
    #[func]
    pub(crate) fn applied(&self, mut net: Obj, tick: i64, timer_scale: f64, carried: bool) {
        crate::calls::hit("GSSimSeatWire.applied");
        let Some(mut player) = self.player_of(&net) else {
            return;
        };
        put(&mut net, &self.names.last_state_tick, tick);
        let identity = field::<Obj>(&net, &self.names.identity);
        let ours = identity
            .as_ref()
            .and_then(|i| field::<bool>(i, &self.names.is_authoritative))
            .unwrap_or(true);
        let predicted = identity
            .as_ref()
            .is_some_and(|i| i.clone().call(&self.names.is_predicted, &[]).booleanize());
        self.forget_the_path(&mut net, identity.as_ref(), ours || predicted);
        let Some(at) = self.push(&net, &player, timer_scale) else {
            return;
        };
        if !ours {
            let was = self.is_changed(&player);
            for row in &self.adopts {
                row.run(&net, &player);
            }
            if let Some((_, _, method)) = &self.on_change
                && was != self.is_changed(&player)
            {
                player.call(method, &[]);
            }
            if self.weapons {
                self.mirror(&mut net, &mut player);
            }
            self.tell_counts(&net, &mut player);
        }
        if !predicted || carried {
            put(&mut player, &self.names.global_position, at);
        }
    }

    /// The interpolator wrote `net` between two snapshots.
    #[func]
    pub(crate) fn interpolated(&self, net: Obj, timer_scale: f64) {
        crate::calls::hit("GSSimSeatWire.interpolated");
        let Some(mut player) = self.player_of(&net) else {
            return;
        };
        if let Some(at) = self.push(&net, &player, timer_scale) {
            put(&mut player, &self.names.global_position, at);
        }
    }

    /// The props (`bodies`, by net id) and toys where the physics left them. A freed behaviour leaves `bodies`; one
    /// out of the tree has nothing to say for the rest of the frame a stage is laid again in.
    #[func]
    pub(crate) fn pull_bodies(&self, mut bodies: AnyDictionary, toys: AnyArray) {
        crate::calls::hit("GSSimSeatWire.pull_bodies");
        let mut gone = Vec::new();
        for (key, v) in bodies.iter_shared() {
            match live(&v) {
                Some(mut net) => Self::say_body(&mut net),
                None => gone.push(key),
            }
        }
        for key in gone {
            bodies.remove(&key);
        }
        for v in toys.iter_shared() {
            if let Some(mut net) = live(&v) {
                Self::say_body(&mut net);
            }
        }
    }
}

impl GSSimSeatWire {
    fn declared(&self, net: &Obj) -> &Declared {
        self.declared.get_or_init(|| Declared {
            timers: has(net, &self.names.net_timers),
            stamina: has(net, &self.names.net_stamina),
            fire_mode: has(net, &self.names.net_fire_mode),
            fitted: has(net, &self.names.net_fitted),
        })
    }

    fn is_changed(&self, player: &Obj) -> bool {
        self.on_change
            .as_ref()
            .is_some_and(|(property, value, _)| whole(&player.get(property)) == *value)
    }

    fn tell_counts(&self, net: &Obj, player: &mut Obj) {
        let Some((rig, method)) = &self.on_counts else {
            return;
        };
        if live(&player.get(rig)).is_none() {
            return;
        }
        let n = &self.names;
        let busy = net.get(&n.net_reloading).booleanize() || net.get(&n.net_switching).booleanize();
        player.call(
            method,
            &[
                net.get(&n.net_magazine),
                net.get(&n.net_reserve),
                net.get(&n.net_slot),
                busy.to_variant(),
            ],
        );
    }

    fn player_of(&self, net: &Obj) -> Option<Obj> {
        live(&net.get(&self.names.player))
    }

    /// `controller.apply_command` of a copy of what was last sent: the motor compares one tick's command with the
    /// one before, so the same object may never stand for both.
    fn command(&self, net: &Obj, player: &Obj) {
        let n = &self.names;
        let (Some(mut controller), Some(sent)) = (
            field::<Obj>(player, &n.controller),
            field::<Obj>(net, &n.last_move),
        ) else {
            return;
        };
        let Some(mut command) = live(
            &sent
                .get_script()
                .map_or(Variant::nil(), |s| s.upcast::<Object>().call(&n.new, &[])),
        ) else {
            return;
        };
        let (low, high) = field::<Obj>(&controller, &n.tunables).map_or((-89.0, 89.0), |t| {
            (number(&t.get(&n.pitch_min)), number(&t.get(&n.pitch_max)))
        });
        let mut step = field::<Vector2>(&sent, &n.r#move).unwrap_or_default();
        if !(step.x.is_finite() && step.y.is_finite()) {
            step = Vector2::ZERO;
        }
        if step.length() > 1.0 {
            step /= step.length();
        }
        let yaw = number(&sent.get(&n.yaw));
        let pitch = number(&sent.get(&n.pitch));
        put(&mut command, &n.r#move, step);
        put(
            &mut command,
            &n.yaw,
            if yaw.is_finite() {
                wrapf(yaw, -180.0, 180.0)
            } else {
                0.0
            },
        );
        put(
            &mut command,
            &n.pitch,
            if pitch.is_finite() {
                clampf(pitch, low, high)
            } else {
                0.0
            },
        );
        put(
            &mut command,
            &n.buttons,
            whole(&sent.get(&n.buttons)) & BUTTONS,
        );
        // A game's own movement style may take buttons away; it is a script hook and only asked where there is one.
        if let Some(mut style) = field::<Obj>(&controller, &n.style) {
            style.call(&n.filter_command, &[command.to_variant()]);
        }
        put(&mut controller, &n.current_command, command);
    }

    fn say(&self, net: &mut Obj, timer_scale: f64) {
        let Some(player) = self.player_of(net) else {
            return;
        };
        let declared = self.declared(net);
        let n = &self.names;
        let Some(state) =
            field::<Obj>(&player, &n.controller).and_then(|c| field::<Obj>(&c, &n.state))
        else {
            return;
        };
        let Some(cols) = field::<PackedFloat64Array>(&state, &n._f) else {
            return;
        };
        let cols = cols.as_slice();
        let extra = Extra {
            crouch_held: state.get(&n.crouch_held).booleanize(),
            timer_scale,
            stamina: number(&state.get(&n.stamina)),
            stamina_exhausted: state.get(&n.stamina_exhausted).booleanize(),
            stamina_delay_left: number(&state.get(&n.stamina_delay_left)),
        };
        put(net, &n.net_position, vec3(cols, 0));
        put(net, &n.net_velocity, vec3(cols, 3));
        put(net, &n.net_yaw, cols[YAW]);
        put(net, &n.net_pitch, state.get(&n.pitch));
        put(net, &n.net_crouch, cols[CROUCH]);
        put(net, &n.net_flags, net_pack::pack_flags(cols, &extra));
        if declared.timers {
            put(net, &n.net_timers, net_pack::pack_timers(cols));
        }
        if declared.stamina {
            put(net, &n.net_stamina, net_pack::pack_stamina(&extra));
        }
        let held: Array<Vector2i> = field(&state, &n.modifiers).unwrap_or_default();
        let mask = held
            .iter_shared()
            .filter(|m| (0..MODIFIERS).contains(&m.x))
            .fold(0i64, |mask, m| mask | 1 << m.x);
        put(net, &n.net_modifiers, mask);

        for row in &self.pulls {
            row.run(&player, net);
        }
        // Only the server's counts: a client's own warps and ping differ from the snapshot, and copying them made
        // the prediction disagree with every snapshot (a replay storm).
        let ours = field::<Obj>(net, &n.identity)
            .and_then(|i| field::<bool>(&i, &n.is_authoritative))
            .unwrap_or(true);
        if ours {
            for row in &self.server_pulls {
                row.run(&player, net);
            }
        }
        if self.weapons
            && let Some(rig) = field::<Obj>(&player, &n.weapons)
        {
            self.say_weapons(net, &rig);
        }
    }

    fn say_weapons(&self, net: &mut Obj, rig: &Obj) {
        let n = &self.names;
        let Some(arsenal) = field::<Obj>(rig, &n.arsenal) else {
            return;
        };
        let current = whole(&arsenal.get(&n._current));
        let held = field::<AnyDictionary>(&arsenal, &n._slots)
            .and_then(|slots| slots.get(&current.to_variant()))
            .and_then(|v| live(&v));
        let reserve = held.as_ref().and_then(|slot| {
            let kind = field::<Obj>(slot, &n.def)?.get(&n.ammo_type);
            let ammo = field::<Obj>(&arsenal, &n._ammo)?;
            field::<AnyDictionary>(&ammo, &n._pools)?.get(&kind)
        });
        let out = weapon_net::pull(&WeaponIn {
            current_slot: current,
            has_slot: held.is_some(),
            fire_mode_index: held
                .as_ref()
                .map_or(0, |s| whole(&s.get(&n.fire_mode_index))),
            magazine: held.as_ref().map_or(0, |s| whole(&s.get(&n.magazine))),
            reserve: reserve.map_or(0, |v| whole(&v)),
            fire_seq: whole(&rig.get(&n.fire_seq)),
            fire_kind: whole(&rig.get(&n.fire_kind)),
            charge_shown: 0.0,
            windup: -1.0,
        });
        let declared = self.declared(net);
        if declared.fire_mode {
            put(net, &n.net_fire_mode, out[1]);
        }
        if declared.fitted {
            let code = held.as_ref().and_then(|slot| self.fitted(&arsenal, slot));
            put(net, &n.net_fitted, code.unwrap_or(0));
        }
        put(net, &n.net_slot, out[0]);
        put(net, &n.net_magazine, out[2]);
        put(net, &n.net_reserve, out[3]);
        put(net, &n.net_fire_seq, out[4]);
        put(net, &n.net_fire_kind, out[5]);
        put(
            net,
            &n.net_reloading,
            arsenal.get(&n._reloading).booleanize(),
        );
        put(
            net,
            &n.net_switching,
            whole(&arsenal.get(&n._switch_done_tick)) >= 0,
        );
    }

    /// The parts on the held gun as one number; `None` for a gun with none, or with more than the field carries.
    fn fitted(&self, arsenal: &Obj, slot: &Obj) -> Option<i64> {
        let n = &self.names;
        let mut parts = field::<Obj>(arsenal, &n.attachments)?;
        let mut fitting = field::<Obj>(slot, &n.fitting)?;
        let id = crate::gs_weapon::inventory::slot_id(slot);
        let gun = crate::gs_weapon::inventory::definition(arsenal, &id)?;
        if crate::gs_weapon::fitting::bits(&mut parts, &gun) > FITTED {
            return None;
        }
        Some(crate::gs_weapon::fitting::encode(
            &mut parts,
            &gun,
            &mut fitting,
        ))
    }

    /// The snapshot's movement into the controller's state: the rewind half of reconciliation. Gives the position.
    fn push(&self, net: &Obj, player: &Obj, timer_scale: f64) -> Option<Vector3> {
        let declared = self.declared(net);
        let n = &self.names;
        let mut state =
            field::<Obj>(player, &n.controller).and_then(|c| field::<Obj>(&c, &n.state))?;
        let mut cols = field::<PackedFloat64Array>(&state, &n._f)?.to_vec();
        let at = field::<Vector3>(net, &n.net_position)?;
        let speed = field::<Vector3>(net, &n.net_velocity)?;
        let held = net_pack::unpack(
            &mut cols,
            [at.x, at.y, at.z],
            [speed.x, speed.y, speed.z],
            number(&net.get(&n.net_yaw)),
            whole(&net.get(&n.net_flags)),
            None,
            timer_scale,
        );
        cols[CROUCH] = number(&net.get(&n.net_crouch));
        cols[CROUCH_HELD] = f64::from(u8::from(held));
        if declared.timers {
            net_pack::unpack_timers(&mut cols, whole(&net.get(&n.net_timers)));
        }
        put(&mut state, &n._f, packed(&cols));
        put(&mut state, &n.pitch, net.get(&n.net_pitch));
        if declared.stamina {
            let left = net_pack::unpack_stamina(whole(&net.get(&n.net_stamina)));
            put(&mut state, &n.stamina, left.left);
            put(&mut state, &n.stamina_exhausted, left.exhausted);
            put(&mut state, &n.stamina_delay_left, left.delay_left);
        }

        let mask = whole(&net.get(&n.net_modifiers));
        if let Some(mut list) = field::<Array<Vector2i>>(&state, &n.modifiers)
            && (mask != 0 || !list.is_empty())
        {
            list.clear();
            for index in (0..MODIFIERS).filter(|i| mask & 1 << i != 0) {
                list.push(Vector2i::new(index, -1));
            }
        }
        if !state.get(&n.batch_dirty).booleanize() {
            state.call(&n.mark_dirty, &[]);
        }
        Some(at)
    }

    /// A counted warp: the interpolator forgets where the entity was, or it is drawn crossing the map.
    fn forget_the_path(&self, net: &mut Obj, identity: Option<&Obj>, never: bool) {
        let n = &self.names;
        let warp = whole(&net.get(&n.net_warp));
        let seen = whole(&net.get(&n._seen_warp));
        if !never
            && seen >= 0
            && warp != seen
            && let Some(identity) = identity
            && let Some(mut interpolator) = field::<Obj>(net, &n.bridge)
                .and_then(|b| field::<Obj>(&b, &n.net))
                .and_then(|m| field::<Obj>(&m, &n.interpolator))
        {
            interpolator.call(&n.forget, &[identity.get(&n.net_id)]);
        }
        put(net, &n._seen_warp, warp);
    }

    /// `ZeeWeaponNet.apply`: another player's rig is mirrored, and the shots since the last snapshot are told.
    fn mirror(&self, net: &mut Obj, player: &mut Obj) {
        let n = &self.names;
        let seq = whole(&net.get(&n.net_fire_seq));
        let kind = whole(&net.get(&n.net_fire_kind));
        let fired = (seq - whole(&net.get(&n._seen_fire_seq))).rem_euclid(FIRE_SEQ_WRAP);
        put(net, &n._seen_fire_seq, seq);
        put(player, &n.mirrored, true);
        put(player, &n.mirror_slot, net.get(&n.net_slot));
        put(player, &n.mirror_switching, net.get(&n.net_switching));
        if fired > 0 {
            let so_far = whole(&player.get(&n.mirror_fired));
            put(player, &n.mirror_fired, so_far + fired);
            put(player, &n.mirror_fire_kind, kind);
            net.emit_signal(&n.weapon_used, &[fired.to_variant(), kind.to_variant()]);
        }
    }

    /// A body into its behaviour. One nothing is bound for reads itself.
    fn say_body(net: &mut Obj) {
        if !crate::body_mirror::pull_one(net) {
            net.call("pull", &[]);
        }
    }
}
