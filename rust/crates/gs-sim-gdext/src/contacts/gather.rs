//! [method GSSimBotContacts.gather]: FC's per-player record loop (`bot_native_gather`) in one
//! call. Each player's head and state columns are read off the objects and put together as the
//! script's contact build does (`gs_sim_contacts::gather::Head`), then brought into the resident
//! table as [method GSSimBotContacts.fill_resident_parts] would; with arms, the weapon rows whose
//! contact, arsenal, revision or slot in hand moved are listed for [method GSSimBotContacts.arm].

use super::GSSimBotContacts;
use godot::builtin::{AnyDictionary, VarArray};
use godot::classes::Script;
use godot::prelude::*;
use gs_sim_contacts::gather::{ArmKey, ArmKeys, Head};
use gs_sim_contacts::{HEAD, STRIDE};

/// The members and methods read, named once.
pub(super) struct Names {
    health: StringName,
    max_health: StringName,
    controller: StringName,
    state: StringName,
    pitch: StringName,
    columns: StringName,
    is_alive: StringName,
    team: StringName,
    global_position: StringName,
    pub(super) arsenal: StringName,
    revision: StringName,
    pub(super) current: StringName,
    /// The stock scripts' own members, behind the methods above.
    alive: StringName,
    columns_member: StringName,
    revision_box: StringName,
    pub(super) slots: StringName,
    pub(super) current_slot: StringName,
}

impl Names {
    pub(super) fn new() -> Self {
        Self {
            health: "health".into(),
            max_health: "max_health".into(),
            controller: "controller".into(),
            state: "state".into(),
            pitch: "pitch".into(),
            columns: "columns".into(),
            is_alive: "is_alive".into(),
            team: "team".into(),
            global_position: "global_position".into(),
            arsenal: "arsenal".into(),
            revision: "revision".into(),
            current: "current".into(),
            alive: "alive".into(),
            columns_member: "_f".into(),
            revision_box: "_revision_box".into(),
            slots: "_slots".into(),
            current_slot: "_current".into(),
        }
    }
}

/// What [method GSSimBotContacts.gather] keeps between calls.
#[derive(Default)]
pub(super) struct Gather {
    pub(super) names: Option<Names>,
    head: Head,
    pub(super) arms: ArmKeys,
    /// Whether the arsenals have `revision()`, looked up on the first arsenal.
    by_revision: Option<bool>,
    pub(super) stock: Stock,
    /// Per row, the objects read last and which of them are stock.
    pub(super) known: Vec<Known>,
}

/// The scripts whose small methods [method GSSimBotContacts.gather] may answer from their members.
#[derive(Default)]
pub(super) struct Stock {
    player: Option<InstanceId>,
    state: Option<InstanceId>,
    pub(super) arsenal: Option<InstanceId>,
}

/// Whether an object has exactly the stock script, asked again only for another object.
#[derive(Clone, Copy, Default)]
pub(super) struct Plain {
    id: Option<InstanceId>,
    plain: bool,
}

impl Plain {
    pub(super) fn of(&mut self, o: &Gd<Object>, stock: Option<InstanceId>) -> bool {
        if stock.is_none() {
            return false;
        }
        let id = Some(o.instance_id_unchecked());
        if self.id != id {
            self.id = id;
            self.plain = o.get_script().map(|s| s.instance_id()) == stock;
        }
        self.plain
    }
}

#[derive(Default)]
pub(super) struct Known {
    player: Plain,
    state: Plain,
    pub(super) arsenal: Plain,
    /// The stock arsenal's change counter: one array it keeps for life, shared by reference.
    revision: Option<(InstanceId, VarArray)>,
}

/// A number member as the script's `PackedFloat64Array` store takes it (int or float).
pub(super) fn num(v: &Variant) -> Option<f64> {
    match v.get_type() {
        VariantType::FLOAT => v.try_to::<f64>().ok(),
        VariantType::INT => v.try_to::<i64>().ok().map(|i| i as f64),
        VariantType::BOOL => v.try_to::<bool>().ok().map(f64::from),
        _ => None,
    }
}

pub(super) fn object(v: &Variant) -> Option<Gd<Object>> {
    if v.is_nil() {
        return None;
    }
    v.try_to::<Gd<Object>>().ok()
}

fn id_of(o: &Option<Gd<Object>>) -> i64 {
    o.as_ref().map_or(0, |o| o.instance_id().to_i64())
}

#[godot_api(secondary)]
impl GSSimBotContacts {
    /// FC's contact build's per-player loop and [method fill_resident_parts] in one call: for each
    /// of [param players] (FC's players, in the contacts' order), the head (alive, team when
    /// [param teams], health, the controller state's pitch) and the state's `columns()` (only the
    /// position for a player without a controller) put together as the script does, then the
    /// resident table brought to them, with air jumps when [param launch_enabled] and a player has a
    /// controller. With [param arms], the weapon rows to work out again are listed for
    /// [method gather_arm_rows]: those whose contact (in [param contacts]), arsenal, `revision()` or
    /// `current()` slot moved, every row without [param keep_arms]. The rows written; -1, with
    /// nothing kept, when a player is not an object, its columns are not whole or the contacts do
    /// not match.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn gather(
        &mut self,
        players: VarArray,
        contacts: VarArray,
        teams: bool,
        eye: f64,
        aim: f64,
        launch_enabled: bool,
        arms: bool,
        keep_arms: bool,
    ) -> i64 {
        crate::calls::hit("GSSimBotContacts.gather");
        let mut g = std::mem::take(&mut self.gather);
        let mut scratch = std::mem::take(&mut self.scratch);
        let whole = gather_records(
            &mut g,
            &players,
            &contacts,
            teams,
            arms,
            keep_arms,
            &mut scratch,
        );
        let wrote = match whole {
            Some(controlled) => {
                self.update_resident(&scratch, eye, aim, launch_enabled && controlled)
            }
            None => -1,
        };
        if wrote < 0 {
            self.kept.clear();
            self.resident.forget();
            g.arms.forget();
        }
        self.scratch = scratch;
        self.gather = g;
        wrote
    }

    /// The scripts whose one-line methods [method gather] may answer from their members, without a script call: a
    /// player's `is_alive()` (its `health.alive`), a state's `columns()` (`_f`), an arsenal's `revision()` and
    /// `current()`. Only an object with exactly that script is read so; one of a script that extends it, or any
    /// object while its script is null here, is asked through its methods, so an override answers. Whether an object has
    /// the script is asked once, when its row first holds it: call this again after a `set_script` on a live one.
    #[func]
    fn gather_stock(
        &mut self,
        player: Option<Gd<Script>>,
        state: Option<Gd<Script>>,
        arsenal: Option<Gd<Script>>,
    ) {
        crate::calls::hit("GSSimBotContacts.gather_stock");
        let id = |s: Option<Gd<Script>>| s.map(|s| s.instance_id());
        self.gather.stock = Stock {
            player: id(player),
            state: id(state),
            arsenal: id(arsenal),
        };
        self.gather.known.clear();
    }

    /// The weapon rows the last [method gather] with arms found moved, in order.
    #[func]
    fn gather_arm_rows(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimBotContacts.gather_arm_rows");
        PackedInt32Array::from(self.gather.arms.changed())
    }

    /// The records the last [method gather] put together ([method stride] per player), for a check.
    #[func]
    fn gather_records(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotContacts.gather_records");
        PackedFloat64Array::from(self.scratch.as_slice())
    }
}

impl Known {
    /// The stock arsenal `a`'s `revision()` and `current()`; `None` when it does not hold the members they answer from.
    fn in_hand(&mut self, a: &Gd<Object>, k: &Names) -> Option<(i64, Option<Gd<Object>>)> {
        let id = a.instance_id_unchecked();
        if self.revision.as_ref().is_none_or(|(held, _)| *held != id) {
            let counter = a.get(&k.revision_box).try_to::<VarArray>().ok()?;
            self.revision = Some((id, counter));
        }
        let (_, counter) = self.revision.as_ref()?;
        let revision = counter.get(0)?.try_to::<i64>().ok()?;
        let slots = a.get(&k.slots).try_to::<AnyDictionary>().ok()?;
        let slot = slots.get(&a.get(&k.current_slot)).unwrap_or_default();
        Some((revision, object(&slot)))
    }
}

/// The records of `players` into `out` and, with `arms`, the moved weapon rows into `g.arms`.
/// Whether a player has a controller; `None` when they are not whole.
fn gather_records(
    g: &mut Gather,
    players: &VarArray,
    contacts: &VarArray,
    teams: bool,
    arms: bool,
    keep_arms: bool,
    out: &mut Vec<f64>,
) -> Option<bool> {
    let n = players.len();
    out.clear();
    out.reserve(n * STRIDE);
    if arms {
        if contacts.len() != n {
            return None;
        }
        g.arms.begin(n, keep_arms);
    }
    let k = g.names.get_or_insert_with(Names::new);
    g.known.resize_with(n, Known::default);
    let mut controlled = false;
    let mut bare = [0.0; STRIDE - HEAD];
    for i in 0..n {
        let mut p = object(&players.at(i))?;
        let known = &mut g.known[i];
        let body = object(&p.get(&k.health));
        let alive = match &body {
            Some(h) if known.player.of(&p, g.stock.player) => h.get(&k.alive),
            _ => p.call(&k.is_alive, &[]),
        };
        let alive = alive.try_to::<bool>().ok()?;
        let team = if teams { num(&p.get(&k.team))? } else { 0.0 };
        let health = match body {
            Some(h) => Some((num(&h.get(&k.health))?, num(&h.get(&k.max_health))?)),
            None => None,
        };
        let state = match object(&p.get(&k.controller)) {
            Some(c) => Some(object(&c.get(&k.state))?),
            None => None,
        };
        match state {
            Some(mut s) => {
                let pitch = num(&s.get(&k.pitch))?;
                let own = known.state.of(&s, g.stock.state);
                let own = own.then(|| s.get(&k.columns_member).try_to::<PackedFloat64Array>().ok());
                let cols = match own.flatten() {
                    Some(cols) => cols,
                    None => s.call(&k.columns, &[]).try_to().ok()?,
                };
                if cols.len() != STRIDE - HEAD {
                    return None;
                }
                out.extend_from_slice(g.head.put(alive, team, health, Some(pitch)));
                out.extend_from_slice(cols.as_slice());
                controlled = true;
            }
            None => {
                let at = p.get(&k.global_position).try_to::<Vector3>().ok()?;
                bare[0] = f64::from(at.x);
                bare[1] = f64::from(at.y);
                bare[2] = f64::from(at.z);
                out.extend_from_slice(g.head.put(alive, team, health, None));
                out.extend_from_slice(&bare);
            }
        }
        if arms {
            let contact = object(&contacts.at(i))?;
            let arsenal = object(&p.get(&k.arsenal));
            let (mut revision, mut slot) = (-1, None);
            let own = arsenal.as_ref().and_then(|a| {
                let plain = known.arsenal.of(a, g.stock.arsenal);
                plain.then(|| known.in_hand(a, k)).flatten()
            });
            if let Some(own) = own {
                (revision, slot) = own;
            } else if let Some(mut a) = arsenal.clone() {
                let by_rev = *g
                    .by_revision
                    .get_or_insert_with(|| a.has_method(&k.revision));
                if by_rev {
                    revision = a.call(&k.revision, &[]).try_to::<i64>().ok()?;
                }
                slot = object(&a.call(&k.current, &[]));
            }
            g.arms.row(
                i,
                ArmKey {
                    contact: contact.instance_id().to_i64(),
                    arsenal: id_of(&arsenal),
                    revision,
                    slot: id_of(&slot),
                },
            );
        }
    }
    Some(controlled)
}
