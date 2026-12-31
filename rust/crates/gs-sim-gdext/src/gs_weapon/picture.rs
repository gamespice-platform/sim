//! `GSSimRigPicture`: what a weapon rig's view and world models are told each tick, and the sounds that follow a tick
//! (a shell going in, the minigun's barrels). One per rig. A model is called only when its numbers changed, and once in
//! a while at rest, so a model that lost its state by itself is put right.
//!
//! Every method takes `&self`: the rig's own scripts call back in here while a tick is told.

use super::arsenal::read_any;
use super::aw_view;
use super::rig::{AW, SERVER, entry};
use super::turn::{self, CHARGE, Hand, Turn};
use crate::any_dict::array;
use crate::names::{held, names, read, write};
use godot::prelude::*;
use gs_sim_weapon::show::Show;
use gs_sim_weapon::spin::{Spin, State};
use std::cell::Cell;

/// `AwWeaponPack.TICK_RATE`, which the barrel recordings are timed at.
const SPIN_DT: f64 = 1.0 / 64.0;
/// `AwWeaponIds.MINIGUN` and `TAG_THROWN`.
const MINIGUN: &str = "minigun";
const THROWN: &str = "thrown";

names!(Keys {
    // the rig
    arsenal,
    role,
    _replaying,
    _view,
    _world,
    _fx,
    _shown,
    _trigger_down,
    _fx_origin_known,
    charge_shown,
    _switch_started,
    _switch_ticks,
    _switch_deploying,
    _reload_started,
    _reload_ticks,
    _charge_started,
    // the models
    rig_told,
    _seq_ran,
    set_spent,
    on_deploy,
    on_reload,
    on_charge,
    on_switching,
    on_reloading,
    play_reload_shell,
    spin_up,
    spin_loop,
    spin_down,
    // the arsenal
    lane_row,
    _revision_box,
    _switch_done_tick,
    _reloading,
    attachments,
    loaded_ammo,
    fitting,
    magazine,
    id,
    tags,
    fire_mode,
    reload_per_round,
    ammo_type,
    cost_per_use,
    infinite_reserve,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// What the view model was told last.
#[derive(Clone, Copy, Default, PartialEq)]
struct View {
    spent: bool,
    deploy: [f64; 2],
    reload: [f64; 2],
    rounds: i64,
    charge: [f64; 2],
}

/// What the world model was told last.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct World {
    spent: bool,
    switching: bool,
    reloading: bool,
}

/// What was told last, and to which models.
#[derive(Clone, Copy, Default, PartialEq)]
struct Told {
    models: [Option<InstanceId>; 2],
    /// The slot, the arsenal's revision (a fitting is changed in place), the fitting and the attachment rules.
    fitted: Option<(i64, i64, [Option<InstanceId>; 2])>,
    view: Option<View>,
    world: Option<World>,
}

/// One rig's picture.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRigPicture {
    show: Cell<Show>,
    told: Cell<Told>,
    spin: Cell<Spin>,
    /// The magazine at the last tick of a round-by-round reload.
    rounds: Cell<Option<i64>>,
}

#[godot_api]
impl GSSimRigPicture {
    /// The presentation tick of `rig` (an `AwWeaponRig` or a `ZeeWeaponRig`); nothing on a server or in a replay.
    #[func]
    fn tell(&self, rig: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimRigPicture.tell");
        let arsenal = KEYS.with(|k| {
            let drawn = read::<i64>(&rig, &k.role) != SERVER && !read::<bool>(&rig, &k._replaying);
            if drawn {
                held::<Object>(&rig, &k.arsenal)
            } else {
                None
            }
        });
        if let Some(arsenal) = arsenal {
            self.show(&rig, &arsenal, AW.extends(&rig), tick);
        }
    }

    /// The next tick tells the models everything.
    #[func]
    fn forget(&self) {
        crate::calls::hit("GSSimRigPicture.forget");
        let mut show = self.show.get();
        show.forget();
        self.show.set(show);
        self.told.set(Told::default());
    }

    /// How far the gun is up: 1 in hand, falling through a holster and rising through a deploy.
    #[func]
    fn deploy_fraction(&self, rig: Gd<Object>, tick: i64) -> f64 {
        crate::calls::hit("GSSimRigPicture.deploy_fraction");
        KEYS.with(|k| deploy(&rig, tick, k)[0])
    }

    /// How far through its reload the gun is; 0 when none runs.
    #[func]
    fn reload_fraction(&self, rig: Gd<Object>, tick: i64) -> f64 {
        crate::calls::hit("GSSimRigPicture.reload_fraction");
        KEYS.with(|k| held::<Object>(&rig, &k.arsenal).map_or(0.0, |a| reload(&rig, &a, tick, k)))
    }

    /// One tick of `dt` seconds of the minigun's barrels: the part whose sound starts now, or an empty name.
    #[func]
    fn spin_step(&self, want: bool, dt: f64) -> StringName {
        crate::calls::hit("GSSimRigPicture.spin_step");
        KEYS.with(|k| self.turn_barrels(want, dt, k).cloned().unwrap_or_default())
    }

    #[func]
    fn spin_active(&self) -> bool {
        crate::calls::hit("GSSimRigPicture.spin_active");
        self.spin.get().active()
    }

    /// The barrels stop dead, with no wind-down. True when they were turning.
    #[func]
    pub(super) fn spin_stop(&self) -> bool {
        crate::calls::hit("GSSimRigPicture.spin_stop");
        let mut spin = self.spin.get();
        let was = spin.stop();
        self.spin.set(spin);
        was
    }
}

impl GSSimRigPicture {
    pub(super) fn show(&self, rig: &Gd<Object>, arsenal: &Gd<Object>, aw: bool, tick: i64) {
        KEYS.with(|k| {
            turn::with(arsenal.clone(), |t| {
                self.present(rig.clone(), arsenal, t, aw, tick, k)
            })
        });
    }

    fn present(
        &self,
        mut rig: Gd<Object>,
        arsenal: &Gd<Object>,
        t: &Turn,
        aw: bool,
        tick: i64,
        k: &Keys,
    ) {
        let mut view = held::<Object>(&rig, &k._view);
        if self.rests(&rig, arsenal, view.as_ref(), aw, k) {
            return;
        }
        let hand = t.hand();
        let def = hand.as_ref().map(|h| &h.def);
        let id = def
            .map(|d| read::<StringName>(d, &k.id))
            .unwrap_or_default();
        if id != read::<StringName>(&rig, &k._shown) {
            self.told.set(Told::default());
            if aw {
                aw_view::weapon_shown(&mut rig, id.clone(), def.cloned());
            } else {
                super::zee::shown(&mut rig, id.clone(), def.cloned());
            }
            view = held::<Object>(&rig, &k._view);
        }
        let mut world = held::<Object>(&rig, &k._world);

        let models = [
            view.as_ref().map(Gd::instance_id),
            world.as_ref().map(Gd::instance_id),
        ];
        let known = view
            .as_ref()
            .is_none_or(|v| !aw || read::<bool>(v, &k.rig_told));
        let mut told = self.told.get();
        if models != told.models || !known || self.show.get().resting() {
            told = Told {
                models,
                ..Told::default()
            };
        }

        let fitting = hand
            .as_ref()
            .and_then(|h| held::<Object>(&h.slot, &k.fitting));
        let rules = held::<Object>(arsenal, &k.attachments);
        let fitted = Some((
            t.current(),
            revision(arsenal, k),
            [
                fitting.map(|f| f.instance_id()),
                rules.map(|r| r.instance_id()),
            ],
        ));
        if fitted != told.fitted {
            if aw {
                aw_view::show_fitting(&mut rig, arsenal);
            } else {
                super::zee::show_fit(&mut rig, arsenal);
            }
        }
        if !read::<bool>(&rig, &k._fx_origin_known) {
            write(&mut rig, &k._fx_origin_known, true);
        }

        let switching = read::<i64>(arsenal, &k._switch_done_tick) >= 0;
        let reloading = read::<bool>(arsenal, &k._reloading);
        let mut fx = held::<Object>(&rig, &k._fx);
        self.shell(&mut rig, fx.as_mut(), hand.as_ref(), reloading, aw, k);
        if aw && let Some(fx) = fx.as_mut() {
            let held_gun = id == MINIGUN;
            let want = held_gun
                && !switching
                && !reloading
                && read::<bool>(&rig, &k._trigger_down)
                && entry(arsenal, &k.loaded_ammo, &id.to_variant())
                    .is_some_and(|pool| t.reserve(&pool.try_to_relaxed().unwrap_or_default()) > 0);
            self.barrels(&mut rig, fx, held_gun && !switching, want, k);
        }

        let spent = aw && read::<i64>(&rig, &k.role) == 0 && def.is_some_and(|d| spent(d, t, k));
        let now = World {
            spent,
            switching,
            reloading,
        };
        let mut shown = None;
        if let Some(view) = view.as_mut() {
            let [charge, strain] = def.map_or([0.0; 2], |d| charge(&rig, d, t, tick, k));
            write(&mut rig, &k.charge_shown, charge);
            let per_tick = read::<i64>(&rig, &k._reload_ticks).max(1);
            #[allow(clippy::cast_precision_loss)] // tick counts
            let next = View {
                spent,
                deploy: deploy(&rig, tick, k),
                reload: [reload(&rig, arsenal, tick, k), 1.0 / per_tick as f64],
                rounds: hand.as_ref().map_or(-1, |h| read(&h.slot, &k.magazine)),
                charge: [charge, strain],
            };
            // The other pack's view ends its reload sequence in here, some ticks after the reload itself.
            let running = !aw && read::<bool>(view, &k._seq_ran);
            tell_view(view, &next, told.view.as_ref(), running, aw, k);
            shown = Some(next);
        }
        if let Some(world) = world.as_mut() {
            tell_world(world, now, told.world, aw, k);
        }
        if aw
            && !known
            && let Some(view) = view.as_mut()
        {
            write(view, &k.rig_told, true);
        }
        self.told.set(Told {
            models,
            fitted,
            view: shown,
            world: Some(now),
        });
    }

    /// Whether the models hold all there is to tell.
    fn rests(
        &self,
        rig: &Gd<Object>,
        arsenal: &Gd<Object>,
        view: Option<&Gd<Object>>,
        aw: bool,
        k: &Keys,
    ) -> bool {
        let unsettled = view.is_some_and(|v| {
            if aw {
                !read::<bool>(v, &k.rig_told)
            } else {
                read::<bool>(v, &k._seq_ran)
            }
        });
        let busy = unsettled
            || self.spin.get().active()
            || read::<i64>(rig, &k._switch_started) >= 0
            || read::<i64>(rig, &k._charge_started) >= 0;
        let row = read::<PackedInt64Array>(arsenal, &k.lane_row);
        let mut show = self.show.get();
        let quiet = show.quiet(
            row.as_slice(),
            revision(arsenal, k),
            read(rig, &k._trigger_down),
            busy,
        );
        self.show.set(show);
        quiet
    }

    /// One shell sound for every tick a round-by-round reload added a round.
    fn shell(
        &self,
        rig: &mut Gd<Object>,
        fx: Option<&mut Gd<Object>>,
        hand: Option<&Hand>,
        reloading: bool,
        aw: bool,
        k: &Keys,
    ) {
        let Some(hand) = hand.filter(|h| read::<bool>(&h.def, &k.reload_per_round)) else {
            self.rounds.set(None);
            return;
        };
        let now = read::<i64>(&hand.slot, &k.magazine);
        // The last round lands on the tick the reload ends, so compare before asking whether one runs.
        if self.rounds.get().is_some_and(|was| now > was)
            && let Some(fx) = fx
        {
            let at = if aw {
                aw_view::listen(rig)
            } else {
                super::zee::listen(rig)
            };
            if aw {
                if let Ok(mut node) = fx.clone().try_cast::<Node3D>() {
                    super::sounds::play(
                        &mut node,
                        &hand.def.get(&k.id).to(),
                        at.to(),
                        super::sounds::Handling::Shell,
                    );
                } else {
                    fx.call(&k.play_reload_shell, &[at, hand.def.get(&k.id)]);
                }
            } else {
                if let Ok(mut node) = fx.clone().try_cast::<Node3D>()
                    && super::zee::audio::stock(fx, 32)
                {
                    super::zee::audio::play(
                        &mut node,
                        &hand.def.get(&k.id).to(),
                        at.to(),
                        super::sounds::Handling::Shell,
                    );
                } else {
                    fx.call(&k.play_reload_shell, &[at]);
                }
            }
        }
        self.rounds.set(reloading.then_some(now));
    }

    /// The minigun's barrels: silence the moment it is not `ready` in hand, a wind-down only after a release.
    fn barrels(
        &self,
        rig: &mut Gd<Object>,
        fx: &mut Gd<Object>,
        ready: bool,
        want: bool,
        k: &Keys,
    ) {
        if !ready && self.spin.get().active() {
            aw_view::stop_spin(rig);
            return;
        }
        if let Some(part) = self.turn_barrels(want, SPIN_DT, k) {
            let at = aw_view::listen(rig);
            super::sounds::spin(fx, part, at.to());
        }
    }

    fn turn_barrels<'a>(&self, want: bool, dt: f64, k: &'a Keys) -> Option<&'a StringName> {
        let mut spin = self.spin.get();
        let part = spin.step(want, dt);
        self.spin.set(spin);
        match part? {
            State::Up => Some(&k.spin_up),
            State::Loop => Some(&k.spin_loop),
            State::Down => Some(&k.spin_down),
            State::Idle => None,
        }
    }
}

fn revision(arsenal: &Gd<Object>, k: &Keys) -> i64 {
    array(read_any(arsenal, &k._revision_box))
        .at(0)
        .try_to_relaxed()
        .unwrap_or(0)
}

fn tell_view(
    view: &mut Gd<Object>,
    now: &View,
    was: Option<&View>,
    running: bool,
    aw: bool,
    k: &Keys,
) {
    if aw && was.is_none_or(|w| w.spent != now.spent) {
        if aw_view::view_owns(view, aw_view::SPENT) {
            view.call(&k.set_spent, &[now.spent.to_variant()]);
        } else {
            view.set("_spent", &now.spent.to_variant());
        }
    }
    if was.is_none_or(|w| w.deploy != now.deploy) {
        #[cfg(feature = "world_hold")]
        if aw && !aw_view::view_owns(view, aw_view::DEPLOY) {
            aw_view::deploy(view, now.deploy[0], now.deploy[1]);
        } else {
            deploy_script(view, now, aw, k);
        }
        #[cfg(not(feature = "world_hold"))]
        deploy_script(view, now, aw, k);
    }
    if running || was.is_none_or(|w| w.reload != now.reload || w.rounds != now.rounds) {
        #[cfg(feature = "world_hold")]
        if aw && !aw_view::view_owns(view, aw_view::RELOAD) {
            aw_view::reload(view, now.reload[0], now.reload[1], now.rounds);
        } else {
            reload_script(view, now, aw, k);
        }
        #[cfg(not(feature = "world_hold"))]
        reload_script(view, now, aw, k);
    }
    if was.is_none_or(|w| w.charge != now.charge) {
        #[cfg(all(feature = "world_hold", feature = "present"))]
        if aw && !aw_view::view_owns(view, aw_view::CHARGE) {
            aw_view::charge(view, now.charge[0], now.charge[1]);
            return;
        }
        let [fraction, strain] = now.charge.map(|n| n.to_variant());
        if aw {
            view.call(&k.on_charge, &[fraction, strain]);
        } else {
            if super::zee::view(view, 8) {
                super::zee::charge(view, now.charge[0], false);
            } else {
                view.call(&k.on_charge, &[fraction]);
            }
        }
    }
}

fn deploy_script(view: &mut Gd<Object>, now: &View, aw: bool, k: &Keys) {
    let [fraction, per_tick] = now.deploy.map(|n| n.to_variant());
    if aw {
        view.call(&k.on_deploy, &[fraction, per_tick]);
    } else {
        if super::zee::view(view, 2) {
            super::zee::deploy(view, now.deploy[0]);
        } else {
            view.call(&k.on_deploy, &[fraction]);
        }
    }
}

fn reload_script(view: &mut Gd<Object>, now: &View, aw: bool, k: &Keys) {
    let [fraction, per_tick] = now.reload.map(|n| n.to_variant());
    if aw {
        view.call(&k.on_reload, &[fraction, per_tick, now.rounds.to_variant()]);
    } else {
        if super::zee::view(view, 4) {
            super::zee::reload(view, now.reload[0]);
        } else {
            view.call(&k.on_reload, &[fraction]);
        }
    }
}

fn tell_world(world: &mut Gd<Object>, now: World, was: Option<World>, aw: bool, k: &Keys) {
    if aw && was.is_none_or(|w| w.spent != now.spent) {
        #[cfg(feature = "world_hold")]
        if !aw_view::world_owns(world, aw_view::SPENT) {
            if now.spent || world.get("_spent").booleanize() {
                world.set("_spent", &now.spent.to_variant());
                if let Ok(mut node) = world.clone().try_cast::<Node3D>() {
                    crate::aw_world_ticks::show(&mut node, !now.spent);
                }
            }
        } else {
            world.call(&k.set_spent, &[now.spent.to_variant()]);
        }
        #[cfg(not(feature = "world_hold"))]
        world.call(&k.set_spent, &[now.spent.to_variant()]);
    }
    if was.is_none_or(|w| w.switching != now.switching) {
        #[cfg(feature = "world_hold")]
        if super::zee::world(world, 2) {
            super::zee::switching(world, now.switching);
        } else if aw && !aw_view::world_owns(world, aw_view::SWITCH) {
            aw_view::switching(world, now.switching);
        } else {
            world.call(&k.on_switching, &[now.switching.to_variant()]);
        }
        #[cfg(not(feature = "world_hold"))]
        world.call(&k.on_switching, &[now.switching.to_variant()]);
    }
    if was.is_none_or(|w| w.reloading != now.reloading) {
        #[cfg(feature = "world_hold")]
        if super::zee::world(world, 4) {
            super::zee::reloading(world, now.reloading);
        } else if aw && !aw_view::world_owns(world, aw_view::WORLD_RELOAD) {
            aw_view::reloading(world, now.reloading);
        } else {
            world.call(&k.on_reloading, &[now.reloading.to_variant()]);
        }
        #[cfg(not(feature = "world_hold"))]
        world.call(&k.on_reloading, &[now.reloading.to_variant()]);
    }
}

/// How far the gun is up, and how much that moves in a tick.
#[allow(clippy::cast_precision_loss)] // tick counts
fn deploy(rig: &Gd<Object>, tick: i64, k: &Keys) -> [f64; 2] {
    let (started, ticks) = (
        read::<i64>(rig, &k._switch_started),
        read::<i64>(rig, &k._switch_ticks),
    );
    if started < 0 || ticks <= 0 {
        return [1.0, 0.0];
    }
    let through = ((tick - started) as f64 / ticks as f64).clamp(0.0, 1.0);
    let per_tick = 1.0 / ticks as f64;
    // A holster runs the animation down and a deploy runs it back up.
    if read(rig, &k._switch_deploying) {
        [through, per_tick]
    } else {
        [1.0 - through, -per_tick]
    }
}

/// The rig times the reload; the arsenal decides whether one runs. A shot, a switch, a drop and a rollback end it
/// without a word, so a start kept past its end must not play the pose for ever.
#[allow(clippy::cast_precision_loss)] // tick counts
fn reload(rig: &Gd<Object>, arsenal: &Gd<Object>, tick: i64, k: &Keys) -> f64 {
    let (started, ticks) = (
        read::<i64>(rig, &k._reload_started),
        read::<i64>(rig, &k._reload_ticks),
    );
    if started < 0 || ticks <= 0 || !read::<bool>(arsenal, &k._reloading) {
        return 0.0;
    }
    ((tick - started) as f64 / ticks as f64).rem_euclid(1.0)
}

/// The held charge, and how near it is to letting go: of the longest hold when the gun has one, else of the draw.
#[allow(clippy::cast_precision_loss)] // tick counts
fn charge(rig: &Gd<Object>, def: &Gd<Object>, t: &Turn, tick: i64, k: &Keys) -> [f64; 2] {
    let started = read::<i64>(rig, &k._charge_started);
    if started < 0 || read::<i64>(def, &k.fire_mode) != CHARGE {
        return [0.0; 2];
    }
    let drawn = t.charge_at(def, tick - started);
    let hold = t.max_hold(def);
    [
        drawn,
        if hold <= 0 {
            drawn
        } else {
            ((tick - started) as f64 / hold as f64).clamp(0.0, 1.0)
        },
    ]
}

/// A thrown weapon with none left: its slot stays in hand until something else is picked, so it is not drawn.
fn spent(def: &Gd<Object>, t: &Turn, k: &Keys) -> bool {
    let thrown = array(read_any(def, &k.tags))
        .iter_shared()
        .any(|tag| tag.to_string() == THROWN);
    let pool = read::<StringName>(def, &k.ammo_type);
    let cost = read::<i64>(def, &k.cost_per_use);
    thrown
        && !pool.is_empty()
        && cost > 0
        && read::<i64>(def, &k.magazine) <= 0
        && !read::<bool>(def, &k.infinite_reserve)
        && t.reserve(&pool) < cost
}
