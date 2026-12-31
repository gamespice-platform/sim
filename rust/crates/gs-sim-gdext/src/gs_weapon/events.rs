//! Arsenal signals delivered to the hand that owns them.
use super::{aw_view, inventory, rig_hooks::GSSimRigHooks, sounds, turn};
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;

static RIG: Stock = Stock::new(
    "aw_weapon_rig.gd",
    &[
        "_on_reload_started",
        "_on_reload_finished",
        "_on_switched",
        "_on_dry_used",
        "_on_fire_mode_changed",
        "_on_reload_cue",
        "reload_motion_ticks",
        "_reload_sound",
        "_on_part_thrown",
    ],
);
static ZEE: Stock = Stock::new(
    "zee_weapon_rig_reload.gd",
    &[
        "_on_reload_started",
        "_on_reload_finished",
        "_on_switched",
        "_on_dry_used",
        "_on_fire_mode_changed",
        "_on_reload_cue",
        "reload_motion_ticks",
        "_reload_sound",
        "reload_start_share",
    ],
);
fn own(rig: &Obj) -> u32 {
    if ZEE.extends(rig) {
        ZEE.own(rig)
    } else {
        RIG.own(rig)
    }
}
static VIEW: Stock = Stock::new("aw_view_model.gd", &["has_reload_cues", "on_catch"]);
static SLOT: Stock = Stock::new("gs_weapon_slot.gd", &["magazine_space"]);
static ARSENAL: Stock = Stock::new("gs_weapon_arsenal.gd", &["slot_at", "current"]);

fn listener(this: &Gd<GSSimRigHooks>, rig: &Obj, method: &str, hook: &str, bit: u32) -> Callable {
    if own(rig) & bit != 0 {
        return rig.callable(hook);
    }
    this.callable(method).bind(&[rig.to_variant()])
}

fn connect(owner: &mut Obj, signal: &str, callback: Callable) {
    if !owner.is_connected(signal, &callback) {
        owner.connect(signal, &callback);
    }
}

fn held(rig: &Obj, number: i64) -> Option<Obj> {
    let mut arsenal = rig.get("arsenal").try_to::<Obj>().ok()?;
    if ARSENAL.own(&arsenal) & 1 != 0 {
        return arsenal.call("slot_at", &vslice![number]).try_to().ok();
    }
    inventory::front(&arsenal, number)
}

fn current(rig: &Obj) -> Option<Obj> {
    let mut arsenal = rig.get("arsenal").try_to::<Obj>().ok()?;
    if ARSENAL.own(&arsenal) & 2 != 0 {
        return arsenal.call("current", &[]).try_to().ok();
    }
    held(rig, arsenal.get("_current").to())
}

fn definition(slot: Option<Obj>) -> Option<Obj> {
    slot?.get("def").try_to().ok()
}
fn weapon(slot: Option<Obj>) -> StringName {
    definition(slot).map_or_else(StringName::default, |def| def.get("id").to())
}

fn playing(rig: &Obj) -> bool {
    !rig.get("_replaying").booleanize() && rig.get("role").to::<i64>() != 2
}

fn play(rig: &mut Obj, id: &StringName, action: sounds::Handling) {
    if let Ok(mut fx) = rig.get("_fx").try_to::<Gd<Node3D>>() {
        let at = if ZEE.extends(rig) {
            super::zee::listen(rig).to()
        } else {
            aw_view::listen(rig).to()
        };
        sounds::play(&mut fx, id, at, action);
    }
}

fn reload_sound(rig: &mut Obj, id: &StringName, stage: &str) {
    let stage = StringName::from(stage);
    if own(rig) & 128 != 0 {
        rig.call("_reload_sound", &vslice![stage, id]);
        return;
    }
    if !playing(rig) {
        return;
    }
    rig.emit_signal("reload_sound", &vslice![stage]);
    play(rig, id, sounds::Handling::Reload(stage));
}

fn motion(rig: &mut Obj, def: &Obj, space: i64) -> i64 {
    if own(rig) & 64 != 0 {
        return rig.call("reload_motion_ticks", &vslice![def, space]).to();
    }
    motion_stock(rig, def, space)
}

fn motion_stock(rig: &Obj, def: &Obj, space: i64) -> i64 {
    let mut authored = def.get("reload_ticks").to::<i64>();
    if def.get("reload_per_round").booleanize() {
        authored = def.get("reload_start_ticks").to::<i64>() + authored * (space - 1).max(0);
    }
    turn::with(rig.get("arsenal").to(), |t| t.ticks(def, authored)).max(1)
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func(gd_self)]
    fn wire_events(this: Gd<Self>, rig: Obj) {
        let mut arsenal = rig.get("arsenal").to::<Obj>();
        for (signal, hook, bit) in [
            ("reload_started", "_on_reload_started", 1),
            ("reload_finished", "_on_reload_finished", 2),
            ("switched", "_on_switched", 4),
            ("dry_used", "_on_dry_used", 8),
            ("fire_mode_changed", "_on_fire_mode_changed", 16),
        ] {
            connect(
                &mut arsenal,
                signal,
                listener(&this, &rig, signal, hook, bit),
            );
        }
        if ZEE.extends(&rig) {
            return;
        }
        if let Ok(mut view) = rig.get("_view").try_to::<Obj>() {
            if view.has_signal("part_thrown") {
                connect(
                    &mut view,
                    "part_thrown",
                    listener(&this, &rig, "part_thrown", "_on_part_thrown", 256),
                );
            }
            connect(
                &mut view,
                "cycle_cue",
                listener(&this, &rig, "reload_cue", "_on_reload_cue", 32),
            );
        }
    }

    #[func]
    fn motion_ticks(rig: Obj, def: Obj, space: i64) -> i64 {
        motion_stock(&rig, &def, space)
    }

    #[func(gd_self)]
    fn reload_started(this: Gd<Self>, number: i64, mut rig: Obj) {
        let Some(mut slot) = held(&rig, number) else {
            return;
        };
        let def = slot.get("def").to::<Obj>();
        let magazine = def.get("magazine").to::<i64>();
        let left = slot.get("magazine").to::<i64>();
        let space = if SLOT.own(&slot) == 0 {
            (magazine - left).max(0)
        } else {
            slot.call("magazine_space", &[]).to()
        };
        let ticks = motion(&mut rig, &def, space);
        let by_round = def.get("reload_per_round").booleanize();
        let id = def.get("id").to::<StringName>();
        let last = rig.get("_last_tick");
        if ZEE.extends(&rig) {
            if !by_round {
                reload_sound(&mut rig, &id, "reload_out")
            }
            rig.set("_reload_started", &last);
            rig.set("_reload_ticks", &ticks.to_variant());
            if !rig.get("_replaying").booleanize()
                && let Ok(mut view) = rig.get("_view").try_to::<Obj>()
            {
                let share = if own(&rig) & 256 != 0 {
                    rig.call("reload_start_share", &vslice![def, space]).to()
                } else if by_round {
                    let start = def.get("reload_start_ticks").to::<i64>();
                    let total = start + def.get("reload_ticks").to::<i64>() * space.max(1);
                    start as f64 / total.max(1) as f64
                } else {
                    0.0
                };
                #[cfg(feature = "world_hold")]
                super::reload_begin::begin(&mut view, left, magazine, share, 0.0, true);
                #[cfg(not(feature = "world_hold"))]
                view.call("on_reload_begin", &vslice![left, magazine, share]);
            }
            return;
        }
        rig.set("_reload_started", &last);
        rig.set("_reload_ticks", &ticks.to_variant());
        rig.set("_cued_reload", &false.to_variant());
        let mut cued = false;
        if !rig.get("_replaying").booleanize()
            && let Ok(mut view) = rig.get("_view").try_to::<Obj>()
        {
            let start = if by_round {
                turn::with(rig.get("arsenal").to(), |t| {
                    t.ticks(&def, def.get("reload_start_ticks").to())
                })
            } else {
                0
            };
            let seconds = ticks as f64 / rig.get("tick_rate").to::<i64>() as f64;
            #[cfg(feature = "world_hold")]
            super::reload_begin::begin(
                &mut view,
                left,
                magazine,
                start as f64 / ticks as f64,
                seconds,
                false,
            );
            #[cfg(not(feature = "world_hold"))]
            view.call(
                "on_reload_begin",
                &vslice![left, magazine, start as f64 / ticks as f64, seconds],
            );
            cued = if !VIEW.extends(&view) || VIEW.own(&view) & 1 != 0 {
                view.call("has_reload_cues", &[]).booleanize()
            } else {
                !view.get("_cue_plan").to::<VarArray>().is_empty()
            };
            rig.set("_cued_reload", &cued.to_variant());
            if cued {
                connect(
                    &mut view,
                    "reload_cue",
                    listener(&this, &rig, "reload_cue", "_on_reload_cue", 32),
                )
            }
            rig.set("_cue_weapon", &id.to_variant());
        }
        if !by_round && !cued {
            reload_sound(&mut rig, &id, "reload_out")
        }
    }

    #[func]
    fn reload_finished(&self, number: i64, _rounds: i64, mut rig: Obj) {
        rig.set("_reload_started", &(-1i64).to_variant());
        if !ZEE.extends(&rig) && rig.get("_cued_reload").booleanize() {
            rig.set("_cued_reload", &false.to_variant());
            return;
        }
        let id = weapon(held(&rig, number));
        reload_sound(&mut rig, &id, "reload_in")
    }

    #[func]
    fn reload_cue(&self, cue: StringName, db: f64, mut rig: Obj) {
        if !playing(&rig) || rig.get("_fx").is_nil() {
            return;
        }
        let stored = rig.get("_cue_weapon");
        let id = definition(current(&rig)).map_or_else(|| stored.to(), |def| def.get("id").to());
        play(&mut rig, &id, sounds::Handling::Cue(cue.clone(), db));
        rig.emit_signal("reload_cue_played", &vslice![cue, stored]);
    }

    #[func]
    fn fire_mode_changed(&self, number: i64, _mode: i64, mut rig: Obj) {
        if !playing(&rig) {
            return;
        }
        let Some(def) = definition(held(&rig, number)) else {
            return;
        };
        let id = def.get("id").to::<StringName>();
        let click = if ZEE.extends(&rig) {
            super::zee::audio::mode(&id)
        } else {
            sounds::mode(&id)
        };
        rig.emit_signal("mode_click", &vslice![click]);
        play(&mut rig, &id, sounds::Handling::Mode(click));
    }

    #[func]
    fn dry_used(&self, number: i64, mut rig: Obj) {
        if !playing(&rig) || rig.get("_fx").is_nil() {
            return;
        }
        let id = weapon(held(&rig, number));
        play(&mut rig, &id, sounds::Handling::Dry);
    }

    #[func]
    fn switched(&self, _from: i64, to: i64, mut rig: Obj) {
        let def = definition(held(&rig, to));
        if let Ok(mut fx) = rig.get("_fx").try_to::<Obj>() {
            sounds::stop_flashes(&mut fx)
        }
        let last = rig.get("_last_tick").to::<i64>();
        let ticks = def.as_ref().map_or(1, |def| {
            turn::with(rig.get("arsenal").to(), |t| {
                t.ticks(def, def.get("deploy_ticks").to())
            })
            .max(1)
        });
        if ZEE.extends(&rig) {
            rig.set("_switch_started", &last.to_variant());
            rig.set("_switch_deploying", &true.to_variant());
            rig.set("_switch_ticks", &ticks.to_variant());
            return;
        }
        let caught = rig.get("_bare_after_throw").booleanize()
            && def.is_some_and(|def| {
                def.get("tags")
                    .to::<Array<StringName>>()
                    .contains(&StringName::from("thrown"))
            });
        let bare = to == 0 && super::rig_hooks::empty_hand(&mut rig);
        rig.set("_switch_started", &(last - i64::from(caught)).to_variant());
        rig.set("_switch_deploying", &true.to_variant());
        rig.set(
            "_switch_ticks",
            &(if caught { 1 } else { ticks }).to_variant(),
        );
        rig.set("_bare_after_throw", &bare.to_variant());
        if caught
            && playing(&rig)
            && let Ok(mut view) = rig.get("_view").try_to::<Obj>()
        {
            if !VIEW.extends(&view) || VIEW.own(&view) & 2 != 0 {
                view.call("on_catch", &[]);
            } else if let Ok(mut pose) = view.get("_pose").try_to::<Obj>() {
                super::action::catch(&mut pose)
            }
        }
    }
}
