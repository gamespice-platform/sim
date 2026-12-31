//! `AwWeaponRig._record_use`: a use counted, announced and shown on the gun in the hands, once per shot or strike.

use super::rig_hooks::GSSimRigHooks;
use super::view_shot::{self, Seat};
use super::world_shot;
use crate::held_slot;
use crate::names::{held, names, read, read_dict, write};
use crate::shot_frame::GSSimShotFrame;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{Camera3D, Script};
use godot::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

const ATTACHMENTS: &str = "res://addons/fc_weapons/content/aw_attachment_pack.gd";
/// `AwWeaponNet`'s kind numbers; a kind it does not know is a shot.
const KINDS: [&str; 6] = ["none", "shot", "swing", "spawn", "beam", "throw"];
const SHOT: i64 = 1;

names!(Keys {
    fire_seq,
    fire_kind,
    kind,
    _replaying,
    used,
    _view,
    _world,
    _fx,
    _frame,
    fire_interval,
    use_interval_ticks,
    authored_tick_rate,
    tick_rate,
    id,
    first_person_flash_scale,
    first_person_layer,
    view_layer,
    barrel_node,
    rail_charge,
    charge_shown,
    suppressed,
    report_scale,
    flash_hidden,
    fitting,
    _fitted,
    muzzle_transform,
    recoil,
    effects,
    flash = "FLASH",
});

/// What the parts on a gun do to its shot.
#[derive(Clone, Copy)]
pub(super) struct Parts {
    pub(super) suppressed: bool,
    pub(super) report: f64,
    pub(super) hidden: bool,
}

pub(super) const BARE: Parts = Parts {
    suppressed: false,
    report: 1.0,
    hidden: false,
};

thread_local! {
    static KEYS: Keys = Keys::default();
    /// The parts of a fitting to what they do; the pack's rows never change.
    static PARTS: RefCell<HashMap<String, Parts>> = RefCell::default();
}

/// Runs the stock `_record_use` of [param rig] for a use of [param arsenal].
pub(crate) fn record(rig: &mut Gd<Object>, arsenal: &Gd<Object>, outcome: &Gd<Object>) {
    KEYS.with(|k| {
        let kind = number(&read::<StringName>(outcome, &k.kind));
        let seq = read::<i64>(rig, &k.fire_seq) + 1;
        write(rig, &k.fire_seq, seq);
        write(rig, &k.fire_kind, kind);
        if read::<bool>(rig, &k._replaying) {
            return;
        }
        rig.emit_signal(&k.used, &[outcome.to_variant()]);
        let slot = object(&held_slot::current(arsenal));
        let def = object(&held_slot::current_def(arsenal));
        let view = held::<Node3D>(rig, &k._view);
        let drawn = match view {
            Some(mut view) => {
                if let Some(gap) = def.as_ref().and_then(|def| interval(rig, arsenal, def, k)) {
                    write(&mut view, &k.fire_interval, gap);
                }
                if super::zee::rig(rig) {
                    super::zee::shot::used(&mut view, outcome);
                    if let Some(mut fx) = held::<Node3D>(rig, &k._fx) {
                        let id = def.map_or_else(StringName::default, |d| read(&d, &k.id));
                        super::zee::shot::draw(rig, &mut fx, &view, outcome, &id, kind);
                        true
                    } else {
                        false
                    }
                } else {
                    view_shot::on_used(&mut view, outcome);
                    match held::<Node3D>(rig, &k._fx).filter(|_| view_shot::draws(&view)) {
                        Some(mut fx) => {
                            let id = def.map_or_else(StringName::default, |d| read(&d, &k.id));
                            dress(rig, &mut fx, &view, slot.as_ref(), k);
                            draw(rig, &mut fx, &view, outcome, &id, kind, k);
                            true
                        }
                        None => false,
                    }
                }
            }
            None => false,
        };
        if let Some(mut world) = held::<Node3D>(rig, &k._world) {
            let shown = read::<bool>(rig, &k.effects) && !drawn;
            world_shot::fired(&mut world, read(outcome, &k.recoil), kind, shown);
        }
    });
}

fn object(v: &Variant) -> Option<Gd<Object>> {
    v.try_to::<Option<Gd<Object>>>().ok().flatten()
}

pub(crate) fn number(kind: &StringName) -> i64 {
    let at = KINDS.iter().position(|k| *kind == *k);
    at.map_or(SHOT, |at| at as i64)
}

/// Seconds between two uses of [param def]; none for one that sets no interval.
fn interval(rig: &Gd<Object>, arsenal: &Gd<Object>, def: &Gd<Object>, k: &Keys) -> Option<f64> {
    let authored = read::<i64>(def, &k.use_interval_ticks);
    let rate = read::<i64>(rig, &k.tick_rate);
    if authored <= 0 || rate <= 0 {
        return None;
    }
    let from = read(def, &k.authored_tick_rate);
    let ticks = super::turn::scaled(authored, from, read(arsenal, &k.tick_rate));
    Some(ticks as f64 / rate as f64)
}

/// Tells the effects whose gun the shot leaves and what is on it.
fn dress(
    rig: &Gd<Object>,
    fx: &mut Gd<Node3D>,
    view: &Gd<Node3D>,
    slot: Option<&Gd<Object>>,
    k: &Keys,
) {
    let fitting = slot.and_then(|slot| held::<Object>(slot, &k.fitting));
    let parts = fitting.map_or(BARE, |f| parts_of(&f));
    write(
        fx,
        &k.first_person_flash_scale,
        view_shot::flash_scale(view),
    );
    write(fx, &k.first_person_layer, read::<i64>(view, &k.view_layer));
    fx.set(&k.barrel_node, &view_shot::barrel(view).to_variant());
    fx.set(&k.rail_charge, &rig.get(&k.charge_shown));
    write(fx, &k.suppressed, parts.suppressed);
    write(fx, &k.report_scale, parts.report);
    write(fx, &k.flash_hidden, parts.hidden);
}

/// What [param fitting] does to a shot.
pub(super) fn parts_of(fitting: &Gd<Object>) -> Parts {
    KEYS.with(|k| fitted_parts(fitting, k))
}

fn fitted_parts(fitting: &Gd<Object>, k: &Keys) -> Parts {
    let fitted = read_dict(fitting, &k._fitted);
    if fitted.is_empty() {
        return BARE;
    }
    let mut key = String::new();
    for id in fitted.values_array().iter_shared() {
        key.push_str(&id.stringify().to_string());
        key.push('|');
    }
    if let Some(known) = PARTS.with_borrow(|parts| parts.get(&key).copied()) {
        return known;
    }
    let Ok(pack) = try_load::<Script>(ATTACHMENTS) else {
        return BARE;
    };
    let constants = pack.get_script_constant_map();
    let Some(rows) = constants
        .get("ROWS")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return BARE;
    };
    let mut ids = fitted
        .values_array()
        .iter_shared()
        .map(|id| id.stringify().to_string())
        .collect::<Vec<_>>();
    ids.sort();
    let mut found = BARE;
    let art = try_load::<Script>("res://addons/fc_weapons/art/aw_attachment_art.gd").ok();
    let sources = art
        .and_then(|art| art.get("_sources").try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    for name in ids {
        let id = StringName::from(name.as_str());
        let row = rows
            .get(&id)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .unwrap_or_default();
        let params = row
            .get("params")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .unwrap_or_default();
        let flag = |key: &str| params.get(key).is_some_and(|v| v.booleanize());
        if flag("loud") {
            found.report *= 1.4
        }
        if flag("subsonic") {
            found.report *= 0.7
        }
        found.hidden |= params
            .get("muzzle_flash")
            .is_some_and(|v| v.stringify().to_string() == "none");
        found.suppressed |= flag("suppressed");
        if !found.suppressed {
            for (_, source) in sources.iter_shared() {
                let Some(source) = source.try_to::<Callable>().ok().filter(Callable::is_valid)
                else {
                    continue;
                };
                if source.method_name() == Some(StringName::from("art_of"))
                    && source
                        .object()
                        .is_some_and(|owner| owner.instance_id() == pack.instance_id())
                {
                    if row.contains_key("path") {
                        break;
                    }
                    continue;
                }
                #[cfg(feature = "world_hold")]
                let art = super::aw_dress::art::registered(&source, &id);
                #[cfg(not(feature = "world_hold"))]
                let art = source
                    .call(&vslice![id])
                    .try_to::<VarDictionary>()
                    .unwrap_or_default();
                if art.is_empty() {
                    continue;
                }
                found.suppressed = art.get("suppressed").is_some_and(|v| v.booleanize());
                break;
            }
        }
    }
    PARTS.with_borrow_mut(|parts| parts.insert(key, found));
    found
}

/// The flash row of the weapon [param id], for its spent case.
pub(super) fn profile(
    frame: &mut Gd<GSSimShotFrame>,
    fx: &Gd<Node3D>,
    id: &StringName,
) -> VarDictionary {
    let class = GSSimShotFrame::class_of(frame, id, "shot");
    let rows = KEYS.with(|k| read_dict(fx, &k.flash));
    rows.get(&class)
        .and_then(|row| row.try_to::<AnyDictionary>().ok())
        .map_or_else(VarDictionary::new, |row| crate::any_dict::read(row))
}

static FX: Stock = Stock::new("aw_shot_fx.gd", &["play_use", "play_eject"]);

/// The replay ray starts at the camera. Its streak follows the actual muzzle and the case is seated once.
pub(crate) fn replay(screen: &Gd<Object>, id: StringName, outcome: Gd<Object>, cam: Gd<Camera3D>) {
    let (Some(view), Some(mut fx)) = (
        held::<Node3D>(screen, &"hands".into()),
        held::<Node3D>(screen, &"flashes".into()),
    ) else {
        return;
    };
    let Some(mut shot) = godot::tools::try_load::<Script>("res://addons/gs_combat/core/gs_shot.gd")
        .ok()
        .and_then(|mut script| script.call("new", &[]).try_to::<Gd<Object>>().ok())
    else {
        return;
    };
    let eye = cam.get_global_transform();
    shot.set("origin", &eye.origin.to_variant());
    shot.set("direction", &(-eye.basis.col_c()).to_variant());
    shot.set("max_range", &200.0f64.to_variant());
    let shots = outcome.get("shots");
    shots.call("clear", &[]);
    shots.call("append", &vslice![shot]);
    KEYS.with(|k| {
        write(
            &mut fx,
            &k.first_person_flash_scale,
            view_shot::flash_scale(&view),
        );
        write(
            &mut fx,
            &k.first_person_layer,
            read::<i64>(&view, &k.view_layer),
        );
        let muzzle = view_shot::replay_muzzle(&view);
        let follow = Callable::from_object_method(&view, &k.muzzle_transform);
        let frame = held::<GSSimShotFrame>(&fx, &k._frame);
        let own = FX.own(&fx);
        if own & 1 != 0 {
            fx.call("play_use", &vslice![outcome, muzzle, id, follow]);
        } else if let Some(frame) = frame.as_ref() {
            GSSimShotFrame::use_shot(
                frame.clone(),
                fx.clone(),
                Some(outcome),
                muzzle,
                id.clone(),
                follow,
            );
        }
        let Some(case) = view_shot::case(&view) else {
            return;
        };
        if own & 2 != 0 {
            fx.call(
                "play_eject",
                &vslice![case.port, id, case.speed, case.scale],
            );
        } else if let Some(mut frame) = frame {
            let profile = profile(&mut frame, &fx, &id);
            GSSimShotFrame::eject(
                frame,
                fx,
                case.port,
                profile,
                case.speed,
                case.scale,
                Callable::invalid(),
            );
        }
    });
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn replay_shot(screen: Gd<Object>, id: StringName, outcome: Gd<Object>, cam: Gd<Camera3D>) {
        replay(&screen, id, outcome, cam)
    }
}

/// The report, the flash and streak, and the spent case, from the gun in the hands.
fn draw(
    rig: &Gd<Object>,
    fx: &mut Gd<Node3D>,
    view: &Gd<Node3D>,
    outcome: &Gd<Object>,
    id: &StringName,
    kind: i64,
    k: &Keys,
) {
    view_shot::note_fired(view);
    // Followed through the rig, not the view: once the view is hidden (third person) a beam still on screen re-seats on
    // the world model's muzzle, where that camera sees the gun.
    let (muzzle, follow) = match view_shot::seat(view) {
        Seat::Eye(at) => (at, Callable::invalid()),
        Seat::Gun(at) => (at, Callable::from_object_method(rig, &k.muzzle_transform)),
    };
    let Some(mut frame) = held::<GSSimShotFrame>(fx, &k._frame) else {
        return;
    };
    GSSimShotFrame::use_shot(
        frame.clone(),
        fx.clone(),
        Some(outcome.clone()),
        muzzle,
        id.clone(),
        follow,
    );
    if kind != SHOT {
        return;
    }
    let Some(case) = view_shot::case(view) else {
        return;
    };
    let profile = profile(&mut frame, fx, id);
    GSSimShotFrame::eject(
        frame,
        fx.clone(),
        case.port,
        profile,
        case.speed,
        case.scale,
        case.follow,
    );
}
