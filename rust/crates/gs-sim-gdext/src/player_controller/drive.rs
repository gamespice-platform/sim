//! `GSSimFpsDrive`: the locally driven `GSFpsController`'s physics frame, drawn frame and command, and the walk that runs
//! one player's tick through the controller batch. The controller's public methods and hooks are still called by name.

use godot::classes::Engine;
use godot::prelude::*;

use super::batch_loop::{self, GSSimControllerBatch};
use super::batch_rows;
use super::controller_row::GSSimFpsControllerTick;
use crate::controller_turn;
use crate::fps_style;
use crate::game_frame::{num, obj};
use crate::names::{names, read, read_dict, write};
use crate::roster_fill::sanitise;
use crate::stock::Stock;

type Obj = Gd<Object>;
type Row = Gd<GSSimFpsControllerTick>;

/// `GSFpsController.Drive`.
const LOCAL: i64 = 0;
const REMOTE: i64 = 2;
/// The most ticks one frame may run, so a stall does not make the next frame longer still.
const BUDGET: i32 = 8;
/// `GSFpsTickEvents.SIDE_SIMULATED` and `GSFpsControllerBatch.LANE_ENDED`.
const SIDE_SIMULATED: i32 = 4;
const LANE_ENDED: i64 = 4;

names!(Keys {
    accumulator = "_accumulator",
    busy = "_busy",
    drive,
    hooked,
    lanes = "_lanes",
    pitch,
    row_count,
    side,
    started = "_started",
    state,
    tick = "_tick",
    walked,
    yaw,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimFpsDrive {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFpsDrive {
    #[func(gd_self)]
    fn open_lane(_this: Gd<Self>, mut walker: Obj, controller: Obj, id: i64) {
        open(&mut walker, &controller, &id.to_variant());
    }

    /// A physics frame of [param controller]: as many fixed steps as the time since the last one holds, each with a fresh
    /// command from its sampler.
    #[func(gd_self)]
    pub(super) fn local(_this: Gd<Self>, mut controller: Obj, delta: f64) {
        crate::calls::hit("GSSimFpsDrive.local");
        let (started, drive) = KEYS.with(|k| {
            let started: bool = read(&controller, &k.started);
            (started, read::<i64>(&controller, &k.drive))
        });
        if !started || drive != LOCAL {
            return;
        }
        // A constant step both peers agree on, not the frame's own delta.
        let step = 1.0 / num(&controller, "tick_rate").max(1.0);
        let mut left = num(&controller, "_accumulator") + delta;
        let mut budget = BUDGET;
        while left >= step && budget > 0 {
            left -= step;
            budget -= 1;
            // Before the tick: what draws from inside it reads how far into the next step it is.
            put(&mut controller, left);
            if let Some(sampler) = obj(&controller, "sampler")
                && let Some(command) = super::sampler::sample_command(sampler, step)
            {
                controller_turn::give(&controller, &command.to_variant());
            }
            let next = KEYS.with(|k| read::<i64>(&controller, &k.tick)) + 1;
            controller_turn::tick(&controller, next, step);
            // A handler inside the tick may have reset it.
            left = num(&controller, "_accumulator");
        }
        if left >= step {
            controller.call("_dropped_time", &[left.to_variant()]);
            left = 0.0;
        }
        put(&mut controller, left);
    }

    /// A drawn frame of [param controller]: its view placed where the state is drawn, turned by this frame's mouse and not
    /// the last tick's.
    #[func(gd_self)]
    pub(super) fn drawn(_this: Gd<Self>, controller: Obj, delta: f64) {
        crate::calls::hit("GSSimFpsDrive.drawn");
        let started = KEYS.with(|k| read::<bool>(&controller, &k.started));
        if !started || Engine::singleton().is_editor_hint() {
            return;
        }
        let Some(view) = obj(&controller, "view") else {
            return;
        };
        let drawn = super::controller_draw::render_state(controller.clone());
        let local = KEYS.with(|k| read::<i64>(&controller, &k.drive)) == LOCAL;
        if local
            && let Some(sampler) = obj(&controller, "sampler")
            && let Ok(mut state) = drawn.try_to::<Obj>()
        {
            let look = super::sampler::look_now(sampler);
            let look = look.try_to::<Vector2>().unwrap_or_default();
            KEYS.with(|k| {
                write(&mut state, &k.yaw, f64::from(look.x));
                write(&mut state, &k.pitch, f64::from(look.y));
            });
        }
        super::view::draw(view, drawn, controller.get("motor"), delta);
    }

    /// Takes [param command] for [param controller]'s next tick, cleaned and with its style's keys out: on a server every
    /// field came from a client.
    #[func(gd_self)]
    fn command(_this: Gd<Self>, controller: Obj, command: Option<Obj>) {
        crate::calls::hit("GSSimFpsDrive.command");
        take_command(controller, command);
    }

    /// A tick of [param controller] by its own `begin_tick`, motor and `end_tick`, for one whose class or game keeps them.
    #[func(gd_self)]
    fn own_tick(_this: Gd<Self>, controller: Obj, tick: i64, delta: f64, timed: bool) {
        crate::calls::hit("GSSimFpsDrive.own_tick");
        own_tick(controller, tick, delta, timed);
    }

    /// `simulate_tick` of [param controller] through [param walker], a `gs_fps_roster_walk.gd`; false, and nothing
    /// happened, when this tick is the controller's own to run.
    #[func(gd_self)]
    fn walk(_this: Gd<Self>, walker: Obj, controller: Obj, tick: i64, delta: f64) -> bool {
        crate::calls::hit("GSSimFpsDrive.walk");
        walk_one(walker, controller, tick, delta)
    }

    /// `simulate_tick` of [param controller], for one that is not in a roster's rows.
    #[func]
    fn tick(controller: Obj, tick: i64, delta: f64) {
        crate::calls::hit("GSSimFpsDrive.tick");
        controller_turn::stock_tick(&controller, tick, delta);
    }

    /// [param controller]'s tick through [param walker], else by itself; whether it was walked.
    #[func]
    fn turn(walker: Obj, controller: Obj, tick: i64, delta: f64) -> bool {
        crate::calls::hit("GSSimFpsDrive.turn");
        super::intent::turn(walker, controller, tick, delta)
    }

    /// `GSPlayerController.simulate`: a tick of [param controller] from a `GSPlayerIntent`; whether its input counted.
    #[func]
    fn simulate(controller: Obj, intent: Option<Obj>, delta: f64) -> bool {
        crate::calls::hit("GSSimFpsDrive.simulate");
        super::intent::simulate(controller, intent, delta)
    }

    /// `GSPlayerControllerSwitch.simulate`: the active controller's.
    #[func]
    fn simulate_active(switch: Obj, intent: Option<Obj>, delta: f64) -> bool {
        crate::calls::hit("GSSimFpsDrive.simulate_active");
        super::intent::switched(switch, intent, delta)
    }

    /// `GSFpsController._apply_intent`.
    #[func]
    fn apply_intent(mut controller: Obj, intent: Option<Obj>, delta: f64) {
        crate::calls::hit("GSSimFpsDrive.apply_intent");
        if let Some(intent) = intent {
            super::intent::give(&mut controller, &intent, delta);
        }
    }

    /// `GSFpsController.eye_transform`.
    #[func]
    fn eye_transform(controller: Obj) -> Transform3D {
        crate::calls::hit("GSSimFpsDrive.eye_transform");
        super::intent::eye_transform(&controller).unwrap_or_default()
    }

    /// The script's part of a row the roster's lanes did not end: [param took] is `walk_row`'s answer, -1 for a controller
    /// that keeps its own tick.
    #[func(gd_self)]
    pub(crate) fn rest(
        _this: Gd<Self>,
        mut walker: Obj,
        mut controller: Obj,
        took: i64,
        tick: i64,
        delta: f64,
    ) {
        crate::calls::hit("GSSimFpsDrive.rest");
        let (at, by) = (tick.to_variant(), delta.to_variant());
        let Some(mut motors) = obj(&walker, "_motors") else {
            return;
        };
        if took < 0 {
            busy(&mut walker, false);
            static WALKER: Stock = Stock::new("gs_fps_roster_walk.gd", &["tick"]);
            if WALKER.extends(&walker) && WALKER.own(&walker) == 0 {
                super::intent::turn(walker.clone(), controller.clone(), tick, delta);
            } else {
                walker.call("tick", &[controller.to_variant(), at, by.clone()]);
            }
            busy(&mut walker, true);
        } else if let Some(mut lane) = lane_of(&mut walker, &controller) {
            let ticked = took & LANE_ENDED != 0
                || if let Some(batch) = lane_batch(&lane, 2)
                    && let Some(events) = obj(&walker, "_events")
                {
                    set_delta(&mut lane, delta);
                    batch
                        .bind()
                        .rest(lane.clone(), motors.clone(), tick, events, took, false)
                } else {
                    let args = [
                        motors.to_variant(),
                        at,
                        walker.get("_events"),
                        by.clone(),
                        took.to_variant(),
                        false.to_variant(),
                    ];
                    lane.call("tick_rest", &args).booleanize()
                };
            tell(&mut walker, &mut controller, &mut lane, ticked, tick, delta);
        }
        if let Some(mut events) = obj(&walker, "_events") {
            start(&mut motors, &mut events, delta);
        }
    }
}

fn lane_batch(lane: &Obj, hook: u32) -> Option<Gd<GSSimControllerBatch>> {
    static LANE: Stock = Stock::new(
        "gs_fps_controller_batch.gd",
        &["tick_one", "tick_rest", "dispatch"],
    );
    if LANE.own(lane) & hook != 0 || !LANE.extends(lane) {
        return None;
    }
    lane.get("_loop").try_to().ok()
}

fn set_delta(lane: &mut Obj, delta: f64) {
    let mut times = lane.get("deltas").to::<PackedFloat64Array>();
    if times.is_empty() {
        return;
    }
    times[0] = delta;
    lane.set("deltas", &times.to_variant());
}

fn start(motors: &mut Obj, events: &mut Obj, delta: f64) {
    static BATCH: Stock = Stock::new("gs_fps_motor_batch.gd", &["start"]);
    if BATCH.own(motors) != 0 || !BATCH.extends(motors) {
        motors.call("start", &[delta.to_variant()]);
    } else {
        batch_rows::start(motors, delta, batch_loop::slots(events));
    }
}

/// The two ends of a tick; the script's are the native row's, plus the phase times when those are kept.
static ENDS: Stock = Stock::new("gs_fps_controller.gd", &["begin_tick", "end_tick"]);

/// `GSFpsController.simulate_own_tick`; `timed` keeps the phase times.
pub(crate) fn own_tick(mut controller: Obj, tick: i64, delta: f64, timed: bool) {
    let args = [tick.to_variant(), delta.to_variant()];
    let row = controller.get("_native_tick").try_to::<Row>().ok();
    let row = row.filter(|_| !timed && ENDS.extends(&controller) && ENDS.own(&controller) == 0);
    let begun = match &row {
        Some(row) => row.bind().begin(controller.clone(), tick, delta, false),
        None => controller.call("begin_tick", &args).booleanize(),
    };
    if !begun {
        return;
    }
    if let Some(mut motor) = obj(&controller, "motor") {
        if let (Ok(state), Ok(command)) = (
            controller.get("state").try_to(),
            controller.get("current_command").try_to(),
        ) {
            super::step::simulate(&mut motor, state, command, delta);
        }
    }
    if timed {
        controller.call("_lap_ctrl", &[2i64.to_variant(), 0i64.to_variant()]);
    }
    match &row {
        Some(row) => row.bind().end(controller, tick, delta, false),
        None => {
            controller.call("end_tick", &args);
        }
    }
}

fn put(controller: &mut Obj, left: f64) {
    KEYS.with(|k| write(controller, &k.accumulator, left));
}

fn busy(walker: &mut Obj, on: bool) {
    KEYS.with(|k| write(walker, &k.busy, on));
}

/// [param controller]'s lane, opened on its first tick; none when its script keeps its own tick.
fn lane_of(walker: &mut Obj, controller: &Obj) -> Option<Obj> {
    let id = controller.instance_id().to_i64().to_variant();
    let mut lane = known_lane(walker, &id);
    if lane.is_none() {
        static WALK: Stock = Stock::new("gs_fps_roster_walk.gd", &["_open"]);
        if WALK.extends(walker) && WALK.own(walker) == 0 {
            open(walker, controller, &id);
        } else {
            walker.call("_open", &[controller.to_variant(), id.clone()]);
        }
        lane = known_lane(walker, &id);
    }
    lane?.try_to::<Option<Obj>>().ok().flatten()
}

fn open(walker: &mut Obj, controller: &Obj, id: &Variant) {
    static TICK: Stock = Stock::new(
        "gs_fps_controller.gd",
        &["simulate_tick", "_emit_early_edges", "_emit_late_edges"],
    );
    let lanes = walker.get("_lanes");
    if let Ok(keys) = lanes.call("keys", &[]).try_to::<godot::builtin::AnyArray>() {
        for old in keys.iter_shared() {
            if godot::obj::InstanceId::try_from_i64(old.to::<i64>())
                .and_then(|id| Obj::try_from_instance_id(id).ok())
                .is_none()
            {
                lanes.call("erase", &[old]);
            }
        }
    }
    let lane = controller
        .get_script()
        .filter(|s| TICK.own_script(s.clone()) == 0)
        .and_then(|script| {
            let mode = crate::roster_tick::controller_mode(script);
            if mode == 0 {
                return None;
            }
            let mut batch = godot::tools::try_load::<godot::classes::Script>(
                "res://addons/gs_player_controller/fp/nodes/gs_fps_controller_batch.gd",
            )
            .ok()?;
            let mut lane = batch.call("new", &[]).try_to::<Obj>().ok()?;
            batch_loop::resize(&mut lane, 1);
            lane.get("controllers")
                .call("set", &[0i64.to_variant(), controller.to_variant()]);
            lane.set("hooked", &(mode == 2).to_variant());
            if mode == 2 {
                let mut tick = lane
                    .get("_roster_tick")
                    .try_to::<Gd<crate::roster_tick::GSSimRosterTick>>()
                    .ok()?;
                tick.bind_mut().allow_hooks = true;
            }
            Some(lane)
        });
    lanes.call("set", &[id.clone(), lane.to_variant()]);
}

fn known_lane(walker: &Obj, id: &Variant) -> Option<Variant> {
    KEYS.with(|k| read_dict(walker, &k.lanes)).get(id)
}

/// A walked tick's edges, hooks and `simulated`, in `simulate_tick`'s order.
fn tell(
    walker: &mut Obj,
    controller: &mut Obj,
    lane: &mut Obj,
    ticked: bool,
    tick: i64,
    delta: f64,
) {
    let hooked = KEYS.with(|k| {
        let walked: i64 = read(walker, &k.walked);
        write(walker, &k.walked, walked + 1);
        read::<bool>(lane, &k.hooked)
    });
    let events = obj(walker, "_events");
    let rows = events.filter(|e| KEYS.with(|k| read::<i64>(e, &k.row_count)) > 0);
    let quiet = rows.is_none();
    if let Some(mut events) = rows {
        if hooked {
            KEYS.with(|k| {
                let mut side: PackedInt32Array = read(&events, &k.side);
                if let Some(first) = side.as_mut_slice().first_mut() {
                    *first &= !SIDE_SIMULATED;
                }
                write(&mut events, &k.side, side);
            });
        }
        if let Some(batch) = lane_batch(lane, 4) {
            let controllers = lane.get("controllers").to::<godot::builtin::AnyArray>();
            batch.bind().dispatch(controllers, events);
        } else {
            lane.call("dispatch", &[events.to_variant()]);
        }
    }
    if hooked {
        let args = [tick.to_variant(), delta.to_variant()];
        #[cfg(all(feature = "course", feature = "hazards"))]
        let handled = crate::wipeout::walk::after(controller, tick);
        #[cfg(not(all(feature = "course", feature = "hazards")))]
        let handled = false;
        if !handled {
            controller.call("_on_post_simulate", &args);
        }
    }
    if hooked || (quiet && ticked) {
        let state = KEYS.with(|k| controller.get(&k.state));
        controller.emit_signal("simulated", &[tick.to_variant(), state]);
    }
}

/// `GSFpsController.apply_command`.
pub(crate) fn take_command(mut controller: Obj, command: Option<Obj>) {
    let Some(mut command) = command else {
        return;
    };
    if let Some(tunables) = obj(&controller, "tunables") {
        let limits = (num(&tunables, "pitch_min"), num(&tunables, "pitch_max"));
        sanitise(&mut command, limits);
    }
    // Before the motor, on both ends: filtering on the server alone makes a client predict what will not happen.
    if let Some(mut style) = obj(&controller, "style") {
        fps_style::apply(&mut style, &mut command);
    }
    controller.set("current_command", &command.to_variant());
}

/// `gs_fps_roster_walk.gd`'s `walk`.
pub(crate) fn walk_one(mut walker: Obj, mut controller: Obj, tick: i64, delta: f64) -> bool {
    let on = |name: &str| walker.get(name).booleanize();
    if delta <= 0.0 || on("_busy") || !on("enabled") || !on("_available") {
        return false;
    }
    let (started, drive) = KEYS.with(|k| {
        let started: bool = read(&controller, &k.started);
        (started, read::<i64>(&controller, &k.drive))
    });
    if !started || drive == REMOTE || obj(&controller, "event_rows").is_some() {
        return false;
    }
    let Some(motor) = obj(&controller, "motor") else {
        return false;
    };
    let stock = motor.get_script().to_variant() == walker.get("_motor_script");
    if !stock || motor.get("profile").booleanize() {
        return false;
    }
    let Some(mut lane) = lane_of(&mut walker, &controller) else {
        return false;
    };
    let (Some(mut motors), Some(mut events)) = (obj(&walker, "_motors"), obj(&walker, "_events"))
    else {
        return false;
    };
    busy(&mut walker, true);
    let hooked = KEYS.with(|k| read::<bool>(&lane, &k.hooked));
    let (at, by) = (tick.to_variant(), delta.to_variant());
    if hooked {
        #[cfg(all(feature = "course", feature = "hazards"))]
        let handled = crate::wipeout::walk::before(&controller, tick);
        #[cfg(not(all(feature = "course", feature = "hazards")))]
        let handled = false;
        if !handled {
            controller.call("_on_pre_simulate", &[at.clone(), by.clone()]);
        }
    }
    // After the hook: it may have moved what the motor stands on.
    start(&mut motors, &mut events, delta);
    let ticked = if let Some(batch) = lane_batch(&lane, 1) {
        set_delta(&mut lane, delta);
        batch.bind().one(lane.clone(), motors, tick, events, delta)
    } else {
        let args = [motors.to_variant(), at, events.to_variant(), by];
        lane.call("tick_one", &args).booleanize()
    };
    tell(&mut walker, &mut controller, &mut lane, ticked, tick, delta);
    busy(&mut walker, false);
    true
}

const FPS_COMMAND: &str = "res://addons/gs_player_controller/fp/core/gs_fps_command.gd";

/// A new `GSFpsCommand`: a controller keeps the one it is handed.
pub(crate) fn new_command() -> Option<Obj> {
    let mut script = godot::classes::ResourceLoader::singleton().load(FPS_COMMAND)?;
    script.call("new", &[]).try_to().ok()
}
