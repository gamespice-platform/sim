//! `GSSimFcClientTick`: a networked client's tick (`game/fc_net_bridge.gd` `client_tick`): the copies flown for
//! drawing, the command recorded, the snapshots reconciled and the tick predicted, and the packet the command is sent in.
//! gs-net's own steps are asked by name.

use std::cell::RefCell;
use std::rc::Rc;

use godot::classes::Script as GdScriptRes;
use godot::prelude::*;

use super::{NAMES, Names, Probe, Script, ask, number, tell, usec, yes};
use crate::fatal_contact::own_command::GSSimFcOwnCommand;
use crate::fc_tick::who;
use crate::gs_net::game_link::{self, Route};
use crate::gs_net::input_path::{encode_ack, keep};
use crate::gs_net::server_roster::inputs_of;
use crate::input_batch::GSSimInputBatch;
use crate::names::{alive, read, read_array, read_dict};
use crate::roster_tick::{field, put};
use crate::spectate::GSSimSpectate;
use crate::stock::Stock;

static BRIDGE: Stock = Stock::new("fc_net_bridge.gd", &["client_tick", "send_input"]);

fn client_tick(bridge: &Script, hook: u32) -> Option<Gd<GSSimFcClientTick>> {
    if BRIDGE.own(bridge) & hook != 0 || !BRIDGE.extends(bridge) {
        return None;
    }
    bridge.get("_client_native").try_to().ok()
}

pub(crate) fn predict(bridge: &Script, tick: i64, moves: Variant, fire: Variant) {
    if let Some(native) = client_tick(bridge, 1) {
        GSSimFcClientTick::tick(native, bridge.clone(), tick, moves, fire);
    } else {
        bridge
            .clone()
            .call("client_tick", &[tick.to_variant(), moves, fire]);
    }
}

pub(super) fn send(bridge: &Script, tick: i64, moves: Variant, fire: Variant) {
    if let Some(native) = client_tick(bridge, 2) {
        GSSimFcClientTick::send(native, bridge.clone(), tick, moves, fire);
    } else {
        bridge
            .clone()
            .call("send_input", &[tick.to_variant(), moves, fire]);
    }
}

/// How far behind the local player's newest state another's may fall before it is not drawn: past the slowest relevance
/// ring and a few lost packets.
const UNSENT_GAP_SEC: f64 = 1.5;
/// Ticks between looks at everyone; the hidden ones are looked at every tick, so one that is sent again shows at once.
const UNSENT_EVERY: i64 = 16;
/// The least ticks after its own a late shot is still fired, and the most seconds (`fatal_contact::late_fires`).
const LATE_FIRE_TICKS: i64 = 16;
const LAG_MAX_SEC: f64 = 0.485;
/// The trigger, in a fire command's buttons.
const ATTACK: i64 = 1;

struct Parts {
    probe: Script,
    cost: Script,
    command: Script,
    content: Script,
}

struct Inner {
    k: Rc<Names>,
    parts: Parts,
    probe: Probe,
    /// The tick a shot was last filled for, with `FcContent.weapon_places` and `FcPlayer.eye_height` as they were on it.
    shot: RefCell<Option<(i64, Variant, f64)>>,
}

/// What the trigger and the legs do this tick, as the client sampled them.
struct Orders {
    tick: i64,
    moves: Variant,
    fire: Variant,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcClientTick {
    inner: Option<Rc<Inner>>,
}

#[godot_api]
impl GSSimFcClientTick {
    /// Takes the scripts it reads: FcFrameProbe, GSFrameCost, FcNetCommand, FcPlayer (no longer read) and FcContent.
    #[func]
    fn setup(
        &mut self,
        probe: Gd<Object>,
        cost: Gd<Object>,
        command: Gd<Object>,
        _player: Gd<Object>,
        content: Gd<Object>,
    ) {
        crate::calls::hit("GSSimFcClientTick.setup");
        self.inner = Some(Rc::new(Inner {
            k: NAMES.with(Rc::clone),
            parts: Parts {
                probe,
                cost,
                command,
                content,
            },
            probe: Probe::default(),
            shot: RefCell::new(None),
        }));
    }

    /// One client tick of [param bridge]: the command is recorded in the manager's history before the predict, because a
    /// reconciliation replays that history.
    #[func(gd_self)]
    pub(crate) fn tick(
        this: Gd<Self>,
        bridge: Gd<Object>,
        tick: i64,
        moves: Variant,
        fire: Variant,
    ) {
        crate::calls::hit("GSSimFcClientTick.tick");
        let inner = this.bind().inner.clone();
        if let Some(inner) = inner {
            inner
                .probe
                .open(&inner.parts.probe, &inner.parts.cost, &inner.k);
            inner.tick(&bridge, &Orders { tick, moves, fire });
            inner.probe.close(&inner.parts.probe);
        }
    }

    /// The packet for [param tick]: the snapshot acknowledgement, then the command with the copies and taps before it.
    #[func(gd_self)]
    pub(crate) fn encode(
        this: Gd<Self>,
        bridge: Gd<Object>,
        tick: i64,
        moves: Variant,
        fire: Variant,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimFcClientTick.encode");
        let inner = this.bind().inner.clone();
        inner
            .and_then(|inner| inner.encode(&bridge, &Orders { tick, moves, fire }))
            .unwrap_or_default()
    }

    /// Sends that packet over the bridge's link, held back while `cl_latency_baseline` delays.
    #[func(gd_self)]
    pub(crate) fn send(
        this: Gd<Self>,
        bridge: Gd<Object>,
        tick: i64,
        moves: Variant,
        fire: Variant,
    ) {
        crate::calls::hit("GSSimFcClientTick.send");
        let inner = this.bind().inner.clone();
        if let Some(inner) = inner {
            inner.send(&bridge, &Orders { tick, moves, fire });
        }
    }

    /// Releases what `cl_latency_baseline` holds and is due.
    #[func(gd_self)]
    pub(crate) fn release(_this: Gd<Self>, bridge: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcClientTick.release");
        release(&bridge, delta, &NAMES.with(Rc::clone));
    }
}

/// A client drives its own clock (gs-net's `auto_tick` off), so held snapshots would wait for ever without this.
pub(super) fn release(bridge: &Script, delta: f64, k: &Names) {
    let latency = alive::<Object>(bridge, &k.net).and_then(|net| alive::<Object>(&net, &k.latency));
    if let Some(mut latency) = latency
        && crate::net_latency::busy(&latency)
    {
        crate::net_latency::advance(&mut latency, delta);
    }
}

/// The spectator's tick (`FcSpectate.client_tick`): whole here for the game's own script, asked of a developer's.
fn watch(spectate: &Script, tick: i64, k: &Names) {
    let own = spectate.get_script().is_some_and(|s| {
        s.upcast::<GdScriptRes>()
            .get_path()
            .to_string()
            .ends_with("/fc_spectate.gd")
    });
    let manager = alive::<Object>(spectate, &k.manager).filter(|_| own);
    let walk = manager
        .as_ref()
        .and_then(|m| alive::<Object>(m, &k.native))
        .and_then(|native| alive::<GSSimSpectate>(&native, &k._walk));
    match (manager, walk) {
        (Some(manager), Some(walk)) => {
            GSSimSpectate::client_step(walk, manager, tick, read_dict(spectate, &k._seen_dead));
        }
        _ => tell(spectate, &k.client_tick, &[tick.to_variant()]),
    }
}

impl Inner {
    fn tick(&self, bridge: &Script, orders: &Orders) {
        let k = &*self.k;
        put(&mut bridge.clone(), &k._tick, orders.tick);
        let Some(mut net) = alive::<Object>(bridge, &k.net).filter(|net| !yes(net, &k.is_server))
        else {
            return;
        };
        let Some(clock) = alive::<Object>(&net, &k.clock) else {
            return;
        };
        if let Some(game) = alive::<Object>(bridge, &k.game) {
            self.copies(&game, &clock, orders.tick);
        }
        self.unsent(bridge, &net, &clock);
        let Some(command) = self.command(bridge, &net, orders) else {
            return;
        };
        if let Some(mut inputs) = alive::<Object>(&net, &k._local_inputs) {
            keep(&mut inputs, &command);
        }
        // The snapshots read since the last tick, reconciled once against the newest, before this tick predicts on top.
        let started = usec();
        let predictor = alive::<Object>(&net, &k.predictor).filter(|_| self.probe.recording.get());
        let replays = |p: &Script| ask::<i64>(p, &k.replays, &[]);
        let before = predictor.as_ref().and_then(replays);
        crate::net_frame::flush_reconcile(&mut net);
        if let Some(predictor) = predictor
            && before.is_some()
            && replays(&predictor) != before
        {
            let ran = predictor.get(&k._last_replay_ticks);
            tell(&self.parts.probe, &k.count, &["replay_n".to_variant(), ran]);
        }
        self.probe.add("reconcile", started);
        let started = usec();
        // Through gs-net's predictor: it remembers the tick, and so skips the replay of a snapshot that agrees.
        crate::net_frame::predict_tick(&mut net, orders.tick, &command.to_variant());
        self.probe.add("predict", started);
        // The predict rounds the command as the wire does: the copies sent again are the rounded ones.
        if let Some(batch) = alive::<GSSimInputBatch>(bridge, &k._input_batch) {
            batch.bind().push_own(command);
        }
    }

    /// What a client that mirrors the server advances itself: the spectator, the rockets and grenades, the bullets.
    fn copies(&self, game: &Script, clock: &Script, tick: i64) {
        let k = &*self.k;
        if let Some(spectate) = alive::<Object>(game, &k.spectate) {
            watch(&spectate, tick, k);
        }
        if let Some(projectiles) = alive::<Object>(game, &k.projectiles)
            && !read_array(&projectiles, &k._live).is_empty()
        {
            let period = crate::net_clock_frame::tick_duration(clock).to_variant();
            tell(&projectiles, &k.tick, &[period]);
        }
        let now = (tick as f64).to_variant();
        let bullets = alive::<Object>(game, &k.bullet_mirrors);
        let air = alive::<Object>(game, &k.air).and_then(|air| alive::<Object>(&air, &k.clock));
        if let Some(air) = air {
            tell(&air, &k.step, &[now.clone(), game.get(&k.bullet_mirrors)]);
        }
        if let Some(bullets) = bullets
            && ask::<i64>(&bullets, &k.count, &[]).unwrap_or(0) > 0
        {
            // A new map has a new combat.
            if let Some(mut world) = alive::<Object>(game, &k._mirror_world) {
                world.set(&k.combat, &game.get(&k.combat));
            }
            tell(&bullets, &k.step, &[now]);
        }
    }

    /// Hides the players the server stopped sending, and shows the ones it sends again (`FcNetUnsent`).
    fn unsent(&self, bridge: &Script, net: &Script, clock: &Script) {
        let k = &*self.k;
        let Some(mut unsent) = alive::<Object>(bridge, &k.unsent) else {
            return;
        };
        let left = read::<i64>(&unsent, &k._until_look) - 1;
        let look = left <= 0;
        put(
            &mut unsent,
            &k._until_look,
            if look { UNSENT_EVERY } else { left },
        );
        let hidden = unsent.get(&k._hidden);
        if !look && read_array(&unsent, &k._hidden).is_empty() {
            return;
        }
        let id = |of: Option<Script>| of.map(|o| o.instance_id());
        let interpolator = alive::<Object>(net, &k.interpolator);
        if id(interpolator.clone()) != id(alive::<Object>(&unsent, &k._native_for)) {
            static UNSENT: Stock = Stock::new("fc_net_unsent.gd", &["_make_native"]);
            if UNSENT.extends(&unsent) && UNSENT.own(&unsent) == 0 {
                crate::net_unsent::configure(unsent.clone(), interpolator.clone());
            } else {
                tell(&unsent, &k._make_native, &[interpolator.to_variant()]);
            }
        }
        let Some(native) = alive::<Object>(&unsent, &k._native) else {
            return;
        };
        let gap = (UNSENT_GAP_SEC * number(&clock.get(&k.tick_rate))) as i64;
        if let Some(interpolator) = interpolator.clone()
            && let Ok(mut pass) = native
                .clone()
                .try_cast::<crate::net_unsent::GSSimNetUnsent>()
            && let Ok(hidden) = hidden.try_to()
        {
            pass.bind_mut().step(
                read_dict(bridge, &k._behaviours),
                hidden,
                interpolator,
                gap,
                yes(&unsent, &k.enabled),
                look,
                yes(&unsent, &k._replay),
            );
            return;
        }
        tell(
            &native,
            &k.step,
            &[
                bridge.get(&k._behaviours),
                hidden,
                interpolator.to_variant(),
                gap.to_variant(),
                unsent.get(&k.enabled),
                look.to_variant(),
                unsent.get(&k._replay),
            ],
        );
    }

    /// The command for a tick, the same whether [`Self::tick`] or [`Self::encode`] made it: the server keeps the first
    /// copy of a tick to arrive, which is usually the encoded one.
    fn command(&self, bridge: &Script, net: &Script, orders: &Orders) -> Option<Script> {
        let k = &*self.k;
        let mut command: Script = ask(&self.parts.command, &k.new, &[])?;
        command.set(&k.tick, &orders.tick.to_variant());
        command.set(&k.moves, &orders.moves);
        command.set(&k.fires, &orders.fire);
        let mut filler = alive::<GSSimFcOwnCommand>(bridge, &k._own_command)?;
        let (places, eye) = self.shot_parts(orders);
        filler.bind_mut().fill(
            command.clone(),
            bridge.clone(),
            net.clone(),
            alive::<Object>(bridge, &k.game),
            self.own_net(bridge),
            self.roster(bridge, net).try_to().ok(),
            places.try_to().unwrap_or_default(),
            eye,
        );
        Some(command)
    }

    /// The weapons' places and the eyes' height, which only a shot is worked out from: asked once on a tick with the trigger
    /// held, whether [`Self::tick`] or [`Self::encode`] comes first, and not at all on any other.
    fn shot_parts(&self, orders: &Orders) -> (Variant, f64) {
        let k = &*self.k;
        let held = orders
            .fire
            .try_to::<Script>()
            .is_ok_and(|fire| read::<i64>(&fire, &k.buttons) & ATTACK != 0);
        if !held {
            return (VarDictionary::new().to_variant(), 0.0);
        }
        if let Some((tick, places, eye)) = &*self.shot.borrow()
            && *tick == orders.tick
        {
            return (places.clone(), *eye);
        }
        let places = crate::fc_tick::bridge::weapon_places(&self.parts.content).to_variant();
        let eye = who::eye_height();
        *self.shot.borrow_mut() = Some((orders.tick, places.clone(), eye));
        (places, eye)
    }

    /// This client's own player's net. Kept by id, so the roster is walked only when that one no longer answers.
    fn own_net(&self, bridge: &Script) -> Option<Script> {
        let k = &*self.k;
        let nets = read_dict(bridge, &k._behaviours);
        let own = |net: Variant| {
            let net = net.try_to::<Script>().ok()?;
            let predicted = yes(&alive::<Object>(&net, &k.identity)?, &k.predicted);
            (predicted && alive::<Object>(&net, &k.player).is_some()).then_some(net)
        };
        if let Some(kept) = nets.get(&bridge.get(&k._own_id)).and_then(own) {
            return Some(kept);
        }
        nets.iter_shared().find_map(|(id, net)| {
            let net = own(net)?;
            bridge.clone().set(&k._own_id, &id);
            Some(net)
        })
    }

    /// The targets a shot may name, filed again only after a join or a leave (`FcShotTargets.roster`).
    fn roster(&self, bridge: &Script, net: &Script) -> Variant {
        let k = &*self.k;
        let Some(targets) = alive::<Object>(bridge, &k._shot_targets) else {
            return Variant::nil();
        };
        let id = |of: Option<Script>| of.map(|o| o.instance_id());
        let registry = alive::<Object>(net, &k.registry);
        let count = read_dict(bridge, &k._behaviours).len() as i64;
        let filed = targets.get(&k._roster);
        if !filed.is_nil()
            && !yes(&targets, &k._stale)
            && field::<i64>(&targets, &k._known) == Some(count)
            && id(registry.clone()) == id(alive::<Object>(&targets, &k._registry))
        {
            return filed;
        }
        let Some(registry) = registry else {
            return Variant::nil();
        };
        crate::fc_tick::bridge::shot_roster(&targets, registry, read_dict(bridge, &k._behaviours))
    }

    fn encode(&self, bridge: &Script, orders: &Orders) -> Option<PackedByteArray> {
        let k = &*self.k;
        let net = alive::<Object>(bridge, &k.net)?;
        let command = self.command(bridge, &net, orders)?;
        let oldest = alive::<Object>(&net, &k._local_inputs)
            .and_then(|inputs| inputs_of(&inputs)?.get(0)?.try_to::<Script>().ok())
            .and_then(|input| field(&input, &k.tick))
            .unwrap_or(orders.tick);
        let limits = PackedInt64Array::from([
            read::<i64>(bridge, &k.input_copies),
            read::<i64>(bridge, &k.resent_taps),
            self.late_fire_ticks(bridge),
        ]);
        let batch = alive::<GSSimInputBatch>(bridge, &k._input_batch)?;
        Some(
            batch
                .bind()
                .encode_own(encode_ack(&net), command, oldest, limits),
        )
    }

    /// How many ticks after its own a late shot is still fired: the shot rewind's window (`fc_max_unlag_ms`).
    fn late_fire_ticks(&self, bridge: &Script) -> i64 {
        let k = &*self.k;
        let Some(game) = alive::<Object>(bridge, &k.game) else {
            return LATE_FIRE_TICKS;
        };
        let unlag = number(&game.get(&k.max_unlag_ms)) * 0.001;
        if unlag <= 0.0 {
            return LATE_FIRE_TICKS;
        }
        let ticks = unlag.min(LAG_MAX_SEC) * number(&game.get(&k.tick_rate));
        LATE_FIRE_TICKS.max(ticks.ceil() as i64)
    }

    fn send(&self, bridge: &Script, orders: &Orders) {
        let k = &*self.k;
        let Some(mut link) = alive::<Object>(bridge, &k.link) else {
            return;
        };
        let Some(packet) = self.encode(bridge, orders) else {
            return;
        };
        let latency =
            alive::<Object>(bridge, &k.net).and_then(|net| alive::<Object>(&net, &k.latency));
        if let Some(latency) = latency
            && number(&latency.get("_effective")) > 0.0
        {
            let sender =
                Callable::from_object_method(&link, &k.send_input).bind(&[packet.to_variant()]);
            crate::net_latency::hold(&latency, &sender.to_variant());
        } else {
            game_link::send(&mut link, Route::Input, 1, packet);
        }
    }
}
