//! `GSSimFcNetInput`: Fatal Contact's `FcPlayerNet._net_apply_input`, one sanitised command copied onto the net it is
//! for, or the late tap or release of that peer the bridge's [GSSimFcLateFires] has waiting.

use super::late_fires::GSSimFcLateFires;
use crate::roster_tick::{field, put};
use godot::builtin::VarDictionary;
use godot::prelude::*;

type Obj = Gd<Object>;

/// `GSWeaponCommand.BUTTON_ATTACK`.
const ATTACK: i64 = 1;
/// `FcNetCommand.EASE_PER_M`.
const EASE_PER_M: f32 = 1000.0;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    fire, view_lag_q, view_back, view_span, view_targets, tick, weapon, buttons,
    last_move, last_fire, last_view_lag, last_view_back, last_view_span, last_view_tick, last_view_base,
    last_view_targets, last_view_targets_tick, late_fire_tick, late_fire_on_tick,
    player, identity, bridge, is_authoritative, owner_peer_id, fire_weapon, late_fire_aim, late_fire_behind,
    late_shots,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcNetInput {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = StringName::from("move"))]
    move_: StringName,
}

fn int(of: &Obj, name: &StringName) -> i64 {
    field(of, name).unwrap_or(0)
}

/// `int(entry[at])`: the wire's entries are ints, a test's may be floats.
fn whole(v: Option<Variant>) -> i64 {
    let Some(v) = v else { return 0 };
    v.try_to::<i64>()
        .or_else(|_| v.try_to::<f64>().map(|f| f as i64))
        .unwrap_or(0)
}

/// `[net_id, back, span(, ease x, y, z)]` rows as `{net_id: [Vector2i(older, newer), ease in metres]}`.
pub(super) fn pairs_of(targets: &VarArray, tick: i64) -> VarDictionary {
    let mut pairs = VarDictionary::new();
    for entry in targets.iter_shared() {
        let Ok(e) = entry.try_to::<VarArray>() else {
            continue;
        };
        let older = tick - whole(e.get(1));
        let mut ease = Vector3::ZERO;
        if e.len() == 6 {
            let axis = |at| whole(e.get(at)) as f32;
            ease = Vector3::new(axis(3), axis(4), axis(5)) / EASE_PER_M;
        }
        let ticks = Vector2i::new(older as i32, (older + whole(e.get(2))) as i32);
        let mut row = VarArray::new();
        row.push(&ticks.to_variant());
        row.push(&ease.to_variant());
        pairs.set(&whole(e.get(0)).to_variant(), &row.to_variant());
    }
    pairs
}

#[godot_api]
impl GSSimFcNetInput {
    /// `FcNetCommand.view_target_pairs`.
    #[func]
    fn pairs(&self, targets: VarArray, tick: i64) -> VarDictionary {
        crate::calls::hit("GSSimFcNetInput.pairs");
        pairs_of(&targets, tick)
    }

    /// `FcNetCommand._sanitise`, for a caller that sanitises one command itself; gs-net's server tick does it here.
    #[func]
    fn sanitise(&self, mut command: Obj) {
        crate::calls::hit("GSSimFcNetInput.sanitise");
        crate::fc_command::sanitise_own(&mut command);
    }

    /// Takes [param command] for [param tick] onto [param net].
    #[func]
    pub(crate) fn run(&self, mut net: Obj, command: Obj, tick: i64) {
        crate::calls::hit("GSSimFcNetInput.run");
        let k = &self.k;
        // Whether the trigger was down on the last command applied, for a late release below.
        let was_held =
            field::<Obj>(&net, &k.last_fire).is_some_and(|f| int(&f, &k.buttons) & ATTACK != 0);
        let lag = int(&command, &k.view_lag_q);
        let measured = int(&command, &k.tick);
        net.set(&k.last_move, &command.get(&self.move_));
        net.set(&k.last_fire, &command.get(&k.fire));
        put(
            &mut net,
            &k.last_view_lag,
            if lag >= 0 { lag as f64 * 0.25 } else { -1.0 },
        );
        net.set(&k.last_view_back, &command.get(&k.view_back));
        net.set(&k.last_view_span, &command.get(&k.view_span));
        put(&mut net, &k.last_view_tick, tick);
        put(&mut net, &k.last_view_base, measured);
        let targets: VarArray = field(&command, &k.view_targets).unwrap_or_default();
        if !targets.is_empty() {
            put(&mut net, &k.last_view_targets, pairs_of(&targets, measured));
        } else if field::<VarDictionary>(&net, &k.last_view_targets).is_some_and(|d| !d.is_empty())
        {
            put(&mut net, &k.last_view_targets, VarDictionary::new());
        }
        put(&mut net, &k.last_view_targets_tick, measured);

        let identity = field::<Obj>(&net, &k.identity);
        let authoritative = identity
            .as_ref()
            .is_some_and(|i| field(i, &k.is_authoritative).unwrap_or(false));
        let mut player = field::<Obj>(&net, &k.player);
        if authoritative && let Some(p) = player.as_mut() {
            p.set(&k.fire_weapon, &command.get(&k.weapon));
        }
        // Both sides aim the shot along the reticle.
        if let (Some(p), Some(mv)) = (player.as_ref(), field::<Obj>(&command, &self.move_)) {
            crate::shot_aim::apply_to(&p.to_variant(), &mv, &command.get(&k.fire));
        }
        let Some(identity) = identity.filter(|_| authoritative) else {
            return;
        };
        let peer = int(&identity, &k.owner_peer_id);
        let bridge = field::<Obj>(&net, &k.bridge);
        let (Some(mut bridge), Some(mut player)) = (bridge.filter(|_| peer != 0), player) else {
            return;
        };
        // A shot whose own command came after its tick fires on this one, aimed where the shooter drew. A release whose own
        // command came late ends a trigger gs-net held over the starved ticks: a weapon that fires on release fires now.
        let Some(mut late) = field::<Gd<GSSimFcLateFires>>(&bridge, &k.late_shots) else {
            return;
        };
        let Some(shot) = late
            .bind_mut()
            .take(&mut bridge, peer, tick, &command, was_held)
        else {
            return;
        };
        put(&mut net, &k.last_fire, shot.fire);
        put(&mut net, &k.last_view_lag, shot.lag);
        put(&mut net, &k.last_view_back, shot.back);
        put(&mut net, &k.last_view_span, shot.span);
        put(
            &mut player,
            &k.late_fire_aim,
            Vector2::new(shot.yaw as f32, shot.pitch as f32),
        );
        put(&mut player, &k.late_fire_behind, (tick - shot.tick).max(0));
        put(&mut player, &k.fire_weapon, shot.weapon);
        put(&mut net, &k.last_view_targets, shot.targets);
        // The bridge already moved the lag and bracket to this tick.
        put(&mut net, &k.last_view_targets_tick, tick);
        put(&mut net, &k.last_view_base, tick);
        put(&mut net, &k.late_fire_tick, shot.tick);
        put(&mut net, &k.late_fire_on_tick, tick);
    }
}
