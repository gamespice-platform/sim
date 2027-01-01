//! `GSSimMapMovers`: a tick of a map's doors, lifts, spinners and trains (GameSpice Map's `GSMapMoverNode`). It works
//! out which moved, pushes or carries the bodies in their way and places their models. The script is called only for a
//! body that is moved, one that blocks a mover, and an entity whose own script says how it moves or shows.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Script;
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_movers::pose::{BLOCK_TICKS, Held, Path, Shape, Sweep, Touch, Track};
use gs_sim_movers::{Bodies, Kind, Mover};

use crate::stock::Stock;

/// A mover whose class overrides neither goes by the rules here.
static MOVER: Stock = Stock::new("gs_map_mover_node.gd", &["pose_delta", "_travel_at"]);

/// A mover whose class overrides neither has its model placed here.
static MOVER_VIEW: Stock = Stock::new("gs_map_mover_node.gd", &["tick_view", "_view"]);

/// A physics brush whose class does not override it is shown here.
static BODY_VIEW: Stock = Stock::new("gs_map_physbox.gd", &["tick_view"]);

/// Any other entity has nothing to show each tick unless its class overrides it.
static ENTITY_VIEW: Stock = Stock::new("gs_map_entity.gd", &["tick_view"]);

pub(crate) fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub(crate) fn xform(t: Transform3D) -> Xform {
    Xform {
        rows: t.basis.rows.map(v3),
        origin: v3(t.origin),
    }
}

pub(crate) fn vector(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

pub(crate) fn transform(x: &Xform) -> Transform3D {
    let [a, b, c] = x.rows.map(vector);
    Transform3D::new(Basis::from_rows(a, b, c), vector(x.origin))
}

fn place(o: &Gd<Object>, name: &str) -> Xform {
    let t: Option<Transform3D> = o.get(name).try_to().ok();
    t.map_or(Xform::IDENTITY, xform)
}

fn point(o: &Gd<Object>, name: &str) -> Vec3 {
    v3(o.get(name).try_to().unwrap_or_default())
}

pub(crate) fn number(o: &Gd<Object>, name: &str) -> f64 {
    let v = o.get(name);
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
        .unwrap_or(0.0)
}

pub(crate) fn whole(o: &Gd<Object>, name: &str) -> i64 {
    o.get(name).try_to_relaxed().unwrap_or(0)
}

pub(crate) fn flag(o: &Gd<Object>, name: &str) -> bool {
    o.get(name).try_to_relaxed().unwrap_or(false)
}

/// `GSMapEntity.moves_rev`: it moves when any mover's motion or box may have changed.
fn moves_rev(entity: &Gd<Script>) -> i64 {
    entity.get("moves_rev").try_to_relaxed().unwrap_or(0)
}

fn path(node: &Gd<Object>, turns: bool) -> Path {
    let corners = node.get("_corners").try_to::<AnyArray>().ok();
    let cum: PackedFloat64Array = node.get("_cum").try_to().unwrap_or_default();
    Path {
        corners: corners
            .iter()
            .flat_map(|c| c.iter_shared())
            .map(|c| v3(c.try_to().unwrap_or_default()))
            .collect(),
        cum: cum.to_vec(),
        turns,
    }
}

fn shape(node: &Gd<Object>, record: &Gd<Object>, kind: &str) -> Shape {
    let axis = || point(record, "axis").normalized();
    match kind {
        "slide" | "button" | "plat" => {
            let (way, distance) = (point(record, "direction"), number(record, "distance"));
            if distance > 0.0 && way != Vec3::default() {
                Shape::Slide(way, distance)
            } else {
                Shape::Still
            }
        }
        "rotate" | "rotate_button" => match number(record, "degrees") {
            0.0 => Shape::Still,
            degrees => Shape::Hinge(axis(), degrees),
        },
        "spin" => Shape::Spin(axis()),
        "path" => Shape::Path(path(
            node,
            record.get("classname").to_string() == "func_tanktrain",
        )),
        _ => Shape::Still,
    }
}

/// The mover as its node has it now, and whether it is solid; `None` for a node without a record.
fn read(node: &Gd<Object>) -> Option<(Track, bool)> {
    let record = node.get("mover").try_to::<Gd<Object>>().ok()?;
    let kind = record.get("kind").to_string();
    let half = point(node, "hit_half");
    let mut track = Track {
        mover: motion(node, &kind),
        shape: shape(node, &record, &kind),
        side: number(node, "_side"),
        origin: point(&record, "origin"),
        frame: place(node, "hit_frame"),
        half,
        base: place(node, "_base"),
    };
    track.bound();
    if half == Vec3::default() {
        track.mover.reach = -1.0;
    }
    Some((track, flag(&record, "solid")))
}

/// The change of frame between two adjacent poses of the same mover.
pub(crate) fn ride(node: &mut Gd<Object>, tick: i64, rate: i64) -> Transform3D {
    if MOVER.own(node) != 0 || !MOVER.extends(node) {
        let mut pose = |t: i64| {
            node.call("pose_delta", vslice![t, rate])
                .try_to::<Transform3D>()
                .unwrap_or_default()
        };
        return pose(tick) * pose(tick - 1).affine_inverse();
    }
    let Some((track, _)) = read(node) else {
        return Transform3D::IDENTITY;
    };
    let pose = |t: i64| transform(&track.pose(track.mover.travel(t, rate)));
    pose(tick) * pose(tick - 1).affine_inverse()
}

pub(crate) fn motion(node: &Gd<Object>, kind: &str) -> Mover {
    Mover {
        kind: match kind {
            "spin" => Kind::Spin,
            "path" => Kind::Path,
            _ => Kind::Fraction,
        },
        from: number(node, "_from"),
        to: number(node, "_to"),
        start: whole(node, "_t0"),
        seconds: number(node, "_tt"),
        at: number(node, "_a0"),
        speed: number(node, "_v"),
        speed_from: number(node, "_vf"),
        accel: number(node, "_acc"),
        length: number(node, "_length"),
        ring: flag(node, "_ring"),
        ..Mover::default()
    }
}

/// Change direction from the current fraction, invalidating the previous arrival.
pub(crate) fn move_to(node: &mut Gd<Object>, io: &mut Gd<Object>, target: f64) {
    let now = whole(io, "now");
    let rate = whole(io, "rate");
    let mover = motion(node, "slide");
    let from = mover.travel(now, rate);
    start_move(node, io, from, target);
}

pub(crate) fn start_move(node: &mut Gd<Object>, io: &mut Gd<Object>, from: f64, target: f64) {
    let now = whole(io, "now");
    let rate = whole(io, "rate");
    let seconds = number(node, "_tt");
    let generation = whole(node, "_gen") + 1;
    node.set("_from", &from.to_variant());
    node.set("_to", &target.to_variant());
    node.set("_t0", &now.to_variant());
    node.set("_gen", &generation.to_variant());
    let ticks = if seconds > 0.0 {
        ((target - from).abs() * seconds * rate as f64 - 1e-6).ceil()
    } else {
        0.0
    };
    crate::map_queue::schedule(
        io,
        node.clone(),
        "__arrive".into(),
        GString::from(&generation.to_string()),
        ticks / rate as f64,
    );
    let state = varray![from, target, now, seconds];
    crate::map_orders::report(io, node, "motion", state.to_variant());
}

pub(crate) fn spin_velocity(mover: &Mover, tick: i64, rate: i64) -> f64 {
    if mover.accel <= 0.0 {
        return mover.speed;
    }
    let step = mover.accel * (tick - mover.start) as f64 / rate as f64;
    let difference = mover.speed - mover.speed_from;
    if difference.abs() <= step {
        mover.speed
    } else {
        mover.speed_from + difference.signum() * step
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapMotion {}

#[godot_api]
impl GSSimMapMotion {
    #[func]
    fn fraction(&self, node: Gd<Object>, tick: i64, rate: i64) -> f64 {
        crate::calls::hit("GSSimMapMotion.fraction");
        motion(&node, "slide").travel(tick, rate)
    }

    #[func]
    fn angle(&self, node: Gd<Object>, tick: i64, rate: i64) -> f64 {
        crate::calls::hit("GSSimMapMotion.angle");
        motion(&node, "spin").travel(tick, rate)
    }

    #[func]
    fn velocity(&self, node: Gd<Object>, tick: i64, rate: i64) -> f64 {
        crate::calls::hit("GSSimMapMotion.velocity");
        spin_velocity(&motion(&node, "spin"), tick, rate)
    }

    #[func]
    fn order(
        &self,
        mut node: Gd<Object>,
        mut io: Gd<Object>,
        name: GString,
        param: GString,
        actor: Variant,
    ) -> bool {
        crate::calls::hit("GSSimMapMotion.order");
        crate::map_orders::input(&mut io, &mut node, &name.to_string(), &param, actor)
    }

    #[func]
    fn press(&self, mut node: Gd<Object>, mut io: Gd<Object>, actor: Variant) {
        crate::calls::hit("GSSimMapMotion.press");
        if let Ok(record) = node.get("mover").try_to::<Gd<Object>>() {
            crate::map_orders::press(&mut io, &mut node, &record, actor);
        }
    }

    #[func]
    fn drive(&self, mut node: Gd<Object>, mut io: Gd<Object>, direction: f64, speed: f64) {
        crate::calls::hit("GSSimMapMotion.drive");
        crate::map_orders::drive(&mut io, &mut node, direction, speed);
    }

    #[func]
    fn distance(&self, node: Gd<Object>, tick: i64, rate: i64) -> f64 {
        crate::calls::hit("GSSimMapMotion.distance");
        motion(&node, "path").travel(tick, rate)
    }

    #[func]
    fn point(&self, node: Gd<Object>, distance: f64) -> Vector3 {
        crate::calls::hit("GSSimMapMotion.point");
        vector(path(&node, false).point(distance, &motion(&node, "path")))
    }

    #[func]
    fn yaw(&self, node: Gd<Object>, distance: f64) -> f64 {
        crate::calls::hit("GSSimMapMotion.yaw");
        path(&node, true).yaw(distance, &motion(&node, "path"))
    }

    #[func]
    fn travel(&self, node: Gd<Object>, tick: i64, rate: i64) -> f64 {
        crate::calls::hit("GSSimMapMotion.travel");
        let Ok(record) = node.get("mover").try_to::<Gd<Object>>() else {
            return 0.0;
        };
        motion(&node, &record.get("kind").to_string()).travel(tick, rate)
    }

    #[func]
    fn pose(&self, node: Gd<Object>, travel: f64) -> Transform3D {
        crate::calls::hit("GSSimMapMotion.pose");
        read(&node).map_or(Transform3D::IDENTITY, |(track, _)| {
            transform(&track.pose(travel))
        })
    }

    #[func]
    fn move_to(&self, mut node: Gd<Object>, mut io: Gd<Object>, target: f64) {
        crate::calls::hit("GSSimMapMotion.move_to");
        move_to(&mut node, &mut io, target);
    }

    #[func]
    fn blocked(&self, mut node: Gd<Object>, mut io: Gd<Object>, info: AnyDictionary) {
        crate::calls::hit("GSSimMapMotion.blocked");
        crate::map_press::blocked_stock(&mut node, &mut io, info);
    }
}

/// Puts the model of `node` where travel `f` has it; false when it is to be tried again next tick. A mover without a
/// model is done: binding one moves its `motion_rev`.
fn draw(node: &Gd<Object>, track: &Track, f: f64) -> bool {
    let Some(shown) = track.shown(f) else {
        return true;
    };
    let Ok(mut model) = node.get("node").try_to::<Gd<Node3D>>() else {
        return true;
    };
    if !flag(node, "alive") {
        return false;
    }
    model.set_transform(transform(&shown));
    true
}

pub(crate) fn show(io: &Gd<Object>, node: &Gd<Object>) {
    if let Some((track, _)) = read(node) {
        let now = Now::read(io.clone());
        draw(node, &track, track.mover.travel(now.tick, now.rate));
    }
}

/// The tick's numbers of the runtime.
pub(crate) struct Now {
    io: Gd<Object>,
    tick: i64,
    rate: i64,
}

impl Now {
    pub(crate) fn read(io: Gd<Object>) -> Self {
        Self {
            tick: whole(&io, "now"),
            rate: whole(&io, "rate"),
            io,
        }
    }

    pub(crate) fn runtime(&self) -> Gd<Object> {
        self.io.clone()
    }

    /// The runtime, as an argument.
    pub(crate) fn io(&self) -> Variant {
        self.io.to_variant()
    }

    fn travel(&self, node: &mut Gd<Object>, back: i64) -> f64 {
        let args = [(self.tick - back).to_variant(), self.rate.to_variant()];
        node.call("_travel_at", &args).try_to_relaxed().unwrap_or(0.0)
    }

    fn pose(&self, node: &mut Gd<Object>, back: i64) -> Xform {
        let args = [(self.tick - back).to_variant(), self.rate.to_variant()];
        let pose: Option<Transform3D> = node.call("pose_delta", &args).try_to().ok();
        pose.map_or(Xform::IDENTITY, xform)
    }
}

/// Who moves an entity.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// The rules here.
    Plain,
    /// A mover whose own script answers for its travel, its pose and its view.
    Asks,
    /// No mover.
    Other,
}

/// Who shows an entity each tick.
#[derive(Clone, Copy, PartialEq)]
enum Shows {
    /// The travel the rules here work out.
    Travel,
    /// A mover's model, placed for the travel its script answers.
    Asked,
    /// A physics brush: the pose of its body.
    Body,
    /// Its class's own `tick_view`.
    Script,
    Nothing,
}

impl Shows {
    fn of(node: &Gd<Object>, way: Way) -> Self {
        if way != Way::Other {
            return match (MOVER_VIEW.own(node), way) {
                (0, Way::Plain) => Self::Travel,
                (0, _) => Self::Asked,
                _ => Self::Script,
            };
        }
        if BODY_VIEW.extends(node) {
            return if BODY_VIEW.own(node) == 0 {
                Self::Body
            } else {
                Self::Script
            };
        }
        if ENTITY_VIEW.own(node) == 0 {
            Self::Nothing
        } else {
            Self::Script
        }
    }
}

/// A body in the box, by its id.
struct Inside {
    id: Variant,
    held: Held,
    /// It blocked the mover, which may count its hits.
    blocked: bool,
    seen: bool,
}

/// One entity.
struct Row {
    node: Gd<Object>,
    way: Way,
    shows: Shows,
    /// The node's `motion_rev` the rest was read at.
    rev: i64,
    track: Option<Track>,
    solid: bool,
    /// The travel its model was last placed for.
    shown: f64,
    inside: Vec<Inside>,
}

impl Row {
    fn new(node: Gd<Object>) -> Self {
        let way = if node.get("motion_rev").is_nil() {
            Way::Other
        } else if MOVER.extends(&node) && MOVER.own(&node) == 0 {
            Way::Plain
        } else {
            Way::Asks
        };
        Self::of(node, way)
    }

    fn of(node: Gd<Object>, way: Way) -> Self {
        let mut row = Self {
            shows: Shows::of(&node, way),
            node,
            way,
            rev: 0,
            track: None,
            solid: false,
            shown: f64::NAN,
            inside: Vec::new(),
        };
        row.read();
        row
    }

    fn read(&mut self) {
        if self.way == Way::Other {
            return;
        }
        self.rev = whole(&self.node, "motion_rev");
        self.shown = f64::NAN;
        self.track = None;
        if let Some((track, solid)) = read(&self.node) {
            self.track = Some(track);
            self.solid = solid;
        }
    }

    fn refresh(&mut self) {
        if self.way != Way::Other && whole(&self.node, "motion_rev") != self.rev {
            self.read();
        }
    }

    /// The step of the box this tick when it moved and has anybody to push.
    fn sweep(&mut self, now: &Now, tick: &Push, bodies: Bodies) -> Option<Sweep> {
        let track = self.track.as_ref()?;
        if !self.solid || track.mover.reach < 0.0 {
            return None;
        }
        let (at, was) = if self.way == Way::Plain {
            let m = &track.mover;
            (
                m.travel(now.tick, now.rate),
                m.travel(now.tick - 1, now.rate),
            )
        } else {
            (now.travel(&mut self.node, 0), now.travel(&mut self.node, 1))
        };
        if at == was {
            self.inside.clear();
            return None;
        }
        if self.inside.is_empty() && !track.mover.any_near(bodies, tick.ride, tick.pushes) {
            return None;
        }
        if !flag(&self.node, "alive") {
            return None;
        }
        let (before, after) = if self.way == Way::Plain {
            (track.pose(was), track.pose(at))
        } else {
            (now.pose(&mut self.node, 1), now.pose(&mut self.node, 0))
        };
        let sweep = Sweep::new(track, &before, &after, tick.ride, tick.pushes);
        if sweep.is_none() {
            self.inside.clear();
        }
        sweep
    }

    /// Notes a push of the body `id` and answers how many in a row it did not give way to.
    fn hold(&mut self, id: &Variant, feet: Vec3, push: Vec3) -> i64 {
        let at = self.inside.iter().position(|b| b.id == *id);
        let held = Held::next(at.map(|i| &self.inside[i].held), feet, push);
        let blocked = held.steps >= BLOCK_TICKS;
        match at {
            Some(i) => {
                let body = &mut self.inside[i];
                body.held = held;
                body.blocked |= blocked;
                body.seen = true;
            }
            None => self.inside.push(Inside {
                id: id.clone(),
                held,
                blocked,
                seen: true,
            }),
        }
        held.steps
    }

    /// Lets go of the bodies this step did not find in the box.
    fn let_go(&mut self) {
        let node = &mut self.node;
        self.inside.retain_mut(|b| {
            if !b.seen && b.blocked {
                crate::map_press::freed(node, &b.id);
            }
            std::mem::take(&mut b.seen)
        });
    }
}

/// A physics brush's tick (`GSMapPhysbox`): the authority reports the pose of a body that moved, ten times a second at
/// most, and a client eases its frozen body toward the last pose received.
pub(crate) fn show_body(node: &mut Gd<Object>, now: &Now) {
    let Ok(mut body) = node.get("body").try_to::<Gd<Node3D>>() else {
        return;
    };
    if !flag(node, "alive") {
        return;
    }
    let at = body.get_transform();
    if !flag(&now.io, "authoritative") {
        if flag(node, "_has_target") {
            let target: Transform3D = node.get("_pose_target").try_to().unwrap_or_default();
            body.set_transform(at.interpolate_with(&target, 0.4));
        }
        return;
    }
    if now.tick - whole(node, "_pose_tick") < (now.rate / 10).max(1) {
        return;
    }
    let sent: Transform3D = node.get("_pose_sent").try_to().unwrap_or_default();
    let turn = at.basis.get_quaternion();
    if f64::from(at.origin.distance_to(sent.origin)) < BODY_STILL
        && f64::from(turn.angle_to(sent.basis.get_quaternion())) < BODY_STILL
    {
        return;
    }
    node.set("_pose_tick", &now.tick.to_variant());
    node.set("_pose_sent", &at.to_variant());
    let o = at.origin;
    let pose: VarArray = [o.x, o.y, o.z, turn.x, turn.y, turn.z, turn.w]
        .iter()
        .map(|x| f64::from(*x).to_variant())
        .collect();
    crate::map_entities::report(&mut now.io.clone(), node, "pose", pose.to_variant());
}

/// Metres and radians below which a body has not moved since its pose was last sent.
const BODY_STILL: f64 = 0.002;

/// A mover that carries a volume.
pub(crate) struct Carrier(Row);

impl Carrier {
    pub(crate) fn new(node: Gd<Object>) -> Self {
        let plain = MOVER.extends(&node) && MOVER.own(&node) == 0;
        Self(Row::of(node, if plain { Way::Plain } else { Way::Asks }))
    }

    /// How far it has moved since the map was built (`GSMapMoverNode.pose_delta`), or `None` once it is gone.
    pub(crate) fn pose(&mut self, now: &Now) -> Option<Xform> {
        let row = &mut self.0;
        if !flag(&row.node, "alive") {
            return None;
        }
        if row.way != Way::Plain {
            return Some(now.pose(&mut row.node, 0));
        }
        row.refresh();
        let track = row.track.as_ref()?;
        Some(track.pose(track.mover.travel(now.tick, now.rate)))
    }
}

/// What the movers may do to the bodies this tick.
struct Push {
    ride: f64,
    pushes: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapMovers {
    rows: Vec<Row>,
    /// `GSMapEntity`, whose `moves_rev` tells of a change.
    entity: Option<Gd<Script>>,
    rev: i64,
}

/// The rows, taken out while the script may call back in.
struct Turn {
    rows: Vec<Row>,
    entity: Option<Gd<Script>>,
    rev: i64,
}

impl Turn {
    fn take(this: &mut Gd<GSSimMapMovers>) -> Self {
        let mut me = this.bind_mut();
        let mut turn = Self {
            rows: std::mem::take(&mut me.rows),
            entity: me.entity.clone(),
            rev: me.rev,
        };
        drop(me);
        turn.refresh();
        turn
    }

    /// Reads again what changed since the rows were read.
    fn refresh(&mut self) {
        let rev = self.entity.as_ref().map_or(0, moves_rev);
        if rev != self.rev {
            self.rev = rev;
            self.rows.iter_mut().for_each(Row::refresh);
        }
    }

    fn give_back(self, this: &mut Gd<GSSimMapMovers>) {
        let mut me = this.bind_mut();
        if me.rows.is_empty() {
            me.rows = self.rows;
            me.rev = self.rev;
        }
    }
}

#[godot_api]
impl GSSimMapMovers {
    /// The entities, in order: movers, and for [method view] others with a [code]tick_view[/code] of their own.
    /// [param entity_script] is GSMapEntity. A mover whose class overrides [code]pose_delta[/code] or
    /// [code]_travel_at[/code] is asked for them, one that overrides [code]tick_view[/code] for its view.
    #[func]
    pub(crate) fn set_movers(
        &mut self,
        list: Variant,
        entity_script: Gd<Script>,
        _mover_script: Gd<Script>,
    ) {
        crate::calls::hit("GSSimMapMovers.set_movers");
        self.rev = moves_rev(&entity_script);
        self.entity = Some(entity_script);
        let list = list.try_to::<AnyArray>().ok();
        self.rows = list
            .iter()
            .flat_map(|l| l.iter_shared())
            .filter_map(|n| n.try_to::<Gd<Object>>().ok())
            .map(Row::new)
            .collect();
    }

    /// Carries the bodies that stand on a mover and pushes the ones in its way, through the runtime's
    /// [code]carry_body[/code], and tells a mover of a body that blocks it. [param bodies] are the volumes' records,
    /// the rest their columns.
    #[func(gd_self)]
    pub(crate) fn push(
        mut this: Gd<Self>,
        io: Gd<Object>,
        bodies: Variant,
        feet: PackedVector3Array,
        heights: PackedFloat32Array,
        radii: PackedFloat32Array,
    ) {
        crate::calls::hit("GSSimMapMovers.push");
        let Ok(infos) = bodies.try_to::<AnyArray>() else {
            return;
        };
        let feet: Vec<Vec3> = feet.as_slice().iter().map(|p| v3(*p)).collect();
        let columns = Bodies {
            feet: &feet,
            heights: heights.as_slice(),
            radii: radii.as_slice(),
        };
        let mut now = Now::read(io);
        let tick = Push {
            ride: number(&now.io, "mover_ride"),
            pushes: flag(&now.io, "mover_push"),
        };
        let mut turn = Turn::take(&mut this);
        for i in 0..turn.rows.len() {
            let row = &mut turn.rows[i];
            if let Some(sweep) = row.sweep(&now, &tick, columns) {
                let moved = push_row(row, &sweep, &mut now, columns, &infos);
                row.let_go();
                if moved {
                    turn.refresh();
                }
            }
        }
        turn.give_back(&mut this);
    }

    /// Places the models of the movers that moved, reports or eases the physics brushes, and calls
    /// [code]tick_view[/code] of the entities whose class overrides it.
    #[func(gd_self)]
    pub(crate) fn view(mut this: Gd<Self>, io: Gd<Object>) {
        crate::calls::hit("GSSimMapMovers.view");
        let now = Now::read(io);
        let mut turn = Turn::take(&mut this);
        for i in 0..turn.rows.len() {
            let row = &mut turn.rows[i];
            match row.shows {
                Shows::Travel | Shows::Asked => {}
                Shows::Body => {
                    show_body(&mut row.node, &now);
                    continue;
                }
                Shows::Script => {
                    row.node.call("tick_view", &[now.io.to_variant()]);
                    turn.refresh();
                    continue;
                }
                Shows::Nothing => continue,
            }
            let Some(track) = &row.track else {
                continue;
            };
            let f = if row.shows == Shows::Travel {
                track.mover.travel(now.tick, now.rate)
            } else {
                now.travel(&mut row.node, 0)
            };
            if f != row.shown && draw(&row.node, track, f) {
                row.shown = f;
            }
        }
        turn.give_back(&mut this);
    }

    /// Places the model of [param mover], a GSMapMoverNode, for the runtime's tick now: for a map that is just bound
    /// or a state that was just loaded.
    #[func(gd_self)]
    fn show(_this: Gd<Self>, io: Gd<Object>, mover: Gd<Object>) {
        crate::calls::hit("GSSimMapMovers.show");
        let mut mover = mover;
        if let Some((track, _)) = read(&mover) {
            let now = Now::read(io);
            let f = if MOVER.own(&mover) == 0 && MOVER.extends(&mover) {
                track.mover.travel(now.tick, now.rate)
            } else {
                now.travel(&mut mover, 0)
            };
            draw(&mover, &track, f);
        }
    }
}

/// Moves the bodies one mover's step reaches; whether it called the script for any.
fn push_row(row: &mut Row, sweep: &Sweep, now: &mut Now, bodies: Bodies, infos: &AnyArray) -> bool {
    let mut called = false;
    let mover = row.node.to_variant();
    let columns = bodies.feet.iter().zip(bodies.heights).zip(bodies.radii);
    for (i, ((&feet, &h), &r)) in columns.enumerate() {
        let (by, pushed) = match sweep.touch(feet, f64::from(h), f64::from(r)) {
            Touch::Clear => continue,
            Touch::Rides(by) => (by, false),
            Touch::Pushes(by) => (by, true),
        };
        let Some(info) = infos.get(i).and_then(|b| b.try_to::<AnyDictionary>().ok()) else {
            continue;
        };
        called = true;
        let body = info.get("body").unwrap_or_default();
        let speed = vector(by) * now.rate as f32;
        crate::map_press::carry(&mut now.io, body, speed, &mover);
        if !pushed {
            continue;
        }
        let id = info.get("id").unwrap_or_default();
        let steps = row.hold(&id, feet, by);
        if steps >= BLOCK_TICKS {
            crate::map_press::blocked(&mut row.node, &mut now.io, info, steps);
        }
    }
    called
}
