//! A copy of a player's command (`GSFpsCommand`, `GSWeaponCommand`, `GS2DCommand`) made here: a tick keeps one or two for
//! every player. A class with a `duplicate_command` or `copy_from` of its own is still asked.

use std::cell::RefCell;
use std::collections::HashMap;

use godot::prelude::*;

use crate::names::names;
use crate::stock::Stock;

type Obj = Gd<Object>;

static WALK: Stock = Stock::new("gs_fps_command.gd", &["duplicate_command"]);
static WEAPON: Stock = Stock::new("gs_weapon_command.gd", &["duplicate_command", "copy_from"]);
static FLAT: Stock = Stock::new("gs_2d_command.gd", &["duplicate_command"]);
const DUPLICATE: u32 = 1;
const COPY_FROM: u32 = 2;

#[derive(Clone, Copy)]
enum Kind {
    Walk,
    Weapon,
    Flat,
}

names!(Keys { aim, buttons, motion = "move", pitch, reach, slot, yaw });

thread_local! {
    static KEYS: Keys = Keys::default();
    /// A command class to its kind and how many classes below the stock one it is; `None` for one that copies itself.
    static KNOWN: RefCell<HashMap<i64, Option<(Kind, u32)>>> = RefCell::default();
}

fn kind(command: &Obj) -> Option<(Kind, u32)> {
    let script = command.get_script()?;
    let id = script.instance_id().to_i64();
    if let Some(known) = KNOWN.with_borrow(|known| known.get(&id).copied()) {
        return known;
    }
    let stocks = [
        (Kind::Walk, &WALK),
        (Kind::Weapon, &WEAPON),
        (Kind::Flat, &FLAT),
    ];
    let found = stocks
        .into_iter()
        .find(|(_, stock)| stock.extends(command) && stock.own(command) & DUPLICATE == 0)
        .and_then(|(kind, stock)| {
            let mut depth = 0;
            let mut at = script;
            while at.get_path().to_string().rsplit('/').next() != Some(stock.file()) {
                at = at.get_base_script()?;
                depth += 1;
            }
            Some((kind, depth))
        });
    KNOWN.with_borrow_mut(|known| known.insert(id, found));
    found
}

/// `command.duplicate_command()`.
pub(crate) fn of(command: &Obj) -> Variant {
    copied(command).map_or_else(
        || command.clone().call("duplicate_command", &[]),
        |copy| copy.to_variant(),
    )
}

fn copied(command: &Obj) -> Option<Obj> {
    let (kind, depth) = kind(command)?;
    let mut class = command.get_script()?;
    for _ in 0..depth {
        class = class.get_base_script()?;
    }
    let mut copy: Obj = class.call("new", &[]).try_to().ok()?;
    KEYS.with(|k| {
        let fields: &[&StringName] = match kind {
            Kind::Walk => &[&k.motion, &k.yaw, &k.pitch, &k.buttons],
            Kind::Weapon => &[&k.slot, &k.buttons, &k.yaw, &k.pitch],
            Kind::Flat => &[&k.motion, &k.aim, &k.reach, &k.buttons],
        };
        for name in fields {
            copy.set(*name, &command.get(*name));
        }
    });
    Some(copy)
}

/// `to.copy_from(from)` of a weapon command.
pub(crate) fn fill(to: &mut Obj, from: &Obj) {
    if !WEAPON.extends(to) || WEAPON.own(to) & COPY_FROM != 0 {
        to.call("copy_from", &[from.to_variant()]);
        return;
    }
    KEYS.with(|k| {
        for name in [&k.slot, &k.buttons, &k.yaw, &k.pitch] {
            to.set(name, &from.get(name));
        }
    });
}
