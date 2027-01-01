//! `GSSimRosterLanes`: a game's whole player loop in one call, over `GSSimRosterTick.walk_row`: per row the other hulls
//! stand where the player saw them, its speed scale is set, it ticks, both are put back and its node stands on its feet.
//! The call answers which rows are due the game's after-move, for the game to do in one go. gs-player-controller's
//! `gs_fps_roster_rows.gd` calls it. A row whose script a developer overrode, or whose tick `walk_row` refuses, ticks
//! through the walk's own script (`rest`).

use crate::batch::GSSimMotorBatch;
use crate::hull_view::GSSimHullView;
use crate::roster_lane::{ENDED, MOVED, OPENED, PLACED, RAN, TOLD, TOOK};
use crate::roster_tick::{GSSimRosterTick, field, put};
use crate::server_tick::GSSimServerTick;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

/// `GSFpsController.Drive.REMOTE`.
const REMOTE: i64 = 2;
/// When a row is due its after-move: never, every tick, or unless it stands on the ground its `grounds` entry names.
const AFTER_ALWAYS: u8 = 1;
const AFTER_GROUND: u8 = 2;
/// Integers a view takes: lag in quarter ticks, the command's tick, back, span.
const VIEW: usize = 4;
/// `rest`'s bits for a row whose whole tick is the controller's own.
const OWN: i64 = -1;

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
    // The walk script.
    rest,
    // A controller, its motor and state.
    _started, drive, event_rows, event_entity, motor, state, _f, max_speed_scale, simulated, _on_pre_simulate,
    _on_post_simulate,
}

/// One player: its controller, its lane (none when the controller ticks itself), the node that follows it, its key.
struct Row {
    controller: Gd<Object>,
    lane: Option<(Gd<Object>, Gd<GSSimRosterTick>)>,
    hooked: bool,
    node: Option<Gd<Node3D>>,
    mover: Variant,
}

/// The server's hull view of a run.
#[derive(Clone)]
struct View {
    native: Gd<GSSimHullView>,
    bodies: AnyDictionary,
    snap: Callable,
    cut: f64,
    reach: f64,
}

/// What a run counts, in the order it answers.
#[derive(Default)]
struct Tally {
    begun: i64,
    walked: i64,
    opened: i64,
    ran: i64,
    placed: i64,
    moved: i64,
    hulls: [i64; 4],
    unsent: i64,
    /// Rows the walk's script ticked or finished.
    script: i64,
    due: Vec<i64>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterLanes {
    #[init(val = Names::new())]
    k: Names,
    motor_script: Option<InstanceId>,
    rows: Vec<Option<Row>>,
    view: Option<View>,
}

#[godot_api]
impl GSSimRosterLanes {
    /// The players [`Self::run`] walks, in order. [param lanes] is each one's batch script object and [param ticks] its
    /// `GSSimRosterTick` (null: the controller ticks itself), [param hooked] 1 for a lane whose hooks run, [param nodes] the
    /// node to stand on its feet or null, [param movers] its key in the view's bodies.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_rows(
        &mut self,
        motor_script: Gd<Object>,
        controllers: AnyArray,
        lanes: AnyArray,
        ticks: AnyArray,
        hooked: PackedByteArray,
        nodes: AnyArray,
        movers: AnyArray,
    ) {
        crate::calls::hit("GSSimRosterLanes.set_rows");
        self.motor_script = Some(motor_script.instance_id());
        let object = |a: &AnyArray, i: usize| a.get(i)?.try_to::<Gd<Object>>().ok();
        self.rows = (0..controllers.len())
            .map(|i| {
                let tick = object(&ticks, i).and_then(|t| t.try_cast::<GSSimRosterTick>().ok());
                Some(Row {
                    controller: object(&controllers, i)?,
                    lane: object(&lanes, i).zip(tick),
                    hooked: hooked.get(i).unwrap_or(0) != 0,
                    node: object(&nodes, i).and_then(|n| n.try_cast::<Node3D>().ok()),
                    mover: movers.get(i).unwrap_or_default(),
                })
            })
            .collect();
    }

    /// The hull view of the runs that follow: the arguments are `GSSimHullView.rewind`'s.
    #[func]
    pub(crate) fn set_view(
        &mut self,
        native: Gd<GSSimHullView>,
        bodies: AnyDictionary,
        snap: Callable,
        cut: f64,
        reach: f64,
    ) {
        crate::calls::hit("GSSimRosterLanes.set_view");
        self.view = Some(View {
            native,
            bodies,
            snap,
            cut,
            reach,
        });
    }

    /// No hull is moved in the runs that follow.
    #[func]
    pub(crate) fn clear_view(&mut self) {
        crate::calls::hit("GSSimRosterLanes.clear_view");
        self.view = None;
    }

    /// Walks every row. [param walk] is the walk script, [param batch] its motor batch, started and empty, [param events]
    /// its event table and [param server] the owner of both. The columns are per row, a short one standing for its default:
    /// [param on] 0 leaves the row out, [param scales] multiplies the motor's speed scale (1), [param views] holds four
    /// integers a row (none: no hull moves), [param after] its after-move mode (0) and [param grounds] the ground mode 2
    /// is done with. Answers rows begun, walked, bodies opened, motor ticks, nodes looked at, nodes moved, hulls moved,
    /// ring answers, misses, teleports, hulls without a view and rows left to script, then every row due its after-move.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run(
        this: Gd<Self>,
        walk: Gd<Object>,
        batch: Gd<Object>,
        events: Gd<Object>,
        server: Gd<GSSimServerTick>,
        tick: i64,
        delta: f64,
        flags: i64,
        on: PackedByteArray,
        scales: PackedFloat64Array,
        views: PackedInt64Array,
        after: PackedByteArray,
        grounds: PackedInt64Array,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRosterLanes.run");
        let mut server = server;
        let motors = server.bind_mut().lane().0;
        let view = this.bind().view.clone();
        let count = this.bind().rows.len();
        let go = Go {
            this,
            walk,
            batch,
            events,
            server,
            motors,
            view,
            tick,
            flags,
        };
        let mut t = Tally::default();
        for i in 0..count {
            if on.get(i) == Some(0) {
                continue;
            }
            let Some(row) = go.held(i) else {
                continue;
            };
            if row
                .node
                .as_ref()
                .is_some_and(|n| n.is_inside_tree() && !n.can_process())
            {
                continue;
            }
            let sent = views
                .as_slice()
                .get(i * VIEW..(i + 1) * VIEW)
                .and_then(|four| <[i64; VIEW]>::try_from(four).ok());
            go.stand_back(&row.mover, sent, &mut t);
            go.step(&row, scales.get(i).unwrap_or(1.0), delta, &mut t);
            if let Some(v) = &go.view {
                v.native.clone().bind_mut().restore();
            }
            let ground = go.follow(&row);
            let due = match after.get(i).unwrap_or(0) {
                AFTER_ALWAYS => ground.is_some(),
                AFTER_GROUND => ground.is_some() && grounds.get(i) != ground,
                _ => false,
            };
            if due {
                t.due.push(i as i64);
            }
        }
        let h = t.hulls;
        let mut told = vec![
            t.begun, t.walked, t.opened, t.ran, t.placed, t.moved, h[0], h[1], h[2], h[3],
            t.unsent, t.script,
        ];
        told.append(&mut t.due);
        PackedInt64Array::from(told)
    }
}

/// What a game does around each row of [`run_between`], in the order of the rows.
pub(crate) trait Between {
    /// Before row `i`: the speed scale and the seconds it ticks for; none leaves its controller alone this tick.
    fn before(&mut self, i: usize) -> Option<(f64, f64)>;
    /// After row `i`, its node on its feet, whether it ticked or not.
    fn after(&mut self, i: usize);
}

/// The arguments [`GSSimRosterLanes::run`] and [`run_between`] share.
pub(crate) struct Walk {
    pub walk: Gd<Object>,
    pub batch: Gd<Object>,
    pub events: Gd<Object>,
    pub server: Gd<GSSimServerTick>,
    pub tick: i64,
    pub flags: i64,
}

/// `run` for a game with work between the rows: each player moves and then acts before the next one moves. No hull is
/// moved. Answers how many rows the walk's script ticked or finished.
pub(crate) fn run_between(this: Gd<GSSimRosterLanes>, by: Walk, work: &mut impl Between) -> i64 {
    let mut server = by.server;
    let motors = server.bind_mut().lane().0;
    let count = this.bind().rows.len();
    let go = Go {
        this,
        walk: by.walk,
        batch: by.batch,
        events: by.events,
        server,
        motors,
        view: None,
        tick: by.tick,
        flags: by.flags,
    };
    let mut t = Tally::default();
    for i in 0..count {
        if let Some((scale, delta)) = work.before(i)
            && let Some(row) = go.held(i)
        {
            go.step(&row, scale, delta, &mut t);
            go.follow(&row);
        }
        work.after(i);
    }
    t.script
}

/// One run's arguments. Nothing of [`GSSimRosterLanes`] is borrowed while a script runs: a handler may set the rows again.
struct Go {
    this: Gd<GSSimRosterLanes>,
    walk: Gd<Object>,
    batch: Gd<Object>,
    events: Gd<Object>,
    server: Gd<GSSimServerTick>,
    motors: Gd<GSSimMotorBatch>,
    view: Option<View>,
    tick: i64,
    flags: i64,
}

impl Go {
    /// One row's tick at `scale` times its motor's own speed scale.
    fn step(&self, row: &Row, scale: f64, delta: f64, t: &mut Tally) {
        let mut motor = self.motor(&row.controller);
        let name = self.this.bind().k.max_speed_scale.clone();
        let kept = motor
            .as_ref()
            .filter(|_| scale != 1.0)
            .and_then(|m| field::<f64>(m, &name));
        if let (Some(m), Some(own)) = (&mut motor, kept) {
            put(m, &name, own * scale);
        }
        self.tick(row, delta, t);
        if let (Some(mut m), Some(own)) = (motor.filter(|m| m.is_instance_valid()), kept) {
            put(&mut m, &name, own);
        }
    }

    fn tick(&self, row: &Row, delta: f64, t: &mut Tally) {
        let Some((lane, ticks)) = row.lane.as_ref().filter(|_| self.walkable(&row.controller))
        else {
            return self.rest(row, OWN, delta, t);
        };
        let mut c = row.controller.clone();
        let args = [self.tick.to_variant(), delta.to_variant()];
        // A developer's own hooks, only on a controller that overrides them.
        if row.hooked {
            if !crate::walk_hooks::before(&c, self.tick) {
                let name = self.this.bind().k._on_pre_simulate.clone();
                c.call(&name, &args);
            }
        }
        self.motors.clone().bind_mut().begin();
        let bits = self.walk(&mut c, lane, ticks, delta);
        if bits & TOOK != 0 {
            t.begun += 1;
            t.opened += i64::from(bits & OPENED != 0);
            t.ran += i64::from(bits & RAN != 0);
        }
        if bits & ENDED != 0 {
            t.walked += 1;
            t.placed += i64::from(bits & PLACED != 0);
            t.moved += i64::from(bits & MOVED != 0);
        }
        if bits & ENDED == 0 || bits & TOLD != 0 {
            return self.rest(row, bits, delta, t);
        }
        if row.hooked {
            if !crate::walk_hooks::after(&mut c, self.tick, delta) {
                let name = self.this.bind().k._on_post_simulate.clone();
                c.call(&name, &args);
            }
        }
        let (simulated, state) = {
            let me = self.this.bind();
            (me.k.simulated.clone(), c.get(&me.k.state))
        };
        if c.has_connections(&simulated) {
            c.emit_signal(&simulated, &[args[0].clone(), state]);
        }
    }

    /// The walk's existing script tick for a row not ended here: [`OWN`], or what `walk_row` answered. It leaves the batch
    /// started and empty.
    fn rest(&self, row: &Row, bits: i64, delta: f64, t: &mut Tally) {
        t.script += 1;
        #[cfg(all(feature = "killview", feature = "weapon", feature = "present"))]
        {
            static WALK: crate::stock::Stock =
                crate::stock::Stock::new("gs_fps_roster_walk.gd", &["rest"]);
            if WALK.extends(&self.walk)
                && WALK.own(&self.walk) == 0
                && let Ok(driver) = self
                    .walk
                    .get("_driver")
                    .try_to::<Gd<crate::player_controller::drive::GSSimFpsDrive>>()
            {
                crate::player_controller::drive::GSSimFpsDrive::rest(
                    driver,
                    self.walk.clone(),
                    row.controller.clone(),
                    bits,
                    self.tick,
                    delta,
                );
                return;
            }
        }
        let name = self.this.bind().k.rest.clone();
        self.walk.clone().call(
            &name,
            &[
                row.controller.to_variant(),
                bits.to_variant(),
                self.tick.to_variant(),
                delta.to_variant(),
            ],
        );
    }

    /// Row `i` with its controller alive; without its node when that is freed.
    fn held(&self, i: usize) -> Option<Row> {
        let me = self.this.bind();
        let row = me.rows.get(i)?.as_ref()?;
        if !row.controller.is_instance_valid() {
            return None;
        }
        Some(Row {
            controller: row.controller.clone(),
            lane: row.lane.clone(),
            hooked: row.hooked,
            node: row.node.as_ref().filter(|n| n.is_instance_valid()).cloned(),
            mover: row.mover.clone(),
        })
    }

    fn motor(&self, c: &Gd<Object>) -> Option<Gd<Object>> {
        field(c, &self.this.bind().k.motor)
    }

    /// Whether a walk may tick the controller: started, not a mirror, its signals its own, the motor the addon's.
    fn walkable(&self, c: &Gd<Object>) -> bool {
        let Some(motor) = self.motor(c) else {
            return false;
        };
        let me = self.this.bind();
        let k = &me.k;
        field::<bool>(c, &k._started) == Some(true)
            && field::<i64>(c, &k.drive).is_some_and(|d| d != REMOTE)
            && c.get(&k.event_rows).is_nil()
            && motor.get_script().map(|s| s.instance_id()) == me.motor_script
    }

    fn walk(
        &self,
        c: &mut Gd<Object>,
        lane: &Gd<Object>,
        ticks: &Gd<GSSimRosterTick>,
        delta: f64,
    ) -> i64 {
        let (event_rows, event_entity) = {
            let me = self.this.bind();
            (me.k.event_rows.clone(), me.k.event_entity.clone())
        };
        put(c, &event_rows, self.events.clone());
        put(c, &event_entity, 0i64);
        let bits = ticks.clone().bind_mut().walk_row(
            lane.clone(),
            self.batch.clone(),
            self.events.clone(),
            self.server.clone(),
            self.tick,
            delta,
            self.flags,
        );
        c.set(&event_rows, &Variant::nil());
        bits
    }

    /// The other hulls where the mover's last command said they were drawn.
    fn stand_back(&self, mover: &Variant, sent: Option<[i64; VIEW]>, t: &mut Tally) {
        let Some(v) = &self.view else {
            return;
        };
        v.native.clone().bind_mut().restore();
        let Some(sent) = sent.filter(|s| s[0] >= 0) else {
            t.unsent += v.native.bind().others(mover.clone(), v.bodies.clone());
            return;
        };
        let (render, older, span) = resolve(sent, self.tick);
        let told = GSSimHullView::rewind(
            v.native.clone(),
            mover.clone(),
            v.bodies.clone(),
            render,
            older,
            span,
            v.cut,
            v.snap.clone(),
            v.reach,
            Variant::nil(),
        );
        for (sum, n) in t.hulls.iter_mut().zip(told.as_slice()) {
            *sum += n;
        }
    }

    /// The row's node on its feet; answers `GSFpsState.ground_id`, none without a state.
    fn follow(&self, row: &Row) -> Option<i64> {
        if !row.controller.is_instance_valid() {
            return None;
        }
        let cols = {
            let me = self.this.bind();
            field::<Gd<Object>>(&row.controller, &me.k.state)
                .and_then(|s| field::<PackedFloat64Array>(&s, &me.k._f))
        }?;
        let f = cols.as_slice();
        let ground = ((*f.get(11)? as i64) << 32) | f[10] as i64;
        let node = row.node.clone().filter(|n| n.is_instance_valid());
        if let Some(mut node) = node.filter(|n| n.is_inside_tree()) {
            let feet = Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32);
            if node.get_global_position() != feet {
                node.set_global_position(feet);
            }
        }
        Some(ground)
    }
}

/// `GSPlayerHullView.resolve`: the tick drawn, the older tick of its pair (-1: none) and their span.
fn resolve([lag_q, command_tick, back, span]: [i64; VIEW], tick: i64) -> (f64, i64, i64) {
    let render = tick as f64 - lag_q as f64 * 0.25;
    let mut older = -1;
    if back >= 0 && command_tick >= 0 {
        older = command_tick - back;
        if span > 0 && render > (older + span) as f64 {
            older += ((render - older as f64) / span as f64) as i64 * span;
            if older as f64 > render {
                older -= span;
            }
        }
    }
    (render, older, span)
}

/// `gs_fps_roster_rows.gd` as its game holds it: the stock `ready` and `tick`, with no script run for either.
pub(crate) mod stock_rows {
    use super::GSSimRosterLanes;
    use crate::game_frame::{num, obj};
    use crate::hull_view::GSSimHullView;
    use crate::player_controller::{batch_loop, batch_rows};
    use crate::server_tick::GSSimServerTick;
    use crate::stock::Stock;
    use godot::classes::RefCounted;
    use godot::prelude::*;

    type Obj = Gd<Object>;

    static ROWS: Stock = Stock::new("gs_fps_roster_rows.gd", &["ready", "tick"]);

    fn flag(of: &Obj, name: &str) -> bool {
        of.get(name).booleanize()
    }

    fn whole(of: &Obj, name: &str) -> i64 {
        of.get(name).try_to().unwrap_or_default()
    }

    /// The hull view the rows ask, while its rules are on.
    fn lagged(rows: &Obj) -> Option<Obj> {
        let rules = obj(rows, "rules")?;
        obj(rows, "view").filter(|_| flag(&rules, "solid") && flag(&rules, "unlag"))
    }

    fn native_view(view: &Obj) -> Option<Gd<GSSimHullView>> {
        if !flag(view, "is_server") {
            return None;
        }
        // A snap rule that changed drops the grid, once.
        if let Ok(grid) = view.get("_grid_snap_fn").try_to::<Callable>()
            && grid.is_valid()
            && grid.to_variant() != view.get("snap_fn")
        {
            view.clone().call("_check_grid", &[]);
        }
        if let Ok(native) = view.get("_native").try_to::<Gd<GSSimHullView>>() {
            return Some(native);
        }
        // Made by the script at its first view.
        view.clone().call("native_view", &[]).try_to().ok()
    }

    /// Whether [`tick`] may run now.
    pub(crate) fn ready(rows: &Obj) -> bool {
        if !ROWS.extends(rows) || ROWS.own(rows) != 0 {
            return rows.clone().call("ready", &[]).booleanize();
        }
        let Some(walk) = obj(rows, "_walk") else {
            return false;
        };
        if !flag(rows, "native")
            || rows.get("_probe").is_nil()
            || rows.get("_loop").is_nil()
            || !flag(&walk, "enabled")
            || !flag(&walk, "_available")
            || flag(&walk, "_busy")
            || lagged(rows).is_some_and(|view| native_view(&view).is_none())
        {
            return false;
        }
        let (Some(mut motors), Some(mut events)) = (obj(&walk, "_motors"), obj(&walk, "_events"))
        else {
            return false;
        };
        let slots = batch_loop::slots(&mut events);
        slots
            && batch_rows::start(&mut motors, 1.0, slots)
            && whole(&motors, "_loop_flags") & 6 == 6
    }

    /// Ticks every row; the rows due their after-move.
    pub(crate) fn tick(rows: &mut Obj, tick: i64, delta: f64) -> PackedInt64Array {
        if ROWS.extends(rows)
            && ROWS.own(rows) & 2 == 0
            && let Some(due) = run(rows, tick, delta)
        {
            return due;
        }
        rows.call("tick", &[tick.to_variant(), delta.to_variant()])
            .try_to()
            .unwrap_or_default()
    }

    fn run(rows: &mut Obj, tick: i64, delta: f64) -> Option<PackedInt64Array> {
        let mut walk = obj(rows, "_walk")?;
        let mut motors = obj(&walk, "_motors")?;
        let mut events = obj(&walk, "_events")?;
        let mut lanes = rows.get("_loop").try_to::<Gd<GSSimRosterLanes>>().ok()?;
        let server = events
            .get("_native")
            .try_to::<Gd<GSSimServerTick>>()
            .ok()?;
        match lagged(rows) {
            Some(view) => lanes.bind_mut().set_view(
                native_view(&view)?,
                rows.get("bodies").try_to().ok()?,
                view.get("snap_fn").to(),
                num(&view, "teleport_cut"),
                num(&view, "reach"),
            ),
            None => lanes.bind_mut().clear_view(),
        }
        let slots = batch_loop::slots(&mut events);
        batch_rows::start(&mut motors, delta, slots);
        let flags = whole(&motors, "_loop_flags");
        walk.set("_busy", &true.to_variant());
        let told = GSSimRosterLanes::run(
            lanes,
            walk.clone(),
            motors,
            events,
            server,
            tick,
            delta,
            flags,
            rows.get("on").to(),
            rows.get("scales").to(),
            rows.get("views").to(),
            rows.get("after_rows").to(),
            rows.get("grounds").to(),
        );
        walk.set("_busy", &false.to_variant());
        let counts = told.as_slice();
        for (name, index) in [("native_rows", 1), ("script_rows", 11)] {
            let raised = (whole(rows, name) + counts[index]).to_variant();
            rows.set(name, &raised);
        }
        if let Some(view) = obj(rows, "view") {
            count(view, counts);
        }
        Some(PackedInt64Array::from(&counts[12..]))
    }

    /// `GSPlayerHullView.count_native`.
    fn count(mut view: Obj, counts: &[i64]) {
        let moved = (whole(&view, "moved_total") + counts[6]).to_variant();
        view.set("moved_total", &moved);
        let mut totals = view.get("counts").to::<VarDictionary>();
        for (name, index) in [("ring", 7), ("teleport", 9), ("none", 10)] {
            let last = totals
                .get(name)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or_default();
            totals.set(name, last + counts[index]);
        }
        if counts[8] > 0
            && let Ok(native) = view.get("_native").try_to::<Gd<GSSimHullView>>()
            && let Ok(owner) = view.try_cast::<RefCounted>()
        {
            GSSimHullView::count_miss(native, owner, counts[8]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn a_repeated_command_steps_its_pair_on() {
        assert_eq!(resolve([8, 100, 4, 2], 100), (98.0, 96, 2));
        assert_eq!(resolve([8, 100, 4, 2], 105), (103.0, 102, 2));
        assert_eq!(resolve([3, 100, -1, 0], 100), (99.25, -1, 0));
    }
}
