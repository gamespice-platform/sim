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

fn number(o: &Gd<Object>, name: &str) -> f64 {
    let v = o.get(name);
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
        .unwrap_or(0.0)
}

fn whole(o: &Gd<Object>, name: &str) -> i64 {
    o.get(name).try_to().unwrap_or(0)
}

fn flag(o: &Gd<Object>, name: &str) -> bool {
    o.get(name).try_to().unwrap_or(false)
}

/// `GSMapEntity.moves_rev`: it moves when any mover's motion or box may have changed.
fn moves_rev(entity: &Gd<Script>) -> i64 {
    entity.get("moves_rev").try_to().unwrap_or(0)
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
        mover: Mover {
            kind: match kind.as_str() {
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
        },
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

    /// The runtime, as an argument.
    pub(crate) fn io(&self) -> Variant {
        self.io.to_variant()
    }

    fn travel(&self, node: &mut Gd<Object>, back: i64) -> f64 {
        let args = [(self.tick - back).to_variant(), self.rate.to_variant()];
        node.call("_travel_at", &args).try_to().unwrap_or(0.0)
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
    /// No mover: only its `tick_view` is called.
    Other,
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
    /// The node's `motion_rev` the rest was read at.
    rev: i64,
    track: Option<Track>,
    solid: bool,
    /// The travel its model was last placed for.
    shown: f64,
    inside: Vec<Inside>,
}

impl Row {
    fn new(node: Gd<Object>, mover_script: &Gd<Script>) -> Self {
        let way = if node.get("motion_rev").is_nil() {
            Way::Other
        } else if node.get_script().as_ref() == Some(mover_script) {
            Way::Plain
        } else {
            Way::Asks
        };
        Self::of(node, way)
    }

    fn of(node: Gd<Object>, way: Way) -> Self {
        let mut row = Self {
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
                node.call("_freed", std::slice::from_ref(&b.id));
            }
            std::mem::take(&mut b.seen)
        });
    }
}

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
    /// [param entity_script] is GSMapEntity, [param mover_script] GSMapMoverNode: a mover with another script is asked
    /// for its travel, pose and view.
    #[func]
    fn set_movers(&mut self, list: Variant, entity_script: Gd<Script>, mover_script: Gd<Script>) {
        crate::calls::hit("GSSimMapMovers.set_movers");
        self.rev = moves_rev(&entity_script);
        self.entity = Some(entity_script);
        let list = list.try_to::<AnyArray>().ok();
        self.rows = list
            .iter()
            .flat_map(|l| l.iter_shared())
            .filter_map(|n| n.try_to::<Gd<Object>>().ok())
            .map(|n| Row::new(n, &mover_script))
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

    /// Places the models of the movers that moved and calls [code]tick_view[/code] of the entities that show
    /// themselves.
    #[func(gd_self)]
    pub(crate) fn view(mut this: Gd<Self>, io: Gd<Object>) {
        crate::calls::hit("GSSimMapMovers.view");
        let now = Now::read(io);
        let mut turn = Turn::take(&mut this);
        for i in 0..turn.rows.len() {
            let row = &mut turn.rows[i];
            if row.way != Way::Plain {
                row.node.call("tick_view", &[now.io.to_variant()]);
                turn.refresh();
                continue;
            }
            let Some(track) = &row.track else {
                continue;
            };
            let f = track.mover.travel(now.tick, now.rate);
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
            let f = Now::read(io).travel(&mut mover, 0);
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
        now.io
            .call("carry_body", &[body, speed.to_variant(), mover.clone()]);
        if !pushed {
            continue;
        }
        let id = info.get("id").unwrap_or_default();
        let steps = row.hold(&id, feet, by);
        if steps >= BLOCK_TICKS {
            let args = [now.io.to_variant(), info.to_variant(), steps.to_variant()];
            row.node.call("_blocked", &args);
        }
    }
    called
}
