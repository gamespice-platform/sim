//! `GSSimOwnPull`: Fatal Contact's `FcPlayerNet.pull` for one player in one call: the movement fields with their
//! sub-quantum hold (`FcNetPullNative.pull`), the weapon fields (`FcNetPullWeapons`), the exact copy with
//! `GSFpsNetSync.push_exact` behind it, and `_pull_rest`. A predicting client runs it for its own player after every
//! simulated and replayed tick. The kernels are the ones the server's pull uses; an authority's own net is refused.

use crate::batch::GSSimMotorBatch;
use crate::net_pull_exact::{FLOATS, carry_hi, rounded};
use crate::net_rest::GSSimNetRest;
use crate::roster_tick::{field, is, put, vec3};
use crate::weapon_net::GSSimFpsWeaponNet;
use godot::global::is_same;
use godot::prelude::*;
use gs_sim_motor::net_pack::{Extra, Held, Wire, pull};
use gs_sim_motor::weapon_net::WeaponIn;
use std::collections::HashMap;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    player, controller, state, motor, identity, arsenal, weapons, windup, _carry, mask,
    _f, pitch, modifiers, stamina, stamina_exhausted, stamina_delay_left, batch_dirty, batch_sink, mark_dirty,
    batch_slot, batch_slot_owner, batch_slot_state, batch_slot_position, batch_slot_velocity,
    is_authoritative, predicted,
    net_position, net_velocity, net_yaw, net_pitch, net_crouch, net_flags, net_modifiers, net_timers2,
    current, current_slot, current_def, ammo, ammo_type, count, attachments, fitting, def, id,
    fire_mode_index, magazine, fire_seq, fire_kind, charge_shown, is_reloading, is_switching,
    net_slot, net_fitted, net_fire_mode, net_magazine, net_reserve, net_reloading, net_switching,
    net_fire_seq, net_fire_kind, net_charge, net_weapon,
    net_carry, net_carry_hi, hi, net_chute, chute_worn, net_invulnerable, invulnerable_view,
    _native_pull, _wire_for, _wire, _wire_built, _wire_config, _velocity_var, _config,
}

/// `GSFpsNetSync.MODIFIER_BITS`.
const MODIFIER_BITS: i32 = 48;
/// Nothing written: the script pulls.
const LEFT: i64 = 0;
const DONE: i64 = 1;
/// Everything written but `net_fitted`, which needs the attachment catalogue's own code.
const FITTED_LEFT: i64 = 2;

/// `GSFpsNetSync.pack_modifiers`.
fn modifier_mask(entries: impl Iterator<Item = i32>) -> i64 {
    entries
        .filter(|x| (0..MODIFIER_BITS).contains(x))
        .fold(0, |mask, x| mask | (1 << x))
}

/// One player's whole net pull.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimOwnPull {
    #[init(val = Names::new())]
    k: Names,
    rest: GSSimNetRest,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    #[init(val = Callable::invalid())]
    fitted: Callable,
    plain: HashMap<InstanceId, bool>,
    gates: Vec<Gate>,
    /// [method run]'s wire table and the list it was filled from.
    table: Option<Gd<GSSimFpsWeaponNet>>,
    ids: Option<Array<StringName>>,
    taken: i64,
}

/// A script's static switch and the value it has while [method GSSimOwnPull.run] may pull.
struct Gate {
    script: Gd<Object>,
    name: StringName,
    want: bool,
}

#[godot_api]
impl GSSimOwnPull {
    /// Pulls [param net]. [param weapons] holds the weapon wire table; [param wire] is
    /// `[max_speed, velocity_bits, yaw_bits, pitch_bits]` of the hold (zeros hold nothing); [param interest_aim]
    /// whether the identity has `interest_aim`. Returns 0 with nothing written where the script must pull, 1 when all
    /// is written, 2 when only `net_fitted` is left to the caller (the held weapon has a fitting).
    #[func]
    fn pull(
        &mut self,
        net: Gd<Object>,
        weapons: Gd<GSSimFpsWeaponNet>,
        wire: PackedFloat64Array,
        timer_scale: f64,
        interest_aim: bool,
    ) -> i64 {
        crate::calls::hit("GSSimOwnPull.pull");
        self.whole(net, &weapons, wire.as_slice(), timer_scale, interest_aim)
            .unwrap_or(LEFT)
    }

    /// What [method run] asks its game: [param is_plain], once per script, whether a net pulls as the stock one does;
    /// [param fitted], the number an arsenal's weapon slot's fitting has on the wire.
    #[func]
    fn setup(&mut self, is_plain: Callable, fitted: Callable) {
        crate::calls::hit("GSSimOwnPull.setup");
        self.is_plain = is_plain;
        self.fitted = fitted;
        self.plain.clear();
    }

    /// Has [method run] leave every net to the script while [param script]'s static [param name] is not [param want].
    #[func]
    fn gate(&mut self, script: Gd<Object>, name: StringName, want: bool) {
        crate::calls::hit("GSSimOwnPull.gate");
        self.gates.push(Gate { script, name, want });
    }

    /// Pulls all of [param net], `net_fitted` too, with the weapon wire table [param ids] and, where [param hold], the
    /// widths of its `_native_pull`. False with nothing written where the script must pull: an authority's net, one
    /// that overrides a part ([method setup]), a [method gate] shut, or a declaration only the script can hold.
    #[func]
    fn run(
        &mut self,
        net: Gd<Object>,
        ids: Array<StringName>,
        hold: bool,
        timer_scale: f64,
    ) -> bool {
        crate::calls::hit("GSSimOwnPull.run");
        let done = self.dispatch(net, ids, hold, timer_scale).is_some();
        self.taken += i64::from(done);
        done
    }

    /// How many pulls [method run] has made.
    #[func]
    fn taken(&self) -> i64 {
        crate::calls::hit("GSSimOwnPull.taken");
        self.taken
    }
}

/// What the held weapon says, read before anything is written.
struct Hand {
    codes: [i64; 8],
    fitted: bool,
    reloading: bool,
    switching: bool,
}

impl GSSimOwnPull {
    fn dispatch(
        &mut self,
        mut net: Gd<Object>,
        ids: Array<StringName>,
        hold: bool,
        timer_scale: f64,
    ) -> Option<()> {
        let identity: Gd<Object> = field(&net, &self.k.identity)?;
        if field(&identity, &self.k.is_authoritative)? {
            return None;
        }
        let open = |g: &Gate| field::<bool>(&g.script, &g.name) == Some(g.want);
        if !self.gates.iter().all(open) || !self.stock(&net) {
            return None;
        }
        let wire = if hold {
            self.wire(&net)?
        } else {
            PackedFloat64Array::from([0.0; 4])
        };
        let table = self.table(ids);
        let done = self.whole(net.clone(), &table, wire.as_slice(), timer_scale, false)?;
        if done == FITTED_LEFT {
            // Asked after the rest is written: the code depends on the arsenal alone.
            let rig: Gd<Object> =
                field(&field::<Gd<Object>>(&net, &self.k.player)?, &self.k.weapons)?;
            let mut arsenal: Gd<Object> = field(&rig, &self.k.arsenal)?;
            let slot = arsenal.call(&self.k.current, &[]);
            let code = self.fitted.call(&[arsenal.to_variant(), slot]);
            net.set(&self.k.net_fitted, &code);
        }
        Some(())
    }

    /// The hold widths of [param net]'s declaration; its script builds them once per declaration.
    fn wire(&self, net: &Gd<Object>) -> Option<PackedFloat64Array> {
        let k = &self.k;
        let mut own: Gd<Object> = field(net, &k._native_pull)?;
        let config = field::<Gd<Object>>(net, &k._velocity_var)
            .and_then(|v| v.get(&k._config).object_id_unchecked());
        if field(&own, &k._wire_built) == Some(true)
            && own.get(&k._wire_config).object_id_unchecked() == config
        {
            return field(&own, &k._wire);
        }
        own.call(&k._wire_for, &[net.to_variant()]).try_to().ok()
    }

    fn stock(&mut self, net: &Gd<Object>) -> bool {
        let Some(script) = net.get_script() else {
            return false;
        };
        let ask = &self.is_plain;
        *self.plain.entry(script.instance_id()).or_insert_with(|| {
            ask.is_valid() && ask.call(&[net.to_variant()]).try_to().unwrap_or(false)
        })
    }

    /// The wire table, filled again when [param ids] is another list than the last.
    fn table(&mut self, ids: Array<StringName>) -> Gd<GSSimFpsWeaponNet> {
        let table = self.table.get_or_insert_with(GSSimFpsWeaponNet::new_gd);
        let kept = self.ids.as_ref();
        if !kept.is_some_and(|k| is_same(&k.to_variant(), &ids.to_variant())) {
            table.bind_mut().set_wire_ids(ids.clone());
            self.ids = Some(ids);
        }
        table.clone()
    }

    fn whole(
        &mut self,
        mut net: Gd<Object>,
        weapons: &Gd<GSSimFpsWeaponNet>,
        wire: &[f64],
        timer_scale: f64,
        interest_aim: bool,
    ) -> Option<i64> {
        let k = &self.k;
        let &[speed, velocity_bits, yaw_bits, pitch_bits] = wire else {
            return None;
        };
        let player: Gd<Object> = field(&net, &k.player)?;
        let controller: Gd<Object> = field(&player, &k.controller)?;
        let mut state: Gd<Object> = field(&controller, &k.state)?;
        let motor: Gd<Object> = field(&controller, &k.motor)?;
        let f: PackedFloat64Array = field(&state, &k._f)?;
        let c = f.as_slice();
        if c.len() < gs_sim_motor::cols::STRIDE {
            return None;
        }
        let pitch: f64 = field(&state, &k.pitch)?;
        let extra = Extra {
            crouch_held: *c.get(31)? != 0.0,
            timer_scale,
            stamina: field(&state, &k.stamina)?,
            stamina_exhausted: field(&state, &k.stamina_exhausted)?,
            stamina_delay_left: field(&state, &k.stamina_delay_left)?,
        };
        let stamina = [
            extra.stamina as f32,
            if extra.stamina_exhausted { 1.0 } else { 0.0 },
            extra.stamina_delay_left as f32,
        ];
        let (exact, after) = rounded(c, stamina)?;
        let modifiers: Array<Vector2i> = field(&state, &k.modifiers)?;
        let velocity: Vector3 = field(&net, &k.net_velocity)?;
        let held = Held {
            velocity: [velocity.x, velocity.y, velocity.z],
            yaw: field(&net, &k.net_yaw)?,
            pitch: field(&net, &k.net_pitch)?,
        };
        let widths = Wire {
            speed,
            velocity_bits: velocity_bits as i64,
            yaw_bits: yaw_bits as i64,
            pitch_bits: pitch_bits as i64,
        };
        let hand = self.hand(&player, weapons)?;
        let mut carry: Gd<Object> = field(&net, &k._carry)?;

        let identity: Option<Gd<Object>> = field(&net, &k.identity);
        let flag = |name: &StringName| {
            identity
                .as_ref()
                .and_then(|i| field::<bool>(i, name))
                .unwrap_or(false)
        };
        if flag(&k.is_authoritative) {
            return None;
        }
        let goes_on = flag(&k.predicted);

        let codes = pull(c, &extra, pitch, &held, &widths);
        let hold = codes[4];
        put(&mut net, &k.net_position, vec3(c, 0));
        if hold & 1 == 0 {
            put(&mut net, &k.net_velocity, vec3(c, 3));
        }
        if hold & 2 == 0 {
            put(&mut net, &k.net_yaw, c[12]);
        }
        if hold & 4 == 0 {
            put(&mut net, &k.net_pitch, pitch);
        }
        put(&mut net, &k.net_crouch, c[30]);
        put(&mut net, &k.net_flags, codes[0]);
        let mask = modifier_mask(modifiers.iter_shared().map(|e| e.x));
        put(&mut net, &k.net_modifiers, mask);
        put(&mut net, &k.net_timers2, codes[2]);

        let [slot, mode, magazine, reserve, seq, kind, charge, weapon] = hand.codes;
        for (name, value) in [
            (&k.net_slot, slot),
            (&k.net_fire_mode, mode),
            (&k.net_magazine, magazine),
            (&k.net_reserve, reserve),
            (&k.net_fire_seq, seq),
            (&k.net_fire_kind, kind),
            (&k.net_charge, charge),
            (&k.net_weapon, weapon),
        ] {
            put(&mut net, name, value);
        }
        if !hand.fitted {
            put(&mut net, &k.net_fitted, 0_i64);
        }
        put(&mut net, &k.net_reloading, hand.reloading);
        put(&mut net, &k.net_switching, hand.switching);

        let mut timed = [0.0_f32; FLOATS + 2];
        timed[..FLOATS].copy_from_slice(&exact);
        if goes_on {
            go_on(k, &mut state, motor, c, &after);
            put(&mut state, &k.stamina, f64::from(stamina[0]));
            put(&mut state, &k.stamina_delay_left, f64::from(stamina[2]));
        }
        let bits = carry.call(&k.mask, &[player.get(&k.arsenal)]);
        net.set(&k.net_carry, &bits);
        carry_hi(&mut net, &carry, &k.net_carry_hi, &k.hi);
        net.set(&k.net_chute, &player.get(&k.chute_worn));
        net.set(&k.net_invulnerable, &player.get(&k.invulnerable_view));
        self.rest.pull_fresh(&mut net, timed, interest_aim)?;
        Some(if hand.fitted { FITTED_LEFT } else { DONE })
    }

    /// The weapon half's inputs through the shared kernel; None without a rig that has an arsenal.
    fn hand(&self, player: &Gd<Object>, weapons: &Gd<GSSimFpsWeaponNet>) -> Option<Hand> {
        let k = &self.k;
        let rig: Gd<Object> = field(player, &k.weapons)?;
        let mut a: Gd<Object> = field(&rig, &k.arsenal)?;
        let slot: Option<Gd<Object>> = a.call(&k.current, &[]).try_to().ok();
        let id = field::<Gd<Object>>(player, &k.arsenal)
            .and_then(|mut own| own.call(&k.current_def, &[]).try_to::<Gd<Object>>().ok())
            .map_or(Some(StringName::default()), |def| field(&def, &k.id))?;
        let mut held = WeaponIn {
            current_slot: a.call(&k.current_slot, &[]).try_to().ok()?,
            has_slot: slot.is_some(),
            fire_mode_index: 0,
            magazine: 0,
            reserve: 0,
            fire_seq: field(&rig, &k.fire_seq)?,
            fire_kind: field(&rig, &k.fire_kind)?,
            charge_shown: field(&rig, &k.charge_shown)?,
            windup: field(player, &k.windup)?,
        };
        let mut fitted = false;
        if let Some(slot) = slot {
            held.fire_mode_index = field(&slot, &k.fire_mode_index)?;
            held.magazine = field(&slot, &k.magazine)?;
            let def: Gd<Object> = field(&slot, &k.def)?;
            let mut ammo: Gd<Object> = a.call(&k.ammo, &[]).try_to().ok()?;
            held.reserve = ammo
                .call(&k.count, &[def.get(&k.ammo_type)])
                .try_to()
                .ok()?;
            fitted = field::<Gd<Object>>(&a, &k.attachments).is_some()
                && field::<Gd<Object>>(&slot, &k.fitting).is_some();
        }
        Some(Hand {
            codes: weapons.bind().codes(&held, &id),
            fitted,
            reloading: a.call(&k.is_reloading, &[]).try_to().ok()?,
            switching: a.call(&k.is_switching, &[]).try_to().ok()?,
        })
    }
}

/// Leaves the state's columns as the copy has them (`GSFpsNetSync.push_exact`). Where the motor's resident row is this
/// state's and current it is written too and stays current; otherwise the state is marked changed, as its setters do.
fn go_on(k: &Names, state: &mut Gd<Object>, mut motor: Gd<Object>, before: &[f64], after: &[f64]) {
    if before == after {
        return;
    }
    put(state, &k._f, PackedFloat64Array::from(after));
    if field(state, &k.batch_dirty).unwrap_or(true) {
        return;
    }
    if rewritten(k, state, &motor, after) {
        put(&mut motor, &k.batch_slot_position, vec3(after, 0));
        put(&mut motor, &k.batch_slot_velocity, vec3(after, 3));
    } else {
        state.call(&k.mark_dirty, &[]);
    }
}

fn rewritten(k: &Names, state: &Gd<Object>, motor: &Gd<Object>, after: &[f64]) -> bool {
    let Some(mut rows) = field::<Gd<GSSimMotorBatch>>(motor, &k.batch_slot_owner) else {
        return false;
    };
    let at: i64 = field(motor, &k.batch_slot).unwrap_or(-1);
    if !state.get(&k.batch_sink).is_nil() {
        return false;
    }
    let ours = is(&motor.get(&k.batch_slot_state), state.instance_id());
    let current = rows.bind().is_current(at);
    ours && current && rows.bind_mut().rewrite(at, after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_outside_the_mask_are_left_out() {
        assert_eq!(modifier_mask([].into_iter()), 0);
        assert_eq!(modifier_mask([0, 3, 3, -1, 48].into_iter()), 0b1001);
        assert_eq!(modifier_mask([47].into_iter()), 1 << 47);
    }
}
