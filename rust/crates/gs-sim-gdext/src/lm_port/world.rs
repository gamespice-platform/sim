//! The house's clock and player rows. Row construction happens on a roster
//! change. Every other tick the occupied rows run in their existing order.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{look::GSSimLookAtMeLook, play::PLAYER, tick::GSSimLookAtMeTick};
use crate::{game_frame::obj, stock::Stock};
use godot::builtin::AnyDictionary;
use godot::classes::{INode3D, Node, Node3D};
use godot::prelude::*;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new("lm_game.gd", &["step", "level_of"]);
static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
static CLIENT: Stock = Stock::new("lm_client_world.gd", &["_covered"]);

pub(super) fn level(game: &Obj, player: &Obj) -> Option<Obj> {
    if GAME.own(game) & 2 != 0 {
        return game
            .clone()
            .call("level_of", &[player.to_variant()])
            .try_to()
            .ok();
    }
    game.get("levels")
        .to::<AnyDictionary>()
        .get(&player.get("level"))?
        .try_to()
        .ok()
}
pub(crate) fn covered(host: &Obj) -> bool {
    if CLIENT.own(host) != 0 {
        return host.clone().call("_covered", &[]).booleanize();
    }
    obj(host, "platform")
        .and_then(|platform| obj(&platform, "gate"))
        .is_some_and(|mut gate| {
            if GATE.extends(&gate) && GATE.own(&gate) == 0 {
                gate.get("_state").to::<i64>() != 2
            } else {
                !gate.call("is_open", &[]).booleanize()
            }
        })
}
pub(super) fn step(mut game: Obj, tick: i64, delta: f64) {
    game.set("tick", &tick.to_variant());
    if let Ok(ticker) = game.get("_ticker").try_to::<Gd<GSSimLookAtMeTick>>() {
        ticker.bind().step(game, delta);
    }
}
#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimLmGame {
    base: Base<Node3D>,
}
#[godot_api]
impl INode3D for GSSimLmGame {
    fn physics_process(&mut self, delta: f64) {
        let mut game = self.to_gd().upcast::<Object>();
        if GAME.own(&game) & 1 != 0 {
            game.call("step", &[delta.to_variant()]);
        } else {
            step(game.clone(), game.get("tick").to::<i64>() + 1, delta);
        }
    }
}
#[godot_api]
impl GSSimLmGame {
    #[func(gd_self)]
    fn step(this: Gd<Self>, delta: f64) {
        let game = this.upcast::<Object>();
        step(game.clone(), game.get("tick").to::<i64>() + 1, delta);
    }
}
pub(super) fn before(mut player: Obj, tick: i64, delta: f64) -> bool {
    if PLAYER.own(&player) & 1 != 0 {
        return player
            .call("before_tick", &[tick.to_variant(), delta.to_variant()])
            .booleanize();
    }
    if player
        .clone()
        .try_cast::<Node>()
        .is_ok_and(|node| node.is_inside_tree() && !node.can_process())
    {
        return false;
    }
    if let Some(sampler) = obj(&player, "sampler")
        && let Some(controller) = obj(&player, "controller")
    {
        let mut node = player.clone().try_cast::<Node>().ok();
        let mut blocked = false;
        while let Some(current) = node {
            if current.has_meta("gs_load_gate")
                && let Ok(gate) = current.get_meta("gs_load_gate").try_to::<Obj>()
            {
                blocked = gate.get("_state").to::<i64>() != 2;
                break;
            }
            node = current.get_parent();
        }
        #[cfg(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        ))]
        let command = if blocked {
            crate::player_controller::drive::new_command()
        } else {
            crate::player_controller::sampler::sample_command(sampler, delta)
        };
        #[cfg(not(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        )))]
        let command = if blocked {
            obj(&player, "FpsCommand").and_then(|mut script| script.call("new", &[]).try_to().ok())
        } else {
            sampler.call("sample", &[delta.to_variant()]).try_to().ok()
        };
        crate::controller_turn::give(&controller, &command.to_variant());
    }
    if PLAYER.own(&player) & 2 != 0 {
        player.call("carry_lift", &[tick.to_variant()]);
    } else if let (Ok(lifter), Ok(level)) = (
        player.get("_lifter").try_to::<Gd<GSSimLookAtMeLook>>(),
        player.get("lift_level").try_to::<Gd<Node3D>>(),
    ) {
        let rate = player.get("tick_rate").to::<i64>();
        GSSimLookAtMeLook::lift(lifter, player, level, tick, rate);
    }
    true
}
pub(super) fn single(mut player: Obj, tick: i64, delta: f64) {
    let own = PLAYER.own(&player);
    if own & 4 != 0 {
        player.call("simulate", &[tick.to_variant(), delta.to_variant()]);
        return;
    }
    if !before(player.clone(), tick, delta) {
        return;
    }
    let Some(controller) = obj(&player, "controller") else {
        return;
    };
    if own & 8 != 0 {
        player.call("step_controller", &[tick.to_variant(), delta.to_variant()]);
    } else {
        crate::controller_turn::tick(&controller, tick, delta);
    }
    if let (Ok(mut body), Some(state)) = (player.try_cast::<Node3D>(), obj(&controller, "state")) {
        body.set_global_position(crate::fps_state::get(&state, "position").to());
    }
}
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "hull_view",
    feature = "killview",
    feature = "weapon",
    feature = "present"
))]
pub(super) fn rows(wrapper: &mut Obj, players: &AnyDictionary, delta: f64) -> Option<Rows> {
    use crate::player_controller::{batch_loop, batch_rows};
    if wrapper.get("_stale").booleanize()
        && !wrapper.call("ready", &[players.to_variant()]).booleanize()
    {
        return None;
    }
    let table = obj(wrapper, "_rows")?;
    let walk = obj(&table, "_walk")?;
    let probe = obj(&table, "_probe")?;
    let lanes = table.get("_loop").try_to().ok()?;
    let mut batch = obj(&walk, "_motors")?;
    let mut events = obj(&walk, "_events")?;
    if !table.get("native").booleanize()
        || !walk.get("enabled").booleanize()
        || !walk.get("_available").booleanize()
        || walk.get("_busy").booleanize()
        || probe.get("_loop").is_nil()
        || !batch_loop::slots(&mut events)
        || !batch_rows::start(&mut batch, delta, true)
    {
        return None;
    }
    let flags = batch.get("_loop_flags").to::<i64>();
    if flags < 0 || flags & 6 != 6 {
        return None;
    }
    Some(Rows {
        lanes,
        walk,
        batch,
        server: events.get("_native").try_to().ok()?,
        events,
        flags,
    })
}
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "hull_view",
    feature = "killview",
    feature = "weapon",
    feature = "present"
))]
pub(super) struct Rows {
    lanes: Gd<crate::roster_lanes::GSSimRosterLanes>,
    walk: Obj,
    batch: Obj,
    events: Obj,
    server: Gd<crate::server_tick::GSSimServerTick>,
    flags: i64,
}
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "hull_view",
    feature = "killview",
    feature = "weapon",
    feature = "present"
))]
impl Rows {
    pub(super) fn run(mut self, tick: i64, delta: f64, on: PackedByteArray) {
        use crate::roster_lanes::GSSimRosterLanes;
        self.lanes.bind_mut().clear_view();
        self.walk.set("_busy", &true.to_variant());
        GSSimRosterLanes::run(
            self.lanes,
            self.walk.clone(),
            self.batch,
            self.events,
            self.server,
            tick,
            delta,
            self.flags,
            on,
            PackedFloat64Array::new(),
            PackedInt64Array::new(),
            PackedByteArray::new(),
            PackedInt64Array::new(),
        );
        self.walk.set("_busy", &false.to_variant());
    }
}
