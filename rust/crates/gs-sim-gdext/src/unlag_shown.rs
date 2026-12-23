//! `GSSimUnlagShown`: where a hitscan shot's shooter was shown every other player, one call a shot. Fatal Contact's
//! `fc_game_unlag.gd` `unlag_rows` over its net bridge's `shot_feet` and `shot_crouch`; the rules are in [`gs_sim_unlag`].

use crate::roster_tick::field;
use crate::unlag::GSSimUnlagRing;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_motor::net_pack::snap_range;
use gs_sim_unlag::{KEYS, Limits, Named, Tally, View};
use std::collections::HashMap;

/// `GSNetVar`'s extent and bits for a position with no config.
const UNBOUND: Wire = Wire {
    extent: 2048.0,
    bits: 19,
};

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read here, made once.
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    health, alive, identity, net_id, net_position, find_var, _config,
    last_view_tick, last_view_targets, last_view_targets_tick, last_view_back, last_view_span, last_view_base,
}

/// How a position goes over the wire.
#[derive(Clone, Copy)]
struct Wire {
    extent: f64,
    bits: i64,
}

impl Wire {
    fn snap(&self, p: [f32; 3]) -> [f32; 3] {
        p.map(|c| snap_range(f64::from(c), -self.extent, self.extent, self.bits) as f32)
    }
}

/// A player's net and the declaration its position is sent by, kept while the player has that net.
struct Sent {
    net: InstanceId,
    /// Whether script may not have a say in it.
    plain: bool,
    spec: Option<Gd<Object>>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimUnlagShown {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    position_type: i64,
    limits: Limits,
    config: Option<InstanceId>,
    #[init(val = UNBOUND)]
    wire: Wire,
    sent: HashMap<i64, Sent>,
    tally: Tally,
}

#[godot_api]
impl GSSimUnlagShown {
    /// [param is_plain] `(net, spec) -> bool` answers whether a player's net and its position's `GSNetVar` (null: none) are the
    /// stock ones, asked once per net; [param position_type] is `GSNetVar.Type.VECTOR3_POSITION`.
    #[func]
    fn setup(&mut self, is_plain: Callable, position_type: i64) {
        crate::calls::hit("GSSimUnlagShown.setup");
        self.is_plain = is_plain;
        self.position_type = position_type;
        self.sent.clear();
    }

    /// The widest pair of ticks and the largest ease a command may name (0: any), and the ticks a target is run on past its newer sample.
    #[func]
    fn limits(&mut self, max_span: i64, ease_max: f64, max_ahead: f64) {
        crate::calls::hit("GSSimUnlagShown.limits");
        self.limits = Limits {
            max_span,
            ease_max,
            max_ahead,
        };
    }

    /// The net config positions are sent with, its world extent and its position bits.
    #[func]
    fn wire(&mut self, config: Option<Gd<Object>>, extent: f64, bits: i64) {
        crate::calls::hit("GSSimUnlagShown.wire");
        self.config = config.map(|c| c.instance_id());
        self.wire = Wire { extent, bits };
    }

    /// `[id, feet xyz, crouch or -1]` for every player of [param players] but [param shooter] who was alive at [param view_tick]
    /// ([param died]: id to the tick of its death) and is recorded in [param ring]; [param nets] is id to `FcPlayerNet`.
    /// Null, with nothing counted, when a target's position is sent some other way: the script stands them.
    #[func]
    fn rows(
        &mut self,
        ring: Gd<GSSimUnlagRing>,
        players: AnyDictionary,
        nets: AnyDictionary,
        died: AnyDictionary,
        shooter: i64,
        view_tick: f64,
    ) -> Variant {
        crate::calls::hit("GSSimUnlagShown.rows");
        self.tally = Tally::default();
        if self.sent.len() > nets.len() {
            self.sent.clear();
        }
        match self.stand(&ring.bind(), [&players, &nets, &died], shooter, view_tick) {
            Some(out) => PackedFloat64Array::from(out).to_variant(),
            None => {
                self.tally = Tally::default();
                Variant::nil()
            }
        }
    }

    /// How the last [method rows] stood its targets: a count for each of [method keys].
    #[func]
    fn tallies(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimUnlagShown.tallies");
        PackedInt64Array::from(self.tally.counts)
    }

    /// The index in [method keys] counted last by the last [method rows]; -1 when nothing was.
    #[func]
    fn last(&self) -> i64 {
        crate::calls::hit("GSSimUnlagShown.last");
        self.tally.last.map_or(-1, |how| how as i64)
    }

    /// The names `FcGame.shot_rewind_counts` counts under, in the order of [method tallies].
    #[func]
    fn keys(&self) -> Array<StringName> {
        crate::calls::hit("GSSimUnlagShown.keys");
        KEYS.iter().map(|key| StringName::from(*key)).collect()
    }
}

impl GSSimUnlagShown {
    /// The rows of [`GSSimUnlagShown::rows`] over players, nets and deaths; None: the script's.
    fn stand(
        &mut self,
        ring: &GSSimUnlagRing,
        [players, nets, died]: [&AnyDictionary; 3],
        shooter: i64,
        view_tick: f64,
    ) -> Option<Vec<f64>> {
        let (view, targets) = match nets.get(&shooter.to_variant()).and_then(object) {
            Some(net) => self.view(&net)?,
            None => (None, None),
        };
        let mut out = Vec::with_capacity(players.len() * 5);
        for (key, player) in players.iter_shared() {
            let id: i64 = key.try_to().ok()?;
            if id == shooter {
                continue;
            }
            let health: Gd<Object> = field(&object(player)?, &self.k.health)?;
            if !field::<bool>(&health, &self.k.alive)? {
                let at = died
                    .get(&key)
                    .map_or(Some(-1), |v| v.try_to::<i64>().ok())?;
                if (at as f64) < view_tick {
                    continue;
                }
            }
            let net = nets.get(&key).and_then(object);
            let wire = match &net {
                Some(net) => self.wire_of(id, net)?,
                None => None,
            };
            let named = match (&targets, &net) {
                (Some(targets), Some(net)) => self.named(targets, net)?,
                _ => None,
            };
            let snap = |p: [f32; 3]| wire.map_or(p, |w| w.snap(p));
            let said = (view.as_ref(), named.as_ref());
            let shown = ring
                .rings
                .shown(id, view_tick, said, &self.limits, snap, &mut self.tally);
            if let Some((feet, crouch)) = shown {
                let [x, y, z] = feet.map(f64::from);
                out.extend([id as f64, x, y, z, crouch]);
            }
        }
        Some(out)
    }

    /// What the shooter's command said, and its targets' own pairs by net id when it named any.
    fn view(&self, net: &Gd<Object>) -> Option<(Option<View>, Option<AnyDictionary>)> {
        let k = &self.k;
        let tick: i64 = field(net, &k.last_view_tick)?;
        if tick < 0 {
            return Some((None, None));
        }
        let targets: AnyDictionary = field(net, &k.last_view_targets)?;
        let view = View {
            tick,
            targets_tick: field(net, &k.last_view_targets_tick)?,
            back: field(net, &k.last_view_back)?,
            span: field(net, &k.last_view_span)?,
            base: field(net, &k.last_view_base)?,
        };
        Some((Some(view), (!targets.is_empty()).then_some(targets)))
    }

    /// The pair and ease the command named for the player of `net`, if it did.
    fn named(&self, targets: &AnyDictionary, net: &Gd<Object>) -> Option<Option<Named>> {
        let Some(identity) = field::<Gd<Object>>(net, &self.k.identity) else {
            return Some(None);
        };
        let net_id = identity.get(&self.k.net_id);
        let Some(said) = targets.get(&net_id).filter(|v| !v.is_nil()) else {
            return Some(None);
        };
        let said: AnyArray = said.try_to().ok()?;
        let pair: Vector2i = said.get(0)?.try_to().ok()?;
        let ease: Vector3 = said.get(1)?.try_to().ok()?;
        Some(Some(Named {
            older: i64::from(pair.x),
            newer: i64::from(pair.y),
            ease: [ease.x, ease.y, ease.z],
        }))
    }

    /// How the position of player `id` is sent: `Some(None)` for one that is not, None when only the script can say.
    fn wire_of(&mut self, id: i64, net: &Gd<Object>) -> Option<Option<Wire>> {
        let kept = self.sent.get(&id).map(|sent| sent.net);
        if kept != Some(net.instance_id()) {
            let sent = self.declared(net);
            self.sent.insert(id, sent);
        }
        let sent = &self.sent[&id];
        if !sent.plain {
            return None;
        }
        let Some(spec) = &sent.spec else {
            return Some(None);
        };
        let config = spec.get(&self.k._config);
        let wire = if config.is_nil() {
            UNBOUND
        } else if self.config.is_some() && config.object_id_unchecked() == self.config {
            self.wire
        } else {
            return None;
        };
        let direct = wire.extent > -wire.extent && (1..=62).contains(&wire.bits);
        direct.then_some(Some(wire))
    }

    fn declared(&self, net: &Gd<Object>) -> Sent {
        let spec = net
            .clone()
            .call(&self.k.find_var, &[self.k.net_position.to_variant()]);
        let plain = self
            .is_plain
            .call(&[net.to_variant(), spec.clone()])
            .try_to()
            .unwrap_or(false);
        let spec = object(spec);
        let typed = spec
            .as_ref()
            .is_none_or(|s| s.get("type").try_to::<i64>().ok() == Some(self.position_type));
        Sent {
            net: net.instance_id(),
            plain: plain && typed,
            spec,
        }
    }
}

fn object(v: Variant) -> Option<Gd<Object>> {
    v.try_to().ok()
}
