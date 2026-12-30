//! `GSSimFcLateFires`: the taps and releases whose command reached Fatal Contact's server after its tick, or was dropped
//! past the input buffer's capacity, kept per peer and fired on a later command with the view the shooter drew.

use crate::any_dict::array;
use crate::roster_tick::{add, field, put};
use godot::builtin::{AnyArray, VarDictionary};
use godot::prelude::*;
use std::collections::{BTreeMap, HashMap, VecDeque};

type Obj = Gd<Object>;

/// `GSWeaponCommand.BUTTON_ATTACK` and `BUTTON_AIM`.
const ATTACK: i64 = 1;
const AIM: i64 = 1 << 8;
/// `FcNetBridge.LATE_FIRE_MAX_TICKS` and `FcGame.COLLISION_LAG_MAX_SEC`.
const LEAST_TICKS: i64 = 16;
const LAG_MAX_SEC: f64 = 0.485;
/// Releases kept per peer.
const RELEASES: usize = 4;
/// Ticks remembered per peer before those far behind the server's are forgotten, and how far behind that is.
const SEEN_MAX: usize = 256;
const SEEN_BEHIND: i64 = 128;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    fire, buttons, tick, weapon, view_lag_q, view_back, view_span, view_targets,
    game, max_unlag_ms, tick_rate, late_count, _last_consumed_tick, _inputs, duplicate_command,
    count_shot_rewind, late_fired, late_dropped, late_fire_honoured, late_fire_dropped, overflow_fires_queued,
}

/// One tap or release as its shooter drew it.
struct Shot {
    tick: i64,
    /// The tick the others were drawn at, or -1.
    view: f64,
    back: i64,
    span: i64,
    yaw: f64,
    pitch: f64,
    targets: VarDictionary,
    weapon: i64,
    aim: bool,
}

/// What a command fires for a waiting [Shot]: its fire command, and the view moved to the command's tick.
pub(crate) struct Taken {
    pub fire: Obj,
    pub lag: f64,
    pub back: i64,
    pub span: i64,
    pub yaw: f64,
    pub pitch: f64,
    pub targets: VarDictionary,
    pub tick: i64,
    pub weapon: i64,
}

#[derive(Default)]
struct Peer {
    fires: VecDeque<Shot>,
    releases: VecDeque<Shot>,
    /// Whether the trigger was down on each tick that reached the server, any copy: a resend is not a late shot.
    seen: HashMap<i64, bool>,
}

impl Peer {
    fn held(&self, tick: i64) -> bool {
        self.seen.get(&tick).copied().unwrap_or(false)
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcLateFires {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = StringName::from("move"))]
    move_: StringName,
    peers: HashMap<i64, Peer>,
}

fn int(of: &Obj, name: &StringName) -> i64 {
    field(of, name).unwrap_or(0)
}

fn lag_ticks(q: i64) -> f64 {
    if q >= 0 { q as f64 * 0.25 } else { -1.0 }
}

impl GSSimFcLateFires {
    fn buttons(&self, command: &Obj) -> i64 {
        field::<Obj>(command, &self.k.fire).map_or(0, |f| int(&f, &self.k.buttons))
    }

    fn shot(&self, command: &Obj, tick: i64, buttons: i64) -> Shot {
        let k = &self.k;
        let q = int(command, &k.view_lag_q);
        let drawn = field::<Obj>(command, &self.move_);
        let fire = field::<Obj>(command, &k.fire).to_variant();
        let (yaw, pitch) = drawn
            .as_ref()
            .map_or((0.0, 0.0), |m| crate::shot_aim::aimed_along(m, &fire));
        let targets: VarArray = field(command, &k.view_targets).unwrap_or_default();
        Shot {
            tick,
            view: if q >= 0 {
                tick as f64 - lag_ticks(q)
            } else {
                -1.0
            },
            back: int(command, &k.view_back),
            span: int(command, &k.view_span),
            yaw,
            pitch,
            targets: super::net_input::pairs_of(&targets, tick),
            weapon: int(command, &k.weapon),
            aim: buttons & AIM != 0,
        }
    }

    /// `FcNetBridge.late_fire_max_ticks`.
    fn window(&self, bridge: &Obj) -> i64 {
        let Some(game) = field::<Obj>(bridge, &self.k.game) else {
            return LEAST_TICKS;
        };
        let ms: f64 = field(&game, &self.k.max_unlag_ms).unwrap_or(0.0);
        if ms <= 0.0 {
            return LEAST_TICKS;
        }
        let rate = int(&game, &self.k.tick_rate) as f64;
        LEAST_TICKS.max(((ms * 0.001).min(LAG_MAX_SEC) * rate).ceil() as i64)
    }

    /// Counts a late shot fired or dropped, on the bridge and in the game's rewind counts, so a dropped one is never silent.
    fn count(&self, bridge: &mut Obj, honoured: bool) {
        let k = &self.k;
        let (here, there) = if honoured {
            (&k.late_fire_honoured, &k.late_fired)
        } else {
            (&k.late_fire_dropped, &k.late_dropped)
        };
        add(bridge, here, 1);
        if let Some(mut game) = field::<Obj>(bridge, &k.game) {
            game.call(&k.count_shot_rewind, &[there.to_variant()]);
        }
    }

    fn taken(&self, shot: Shot, fire: Obj, tick: i64, command: &Obj) -> Taken {
        let k = &self.k;
        let whole = shot.back >= 0;
        Taken {
            fire,
            lag: if shot.view >= 0.0 {
                tick as f64 - shot.view
            } else {
                lag_ticks(int(command, &k.view_lag_q))
            },
            back: if whole {
                shot.back + tick - shot.tick
            } else {
                int(command, &k.view_back)
            },
            span: if whole {
                shot.span
            } else {
                int(command, &k.view_span)
            },
            yaw: shot.yaw,
            pitch: shot.pitch,
            targets: shot.targets,
            tick: shot.tick,
            weapon: shot.weapon,
        }
    }

    /// What [param command], applied on [param tick], fires for a tap or a release of [param peer] that waits.
    /// [param was_held]: the trigger was down on the command applied before it.
    pub(crate) fn take(
        &mut self,
        bridge: &mut Obj,
        peer: i64,
        tick: i64,
        command: &Obj,
        was_held: bool,
    ) -> Option<Taken> {
        let waiting = self.peers.get(&peer)?;
        let release = was_held && !waiting.releases.is_empty();
        if waiting.fires.is_empty() && !release {
            return None;
        }
        let window = self.window(bridge);
        let pressed = self.buttons(command) & ATTACK != 0;
        let at = int(command, &self.k.tick);
        if let Some(shot) = self.next_fire(bridge, peer, (tick, at), window, pressed) {
            self.count(bridge, true);
            let mut fire = field::<Obj>(command, &self.k.fire)?
                .call(&self.k.duplicate_command, &[])
                .try_to::<Obj>()
                .ok()?;
            // Down the sights as the tap was, not as the command it rides on: a scoped shot otherwise took the hip cone here.
            let buttons = (int(&fire, &self.k.buttons) | ATTACK) & !AIM;
            put(
                &mut fire,
                &self.k.buttons,
                buttons | if shot.aim { AIM } else { 0 },
            );
            return Some(self.taken(shot, fire, tick, command));
        }
        if !release || pressed {
            return None;
        }
        let waiting = self.peers.get_mut(&peer)?;
        let mut found = None;
        while waiting.releases.front().is_some_and(|r| r.tick < at) {
            let entry = waiting.releases.pop_front()?;
            if tick - entry.tick < window {
                found = Some(entry);
            }
        }
        let shot = found?;
        // The shooter pressed again between that release and this command: this release is another one, on time.
        if (shot.tick + 1..at).any(|t| waiting.held(t)) {
            return None;
        }
        let fire = field::<Obj>(command, &self.k.fire)?;
        Some(self.taken(shot, fire, tick, command))
    }

    /// The oldest tap of [param peer] when the command for `ticks.1`, applied on `ticks.0`, is to fire it.
    fn next_fire(
        &mut self,
        bridge: &mut Obj,
        peer: i64,
        ticks: (i64, i64),
        window: i64,
        pressed: bool,
    ) -> Option<Shot> {
        let (tick, at) = ticks;
        let mut old = 0;
        let queue = &mut self.peers.get_mut(&peer)?.fires;
        while queue.front().is_some_and(|s| tick - s.tick >= window) {
            queue.pop_front();
            old += 1;
        }
        for _ in 0..old {
            self.count(bridge, false);
        }
        let waiting = self.peers.get_mut(&peer)?;
        let due = waiting.fires.front()?.tick;
        if due > tick {
            // A tap the input buffer dropped ahead of the server waits for its own tick.
            return None;
        }
        if due == tick && at == tick && pressed {
            // A resend of the dropped command came back in time and fires the tap on time itself.
            waiting.fires.pop_front();
            return None;
        }
        if pressed && !(due..at).all(|t| waiting.held(t)) {
            // A new tap of its own on this command: it fires now, and the late one waits for a command that does not.
            return None;
        }
        // Not firing, or the late tap still held (its first ticks came late, this one on time): the late tap fires, once.
        waiting.fires.pop_front()
    }
}

#[godot_api]
impl GSSimFcLateFires {
    /// Finds the taps and releases in [param batch] whose command is new here but for a tick the server has simulated:
    /// the input buffer skips such a copy without a count. Runs before the batch is pushed.
    #[func]
    pub(super) fn note(&mut self, mut bridge: Obj, peer: i64, buffer: Obj, batch: AnyArray) {
        crate::calls::hit("GSSimFcLateFires.note");
        let consumed = int_of(&buffer.get(&self.k._last_consumed_tick), -1);
        let rows: Vec<Option<(Obj, i64, i64)>> = array(batch)
            .iter_shared()
            .map(|item| {
                let command = item.try_to::<Obj>().ok()?;
                let (tick, buttons) = (int(&command, &self.k.tick), self.buttons(&command));
                Some((command, tick, buttons))
            })
            .collect();
        let mut waiting = self.peers.remove(&peer).unwrap_or_default();
        for (i, row) in rows.iter().enumerate() {
            let Some((command, tick, buttons)) = row else {
                continue;
            };
            let (tick, held) = (*tick, buttons & ATTACK != 0);
            if waiting.seen.contains_key(&tick) {
                continue;
            }
            waiting.seen.insert(tick, held);
            if consumed < 0 || tick > consumed {
                continue;
            }
            // A late tick is judged against the one before it, in this packet or an earlier one.
            let here = rows.iter().rev().flatten().find(|r| r.1 == tick - 1);
            let held_before = here.map_or_else(|| waiting.held(tick - 1), |r| r.2 & ATTACK != 0);
            if !held {
                if held_before {
                    waiting
                        .releases
                        .push_back(self.shot(command, tick, *buttons));
                    if waiting.releases.len() > RELEASES {
                        waiting.releases.pop_front();
                    }
                }
                continue;
            }
            // Only the tick the trigger went down on is the tap: one held for three late ticks is one shot. With its next
            // tick simulated on time and still held, that tick took the tap's edge and fired it.
            if held_before || (tick < consumed && waiting.held(tick + 1)) {
                continue;
            }
            if consumed - tick >= self.window(&bridge) {
                self.count(&mut bridge, false);
                if i + 1 != rows.len() {
                    // The packet's own command is counted late by the buffer.
                    add(&mut buffer, &self.k.late_count, 1);
                }
                continue;
            }
            waiting.fires.push_back(self.shot(command, tick, *buttons));
        }
        if waiting.seen.len() > SEEN_MAX {
            waiting.seen.retain(|t, _| *t >= consumed - SEEN_BEHIND);
        }
        self.peers.insert(peer, waiting);
    }

    /// Queues the taps among the commands the buffer just dropped unconsumed past its capacity (those older than its oldest
    /// now, of [param before] the push and [param batch]) for their own tick, which the server reaches on a starved command.
    #[func]
    pub(super) fn overflow(
        &mut self,
        mut bridge: Obj,
        peer: i64,
        buffer: Obj,
        before: AnyArray,
        batch: AnyArray,
    ) {
        crate::calls::hit("GSSimFcLateFires.overflow");
        let consumed = int_of(&buffer.get(&self.k._last_consumed_tick), -1);
        let oldest = array(buffer.get(&self.k._inputs)).get(0);
        let oldest = oldest.and_then(|input| input.try_to::<Obj>().ok());
        let kept_from = oldest.map_or(i64::from(i32::MAX), |o| int(&o, &self.k.tick));
        let mut dropped: BTreeMap<i64, Obj> = BTreeMap::new();
        for item in array(before)
            .iter_shared()
            .chain(array(batch).iter_shared())
        {
            let Ok(command) = item.try_to::<Obj>() else {
                continue;
            };
            let tick = int(&command, &self.k.tick);
            if tick > consumed && tick < kept_from {
                dropped.insert(tick, command);
            }
        }
        let mut waiting = self.peers.remove(&peer).unwrap_or_default();
        let mut queued = 0;
        for (&tick, command) in &dropped {
            let buttons = self.buttons(command);
            // Held across: the tick before took the edge, or the kept tick after takes it on time. A tick after that was
            // dropped too takes nothing.
            if buttons & ATTACK == 0
                || waiting.held(tick - 1)
                || (tick + 1 >= kept_from && waiting.held(tick + 1))
                || waiting.fires.iter().any(|s| s.tick == tick)
            {
                continue;
            }
            waiting.fires.push_back(self.shot(command, tick, buttons));
            queued += 1;
        }
        if queued > 0 {
            waiting.fires.make_contiguous().sort_by_key(|s| s.tick);
            add(&mut bridge, &self.k.overflow_fires_queued, queued);
        }
        self.peers.insert(peer, waiting);
    }
}

fn int_of(v: &Variant, or: i64) -> i64 {
    v.try_to::<i64>().unwrap_or(or)
}
