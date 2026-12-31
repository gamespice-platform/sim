//! `GSSimNetPullRoster`: every player's net pull in one call. It keeps each net's row in `GSSimFpsNetPullBatch`, writes
//! its weapon, widths and vitals again when one moved, its movement every pull, and a peer's exact copy with it. Only a
//! net with another pull of its own, or with parts this cannot read, goes back to Fatal Contact's `fc_player_net.gd`.

use crate::fitting_code::{self, FittingNames};
use crate::net_pull_batch::{
    GSSimFpsNetPullBatch, REST_STRIDE, WEAPON_WRITE, read_held, write_changed,
};
use crate::net_pull_exact::{Carried, ExactNames, own_copy};
use crate::net_pull_states::Movement;
use crate::own_pull::modifier_mask;
use crate::player_state::GSSimPlayerState;
use crate::roster_tick::{field, is, put};
use godot::builtin::AnyArray;
use godot::global::is_same;
use godot::prelude::*;
use gs_sim_motor::net_pull_batch::RESIDENT_COLUMNS;
use std::collections::{HashMap, HashSet};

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
    player, bridge, identity, net_chute, _batched_tick, _velocity_var, _config, _native_pull, _wire_built,
    _wire_config, _wire, _wire_for, is_authoritative, owner_peer_id,
    // A player and what it holds.
    weapons, controller, state, state_row, health, _command, _view_owed, windup, blinded, challenge, challenge_value,
    chute_worn, aiming, net_aiming, app_points_on, app_points, beacon, flashlight, protected_view, invulnerable_view, alive, armour, yaw, pitch,
    // A weapon rig and its arsenal.
    arsenal, fire_seq, fire_kind, charge_shown, _revision_box, _current, _reloading, _switch_done_tick,
    attachments, fitting, fire_mode_index, magazine, def, ammo_type, id,
    // A state and its row.
    _f, stamina, stamina_exhausted, stamina_delay_left, modifiers, slot, _table,
}

/// A weapon as its row was written from: `[revision, slot, reloading, switching, fire_seq, fire_kind]` and
/// `[charge, windup]`.
type Weapon = ([i64; 6], [f64; 2]);
/// The vitals and flags as they were written: `[flags, challenge, challenge_value, app_points]` and `[health, armour]`.
type Rest = ([i64; 4], [f64; 2]);

/// What was last written of a net, and the tick of the pull that did it: another in `_batched_tick` means something else
/// wrote the fields since.
struct Kept {
    handle: i64,
    wire: [f64; 4],
    /// The weapon written and the arsenal it is from; `None` for one to write every pull.
    weapon: Option<(Weapon, InstanceId)>,
    /// The vitals written, for this identity and owner.
    rest: Option<Rest>,
    identity: InstanceId,
    owner: i64,
    pulled: i64,
    /// A played player's carry words as last built.
    carried: Carried,
}

/// The pull of one net, read before anything is written.
struct Pull {
    movement: Movement,
    aim: [f64; 2],
    /// Whether the player's last turn left that aim in the state table.
    seen: bool,
    wire: [f64; 4],
    owner: i64,
    identity: Gd<Object>,
    gun: Option<Gun>,
    /// Whether anything of `rest` moved.
    rested: bool,
    rest: Rest,
}

/// A weapon row to write: what it was built from, `write_weapon`'s values and the held def's id.
struct Gun {
    from: Weapon,
    /// The arsenal `from` tells apart, or `None` where the player holds another than his rig.
    arsenal: Option<InstanceId>,
    row: [f64; WEAPON_WRITE],
    id: StringName,
}

/// How a net's pull goes.
// One per player per pull, on the stack: a box would allocate for each.
#[allow(clippy::large_enum_variant)]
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
    #[init(val = Callable::invalid())]
    fitted: Callable,
    plain: HashMap<InstanceId, bool>,
    kept: HashMap<InstanceId, Kept>,
    #[init(val = ExactNames::new())]
    exact: ExactNames,
    #[init(val = FittingNames::new())]
    fittings: FittingNames,
    /// The wire table of the carry words; a game that gave none has its script asked for them.
    ids: Option<Array<StringName>>,
    /// The batch that has the kept rows.
    batch: Option<Gd<GSSimFpsNetPullBatch>>,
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
    }

    /// [param fitted] gives an arsenal's weapon slot the number its fitting has on the wire. Without it a player whose
    /// weapon has a fitting is the script's to pull.
    #[func]
    fn code_fittings(&mut self, fitted: Callable) {
        crate::calls::hit("GSSimNetPullRoster.code_fittings");
        self.fitted = fitted;
    }

    /// [param ids], the wire table of the carry words, given before a [method pull]: with it no script is asked what a
    /// played player carries.
    #[func]
    pub(crate) fn carry_table(&mut self, ids: Array<StringName>) {
        crate::calls::hit("GSSimNetPullRoster.carry_table");
        let same = |k: &Array<StringName>| is_same(&k.to_variant(), &ids.to_variant());
        if !self.ids.as_ref().is_some_and(same) {
            self.ids = Some(ids);
            for kept in self.kept.values_mut() {
                kept.carried = None;
            }
        }
    }

    /// Lets go of every net's row.
    #[func]
    pub(crate) fn clear(&mut self) {
        crate::calls::hit("GSSimNetPullRoster.clear");
        if let Some(batch) = &mut self.batch {
            let mut batch = batch.bind_mut();
            for (_, kept) in self.kept.drain() {
                batch.untrack(kept.handle);
            }
        }
        self.kept.clear();
    }

    /// Pulls [param nets] for [param tick] into [param batch], their movement from [param table]. [param gates]: 1 while
    /// [param bridge]'s snapshot is due, 2 to leave the players nobody plays alone when it is not, 4 while sub-quantum
    /// changes are held, 8 while [param table] keeps the aims the players' turns left. Returns the indexes left for the
    /// script to pull whole; those it did carry [param tick] in `_batched_tick`. Any other writer of a net's fields says
    /// so by changing that. A net no longer in [param nets] loses its row.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pull(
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
        (self.pulled, self.views) = (0, 0);
        if self.batch.as_ref() != Some(&batch) {
            self.clear();
            self.batch = Some(batch.clone());
        }
        let mut batch = batch;
        let mut left = PackedInt32Array::new();
        let mut seen = HashSet::with_capacity(self.kept.len());
        for (i, net) in nets.iter_shared().enumerate() {
            let Ok(mut net) = net.try_to::<Gd<Object>>() else {
                left.push(i as i32);
                continue;
            };
            seen.insert(net.instance_id());
            let done = match self.way(&net, &now) {
                Way::Idle => continue,
                Way::Script => false,
                Way::Here(pull) => self.write(&mut batch, &mut net, pull, tick, timer_scale),
            };
            if !done {
                if let Some(kept) = self.kept.remove(&net.instance_id()) {
                    batch.bind_mut().untrack(kept.handle);
                }
                left.push(i as i32);
            }
        }
        if self.kept.len() > seen.len() || self.kept.keys().any(|id| !seen.contains(id)) {
            let mut batch = batch.bind_mut();
            self.kept.retain(|id, kept| {
                let stays = seen.contains(id);
                if !stays {
                    batch.untrack(kept.handle);
                }
                stays
            });
        }
        left
    }

    /// Whether every net with stock hooks is pulled whole here: the first pull, the exact copy and the carry mask too.
    /// A library without this leaves those to a script gather Fatal Contact no longer has.
    #[func]
    fn whole(&self) -> bool {
        crate::calls::hit("GSSimNetPullRoster.whole");
        true
    }

    /// For a game built before [method whole], which asked for the owned players' exact copies here: always done.
    #[func]
    fn own_copies(&mut self, _floats: i64) -> bool {
        crate::calls::hit("GSSimNetPullRoster.own_copies");
        true
    }

    /// For the same game: the nets whose exact copy is left to the script, always none.
    #[func]
    fn owners(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimNetPullRoster.owners");
        PackedInt32Array::new()
    }

    /// How many nets the last [method pull] pulled.
    #[func]
    pub(crate) fn pulled(&self) -> i64 {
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
        #[cfg(feature = "motor")]
        static ROSTER: crate::stock::Stock =
            crate::stock::Stock::new("fc_net_pull_roster.gd", &["_is_plain"]);
        #[cfg(feature = "motor")]
        if self
            .is_plain
            .method_name()
            .is_some_and(|m| m == "_is_plain")
            && self
                .is_plain
                .object()
                .is_some_and(|o| ROSTER.extends(&o) && ROSTER.own(&o) == 0)
        {
            return crate::fc_tick::player_net::stock(net, 2);
        }
        let ask = &self.is_plain;
        *self.plain.entry(script.instance_id()).or_insert_with(|| {
            ask.call(&[net.to_variant()])
                .try_to::<bool>()
                .unwrap_or(false)
        })
    }

    /// `fc_tick::asks::wants_pull`, then the script's gather; `None` where only the script can tell.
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
        let kept = self
            .kept
            .get(&net.instance_id())
            .filter(|o| o.pulled == batched);
        let player: Gd<Object> = field(net, &k.player)?;
        let gun = armed(k, &player, kept, (&self.fittings, &self.fitted))?;
        let rest = vitals(k, &player)?;
        let same = |o: &Kept| {
            o.rest == Some(rest) && o.owner == owner && o.identity == identity.instance_id()
        };
        let rested = !kept.is_some_and(same);
        let wire = if now.hold { widths(k, net)? } else { [0.0; 4] };
        let (movement, slot) = moved(k, &player, now)?;
        let (aim, seen) = aimed(k, &player, slot, now)?;
        Some(Way::Here(Pull {
            movement,
            aim,
            seen,
            wire,
            owner,
            identity,
            gun,
            rested,
            rest,
        }))
    }

    /// Writes one pull. False where the script must pull the net after all; it writes every field again.
    fn write(
        &mut self,
        batch: &mut Gd<GSSimFpsNetPullBatch>,
        net: &mut Gd<Object>,
        p: Pull,
        tick: i64,
        timer_scale: f64,
    ) -> bool {
        let id = net.instance_id();
        let batched: Option<i64> = field(net, &self.k._batched_tick);
        let mut batch = batch.bind_mut();
        batch.name_fields();
        let batch = &mut *batch;
        if let Some(old) = self.kept.get(&id)
            && Some(old.pulled) != batched
        {
            batch.untrack(old.handle);
            self.kept.remove(&id);
        }
        let kept = self.kept.entry(id).or_insert_with(|| Kept {
            handle: batch.track(net.clone()),
            // No width is this, so the first pull writes them.
            wire: [f64::NAN; 4],
            weapon: None,
            rest: None,
            identity: p.identity.instance_id(),
            owner: p.owner,
            pulled: tick,
            carried: None,
        });
        let handle = kept.handle;
        if p.wire != kept.wire {
            if !batch.write_wire(handle, PackedFloat64Array::from(&p.wire)) {
                return false;
            }
            kept.wire = p.wire;
        }
        if let Some(gun) = p.gun {
            if !batch.write_weapon(handle, PackedFloat64Array::from(&gun.row), gun.id) {
                return false;
            }
            kept.weapon = gun.arsenal.map(|a| (gun.from, a));
        }
        let names = &batch.names;
        let Some(t) = batch.rows.get_mut(handle as usize).and_then(Option::as_mut) else {
            return false;
        };
        let held = t.row.held().unwrap_or_else(|| read_held(&t.net, names));
        let (row, loose) = &p.movement;
        let (now, changed) = t.row.step(row, loose, held, timer_scale);
        write_changed(&mut t.net, names, &now, changed);
        if p.rested {
            let row = PackedFloat64Array::from(&rest_row(&p.rest, p.owner != 0));
            if !batch.write_rest(handle, row, Some(p.identity.clone())) {
                return false;
            }
            put(net, &self.k.net_chute, p.rest.0[0] >> CHUTE_BIT & 1 != 0);
            put(net, &self.k.net_aiming, p.rest.0[0] >> AIM_BIT & 1 != 0);
            (kept.rest, kept.owner) = (Some(p.rest), p.owner);
            kept.identity = p.identity.instance_id();
        }
        batch.set_aim(handle, p.aim);
        if p.owner != 0 && !own_copy(&self.exact, net, self.ids.as_ref(), &mut kept.carried) {
            return false;
        }
        kept.pulled = tick;
        put(net, &self.k._batched_tick, tick);
        self.pulled += 1;
        self.views += i64::from(p.seen);
        true
    }
}

/// `FcNetPullNative._wire_for`'s widths, which that script builds once per declaration; `None` where only it can hold.
fn widths(k: &Names, net: &Gd<Object>) -> Option<[f64; 4]> {
    let mut own: Gd<Object> = field(net, &k._native_pull)?;
    let config = field::<Gd<Object>>(net, &k._velocity_var)
        .and_then(|v| v.get(&k._config).object_id_unchecked());
    let built = field(&own, &k._wire_built) == Some(true)
        && own.get(&k._wire_config).object_id_unchecked() == config;
    let wire: PackedFloat64Array = if built {
        field(&own, &k._wire)?
    } else {
        own.call(&k._wire_for, &[net.to_variant()]).try_to().ok()?
    };
    wire.as_slice().try_into().ok()
}

/// The weapon row to write, or `Some(None)` while the last one stands; `None` for the script. An arsenal's revision covers
/// the slot's def, magazine, fire mode and fitting and the ammo pools.
fn armed(
    k: &Names,
    player: &Gd<Object>,
    kept: Option<&Kept>,
    (fittings, fitted): (&FittingNames, &Callable),
) -> Option<Option<Gun>> {
    let rig: Gd<Object> = field(player, &k.weapons)?;
    let a: Gd<Object> = field(&rig, &k.arsenal)?;
    let revision = field::<VarArray>(&a, &k._revision_box)?.get(0)?;
    let from: Weapon = (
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
    if kept.is_some_and(|o| o.weapon == Some((from, a.instance_id()))) {
        return Some(None);
    }
    let ([_, at, reloading, switching, seq, kind], [charge, windup]) = from;
    let mut row = [0.0; WEAPON_WRITE];
    row[0] = at as f64;
    row[5..9].copy_from_slice(&[seq as f64, kind as f64, charge, windup]);
    row[10..].copy_from_slice(&[reloading as f64, switching as f64]);
    let mut id = StringName::default();
    let held = crate::held_slot::current(&a);
    if !held.is_nil() && held.object_id_unchecked().is_some() {
        let s: Gd<Object> = held.try_to().ok()?;
        let def: Gd<Object> = field(&s, &k.def)?;
        let reserve = crate::held_slot::reserve(&a, &def.get(&k.ammo_type))?;
        row[1] = 1.0;
        row[2] = field::<i64>(&s, &k.fire_mode_index)? as f64;
        row[3] = field::<i64>(&s, &k.magazine)? as f64;
        row[4] = reserve as f64;
        let bare = |o: &Gd<Object>, name| o.get(name).object_id_unchecked().is_none();
        if !bare(&a, &k.attachments) && !bare(&s, &k.fitting) {
            if !fitted.is_valid() {
                return None;
            }
            let code = match fitting_code::code(fittings, &a, &s) {
                Some(code) => code,
                None => fitted.call(&[a.to_variant(), held]).try_to().ok()?,
            };
            row[9] = code as f64;
        }
        id = field(&def, &k.id)?;
    }
    // The held weapon's name is the player's own arsenal's; one that is not his rig's has a revision of its own.
    let own = player.get(&k.arsenal);
    let arsenal = is(&own, a.instance_id()).then(|| a.instance_id());
    if arsenal.is_none() {
        let def = own.try_to::<Gd<Object>>().ok();
        let def = def.and_then(|o| {
            crate::held_slot::current_def(&o)
                .try_to::<Gd<Object>>()
                .ok()
        });
        id = def.map_or(Some(StringName::default()), |d| field(&d, &k.id))?;
    }
    Some(Some(Gun {
        from,
        arsenal,
        row,
        id,
    }))
}

/// The row `write_rest` takes.
fn rest_row(rest: &Rest, owned: bool) -> [f64; REST_STRIDE] {
    let ([flags, challenge, value, points], [health, armour]) = *rest;
    let bit = |n: i64| (flags >> n & 1) as f64;
    [
        bit(0),
        challenge as f64,
        value as f64,
        bit(1),
        points as f64,
        bit(2),
        bit(3),
        bit(4),
        bit(5),
        health,
        armour,
        bit(6),
        f64::from(u8::from(!owned)),
    ]
}

/// The parachute's bit in the vitals row's flags, past those `write_rest` reads.
const CHUTE_BIT: u32 = 7;
/// Aiming down sights: replicated so others see the gun shouldered.
const AIM_BIT: u32 = 8;

/// What `FcPlayerNet._pull_rest` writes, as it is compared.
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
    // A bit gs-sim's rest columns do not write (`pull` does); a game without parachutes has no such field.
    flags |= i64::from(field::<bool>(player, &k.chute_worn).unwrap_or(false)) << CHUTE_BIT;
    flags |= i64::from(field::<bool>(player, &k.aiming).unwrap_or(false)) << AIM_BIT;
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

/// Where `player` stands and looks, from his motor row where that is current and his state otherwise; and his table row.
fn moved(k: &Names, player: &Gd<Object>, now: &Frame) -> Option<(Movement, i32)> {
    let state: Gd<Object> = field(&field(player, &k.controller)?, &k.state)?;
    let row: Option<Gd<Object>> = field(player, &k.state_row);
    let slot = row
        .filter(|r| is(&r.get(&k._table), now.table.instance_id()))
        .and_then(|r| i32::try_from(field::<i64>(&r, &k.slot)?).ok())
        .unwrap_or(-1);
    let modifiers: Array<Vector2i> = field(&state, &k.modifiers)?;
    let loose = [
        field(&state, &k.pitch)?,
        field(&state, &k.stamina)?,
        f64::from(u8::from(field::<bool>(&state, &k.stamina_exhausted)?)),
        field(&state, &k.stamina_delay_left)?,
        modifier_mask(modifiers.iter_shared().map(|e| e.x)) as f64,
    ];
    let held: PackedFloat64Array = field(&state, &k._f)?;
    let columns = held.as_slice().first_chunk::<RESIDENT_COLUMNS>()?;
    if slot >= 0 && loose[1..] == [1.0, 0.0, 0.0, 0.0] {
        // Bound for the read alone: a net object's setter may push into the table.
        let view = [columns[gs_sim_motor::cols::YAW], loose[0]];
        if let Some(movement) = now.table.bind().movement(slot, view) {
            return Some((movement, slot));
        }
    }
    Some(((*columns, loose), slot))
}

/// `FcPlayer.aim_direction`'s yaw and pitch, and whether the player's last turn left them in the state table.
fn aimed(k: &Names, player: &Gd<Object>, slot: i32, now: &Frame) -> Option<([f64; 2], bool)> {
    if field::<bool>(player, &k._view_owed)? {
        // The script takes the view itself when the table has none.
        let slot = usize::try_from(slot).ok().filter(|_| now.views)?;
        return Some((now.table.bind().views.aim(slot)?, true));
    }
    let command: Gd<Object> = field(player, &k._command)?;
    Some((
        [field(&command, &k.yaw)?, field(&command, &k.pitch)?],
        false,
    ))
}
