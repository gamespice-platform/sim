//! `GSSimNetPullRoster`: the players' net pulls gathered here for those whose weapon row and vitals stand as
//! `GSSimFpsNetPullBatch` last wrote them. Fatal Contact's `fc_net_pull_batch.gd` with `fc_net_pull_row.gd` is the
//! specification; a net with anything to rewrite goes back to them untouched.

use crate::net_pull_batch::{GSSimFpsNetPullBatch, read_held, write_changed};
use crate::player_state::GSSimPlayerState;
use crate::roster_tick::{field, is, put};
use godot::builtin::AnyArray;
use godot::prelude::*;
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
    // A net object, its declared velocity and its per-player pull.
    player, bridge, identity, _batched_tick, _pull_row, _velocity_var, _config, _native_pull, _wire_built,
    _wire_config, _wire, is_authoritative, owner_peer_id,
    // A player and what it holds.
    weapons, controller, state, state_row, health, _command, _view_owed, windup, blinded, challenge, challenge_value,
    app_points_on, app_points, beacon, flashlight, protected_view, invulnerable_view, alive, armour, yaw, pitch,
    // A weapon rig and its arsenal.
    arsenal, fire_seq, fire_kind, charge_shown, _revision_box, _current, _reloading, _switch_done_tick,
    // A state and its row.
    _f, stamina, stamina_exhausted, stamina_delay_left, modifiers, slot, _table,
    // The script's row of a net.
    handle, wire, revision, reloading, switching, charge, flags, owner_peer,
}

/// A weapon as its row was written from: `[revision, slot, reloading, switching, fire_seq, fire_kind]` and
/// `[charge, windup]`.
type Weapon = ([i64; 6], [f64; 2]);
/// The vitals and flags as they were written: `[flags, challenge, challenge_value, app_points]` and `[health, armour]`.
type Rest = ([i64; 4], [f64; 2]);

/// What the script's row of a net says was last written, and the tick of the pull this copy was good for.
struct Kept {
    row: Gd<Object>,
    handle: usize,
    weapon: Weapon,
    arsenal: Option<InstanceId>,
    rest: Rest,
    identity: Option<InstanceId>,
    owner: i64,
    pulled: i64,
}

/// The pull of one net, read before anything is written.
struct Pull {
    handle: usize,
    slot: i32,
    view: [f64; 2],
    /// The player's own aim, or `None` while its last turn left it in the state table.
    aim: Option<[f64; 2]>,
    owned: bool,
}

/// How a net's pull goes.
enum Way {
    /// Nobody reads it this tick.
    Idle,
    Script,
    Here(Pull),
}

/// One tick's callers' values.
struct Frame<'a> {
    tick: i64,
    due: bool,
    idle: bool,
    hold: bool,
    views: bool,
    bridge: Option<InstanceId>,
    table: &'a Gd<GSSimPlayerState>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetPullRoster {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    plain: HashMap<InstanceId, bool>,
    kept: HashMap<InstanceId, Kept>,
    owners: PackedInt32Array,
    pulled: i64,
    views: i64,
}

#[godot_api]
impl GSSimNetPullRoster {
    /// [param is_plain] answers whether a net (asked once per script) pulls as the stock one does.
    #[func]
    fn setup(&mut self, is_plain: Callable) {
        crate::calls::hit("GSSimNetPullRoster.setup");
        self.is_plain = is_plain;
        self.plain.clear();
        self.kept.clear();
    }

    /// Lets go of every net's row.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimNetPullRoster.clear");
        self.kept.clear();
    }

    /// Pulls [param nets] for [param tick] into [param batch], their movement from [param table]. [param gates]: 1 while
    /// [param bridge]'s snapshot is due, 2 to leave the players nobody plays alone when it is not, 4 while sub-quantum
    /// changes are held, 8 while [param table] keeps the aims the players' turns left. Returns the indexes left for the
    /// script, untouched; those it did carry [param tick] in `_batched_tick`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn pull(
        &mut self,
        nets: AnyArray,
        tick: i64,
        bridge: Option<Gd<Object>>,
        batch: Gd<GSSimFpsNetPullBatch>,
        table: Gd<GSSimPlayerState>,
        gates: i64,
        timer_scale: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimNetPullRoster.pull");
        let now = Frame {
            tick,
            due: gates & 1 != 0,
            idle: gates & 2 != 0,
            hold: gates & 4 != 0,
            views: gates & 8 != 0,
            bridge: bridge.map(|b| b.instance_id()),
            table: &table,
        };
        self.owners.clear();
        (self.pulled, self.views) = (0, 0);
        let mut batch = batch;
        let mut left = PackedInt32Array::new();
        for (i, net) in nets.iter_shared().enumerate() {
            let Ok(mut net) = net.try_to::<Gd<Object>>() else {
                left.push(i as i32);
                continue;
            };
            let pull = match self.way(&net, &now) {
                Way::Idle => continue,
                Way::Script => None,
                Way::Here(pull) => Some(pull),
            };
            let Some(pull) = pull.filter(|p| write(&mut batch, p, &table, timer_scale)) else {
                left.push(i as i32);
                continue;
            };
            put(&mut net, &self.k._batched_tick, tick);
            if let Some(kept) = self.kept.get_mut(&net.instance_id()) {
                kept.pulled = tick;
            }
            self.pulled += 1;
            self.views += i64::from(pull.aim.is_none());
            if pull.owned {
                self.owners.push(i as i32);
            }
        }
        left
    }

    /// The indexes of the last [method pull] that a peer plays: their exact copy and carry mask are the caller's.
    #[func]
    fn owners(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimNetPullRoster.owners");
        self.owners.clone()
    }

    /// How many nets the last [method pull] pulled.
    #[func]
    fn pulled(&self) -> i64 {
        crate::calls::hit("GSSimNetPullRoster.pulled");
        self.pulled
    }

    /// How many of those took the aim their turn left in the state table.
    #[func]
    fn views(&self) -> i64 {
        crate::calls::hit("GSSimNetPullRoster.views");
        self.views
    }
}

impl GSSimNetPullRoster {
    fn way(&mut self, net: &Gd<Object>, now: &Frame) -> Way {
        if !self.stock(net) || net.get(&self.k.bridge).object_id_unchecked() != now.bridge {
            return Way::Script;
        }
        self.read(net, now).unwrap_or(Way::Script)
    }

    fn stock(&mut self, net: &Gd<Object>) -> bool {
        let Some(script) = net.get_script() else {
            return false;
        };
        let ask = &self.is_plain;
        *self.plain.entry(script.instance_id()).or_insert_with(|| {
            ask.call(&[net.to_variant()])
                .try_to::<bool>()
                .unwrap_or(false)
        })
    }

    /// `batch_wants`, then the script's gather; `None` where only the script can tell.
    fn read(&mut self, net: &Gd<Object>, now: &Frame) -> Option<Way> {
        let k = &self.k;
        let batched: i64 = field(net, &k._batched_tick)?;
        if batched == now.tick {
            return Some(Way::Idle);
        }
        let identity: Gd<Object> = field(net, &k.identity)?;
        let owner: i64 = field(&identity, &k.owner_peer_id)?;
        if !field::<bool>(&identity, &k.is_authoritative)? || (!now.due && now.idle && owner == 0) {
            return Some(Way::Idle);
        }
        let row = net.get(&k._pull_row);
        let id = net.instance_id();
        // Any pull of the script's stamps the net, and may have rewritten the row.
        let current = self
            .kept
            .get(&id)
            .is_some_and(|o| o.pulled == batched && is(&row, o.row.instance_id_unchecked()));
        if !current {
            self.kept.remove(&id);
            let fresh = keep(k, net, row.try_to().ok()?, batched, now.hold)?;
            self.kept.insert(id, fresh);
        }
        let kept = self.kept.get(&id)?;
        if owner != kept.owner || kept.identity != Some(identity.instance_id()) {
            return None;
        }
        let player: Gd<Object> = field(net, &k.player)?;
        if !wired(k, net, now.hold) || !armed(k, &player, kept)? || vitals(k, &player)? != kept.rest
        {
            return None;
        }
        let pull = moved(k, &player, now)?;
        Some(Way::Here(Pull {
            handle: kept.handle,
            owned: owner != 0,
            ..pull
        }))
    }
}

/// Copies the script's `row`; `None` when it is not what the net's next pull would find.
fn keep(k: &Names, net: &Gd<Object>, row: Gd<Object>, pulled: i64, hold: bool) -> Option<Kept> {
    let flags: i64 = field(&row, &k.flags)?;
    let wire: PackedFloat64Array = field(&row, &k.wire)?;
    if flags < 0 || wire.is_empty() {
        return None;
    }
    let widths = if hold {
        field::<PackedFloat64Array>(&field(net, &k._native_pull)?, &k._wire)?
    } else {
        PackedFloat64Array::from(&[0.0; 4])
    };
    if widths != wire {
        return None;
    }
    Some(Kept {
        handle: usize::try_from(field::<i64>(&row, &k.handle)?).ok()?,
        weapon: (
            [
                field(&row, &k.revision)?,
                field(&row, &k.slot)?,
                i64::from(field::<bool>(&row, &k.reloading)?),
                i64::from(field::<bool>(&row, &k.switching)?),
                field(&row, &k.fire_seq)?,
                field(&row, &k.fire_kind)?,
            ],
            [field(&row, &k.charge)?, field(&row, &k.windup)?],
        ),
        arsenal: row.get(&k.arsenal).object_id_unchecked(),
        rest: (
            [
                flags,
                field(&row, &k.challenge)?,
                field(&row, &k.challenge_value)?,
                field(&row, &k.app_points)?,
            ],
            [field(&row, &k.health)?, field(&row, &k.armour)?],
        ),
        identity: row.get(&k.identity).object_id_unchecked(),
        owner: field(&row, &k.owner_peer)?,
        pulled,
        row,
    })
}

/// Whether the net's wire widths are the ones built last.
fn wired(k: &Names, net: &Gd<Object>, hold: bool) -> bool {
    if !hold {
        return true;
    }
    let Some(own) = field::<Gd<Object>>(net, &k._native_pull) else {
        return false;
    };
    let config = field::<Gd<Object>>(net, &k._velocity_var)
        .and_then(|v| v.get(&k._config).object_id_unchecked());
    field(&own, &k._wire_built) == Some(true)
        && own.get(&k._wire_config).object_id_unchecked() == config
}

/// Whether `player` holds the weapon its row was written from.
fn armed(k: &Names, player: &Gd<Object>, kept: &Kept) -> Option<bool> {
    let rig: Gd<Object> = field(player, &k.weapons)?;
    let a: Gd<Object> = field(&rig, &k.arsenal)?;
    if kept.arsenal != Some(a.instance_id()) {
        return Some(false);
    }
    let revision = field::<VarArray>(&a, &k._revision_box)?.get(0)?;
    let weapon = (
        [
            revision.try_to::<i64>().ok()?,
            field(&a, &k._current)?,
            i64::from(field::<bool>(&a, &k._reloading)?),
            i64::from(field::<i64>(&a, &k._switch_done_tick)? >= 0),
            field(&rig, &k.fire_seq)?,
            field(&rig, &k.fire_kind)?,
        ],
        [field(&rig, &k.charge_shown)?, field(player, &k.windup)?],
    );
    Some(weapon == kept.weapon)
}

/// The values `Row.sync_rest` compares.
fn vitals(k: &Names, player: &Gd<Object>) -> Option<Rest> {
    let body: Gd<Object> = field(player, &k.health)?;
    let mut flags = i64::from(field::<bool>(&body, &k.alive)?) << 6;
    let bits = [
        &k.blinded,
        &k.app_points_on,
        &k.beacon,
        &k.flashlight,
        &k.protected_view,
        &k.invulnerable_view,
    ];
    for (bit, name) in bits.into_iter().enumerate() {
        flags |= i64::from(field::<bool>(player, name)?) << bit;
    }
    Some((
        [
            flags,
            field(player, &k.challenge)?,
            field(player, &k.challenge_value)?,
            field(player, &k.app_points)?,
        ],
        [field(&body, &k.health)?, field(&body, &k.armour)?],
    ))
}

/// Where `player` stands and looks, for one whose motor row says the rest; its handle and owner are the caller's.
fn moved(k: &Names, player: &Gd<Object>, now: &Frame) -> Option<Pull> {
    let state: Gd<Object> = field(&field(player, &k.controller)?, &k.state)?;
    let row: Gd<Object> = field(player, &k.state_row)?;
    let slot = i32::try_from(field::<i64>(&row, &k.slot)?).ok()?;
    if slot < 0
        || !is(&row.get(&k._table), now.table.instance_id())
        || field::<f64>(&state, &k.stamina)? != 1.0
        || field::<bool>(&state, &k.stamina_exhausted)?
        || field::<f64>(&state, &k.stamina_delay_left)? != 0.0
        || !state
            .get(&k.modifiers)
            .try_to::<AnyArray>()
            .ok()?
            .is_empty()
    {
        return None;
    }
    let cols: PackedFloat64Array = field(&state, &k._f)?;
    let view = [cols.get(gs_sim_motor::cols::YAW)?, field(&state, &k.pitch)?];
    let aim = if field::<bool>(player, &k._view_owed)? {
        // The script takes the view itself when the table has none.
        let left = now.table.bind().views.aim(slot as usize);
        if !now.views || left.is_none() {
            return None;
        }
        None
    } else {
        let command: Gd<Object> = field(player, &k._command)?;
        Some([field(&command, &k.yaw)?, field(&command, &k.pitch)?])
    };
    Some(Pull {
        handle: 0,
        slot,
        view,
        aim,
        owned: false,
    })
}

/// Writes one pull as `pull_states` and `write_aims` do; false, writing nothing, for a motor row the script has changed
/// since or a handle not tracked.
fn write(
    batch: &mut Gd<GSSimFpsNetPullBatch>,
    p: &Pull,
    table: &Gd<GSSimPlayerState>,
    timer_scale: f64,
) -> bool {
    // Bound for the reads alone: a net object's setter may push into the table.
    let (movement, left) = {
        let table = table.bind();
        (
            table.movement(p.slot, p.view),
            table.views.aim(p.slot as usize),
        )
    };
    let Some((row, loose)) = movement else {
        return false;
    };
    let mut batch = batch.bind_mut();
    batch.name_fields();
    let batch = &mut *batch;
    let names = &batch.names;
    let Some(t) = batch.rows.get_mut(p.handle).and_then(Option::as_mut) else {
        return false;
    };
    let held = t.row.held().unwrap_or_else(|| read_held(&t.net, names));
    let (now, changed) = t.row.step(&row, &loose, held, timer_scale);
    write_changed(&mut t.net, names, &now, changed);
    if let Some(aim) = p.aim.or(left) {
        batch.set_aim(p.handle as i64, aim);
    }
    true
}
