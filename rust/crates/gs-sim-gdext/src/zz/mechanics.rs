//! game-zombie-zone's map mechanics for one tick: how far each door, lift and train has gone, who opens a door by
//! standing near it, who enters a trigger, what a hurt or push volume reaches, and where each mover's body and node
//! are. The state stays in the script's dictionaries (inputs, snapshots and a suite write them); what never changes
//! after a build is read once. An output, a direction change and the door's own box test stay the script's functions.

#[cfg(feature = "movers")]
pub(crate) mod events;
pub(crate) mod input;
use std::cell::Cell;
use std::rc::Rc;

use godot::builtin::{Aabb, AnyArray, AnyDictionary, Plane as GPlane};
use godot::classes::physics_server_3d::BodyState;
use godot::classes::{CollisionObject3D, Node3D, PhysicsServer3D, Script};
use godot::obj::Singleton;
use godot::prelude::*;
use gs_sim_volumes::brushes::{Plane, touches_column};

use super::hazards::{number, point, put, real, whole};
use crate::zz_survivor::{is_alive, object, read, stand};

static MECHANICS: crate::stock::Stock = crate::stock::Stock::new(
    "zz_mechanics.gd",
    &[
        "step",
        "_logic_to",
        "_fire",
        "_set_dir",
        "_occupied",
        "ladder_boxes",
        "_swing_away",
    ],
);
static LOGIC: crate::stock::Stock = crate::stock::Stock::new("gs_map_io.gd", &["raise", "_settle"]);

/// Ticks between two looks at who is near an automatic door, and between two looks at the volumes.
const NEAR_EVERY: i64 = 4;
const VOLUME_EVERY: i64 = 2;
/// How far past its own box an automatic door feels somebody, and how long it stays open with nobody there.
const DOOR_PAD: f32 = 1.5;
const STAY_OPEN_SECONDS: f64 = 2.0;
/// Past a box's faces a point still counts as near: more than float rounding, less than an exact test feels.
const PAD: f32 = 0.01;
/// How far outside a brush's plane a point still counts as inside.
const PLANE_SLACK: f32 = 0.0001;
const PLAYER_HEIGHT: f64 = 1.8;
const NPC_HEIGHT: f64 = 1.75;
const TEAM_ZOMBIES: i64 = 2;
const TEAM_SURVIVORS: i64 = 3;
const VOLUME_SCRIPT: &str = "res://addons/gs_map/bsp/gs_map_volume.gd";

/// How a mover goes from closed to open.
enum Way {
    /// Along the points of a track, from the first one.
    Path {
        points: Vec<Vector3>,
        length: f64,
    },
    /// Round and round for ever.
    Spin {
        axis: Vector3,
        rate: f64,
    },
    /// By an angle about its axis.
    Turn {
        axis: Vector3,
        angle: f64,
    },
    Slide {
        by: Vector3,
    },
}

/// One mover: its dictionary, and what the build fixed.
struct Mover {
    live: VarDictionary,
    index: i64,
    way: Way,
    solid: bool,
    origin: Vector3,
    /// Where a door's leaf stands closed.
    base: Option<Transform3D>,
    zone: Aabb,
    travel: f64,
    wait: f64,
    auto: bool,
    toggle: bool,
    entity: i64,
}

/// A trigger volume.
struct Trigger {
    live: VarDictionary,
    volume: Gd<Object>,
    entity: i64,
    /// The box round the brushes; none for a volume that has to be asked.
    column: Option<Aabb>,
    brushes: Vec<Vec<Plane>>,
}

/// A push or gravity volume a player's prediction feels.
struct Force {
    live: VarDictionary,
    volume: Gd<Object>,
    push: bool,
    bounds: Aabb,
    /// None for a volume with a script of its own, which is asked.
    brushes: Option<Vec<Vec<Plane>>>,
}

#[derive(Default)]
struct Built {
    movers: Vec<Mover>,
    copies: Vec<Mover>,
    triggers: Vec<Trigger>,
    forces: Vec<Force>,
    toggles: Vec<(VarDictionary, Aabb)>,
}

/// Somebody a map volume can touch.
struct Body {
    who: Gd<Object>,
    feet: Vector3,
    player: bool,
}

impl Body {
    fn height(&self) -> f64 {
        if self.player {
            PLAYER_HEIGHT
        } else {
            NPC_HEIGHT
        }
    }

    /// The row gs-map's volumes read. A zombie counts as a client of the source game (it was one), so a volume made
    /// for "clients" reaches it and the map's own team filter picks who.
    fn row(&self) -> VarDictionary {
        let mut row = VarDictionary::new();
        let (id, name, class, team) = if self.player {
            let id = self.who.get("player_id");
            let name = id.stringify();
            (id, name, "player", TEAM_SURVIVORS)
        } else {
            (
                self.who.get("instance_id"),
                GString::new(),
                "npc",
                TEAM_ZOMBIES,
            )
        };
        put(&mut row, "id", id);
        put(&mut row, "body", self.who.to_variant());
        put(&mut row, "position", self.feet.to_variant());
        put(&mut row, "height", self.height().to_variant());
        put(&mut row, "kind", "player".to_variant());
        put(&mut row, "name", name.to_variant());
        put(&mut row, "class", class.to_variant());
        put(&mut row, "team", team.to_variant());
        row
    }
}

fn grown(of: Aabb, by: f32) -> Aabb {
    let more = Vector3::new(by, by, by);
    Aabb {
        position: of.position - more,
        size: of.size + more + more,
    }
}

fn holds(within: &Aabb, at: Vector3) -> bool {
    let (low, high) = (within.position, within.position + within.size);
    at.x >= low.x
        && at.y >= low.y
        && at.z >= low.z
        && at.x <= high.x
        && at.y <= high.y
        && at.z <= high.z
}

/// Whether two boxes share room; touching faces do not.
fn overlap(a: &Aabb, b: &Aabb) -> bool {
    let (ah, bh) = (a.position + a.size, b.position + b.size);
    a.position.x < bh.x
        && ah.x > b.position.x
        && a.position.y < bh.y
        && ah.y > b.position.y
        && a.position.z < bh.z
        && ah.z > b.position.z
}

/// The thin column a body stands for.
fn column(feet: Vector3, height: f64) -> Aabb {
    Aabb {
        position: feet - Vector3::new(0.05, 0.0, 0.05),
        size: Vector3::new(0.1, height as f32, 0.1),
    }
}

fn flag(entry: &VarDictionary, name: &str) -> bool {
    entry.get(name).is_some_and(|v| v.booleanize())
}

fn boxed(entry: &VarDictionary, name: &str) -> Aabb {
    entry
        .get(name)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn node(entry: &VarDictionary, name: &str) -> Option<Gd<Node3D>> {
    entry.get(name)?.try_to::<Gd<Node3D>>().ok()
}

fn callable(of: &Gd<Object>, name: &str) -> Option<Callable> {
    of.get(name)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}

/// The dictionaries of a script list, sharing their storage.
fn entries(owner: &Gd<Object>, name: &str) -> Vec<VarDictionary> {
    owner
        .get(name)
        .try_to::<AnyArray>()
        .map(|all| {
            all.iter_shared()
                .filter_map(|one| one.try_to().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn brushes(volume: &Gd<Object>) -> Vec<Vec<Plane>> {
    let Ok(all) = volume.get("_brushes").try_to::<AnyArray>() else {
        return Vec::new();
    };
    all.iter_shared()
        .filter_map(|brush| brush.try_to::<AnyArray>().ok())
        .map(|brush| {
            brush
                .iter_shared()
                .filter_map(|plane| plane.try_to::<GPlane>().ok())
                .map(|p| [p.normal.x, p.normal.y, p.normal.z, p.d])
                .collect()
        })
        .collect()
}

/// Whether [param volume] runs gs-map's own script, so its brushes answer for it.
fn stock(volume: &Gd<Object>) -> bool {
    volume
        .get_script()
        .is_some_and(|script: Gd<Script>| script.get_path() == VOLUME_SCRIPT)
}

fn inside(brushes: &[Vec<Plane>], at: Vector3) -> bool {
    brushes.iter().any(|brush| {
        brush
            .iter()
            .all(|p| p[0] * at.x + p[1] * at.y + p[2] * at.z <= p[3] + PLANE_SLACK)
    })
}

fn turned(axis: Vector3, angle: f64) -> Basis {
    match axis.try_normalized() {
        Some(axis) => Basis::from_axis_angle(axis, angle as f32),
        None => Basis::IDENTITY,
    }
}

impl Mover {
    fn read(live: VarDictionary, index: i64) -> Option<Self> {
        let source = object(live.get("mv")?)?;
        let kind = live
            .get("kind")
            .map(|k| k.stringify().to_string())
            .unwrap_or_default();
        let degrees = |name: &str| number(&source.get(name)).unwrap_or(0.0).to_radians();
        let axis = read::<Vector3>(&source, "axis");
        let way = match kind.as_str() {
            "path" => Way::Path {
                points: live
                    .get("pts")
                    .and_then(|p| p.try_to::<PackedVector3Array>().ok())
                    .map(|p| p.to_vec())
                    .unwrap_or_default(),
                length: real(&live, "len", 0.0),
            },
            "spin" => Way::Spin {
                axis,
                rate: number(&source.clone().call("spin_rate", &[])).unwrap_or(0.0),
            },
            _ => match source.get("kind").stringify().to_string().as_str() {
                "rotate" | "rotate_button" => Way::Turn {
                    axis,
                    angle: degrees("degrees"),
                },
                _ => Way::Slide {
                    by: read::<Vector3>(&source, "direction")
                        * number(&source.get("distance")).unwrap_or(0.0) as f32,
                },
            },
        };
        Some(Self {
            index,
            way,
            solid: matches!(kind.as_str(), "slide" | "rotate" | "plat" | "path"),
            origin: point(&live, "origin"),
            base: live
                .get("door")
                .and_then(|_| live.get("base"))
                .and_then(|base| base.try_to().ok()),
            zone: boxed(&live, "zone"),
            travel: real(&live, "travel", 1.0),
            wait: real(&live, "wait", 0.0),
            auto: flag(&live, "auto"),
            toggle: flag(&live, "toggle"),
            entity: whole(&live, "entity"),
            live,
        })
    }

    /// How far open the mover is at [param tick], 0 to 1.
    fn fraction(&self, tick: i64, rate: f64) -> f64 {
        let (dir, from) = (whole(&self.live, "dir"), real(&self.live, "from", 0.0));
        if dir == 0 {
            return from;
        }
        let gone = dir as f64 * (tick - whole(&self.live, "start")) as f64 / (self.travel * rate);
        (from + gone).clamp(0.0, 1.0)
    }

    fn at(&self, fraction: f64) -> Transform3D {
        let open = fraction.clamp(0.0, 1.0);
        let (basis, moved) = match &self.way {
            Way::Path { points, length } => (Basis::IDENTITY, along(points, open * length)),
            Way::Spin { .. } => (Basis::IDENTITY, Vector3::ZERO),
            Way::Turn { axis, angle } => {
                let side = if self.base.is_some() {
                    real(&self.live, "side", 1.0)
                } else {
                    1.0
                };
                (turned(*axis, angle * open * side), Vector3::ZERO)
            }
            Way::Slide { by } => (Basis::IDENTITY, *by * open as f32),
        };
        match (&self.way, self.base) {
            (Way::Turn { .. } | Way::Slide { .. }, Some(base)) => {
                Transform3D::new(basis * base.basis, base.origin)
            }
            _ => Transform3D::new(basis, self.origin + moved),
        }
    }

    /// Puts the mover's body and node where they are at [param tick].
    fn pose(&self, tick: i64, rate: f64) {
        let (body, drawn) = (node(&self.live, "body"), node(&self.live, "node"));
        if body.is_none() && drawn.is_none() {
            return;
        }
        if let Way::Spin { axis, rate: turn } = self.way {
            if let Some(mut drawn) = drawn {
                drawn.set_transform(Transform3D::new(
                    turned(axis, turn * tick as f64 / rate),
                    self.origin,
                ));
            }
            return;
        }
        let open = self.fraction(tick, rate);
        if open == real(&self.live, "posed", -1.0) {
            return;
        }
        put(&mut self.live.clone(), "posed", open.to_variant());
        let to = self.at(open);
        if let Some(mut body) = body {
            body.set_transform(to);
            tell_server(body);
        }
        if let Some(mut drawn) = drawn {
            drawn.set_transform(to);
            if self.base.is_some()
                && let Some(solid) = drawn.get_node_or_null("col_solid")
                && let Ok(solid) = solid.try_cast::<Node3D>()
            {
                tell_server(solid);
            }
        }
    }
}

/// Tells the physics server at once, so a query this tick finds the body where it is.
fn tell_server(body: Gd<Node3D>) {
    if !body.is_inside_tree() {
        return;
    }
    let at = body.get_global_transform();
    if let Ok(body) = body.try_cast::<CollisionObject3D>() {
        PhysicsServer3D::singleton().body_set_state(
            body.get_rid(),
            BodyState::TRANSFORM,
            &at.to_variant(),
        );
    }
}

/// How far a train is from its first point, [param gone] metres along its track.
fn along(points: &[Vector3], gone: f64) -> Vector3 {
    let mut left = gone;
    for i in 1..points.len() {
        let (a, b) = (points[i - 1], points[i]);
        let part = a.distance_to(b) as f64;
        if left <= part || i == points.len() - 1 {
            return a.lerp(b, (left / part.max(0.0001)).clamp(0.0, 1.0) as f32) - points[0];
        }
        left -= part;
    }
    Vector3::ZERO
}

impl Trigger {
    fn read(live: VarDictionary) -> Option<Self> {
        let volume = object(live.get("vol")?)?;
        let own = stock(&volume) && volume.clone().call("culls_columns", &[]).booleanize();
        Some(Self {
            entity: whole(&live, "entity"),
            column: own.then(|| {
                let round = volume.clone().call("column_box", &[]).try_to::<Aabb>();
                grown(round.unwrap_or_default(), PAD)
            }),
            brushes: if own { brushes(&volume) } else { Vec::new() },
            volume,
            live,
        })
    }

    fn maybe(&self, points: &[Vector3]) -> bool {
        self.column
            .is_none_or(|round| points.iter().any(|at| holds(&round, *at)))
    }

    fn any(&self, points: &[Vector3]) -> bool {
        if self.column.is_some() {
            return points.iter().any(|at| inside(&self.brushes, *at));
        }
        let mut volume = self.volume.clone();
        points
            .iter()
            .any(|at| volume.call("contains", &[at.to_variant()]).booleanize())
    }
}

impl Force {
    fn read(live: VarDictionary) -> Option<Self> {
        let volume = object(live.get("vol")?)?;
        let kind = live
            .get("kind")
            .map(|k| k.stringify().to_string())
            .unwrap_or_default();
        if kind != "push" && kind != "gravity" {
            return None;
        }
        Some(Self {
            push: kind == "push",
            bounds: boxed(&live, "bounds"),
            brushes: stock(&volume).then(|| brushes(&volume)),
            volume,
            live,
        })
    }

    fn touches(&self, feet: Vector3, height: f64) -> bool {
        if !flag(&self.live, "enabled") || !overlap(&self.bounds, &column(feet, height)) {
            return false;
        }
        // A volume that names who it is for and does not name clients leaves a player alone.
        let who = read::<i64>(&self.volume, "spawnflags") & 15;
        if who != 0 && who & 1 == 0 {
            return false;
        }
        match &self.brushes {
            Some(brushes) => touches_column(brushes, [feet.x, feet.y, feet.z], height),
            None => self
                .volume
                .clone()
                .call("touches_column", &[feet.to_variant(), height.to_variant()])
                .booleanize(),
        }
    }

    fn push(&self) -> Vector3 {
        let set = self.live.get("push").and_then(|p| p.try_to().ok());
        set.unwrap_or_else(|| {
            self.volume
                .clone()
                .call("push_velocity", &[])
                .try_to()
                .unwrap_or_default()
        })
    }
}

impl Built {
    fn read(owner: &Gd<Object>) -> Self {
        let copies = owner.get("_cmovers").try_to::<AnyDictionary>();
        Self {
            movers: entries(owner, "_movers")
                .into_iter()
                .enumerate()
                .filter_map(|(i, live)| Mover::read(live, i as i64))
                .collect(),
            copies: copies
                .map(|all| {
                    all.iter_shared()
                        .filter_map(|(index, live)| {
                            Mover::read(live.try_to().ok()?, number(&index)? as i64)
                        })
                        .collect()
                })
                .unwrap_or_default(),
            triggers: entries(owner, "_volumes")
                .into_iter()
                .filter_map(Trigger::read)
                .collect(),
            forces: entries(owner, "_predicted")
                .into_iter()
                .filter_map(Force::read)
                .collect(),
            toggles: entries(owner, "_toggles")
                .into_iter()
                .map(|live| {
                    let bounds = boxed(&live, "bounds");
                    (live, bounds)
                })
                .collect(),
        }
    }

    fn mover(&self, index: i64) -> Option<&Mover> {
        let own = usize::try_from(index).ok().and_then(|i| self.movers.get(i));
        own.filter(|m| m.index == index).or_else(|| {
            self.movers
                .iter()
                .chain(&self.copies)
                .find(|m| m.index == index)
        })
    }

    fn all(&self) -> impl Iterator<Item = &Mover> {
        self.movers.iter().chain(&self.copies)
    }
}

/// Every living body of [param game], survivors first.
fn bodies_of(game: &Gd<Object>) -> Vec<Body> {
    let mut out = Vec::new();
    if let Ok(players) = game.get("players").try_to::<AnyDictionary>() {
        for who in players.values_array().iter_shared().filter_map(object) {
            if is_alive(&who)
                && !who.get("watching").booleanize()
                && let Some((feet, _)) = stand(&who)
            {
                out.push(Body {
                    who,
                    feet,
                    player: true,
                });
            }
        }
    }
    out.extend(zombies_of(game).into_iter().map(|(who, feet)| Body {
        who,
        feet,
        player: false,
    }));
    out
}

/// Every living zombie of [param game] and where it is.
fn zombies_of(game: &Gd<Object>) -> Vec<(Gd<Object>, Vector3)> {
    let npcs = object(game.get("horde"))
        .and_then(|horde| object(horde.get("spawner")))
        .and_then(|spawner| spawner.get("_npcs").try_to::<AnyDictionary>().ok());
    let Some(npcs) = npcs else {
        return Vec::new();
    };
    npcs.values_array()
        .iter_shared()
        .filter_map(object)
        .filter(|npc| npc.get("alive").booleanize())
        .filter_map(|npc| {
            let at = npc
                .get("node")
                .try_to::<Gd<Node3D>>()
                .ok()?
                .get_global_position();
            Some((npc, at))
        })
        .collect()
}

/// The game behind the callables the script was given, when they are the game's own answers and not a mod's or a
/// suite's: then the bodies are read here.
fn behind(owner: &Gd<Object>, pairs: &[(&str, &str)]) -> Option<Gd<Object>> {
    let lane = object(owner.get("lane"))?;
    for (given, own) in pairs {
        if callable(owner, given)? != callable(&lane, own)? {
            return None;
        }
    }
    object(lane.get("game"))
}

fn rate_of(owner: &Gd<Object>) -> f64 {
    number(&owner.get("tick_rate")).unwrap_or(64.0)
}

pub(crate) fn tick(owner: &mut Gd<Object>, tick: i64) {
    if !MECHANICS.extends(owner) || MECHANICS.own(owner) & 1 != 0 {
        owner.call("step", vslice![tick]);
    } else if let Ok(native) = owner.get("native").try_to::<Gd<GSSimZzMechanics>>() {
        GSSimZzMechanics::step(native, owner.clone(), tick);
    }
}

fn clock(owner: &mut Gd<Object>, tick: i64) {
    if MECHANICS.own(owner) & 2 != 0 {
        owner.call("_logic_to", vslice![tick]);
        return;
    }
    let Some(mut io) = object(owner.get("_logic")) else {
        return;
    };
    if read::<i64>(owner, "_logic_busy") > 0 {
        return;
    }
    let now = read::<i64>(&io, "now");
    if !read::<bool>(owner, "_logic_synced") {
        owner.set("_logic_synced", &true.to_variant());
        owner.set("_logic_base", &(tick - now).to_variant());
    }
    let behind = tick - read::<i64>(owner, "_logic_base") - now;
    if behind > 0 {
        #[cfg(feature = "movers")]
        crate::map_io::advance(&mut io, behind.min(4096));
        #[cfg(not(feature = "movers"))]
        io.call("advance", vslice![behind.min(4096)]);
    }
}

fn fire(owner: &mut Gd<Object>, entity: i64, output: &str, tick: i64) {
    if MECHANICS.own(owner) & 4 != 0 {
        owner.call("_fire", vslice![entity, output, tick]);
        return;
    }
    let Some(mut io) = object(owner.get("_logic")) else {
        return;
    };
    if read::<i64>(owner, "_logic_busy") == 0 {
        clock(owner, tick)
    }
    let actor = owner.get("_activator");
    #[cfg(feature = "movers")]
    if LOGIC.extends(&io) && LOGIC.own(&io) == 0 {
        if !io.get("authoritative").booleanize() {
            return;
        }
        let Some(node) = io
            .get("_by_index")
            .to::<VarDictionary>()
            .get(entity)
            .and_then(object)
        else {
            return;
        };
        crate::map_entities::output(&mut io, &node, output, actor, GString::new());
        crate::map_io::settle(&mut io);
        return;
    }
    io.call("raise", vslice![entity, output, actor]);
}

fn swing(owner: &mut Gd<Object>, mover: &Mover, live: &mut VarDictionary) {
    static DOOR: crate::stock::Stock =
        crate::stock::Stock::new("gs_map_mover.gd", &["side_away_from"]);
    static GAME: crate::stock::Stock =
        crate::stock::Stock::new("zz_game.gd", &["_mechanics_opener"]);
    if MECHANICS.own(owner) & 64 != 0 {
        owner.call("_swing_away", vslice![*live]);
        return;
    }
    let Some(mut mv) = live.get("mv").and_then(object) else {
        return;
    };
    let mut at = owner.get("_activator");
    if at.is_nil()
        && let Some(opener) = callable(owner, "opener_fn")
    {
        let zone = grown(mover.zone, DOOR_PAD);
        if opener.get_bound_arguments_count() == 0
            && opener
                .method_name()
                .is_some_and(|name| name == "_mechanics_opener")
            && let Some(game) = opener.object()
            && GAME.extends(&game)
            && GAME.own(&game) == 0
        {
            let survivors = players(&game);
            let zombies = zombies_of(&game);
            let center = zone.center();
            let nearest = survivors
                .as_slice()
                .iter()
                .copied()
                .chain(zombies.into_iter().map(|(_, at)| at))
                .filter(|at| holds(&zone, *at))
                .min_by(|a, b| {
                    a.distance_squared_to(center)
                        .total_cmp(&b.distance_squared_to(center))
                });
            at = nearest.map_or_else(Variant::nil, |v| v.to_variant());
        } else {
            at = opener.call(vslice![zone]);
        }
    }
    let side = if !DOOR.extends(&mv) || DOOR.own(&mv) != 0 {
        mv.call("side_away_from", &[at]).to::<f64>()
    } else if let Ok(at) = at.try_to::<Vector3>() {
        let yaw = number(&mv.get("yaw")).unwrap_or_default().to_radians() as f32;
        let front = Basis::from_axis_angle(Vector3::UP, yaw) * Vector3::RIGHT;
        if (at - read::<Vector3>(&mv, "origin")).dot(front) >= 0. {
            1.
        } else {
            -1.
        }
    } else {
        1.
    };
    put(live, "side", side.to_variant());
}

fn turn(owner: &mut Gd<Object>, mover: &Mover, dir: i64, tick: i64) {
    if MECHANICS.own(owner) & 8 != 0 {
        owner.call("_set_dir", vslice![mover.live, dir, tick]);
        return;
    }
    let mut live = mover.live.clone();
    let fraction = mover.fraction(tick, rate_of(owner));
    let previous = whole(&live, "dir");
    if dir > 0
        && mover.base.is_some()
        && fraction <= 0.
        && live
            .get("mv")
            .and_then(object)
            .is_some_and(|mv| read::<i64>(&mv, "open_dir") == 0)
    {
        swing(owner, mover, &mut live);
    }
    put(&mut live, "from", fraction.to_variant());
    put(&mut live, "start", tick.to_variant());
    put(&mut live, "dir", dir.to_variant());
    let index = whole(&live, "idx");
    owner.get("_told").to::<VarDictionary>().set(index, true);
    owner.emit_signal("state_changed", vslice![index]);
    if dir > 0 && previous <= 0 {
        fire(owner, mover.entity, "OnOpen", tick);
    } else if dir < 0 && previous >= 0 {
        fire(owner, mover.entity, "OnClose", tick);
    }
}

fn players(game: &Gd<Object>) -> PackedVector3Array {
    game.get("players")
        .to::<AnyDictionary>()
        .values_array()
        .iter_shared()
        .filter_map(object)
        .filter(|player| is_alive(player) && !player.get("watching").booleanize())
        .filter_map(|player| stand(&player).map(|(feet, _)| feet + Vector3::UP * 0.9))
        .collect()
}
fn points(owner: &Gd<Object>) -> Option<PackedVector3Array> {
    if let Some(game) = behind(owner, &[("points_fn", "points_for")]) {
        return Some(players(&game));
    }
    callable(owner, "points_fn")?.call(&[]).try_to().ok()
}

fn occupied(owner: &mut Gd<Object>, zone: Aabb) -> bool {
    if MECHANICS.own(owner) & 16 != 0 {
        return owner.call("_occupied", vslice![zone]).booleanize();
    }
    if let Some(game) = behind(owner, &[("occupants_fn", "occupants_for")]) {
        return players(&game).as_slice().iter().any(|at| holds(&zone, *at))
            || zombies_of(&game).iter().any(|(_, at)| holds(&zone, *at));
    }
    callable(owner, "occupants_fn").is_some_and(|ask| ask.call(vslice![zone]).booleanize())
}

/// Ends a move that has arrived, and closes a door whose wait is over once nobody stands in it.
fn advance(owner: &mut Gd<Object>, mover: &Mover, tick: i64, rate: f64) {
    let mut live = mover.live.clone();
    let dir = whole(&live, "dir");
    if dir == 0 {
        let close_at = real(&live, "close_at", -1.0) as i64;
        if close_at < 0 || tick < close_at {
            return;
        }
        if occupied(owner, mover.zone) {
            put(&mut live, "close_at", (tick + rate as i64).to_variant());
        } else {
            put(&mut live, "close_at", (-1i64).to_variant());
            turn(owner, mover, -1, tick);
        }
        return;
    }
    let open = mover.fraction(tick, rate);
    if (dir > 0 && open < 1.0) || (dir < 0 && open > 0.0) {
        return;
    }
    put(
        &mut live,
        "from",
        (if dir > 0 { 1.0f64 } else { 0.0 }).to_variant(),
    );
    put(&mut live, "dir", 0i64.to_variant());
    put(&mut live, "start", tick.to_variant());
    if dir < 0 {
        fire(owner, mover.entity, "OnFullyClosed", tick);
        return;
    }
    fire(owner, mover.entity, "OnFullyOpen", tick);
    if mover.wait > 0.0 && !mover.toggle && !mover.auto && mover.solid {
        let close_at = tick + (mover.wait * rate).round() as i64;
        put(&mut live, "close_at", close_at.to_variant());
    }
}

/// Fires a trigger and shuts it, for good or for its wait.
fn trip(owner: &mut Gd<Object>, trigger: &Trigger, tick: i64, rate: f64) {
    fire(owner, trigger.entity, "OnTrigger", tick);
    fire(owner, trigger.entity, "OnStartTouchAll", tick);
    let wait = number(&trigger.volume.get("wait")).unwrap_or(0.0);
    let mut live = trigger.live.clone();
    if wait < 0.0 || trigger.volume.get("kind").stringify() == "once" {
        put(&mut live, "enabled", false.to_variant());
    } else if wait > 0.0 {
        put(
            &mut live,
            "ready",
            (tick + (wait * rate).round() as i64).to_variant(),
        );
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimZzMechanics {
    built: Option<Rc<Built>>,
    calls: Cell<i64>,
    volumes_skipped: Cell<i64>,
    doors_skipped: Cell<i64>,
    bodies_skipped: Cell<i64>,
    base: Base<RefCounted>,
}

#[godot_api]
impl IRefCounted for GSSimZzMechanics {
    fn init(base: Base<RefCounted>) -> Self {
        Self {
            built: None,
            calls: Cell::new(0),
            volumes_skipped: Cell::new(0),
            doors_skipped: Cell::new(0),
            bodies_skipped: Cell::new(0),
            base,
        }
    }
}

fn more(count: &Cell<i64>, by: usize) {
    count.set(count.get() + by as i64);
}

/// Where the players stood when the doors first asked: their spots, and who was at each.
type Stood = (PackedVector3Array, Vec<(Gd<Object>, Vector3)>);

impl GSSimZzMechanics {
    /// What the build fixed. A shared handle: a script function called while it is in use may mark it changed, and
    /// may ask this object again.
    fn built(this: &mut Gd<Self>, owner: &Gd<Object>) -> Rc<Built> {
        let kept = this.bind().built.clone();
        kept.unwrap_or_else(|| {
            let fresh = Rc::new(Built::read(owner));
            this.bind_mut().built = Some(fresh.clone());
            fresh
        })
    }

    /// Opens the automatic doors somebody is near and closes the ones left alone.
    fn doors(this: &Gd<Self>, owner: &mut Gd<Object>, built: &Built, tick: i64, rate: f64) {
        let script_doors =
            object(owner.get("lane")).is_none_or(|lane| lane.get("script_doors").booleanize());
        // The game behind the doors' own test, until a door moves: its outputs may have moved somebody.
        let mut game = (!script_doors)
            .then(|| {
                behind(
                    owner,
                    &[
                        ("occupants_fn", "occupants_for"),
                        ("points_fn", "points_for"),
                    ],
                )
            })
            .flatten();
        let mut stood: Option<Stood> = None;
        for (i, mover) in built.all().enumerate() {
            if !mover.auto || flag(&mover.live, "locked") {
                continue;
            }
            let zone = grown(mover.zone, DOOR_PAD);
            let near = match &game {
                Some(game) if i < built.movers.len() => {
                    let (survivors, zombies) =
                        stood.get_or_insert_with(|| (players(game), zombies_of(game)));
                    let wide = grown(zone, PAD);
                    if survivors.as_slice().iter().any(|at| holds(&wide, *at)) {
                        survivors.as_slice().iter().any(|at| holds(&zone, *at))
                            || zombies.iter().any(|(_, at)| holds(&zone, *at))
                    } else {
                        more(&this.bind().doors_skipped, 1);
                        zombies.iter().any(|(_, at)| holds(&zone, *at))
                    }
                }
                _ => occupied(owner, zone),
            };
            let mut live = mover.live.clone();
            let dir = whole(&live, "dir");
            let opened = dir > 0 || real(&live, "from", 0.0) > 0.0;
            let mut to = 0;
            if near {
                put(&mut live, "last_near", tick.to_variant());
                if dir < 0 || !opened {
                    to = 1;
                }
            } else if opened && dir >= 0 {
                let stay = if mover.wait > 0.0 {
                    mover.wait
                } else {
                    STAY_OPEN_SECONDS
                };
                if (tick - whole(&live, "last_near")) as f64 / rate >= stay {
                    to = -1;
                }
            }
            if to != 0 {
                turn(owner, mover, to, tick);
                game = None;
            }
        }
    }

    /// Who walked into and out of the trigger volumes.
    fn triggers(this: &Gd<Self>, owner: &mut Gd<Object>, built: &Built, tick: i64, rate: f64) {
        if built.triggers.is_empty() {
            return;
        }
        let Some(points) = points(owner) else { return };
        let points = points.as_slice();
        for trigger in &built.triggers {
            let maybe = trigger.maybe(points);
            if !maybe {
                more(&this.bind().volumes_skipped, 1);
            }
            let mut live = trigger.live.clone();
            let was = flag(&live, "inside");
            if !maybe && !was {
                continue;
            }
            let any = maybe && trigger.any(points);
            if !any {
                if was {
                    put(&mut live, "inside", false.to_variant());
                    fire(owner, trigger.entity, "OnEndTouch", tick);
                    fire(owner, trigger.entity, "OnEndTouchAll", tick);
                }
                continue;
            }
            let armed = flag(&live, "enabled") && tick >= whole(&live, "ready");
            if !was {
                put(&mut live, "inside", true.to_variant());
                if armed {
                    fire(owner, trigger.entity, "OnStartTouch", tick);
                    trip(owner, trigger, tick, rate);
                }
            } else if armed && number(&trigger.volume.get("wait")).unwrap_or(0.0) > 0.0 {
                trip(owner, trigger, tick, rate);
            }
        }
    }

    /// Hands gs-map's hurt, push, teleport and gravity volumes the bodies near one that is on.
    fn hazards(this: &Gd<Self>, owner: &mut Gd<Object>, built: &Built) {
        let Some(mut volumes) = object(owner.get("_vols")) else {
            return;
        };
        let Some(ask) = callable(owner, "bodies_fn") else {
            return;
        };
        let on: Vec<Aabb> = built
            .toggles
            .iter()
            .filter(|(live, _)| flag(live, "enabled"))
            .map(|(_, bounds)| *bounds)
            .collect();
        let reached = |feet: Vector3, height: f64| {
            let body = column(feet, height);
            on.iter().any(|bounds| overlap(bounds, &body))
        };
        let mut near = VarArray::new();
        if let Some(game) = behind(owner, &[("bodies_fn", "bodies_for")]) {
            for body in bodies_of(&game) {
                if reached(body.feet, body.height()) {
                    near.push(&body.row().to_variant());
                } else {
                    more(&this.bind().bodies_skipped, 1);
                }
            }
        } else if let Ok(all) = ask.call(&[]).try_to::<AnyArray>() {
            for row in all.iter_shared() {
                let Ok(entry) = row.try_to::<VarDictionary>() else {
                    continue;
                };
                if reached(
                    point(&entry, "position"),
                    real(&entry, "height", PLAYER_HEIGHT),
                ) {
                    near.push(&row);
                }
            }
        }
        if let Some(mut io) = object(owner.get("_vol_io")) {
            #[cfg(feature = "movers")]
            crate::map_io::advance(&mut io, 1);
            #[cfg(not(feature = "movers"))]
            io.call("advance", &[1i64.to_variant()]);
        }
        #[cfg(all(feature = "volumes", feature = "movers"))]
        crate::map_volumes::step(&mut volumes, &near.to_variant());
        #[cfg(not(all(feature = "volumes", feature = "movers")))]
        volumes.call("step", &[near.to_variant()]);
    }

    fn pose_all(owner: &mut Gd<Object>, built: &Built, tick: i64) {
        if owner.get("_posed_tick").try_to::<i64>().ok() == Some(tick) {
            return;
        }
        owner.set("_posed_tick", &tick.to_variant());
        let rate = rate_of(owner);
        for mover in built.all() {
            mover.pose(tick, rate);
        }
    }
}

#[godot_api]
impl GSSimZzMechanics {
    /// Says that a mover, a copy or a volume came, went or got another shape: they are read again on the next use.
    #[func]
    pub(crate) fn changed(&mut self) {
        crate::calls::hit("GSSimZzMechanics.changed");
        self.built = None;
    }

    /// Puts every mover's body where the mover rests, once after a build.
    #[func(gd_self)]
    pub(crate) fn rest(mut this: Gd<Self>, owner: Gd<Object>) {
        crate::calls::hit("GSSimZzMechanics.rest");
        let built = Self::built(&mut this, &owner);
        for mover in built.all() {
            if let Some(mut body) = node(&mover.live, "body") {
                body.set_transform(mover.at(real(&mover.live, "from", 0.0)));
                tell_server(body);
            }
        }
    }

    /// One tick: the map's logic, the doors, the triggers and the volumes on the server, and the bodies on both ends.
    #[func(gd_self)]
    pub(crate) fn step(mut this: Gd<Self>, mut owner: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimZzMechanics.step");
        more(&this.bind().calls, 1);
        owner.set("_last_tick", &tick.to_variant());
        if owner.get("authoritative").booleanize() {
            if !owner.get("_started").booleanize() {
                owner.set("_started", &true.to_variant());
                owner.call("_start", &[tick.to_variant()]);
            }
            clock(&mut owner, tick);
            let rate = rate_of(&owner);
            let built = Self::built(&mut this, &owner);
            for mover in built.all() {
                advance(&mut owner, mover, tick, rate);
            }
            if tick % NEAR_EVERY == 0 {
                let built = Self::built(&mut this, &owner);
                Self::doors(&this, &mut owner, &built, tick, rate);
            }
            if tick % VOLUME_EVERY == 0 {
                Self::triggers(&this, &mut owner, &built, tick, rate);
                let built = Self::built(&mut this, &owner);
                Self::hazards(&this, &mut owner, &built);
            }
        }
        let built = Self::built(&mut this, &owner);
        Self::pose_all(&mut owner, &built, tick);
    }

    /// The nearest unlocked interaction zone along the use ray, with the same
    /// tie break as the map's mover order.
    #[func(gd_self)]
    pub(crate) fn try_press(
        mut this: Gd<Self>,
        mut owner: Gd<Object>,
        eye: Vector3,
        look: Vector3,
        reach: f64,
        tick: i64,
    ) -> bool {
        if !owner.get("authoritative").booleanize() {
            return false;
        }
        let built = Self::built(&mut this, &owner);
        let direction = look.normalized_or_zero();
        let mut best = None;
        let mut distance = reach;
        for mover in &built.movers {
            let kind = mover
                .live
                .get("kind")
                .map(|v| v.to_string())
                .unwrap_or_default();
            let button = matches!(kind.as_str(), "button" | "rotate_button");
            if button {
                if !flag(&mover.live, "live") {
                    continue;
                }
            } else if !mover.solid
                || mover.auto
                || !mover
                    .live
                    .get("mv")
                    .and_then(object)
                    .is_some_and(|mv| mv.get("use").booleanize())
            {
                continue;
            }
            let Some(hit) = grown(mover.zone, 0.3).intersect_ray(eye, direction) else {
                continue;
            };
            let d = f64::from(eye.distance_to(hit));
            if d <= distance {
                distance = d;
                best = Some(mover.entity);
            }
        }
        let Some(entity) = best else { return false };
        owner.set("_activator", &eye.to_variant());
        input::apply(
            &mut owner,
            entity,
            "Press",
            &GString::new().to_variant(),
            tick,
        );
        owner.set("_activator", &Variant::nil());
        true
    }

    /// Puts every mover's body and node where it is at [param tick].
    #[func(gd_self)]
    pub(crate) fn pose(mut this: Gd<Self>, mut owner: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimZzMechanics.pose");
        let built = Self::built(&mut this, &owner);
        Self::pose_all(&mut owner, &built, tick);
    }

    /// How far open the mover at [param index] is at [param tick]; 0 for one that is not there.
    #[func(gd_self)]
    pub(crate) fn fraction(mut this: Gd<Self>, owner: Gd<Object>, index: i64, tick: i64) -> f64 {
        crate::calls::hit("GSSimZzMechanics.fraction");
        let built = Self::built(&mut this, &owner);
        built
            .mover(index)
            .map_or(0.0, |m| m.fraction(tick, rate_of(&owner)))
    }

    /// Where the mover at [param index] is, [param fraction] open.
    #[func(gd_self)]
    pub(crate) fn transform(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        index: i64,
        fraction: f64,
    ) -> Transform3D {
        crate::calls::hit("GSSimZzMechanics.transform");
        let built = Self::built(&mut this, &owner);
        built
            .mover(index)
            .map_or(Transform3D::IDENTITY, |m| m.at(fraction))
    }

    /// How far the mover with the body [param ground] takes somebody standing at [param at] in the tick after
    /// [param tick].
    #[func(gd_self)]
    pub(crate) fn carry(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        ground: i64,
        at: Vector3,
        tick: i64,
    ) -> Vector3 {
        crate::calls::hit("GSSimZzMechanics.carry");
        let index = owner
            .get("_by_body")
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|all| all.get(&ground.to_variant()))
            .and_then(|index| number(&index));
        let Some(index) = index else {
            return Vector3::ZERO;
        };
        let built = Self::built(&mut this, &owner);
        let Some(mover) = built
            .mover(index as i64)
            .filter(|m| whole(&m.live, "dir") != 0)
        else {
            return Vector3::ZERO;
        };
        let rate = rate_of(&owner);
        let now = mover.at(mover.fraction(tick, rate));
        let next = mover.at(mover.fraction(tick + 1, rate));
        (next * now.affine_inverse()) * at - at
    }

    /// The speed the push volumes round a body give it.
    #[func(gd_self)]
    pub(crate) fn push_at(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        feet: Vector3,
        height: f64,
    ) -> Vector3 {
        crate::calls::hit("GSSimZzMechanics.push_at");
        let built = Self::built(&mut this, &owner);
        let mut sum = Vector3::ZERO;
        for force in built
            .forces
            .iter()
            .filter(|f| f.push && f.touches(feet, height))
        {
            sum += force.push();
        }
        sum
    }

    /// The share of gravity a body feels: the first gravity volume it touches, or 1.
    #[func(gd_self)]
    pub(crate) fn gravity_at(
        mut this: Gd<Self>,
        owner: Gd<Object>,
        feet: Vector3,
        height: f64,
    ) -> f64 {
        crate::calls::hit("GSSimZzMechanics.gravity_at");
        let built = Self::built(&mut this, &owner);
        let touched = built
            .forces
            .iter()
            .find(|f| !f.push && f.touches(feet, height));
        touched.map_or(1.0, |force| {
            let record = force.volume.get("record").try_to::<AnyDictionary>().ok();
            let share = record.and_then(|r| r.get(&"gravity".to_variant()));
            // A map's record holds its numbers as text.
            share.map_or(1.0, |v| {
                number(&v)
                    .unwrap_or_else(|| v.stringify().to_string().trim().parse().unwrap_or(0.0))
            })
        })
    }

    /// The row of every living body of [param game], survivors first, as gs-map's volumes read them.
    #[func]
    pub(crate) fn bodies(game: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimZzMechanics.bodies");
        bodies_of(&game)
            .iter()
            .map(|body| body.row().to_variant())
            .collect()
    }

    /// The counters: calls, volumes, doors and bodies skipped.
    #[func]
    fn counts(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimZzMechanics.counts");
        PackedInt64Array::from([
            self.calls.get(),
            self.volumes_skipped.get(),
            self.doors_skipped.get(),
            self.bodies_skipped.get(),
        ])
    }

    /// The counters as one line, for a match's log.
    #[func]
    fn describe(&self) -> GString {
        crate::calls::hit("GSSimZzMechanics.describe");
        let line = format!(
            "native mechanics: calls={} volumes_skipped={} doors_skipped={} bodies_skipped={}",
            self.calls.get(),
            self.volumes_skipped.get(),
            self.doors_skipped.get(),
            self.bodies_skipped.get()
        );
        GString::from(line.as_str())
    }
}
