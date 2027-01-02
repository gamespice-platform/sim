//! What a server copies from a weapon carrier onto its replicated object every tick (GameSpice Weapon's
//! `GSWeaponNetSync.pull` and the weapon packs' own `pull`), and what a client takes from a snapshot (`push` and the
//! owner's corrections): one call per carrier. A property the target does not
//! declare is left out; only a fitted weapon asks its attachments for their code.

use crate::names::{alive, names, read, write};
use godot::prelude::*;

names!(Keys {
    // an arsenal and what it holds
    _slots,
    _current,
    _ammo,
    _pools,
    _reloading,
    _switch_done_tick,
    attachments,
    catalogue,
    // a slot and its weapon
    def,
    id,
    ammo_type,
    magazine,
    fire_mode_index,
    fitting,
    // a rig or a fire tracker
    arsenal,
    fire_seq,
    fire_kind,
    charge_shown,
    guarding,
    draw_shown,
    swing_style,
    seq,
    kind,
    // the replicated object
    net_slot,
    net_fitted,
    net_fire_mode,
    net_magazine,
    net_reserve,
    net_reloading,
    net_switching,
    net_fire_seq,
    net_fire_kind,
    net_charge,
    net_guard,
    net_draw,
    net_swing_style,
    net_pose,
    // a watcher's copy of somebody else's gun
    net_use_seq,
    net_use_style,
    net_blocking,
    blocking,
    draw,
    reloading,
    set_blocking,
    set_draw,
    set_reloading,
    loose,
    start_use,
    reload_heard,
    on_switching,
    on_reloading,
    on_held,
    on_fired,
    // snapshots in a row that disagreed with the owner's own fire mode
    fm_mismatch,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

// The widths `GSWeaponNetSync` and the packs' specs register.
const SLOT_MAX: i64 = (1 << 5) - 1;
const MAGAZINE_MAX: i64 = (1 << 9) - 1;
const RESERVE_MAX: i64 = (1 << 11) - 1;
const FITTED_BITS: i64 = 32;
const FIRE_MODE_MAX: i64 = (1 << 2) - 1;
const FIRE_SEQ_WRAP: i64 = 1 << 4;
const LEVEL_MAX: f64 = 15.0;
const SWING_STYLE_MAX: i64 = (1 << 3) - 1;

fn declares(target: &Gd<Object>, name: &StringName) -> bool {
    !target.get(name).is_nil()
}

/// A 0..1 share as the 4 bits it is sent in; a rig that has none reads as 0.
fn level(rig: &Gd<Object>, name: &StringName) -> i64 {
    let value = rig.get(name);
    let share = value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|whole| whole as f64))
        .unwrap_or(0.0);
    (share.clamp(0.0, 1.0) * LEVEL_MAX).round() as i64
}

fn object_at(of: &VarDictionary, key: i64) -> Option<Gd<Object>> {
    of.get(&key.to_variant())?
        .try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()
}

fn held_slot(arsenal: &Gd<Object>, k: &Keys) -> Option<Gd<Object>> {
    let slots: VarDictionary = read(arsenal, &k._slots);
    object_at(&slots, read(arsenal, &k._current))
}

/// The attachments, the held weapon as the catalogue has it and what is fitted on it as one number (0 when nothing is);
/// `None` when this weapon's fitting is not sent.
fn fitted(
    arsenal: &Gd<Object>,
    slot: &Gd<Object>,
    def: &Gd<Object>,
    k: &Keys,
) -> Option<(Gd<Object>, Variant, i64)> {
    let mut attachments = alive::<Object>(arsenal, &k.attachments)?;
    let base = super::inventory::definition(arsenal, &read(def, &k.id))?;
    if super::fitting::bits(&mut attachments, &base) > FITTED_BITS {
        return None;
    }
    let code = alive::<Object>(slot, &k.fitting).map_or(0, |mut fit| {
        super::fitting::encode(&mut attachments, &base, &mut fit)
    });
    Some((attachments, base.to_variant(), code))
}

pub(crate) fn fitting_code(arsenal: &Gd<Object>) -> Option<i64> {
    KEYS.with(|k| {
        let slot = held_slot(arsenal, k)?;
        let def = alive::<Object>(&slot, &k.def)?;
        fitted(arsenal, &slot, &def, k).map(|(_, _, code)| code)
    })
}

/// The modes the held weapon may fire in.
fn modes(arsenal: &Gd<Object>, slot: &Gd<Object>, k: &Keys) -> Array<i64> {
    let Some(def) = alive::<Object>(slot, &k.def) else {
        return Array::new();
    };
    super::turn::with(arsenal.clone(), |turn| turn.modes(&def))
}

/// The fire mode a snapshot gives the held weapon, when it is not the one it has.
fn new_mode(arsenal: &Gd<Object>, source: &Gd<Object>, slot: &Gd<Object>, k: &Keys) -> Option<i64> {
    let sent = source.get(&k.net_fire_mode).try_to::<i64>().ok()?;
    let has: i64 = read(slot, &k.fire_mode_index);
    if sent == has {
        return None;
    }
    let last = (modes(arsenal, slot, k).len() as i64 - 1).max(0);
    Some(sent.clamp(0, last)).filter(|mode| *mode != has)
}

/// [`new_mode`] while the snapshot holds the same slot as the arsenal.
fn mode_differs(source: &Gd<Object>, arsenal: &Gd<Object>, k: &Keys) -> Option<(Gd<Object>, i64)> {
    let sent: i64 = read(source, &k.net_slot);
    if sent > 0 && sent != read::<i64>(arsenal, &k._current) {
        return None;
    }
    let slot = held_slot(arsenal, k)?;
    let mode = new_mode(arsenal, source, &slot, k)?;
    Some((slot, mode))
}

fn pull_arsenal(arsenal: &Gd<Object>, target: &mut Gd<Object>, k: &Keys) {
    let current: i64 = read(arsenal, &k._current);
    write(target, &k.net_slot, current.clamp(0, SLOT_MAX));

    let slot = held_slot(arsenal, k);
    let def = slot.as_ref().and_then(|slot| alive::<Object>(slot, &k.def));

    if declares(target, &k.net_fitted) {
        let code = match (&slot, &def) {
            // An empty weapon has nothing to work out.
            (Some(slot), Some(def)) if alive::<Object>(slot, &k.fitting).is_some() => {
                fitted(arsenal, slot, def, k).map_or(0, |(_, _, code)| code)
            }
            _ => 0,
        };
        write(target, &k.net_fitted, code);
    }
    let count = |name: &StringName| slot.as_ref().map_or(0, |slot| read::<i64>(slot, name));
    if declares(target, &k.net_fire_mode) {
        let mode = count(&k.fire_mode_index).clamp(0, FIRE_MODE_MAX);
        write(target, &k.net_fire_mode, mode);
    }
    write(
        target,
        &k.net_magazine,
        count(&k.magazine).clamp(0, MAGAZINE_MAX),
    );

    let reserve = def
        .zip(alive::<Object>(arsenal, &k._ammo))
        .and_then(|(def, ammo)| read::<VarDictionary>(&ammo, &k._pools).get(&def.get(&k.ammo_type)))
        .and_then(|held| held.try_to_relaxed::<i64>().ok())
        .unwrap_or(0);
    write(target, &k.net_reserve, reserve.clamp(0, RESERVE_MAX));
}

fn pull_timers(arsenal: &Gd<Object>, target: &mut Gd<Object>, k: &Keys) {
    write(
        target,
        &k.net_reloading,
        read::<bool>(arsenal, &k._reloading),
    );
    let switching = read::<i64>(arsenal, &k._switch_done_tick) >= 0;
    write(target, &k.net_switching, switching);
}

/// Uses between two readings of the fire counter, its wrap allowed for.
fn uses(previous: i64, now: i64) -> i64 {
    (now - previous).rem_euclid(FIRE_SEQ_WRAP)
}

/// The kick a watched gun shows for a use of `kind` (the packs' `KIND_*` numbers).
fn recoil(kind: i64) -> Vector2 {
    match kind {
        2 => Vector2::new(1.2, 0.0),
        3 | 5 => Vector2::new(2.0, 0.0),
        4 => Vector2::new(0.05, 0.0),
        _ => Vector2::new(0.6, 0.1),
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponPull {}

#[godot_api]
impl GSSimWeaponPull {
    #[func]
    fn show_attachment(mut world: Gd<Object>, code: i64) {
        super::aw_view::stock_model_fitting(&mut world, code)
    }

    #[func]
    fn attachment_bits(mut catalogue: Gd<Object>, def: Gd<Object>) -> i64 {
        super::fitting::stock_bits(&mut catalogue, &def)
    }
    #[func]
    fn encode_attachment(
        mut catalogue: Gd<Object>,
        def: Gd<Object>,
        mut fitting: Gd<Object>,
    ) -> i64 {
        super::fitting::stock_encode(&mut catalogue, &def, &mut fitting)
    }
    #[func]
    fn decode_attachment(
        mut catalogue: Gd<Object>,
        def: Gd<Object>,
        code: i64,
    ) -> Option<Gd<Object>> {
        super::fitting::stock_decode(&mut catalogue, &def, code)
    }

    /// How many uses lie between two readings of the wrapping fire counter.
    #[func]
    fn uses_between(&self, previous: i64, now: i64) -> i64 {
        crate::calls::hit("GSSimWeaponPull.uses_between");
        uses(previous, now)
    }

    /// The weapon packs' `apply`: plays what a snapshot says happened on a watcher's copy of somebody's weapon,
    /// `world_model` when there is one, and answers `{"seq", "fired", "kind"}`. `voices_reload` marks the gun as the one
    /// that sounds its reload; a pack without held poses passes a `draw_max` of 0.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn watch(
        &self,
        source: Option<Gd<Object>>,
        world_model: Option<Gd<Object>>,
        previous_seq: i64,
        voices_reload: bool,
        charge_max: f64,
        draw_max: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimWeaponPull.watch");
        let (mut seq, mut fired, mut kind) = (previous_seq, 0, 0);
        if let Some(source) = source {
            KEYS.with(|k| {
                seq = read::<i64>(&source, &k.net_fire_seq);
                kind = read::<i64>(&source, &k.net_fire_kind);
                fired = uses(previous_seq, seq);
                let Some(mut model) = world_model else {
                    return;
                };
                if voices_reload {
                    write(&mut model, &k.reload_heard, true);
                }
                let switching = read::<bool>(&source, &k.net_switching);
                #[cfg(feature = "world_hold")]
                let stock_switch = !super::aw_view::world_owns(&model, super::aw_view::SWITCH);
                #[cfg(not(feature = "world_hold"))]
                let stock_switch = false;
                #[cfg(feature = "world_hold")]
                if super::zee::world(&model, 2) {
                    super::zee::switching(&mut model, switching);
                } else if stock_switch {
                    super::aw_view::switching(&mut model, switching)
                }
                if !stock_switch && !super::zee::world(&model, 2) {
                    model.call(&k.on_switching, &[switching.to_variant()]);
                }
                let reloading = read::<bool>(&source, &k.net_reloading);
                #[cfg(feature = "world_hold")]
                let stock_reload =
                    !super::aw_view::world_owns(&model, super::aw_view::WORLD_RELOAD);
                #[cfg(not(feature = "world_hold"))]
                let stock_reload = false;
                #[cfg(feature = "world_hold")]
                if super::zee::world(&model, 4) {
                    super::zee::reloading(&mut model, reloading);
                } else if stock_reload {
                    super::aw_view::reloading(&mut model, reloading)
                }
                if !stock_reload && !super::zee::world(&model, 4) {
                    model.call(&k.on_reloading, &[reloading.to_variant()]);
                }
                // Before on_fired, so the world model still knows the draw the shot released.
                if declares(&source, &k.net_charge) {
                    let charge = read::<i64>(&source, &k.net_charge) as f64 / charge_max;
                    super::aw_view::world_charge(&mut model, charge);
                }
                let guards = declares(&source, &k.net_guard);
                let draws = declares(&source, &k.net_draw);
                let swings = declares(&source, &k.net_swing_style);
                if draw_max > 0.0 && (guards || draws || swings) {
                    let swing = if swings {
                        read::<i64>(&source, &k.net_swing_style)
                    } else {
                        0
                    };
                    let draw = if draws {
                        read::<i64>(&source, &k.net_draw)
                    } else {
                        0
                    };
                    let guard = guards && read::<bool>(&source, &k.net_guard);
                    if super::zee::world(&model, 16) {
                        super::zee::held(&mut model, guard, draw as f64 / draw_max, swing);
                    } else {
                        model.call(
                            &k.on_held,
                            &[
                                guard.to_variant(),
                                (draw as f64 / draw_max).to_variant(),
                                swing.to_variant(),
                            ],
                        );
                    }
                }
                if declares(&source, &k.net_fitted) {
                    let fitted = read::<i64>(&source, &k.net_fitted);
                    super::aw_view::model_fitting(&mut model, fitted);
                }
                // One kick however many shots arrived in the snapshot: one per shot would put a burst's recoil into a
                // single frame.
                if fired > 0 {
                    match model.try_cast::<Node3D>() {
                        Ok(mut model) => {
                            super::world_shot::fired(&mut model, recoil(kind), kind, true);
                        }
                        Err(mut model) => {
                            let args = [recoil(kind).to_variant(), kind.to_variant()];
                            model.call(&k.on_fired, &args);
                        }
                    }
                }
            });
        }
        let mut answer = VarDictionary::new();
        answer.set("seq", seq);
        answer.set("fired", fired);
        answer.set("kind", kind);
        answer
    }

    /// gs-medieval's `ZzMedievalNet.Sender.pull`: the uses counted, their style and what `anim` holds up.
    #[func]
    fn medieval(
        &self,
        anim: Option<Gd<Object>>,
        target: Option<Gd<Object>>,
        seq: i64,
        style: i64,
        draw_max: f64,
    ) {
        crate::calls::hit("GSSimWeaponPull.medieval");
        let (Some(anim), Some(mut target)) = (anim, target) else {
            return;
        };
        KEYS.with(|k| {
            write(&mut target, &k.net_use_seq, seq);
            write(&mut target, &k.net_use_style, style);
            write(
                &mut target,
                &k.net_blocking,
                read::<bool>(&anim, &k.blocking),
            );
            let draw = read::<f64>(&anim, &k.draw).clamp(0.0, 1.0) * draw_max;
            write(&mut target, &k.net_draw, draw.round() as i64);
            write(
                &mut target,
                &k.net_reloading,
                read::<bool>(&anim, &k.reloading),
            );
        });
    }

    /// gs-medieval's `ZzMedievalNet.apply`: plays what a snapshot says on a watcher's `anim` and answers the counter
    /// seen. A burst of uses between snapshots plays once, with the last style; `loose` and `fire` are the styles that
    /// loose a shot.
    #[func]
    fn medieval_watch(
        &self,
        source: Option<Gd<Object>>,
        anim: Option<Gd<Object>>,
        previous_seq: i64,
        draw_max: f64,
        loose: i64,
        fire: i64,
    ) -> i64 {
        crate::calls::hit("GSSimWeaponPull.medieval_watch");
        let (Some(source), Some(mut anim)) = (source, anim) else {
            return previous_seq;
        };
        KEYS.with(|k| {
            let seq = read::<i64>(&source, &k.net_use_seq);
            let blocking = read::<bool>(&source, &k.net_blocking);
            #[cfg(feature = "world_hold")]
            if crate::zz_medieval::anim::controls::ANIM.extends(&anim) {
                use crate::zz_medieval::anim::controls;
                controls::block(&mut anim, blocking);
                let draw = read::<i64>(&source, &k.net_draw) as f64;
                controls::draw(&mut anim, draw.clamp(0., draw_max) / draw_max);
                controls::reload(&mut anim, read::<bool>(&source, &k.net_reloading), 0.);
                if uses(previous_seq, seq) > 0 {
                    let style = read::<i64>(&source, &k.net_use_style);
                    if style == loose || style == fire {
                        controls::loose(&mut anim);
                    } else {
                        controls::swing(&mut anim, style, 0.);
                    }
                }
                return seq;
            }
            anim.call(&k.set_blocking, &[blocking.to_variant()]);
            let draw = read::<i64>(&source, &k.net_draw) as f64;
            let draw = draw.clamp(0.0, draw_max) / draw_max;
            anim.call(&k.set_draw, &[draw.to_variant()]);
            let reloading = read::<bool>(&source, &k.net_reloading);
            if reloading != read::<bool>(&anim, &k.reloading) {
                anim.call(&k.set_reloading, &[reloading.to_variant()]);
            }
            if uses(previous_seq, seq) > 0 {
                let style = read::<i64>(&source, &k.net_use_style);
                if style == loose || style == fire {
                    anim.call(&k.loose, &[]);
                } else {
                    anim.call(&k.start_use, &[style.to_variant()]);
                }
            }
            seq
        })
    }

    /// `GSWeaponNetSync.pull`: the slot, the fitting, the fire mode and the counts.
    #[func]
    fn arsenal(&self, arsenal: Option<Gd<Object>>, target: Option<Gd<Object>>) {
        crate::calls::hit("GSSimWeaponPull.arsenal");
        let (Some(arsenal), Some(mut target)) = (arsenal, target) else {
            return;
        };
        KEYS.with(|k| pull_arsenal(&arsenal, &mut target, k));
    }

    /// A weapon rig's `pull`: its arsenal's state, its uses, its charge and what it holds up. A rig without an arsenal
    /// still sends its uses.
    #[func]
    pub(crate) fn rig(&self, rig: Option<Gd<Object>>, target: Option<Gd<Object>>) {
        crate::calls::hit("GSSimWeaponPull.rig");
        let (Some(rig), Some(mut target)) = (rig, target) else {
            return;
        };
        KEYS.with(|k| {
            let target = &mut target;
            let arsenal = alive::<Object>(&rig, &k.arsenal);
            if let Some(arsenal) = arsenal.filter(|a| declares(a, &k._switch_done_tick)) {
                pull_arsenal(&arsenal, target, k);
                pull_timers(&arsenal, target, k);
            }
            let uses = read::<i64>(&rig, &k.fire_seq) % FIRE_SEQ_WRAP;
            write(target, &k.net_fire_seq, uses);
            write(target, &k.net_fire_kind, read::<i64>(&rig, &k.fire_kind));
            write(target, &k.net_charge, level(&rig, &k.charge_shown));
            if declares(target, &k.net_guard) {
                write(target, &k.net_guard, read::<bool>(&rig, &k.guarding));
            }
            if declares(target, &k.net_draw) {
                write(target, &k.net_draw, level(&rig, &k.draw_shown));
            }
            if declares(target, &k.net_swing_style) {
                let style = read::<i64>(&rig, &k.swing_style).clamp(0, SWING_STYLE_MAX);
                write(target, &k.net_swing_style, style);
            }
        });
    }

    /// The same for a carrier without a rig: its arsenal, what its fire tracker counted and the pose it is in.
    #[func]
    fn tracked(
        &self,
        arsenal: Option<Gd<Object>>,
        tracker: Option<Gd<Object>>,
        target: Option<Gd<Object>>,
        pose: i64,
    ) {
        crate::calls::hit("GSSimWeaponPull.tracked");
        let (Some(arsenal), Some(mut target)) = (arsenal, target) else {
            return;
        };
        KEYS.with(|k| {
            let target = &mut target;
            pull_arsenal(&arsenal, target, k);
            pull_timers(&arsenal, target, k);
            write(target, &k.net_pose, pose);
            if let Some(tracker) = tracker {
                let uses = read::<i64>(&tracker, &k.seq) % FIRE_SEQ_WRAP;
                write(target, &k.net_fire_seq, uses);
                write(target, &k.net_fire_kind, read::<i64>(&tracker, &k.kind));
            }
        });
    }

    /// `GSWeaponNetSync.push`: a watcher's copy takes the slot, the fire mode and the fitting a snapshot names.
    #[func]
    fn push(&self, source: Option<Gd<Object>>, arsenal: Option<Gd<Object>>, with_fire_mode: bool) {
        crate::calls::hit("GSSimWeaponPull.push");
        let (Some(source), Some(mut arsenal)) = (source, arsenal) else {
            return;
        };
        KEYS.with(|k| {
            let sent: i64 = read(&source, &k.net_slot);
            if sent > 0 && sent != read::<i64>(&arsenal, &k._current) {
                let slots: VarDictionary = read(&arsenal, &k._slots);
                if slots.contains_key(&sent.to_variant()) {
                    super::turn::with(arsenal.clone(), |turn| turn.select(sent, 0));
                }
            }
            let Some(mut slot) = held_slot(&arsenal, k) else {
                return;
            };
            if with_fire_mode && let Some(mode) = new_mode(&arsenal, &source, &slot, k) {
                write(&mut slot, &k.fire_mode_index, mode);
            }
            let (Ok(code), Some(def)) = (
                source.get(&k.net_fitted).try_to::<i64>(),
                alive::<Object>(&slot, &k.def),
            ) else {
                return;
            };
            let Some((mut attachments, base, has)) = fitted(&arsenal, &slot, &def, k) else {
                return;
            };
            if code != has {
                if let Some(fit) = super::fitting::decode(&mut attachments, &base.to(), code) {
                    let current = read(&arsenal, &k._current);
                    super::fitting::apply(&mut arsenal, current, &fit);
                }
            }
        });
    }

    /// `GSWeaponNetSync.fire_mode_will_change`.
    #[func]
    fn mode_will_change(&self, source: Option<Gd<Object>>, arsenal: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimWeaponPull.mode_will_change");
        let (Some(source), Some(arsenal)) = (source, arsenal) else {
            return false;
        };
        KEYS.with(|k| mode_differs(&source, &arsenal, k).is_some())
    }

    /// `GSWeaponNetSync.correct_fire_mode`: the server's mode, once it disagreed for `grace` snapshots in a row.
    #[func]
    fn correct_mode(
        &self,
        source: Option<Gd<Object>>,
        arsenal: Option<Gd<Object>>,
        grace: i64,
    ) -> bool {
        crate::calls::hit("GSSimWeaponPull.correct_mode");
        let (Some(source), Some(mut arsenal)) = (source, arsenal) else {
            return false;
        };
        KEYS.with(|k| {
            let seen = if arsenal.has_meta(&k.fm_mismatch) {
                arsenal
                    .get_meta(&k.fm_mismatch)
                    .try_to_relaxed()
                    .unwrap_or(0)
            } else {
                0_i64
            };
            let Some((slot, mode)) = mode_differs(&source, &arsenal, k) else {
                if seen != 0 {
                    arsenal.set_meta(&k.fm_mismatch, &0_i64.to_variant());
                }
                return false;
            };
            arsenal.set_meta(&k.fm_mismatch, &(seen + 1).to_variant());
            if seen + 1 < grace {
                return false;
            }
            let Some(wanted) = modes(&arsenal, &slot, k).get(mode as usize) else {
                return false;
            };
            if !super::turn::with(arsenal.clone(), |turn| turn.set_mode(wanted)) {
                return false;
            }
            arsenal.set_meta(&k.fm_mismatch, &0_i64.to_variant());
            true
        })
    }

    /// `GSWeaponNetSync.correct_ammo`: the server's counts, onto the owner's predicted arsenal.
    #[func]
    fn correct_ammo(&self, source: Option<Gd<Object>>, arsenal: Option<Gd<Object>>) {
        crate::calls::hit("GSSimWeaponPull.correct_ammo");
        let (Some(source), Some(arsenal)) = (source, arsenal) else {
            return;
        };
        KEYS.with(|k| {
            let Some(mut slot) = held_slot(&arsenal, k) else {
                return;
            };
            write(
                &mut slot,
                &k.magazine,
                read::<i64>(&source, &k.net_magazine),
            );
            let pool: StringName = alive::<Object>(&slot, &k.def)
                .map(|def| read(&def, &k.ammo_type))
                .unwrap_or_default();
            if !pool.is_empty()
                && let Some(mut ammo) = alive::<Object>(&arsenal, &k._ammo)
            {
                let count: i64 = read(&source, &k.net_reserve);
                super::carry::set_pool(&mut ammo, &pool.to_variant(), count, false);
            }
        });
    }
}
