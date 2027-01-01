//! The course's roster and its single-player prediction use the same pose
//! and after-move. A batched controller marks its after-move for the roster.

use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

use super::after::GSSimWipeoutAfter;
use super::map::{child, flag, num};
use super::stage;

type Obj = Gd<Object>;
static CONTROLLER: Stock = Stock::new(
    "wo_controller.gd",
    &["_on_pre_simulate", "_on_post_simulate"],
);
static PLAYER: Stock = Stock::new(
    "wo_player.gd",
    &["_before_tick", "_after_tick", "read_keys", "simulate"],
);
static AFTER: Stock = Stock::new("wo_after.gd", &["run"]);
static ROWS: Stock = Stock::new("gs_fps_roster_rows.gd", &["ready", "tick"]);

fn owner(controller: &Obj, key: &str, method: &str) -> Option<Obj> {
    let hook = controller.get(key).try_to::<Callable>().ok()?;
    if hook.method_name() != Some(StringName::from(method)) || hook.get_bound_arguments_count() != 0
    {
        return None;
    }
    let player = hook.object()?;
    PLAYER.extends(&player).then_some(player)
}

pub(crate) fn before(controller: &Obj, tick: i64) -> bool {
    if !CONTROLLER.extends(controller) || CONTROLLER.own(controller) & 1 != 0 {
        return false;
    }
    let Some(player) = owner(controller, "before_fn", "_before_tick") else {
        return false;
    };
    if PLAYER.own(&player) & 1 != 0 {
        return false;
    }
    if let Some(mut stage) = child(&player, "stage") {
        stage::pose(&mut stage, tick);
    }
    true
}

pub(crate) fn after(controller: &mut Obj, tick: i64) -> bool {
    if !CONTROLLER.extends(controller) || CONTROLLER.own(controller) & 2 != 0 {
        return false;
    }
    if flag(controller, "after_batched") && controller.get("after_fn") == controller.get("batch_fn")
    {
        controller.set("after_due", &true.to_variant());
        return true;
    }
    let Some(player) = owner(controller, "after_fn", "_after_tick") else {
        return false;
    };
    if PLAYER.own(&player) & 2 != 0 {
        return false;
    }
    let Some(wrapper) = child(&player, "_solo_after") else {
        return false;
    };
    if AFTER.own(&wrapper) & 1 != 0 {
        return false;
    }
    let Some(stage) = child(&player, "stage") else {
        return true;
    };
    let Ok(native) = wrapper.get("_native").try_to::<Gd<GSSimWipeoutAfter>>() else {
        return true;
    };
    let players = player.get("_solo").to::<AnyArray>();
    native
        .bind()
        .single(players, stage, wrapper.get("_settling").to(), tick);
    true
}

pub(super) fn keys(native: &GSSimWipeoutAfter, player: &Obj, delta: f64) {
    if PLAYER.own(player) & 4 != 0 || !PLAYER.extends(player) {
        player.clone().call("read_keys", &[delta.to_variant()]);
        return;
    }
    if let Some(wrapper) = child(player, "_solo_after")
        && let Ok(meta) = wrapper.get("_settling").try_to_relaxed::<StringName>()
        && player.has_meta(&meta)
    {
        #[cfg(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        ))]
        if let Some(controller) = child(player, "controller")
            && let Some(command) = crate::player_controller::drive::new_command()
        {
            crate::controller_turn::give(&controller, &command.to_variant());
        }
        #[cfg(not(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        )))]
        player.clone().call("read_keys", &[delta.to_variant()]);
    } else {
        native.keys(player.clone(), delta);
    }
}

pub(super) fn sample(sampler: Obj, delta: f64) -> Variant {
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    return crate::player_controller::sampler::sample_command(sampler, delta).to_variant();
    #[cfg(not(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    )))]
    sampler.clone().call("sample", &[delta.to_variant()])
}

#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "hull_view"
))]
pub(super) fn roster(
    native: &GSSimWipeoutAfter,
    rows: &mut Obj,
    players: AnyArray,
    stage: bool,
    tick: i64,
    delta: f64,
) -> Option<VarArray> {
    use crate::player_controller::{batch_loop, batch_rows};
    use crate::roster_lanes::GSSimRosterLanes;
    use crate::server_tick::GSSimServerTick;

    let mut walk = child(rows, "_walk")?;
    if !flag(&walk, "enabled")
        || !flag(&walk, "_available")
        || flag(&walk, "_busy")
        || !flag(rows, "native")
        || rows.get("_probe").is_nil()
    {
        return None;
    }
    let mut motors = child(&walk, "_motors")?;
    let mut events = child(&walk, "_events")?;
    let mut lane = rows.get("_loop").try_to::<Gd<GSSimRosterLanes>>().ok()?;
    let server = events.get("_native").try_to::<Gd<GSSimServerTick>>().ok()?;
    let slots = batch_loop::slots(&mut events);
    if !slots || !batch_rows::start(&mut motors, 1.0, slots) || num(&motors, "_loop_flags") & 6 != 6
    {
        return None;
    }
    let gathered = native.gather(players, stage, tick, delta);
    let on = gathered.at(0).to::<PackedByteArray>();
    rows.set("on", &on.to_variant());
    lane.bind_mut().clear_view();
    batch_rows::start(&mut motors, delta, slots);
    let flags = num(&motors, "_loop_flags");
    walk.set("_busy", &true.to_variant());
    let told = GSSimRosterLanes::run(
        lane,
        walk.clone(),
        motors,
        events,
        server,
        tick,
        delta,
        flags,
        on,
        rows.get("scales").to(),
        rows.get("views").to(),
        rows.get("after_rows").to(),
        rows.get("grounds").to(),
    );
    walk.set("_busy", &false.to_variant());
    for (name, at) in [("native_rows", 1), ("script_rows", 11)] {
        let raised = (num(rows, name) + told.get(at).unwrap_or_default()).to_variant();
        rows.set(
            name,
            &raised,
        );
    }
    Some(gathered)
}

pub(super) fn advance(
    native: &GSSimWipeoutAfter,
    rows: &mut Obj,
    players: AnyArray,
    stage: bool,
    tick: i64,
    delta: f64,
) -> Option<VarArray> {
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "hull_view"
    ))]
    if ROWS.own(rows) == 0 && ROWS.extends(rows) && rows.get("view").is_nil() {
        return roster(native, rows, players, stage, tick, delta);
    }
    if !rows.call("ready", &[]).booleanize() {
        return None;
    }
    let gathered = native.gather(players, stage, tick, delta);
    rows.set("on", &gathered.at(0));
    rows.call("tick", vslice![tick, delta]);
    Some(gathered)
}

pub(super) fn covered(game: &Obj, tick: i64, delta: f64) {
    let players = game.get("players").to::<VarDictionary>();
    for mut player in players
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
    {
        if player.get("sampler").is_nil()
            || player
                .clone()
                .try_cast::<Node>()
                .is_ok_and(|n| !n.can_process())
        {
            continue;
        }
        if PLAYER.own(&player) & 8 != 0 || !PLAYER.extends(&player) {
            player.call("simulate", vslice![tick, delta]);
            continue;
        }
        if let Some(native) = child(&player, "_solo_after")
            .and_then(|a| a.get("_native").try_to::<Gd<GSSimWipeoutAfter>>().ok())
        {
            keys(&native.bind(), &player, delta);
        }
        if let Some(controller) = child(&player, "controller") {
            crate::controller_turn::tick(&controller, tick, delta);
        }
    }
}

#[godot_api(secondary)]
impl GSSimWipeoutAfter {
    #[func]
    pub(super) fn step_roster(&self, wrapper: Obj, stage: Option<Obj>, tick: i64, delta: f64) {
        let Some(rows) = child(&wrapper, "_rows") else {
            return;
        };
        let Ok(players) = wrapper.get("_seated").try_to::<AnyArray>() else {
            return;
        };
        if players.is_empty() {
            return;
        }
        let own = stage.as_ref().map_or(0, stage::rules);
        let (deck, hazards, boxes) = if let Some(mut live) = stage.clone() {
            (
                stage::deck(&live),
                stage::hazards(&mut live),
                stage::boxes(&live),
            )
        } else {
            (None, None, Array::new())
        };
        self.step(
            rows,
            players,
            stage,
            deck,
            hazards,
            boxes,
            wrapper.get("_settling").to(),
            tick,
            delta,
            own,
        );
    }
    #[func]
    fn single(&self, players: AnyArray, mut stage: Obj, settling: StringName, tick: i64) {
        let Some(deck) = stage::deck(&stage) else {
            return;
        };
        let Some(hazards) = stage::hazards(&mut stage) else {
            return;
        };
        let boxes = stage::boxes(&stage);
        let own = stage::rules(&stage);
        self.run(
            players,
            Some(stage),
            deck,
            hazards,
            boxes,
            settling,
            tick,
            PackedFloat64Array::new(),
            own,
        );
    }
    #[func]
    fn read_player(&self, player: Obj, delta: f64) {
        let _entered = crate::stock::entered(&player, "read_keys");
        keys(self, &player, delta);
    }
    #[func]
    fn before_tick(controller: Obj, tick: i64) -> bool {
        before(&controller, tick)
    }
    #[func]
    fn after_tick(mut controller: Obj, tick: i64) -> bool {
        after(&mut controller, tick)
    }
}
