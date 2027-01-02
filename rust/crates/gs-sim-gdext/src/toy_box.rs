//! `GSSimToyBox`: the whole server tick of a gs-props `GSPropBodyBox`. It reads the box's toys itself, pushes and loads
//! them for the people (loose ones by impulse, hinged ones through `GSSimToySwings`), puts them to sleep, sends the lost
//! ones home and keeps the awake cap. A toy's or a box's script is asked only for a hook it overrides, and with nothing
//! here borrowed, because it may call back in.

use std::cell::{Cell, RefCell};
use std::sync::LazyLock;

use crate::game_frame::{float, num, obj};
use crate::ribbons::v;
use crate::stock::Stock;
use godot::builtin::AnyArray;

/// The two clocks advance even while there are no fast toys.
pub(crate) fn rolling_hits(
    rule: &mut Gd<Object>,
    box_: &Gd<Object>,
    victims: &AnyArray,
    delta: f64,
) -> Vec<VarDictionary> {
    static ROLLING: Stock = Stock::new("gs_prop_rolling.gd", &["scan", "damage_for"]);
    static TOY: Stock = Stock::new("gs_prop_toy_parts.gd", &["radius"]);
    if !ROLLING.extends(rule) || ROLLING.own(rule) & 1 != 0 {
        return rule
            .call("scan", vslice![*box_, *victims, delta])
            .try_to::<AnyArray>()
            .map_or_else(
                |_| Vec::new(),
                |hits| {
                    hits.iter_shared()
                        .filter_map(|hit| hit.try_to().ok())
                        .collect()
                },
            );
    }
    let now = num(rule, "_now") + delta;
    rule.set("_now", &now.to_variant());
    let mut out = Vec::new();
    if victims.is_empty() {
        return out;
    }
    let mut last = rule.get("_last").to::<VarDictionary>();
    let kinds = rule.get("kinds").to::<Array<StringName>>();
    let speed_floor = num(rule, "min_speed");
    let cooldown = num(rule, "cooldown");
    let damage_per_speed = num(rule, "damage_per_speed");
    let max_damage = num(rule, "max_damage");
    let toys = box_.get("toys").to::<AnyArray>();
    for toy in toys
        .iter_shared()
        .filter_map(|value| value.try_to::<Gd<Object>>().ok())
        .filter(|toy| toy.is_instance_valid())
    {
        let Some(body) = obj(&toy, "body").and_then(|body| body.try_cast::<RigidBody3D>().ok())
        else {
            continue;
        };
        if !body.is_inside_tree() || !kinds.contains(&toy.get("kind").to::<StringName>()) {
            continue;
        }
        let velocity = body.get_linear_velocity();
        let speed = f64::from(velocity.length());
        if speed < speed_floor {
            continue;
        }
        let at = body.get_global_position();
        let reach = if TOY.extends(&toy) && TOY.own(&toy) == 0 {
            num(&toy, "_radius")
        } else {
            float(&toy.clone().call("radius", &[]))
        } + 0.1;
        let index = toy.get("index").to::<i64>();
        for victim in victims
            .iter_shared()
            .filter_map(|v| v.try_to::<VarDictionary>().ok())
        {
            let Some(feet) = victim
                .get("position")
                .and_then(|p| p.try_to::<Vector3>().ok())
            else {
                continue;
            };
            let radius = victim.get("radius").map_or(0.35, |v| float(&v));
            let height = victim.get("height").map_or(1.8, |v| float(&v));
            let flat = f64::from(Vector2::new(at.x - feet.x, at.z - feet.z).length());
            let up = f64::from(at.y - feet.y);
            if flat > reach + radius || up < -reach || up > height + reach {
                continue;
            }
            let id = victim.get("id").unwrap_or_default();
            let key = GString::from(&format!("{index}:{}", id.stringify()));
            if now - last.get(&key).map_or(f64::NEG_INFINITY, |v| float(&v)) < cooldown {
                continue;
            }
            last.set(&key, now);
            let mass = f64::from(body.get_mass());
            let damage = if ROLLING.own(rule) & 2 != 0 {
                float(&rule.call("damage_for", vslice![speed, mass]))
            } else {
                ((speed - speed_floor + 1.0) * damage_per_speed * mass.max(1.0) / 10.0)
                    .min(max_damage)
            };
            out.push(vdict!{"victim"=>&id,"toy"=>&toy,"direction"=>velocity.normalized_or_zero(),"damage"=>damage});
        }
    }
    out
}

use crate::toy_push::{BEARS, Bounds, DRIVEN, LIGHT, LOOSE, Rest, SCRIPTED, Toy, cell};
use crate::toy_swings::GSSimToySwings;
use godot::classes::physics_server_3d::BodyState;
use godot::classes::{Engine, Os, PhysicsServer3D, RigidBody3D};
use godot::prelude::*;
use gs_sim_present::shoves::Person;

static BOX: Stock = Stock::new(
    "gs_prop_toy_box.gd",
    &["push_from", "advance", "push_all", "stand_all", "stand_on"],
);
const OWN_PUSH: u32 = 1;
const OWN_ADVANCE: u32 = 2;
const OWN_PUSH_ALL: u32 = 4;
const OWN_STAND_ALL: u32 = 8;
const OWN_STAND: u32 = 16;
static TOY: Stock = Stock::new("gs_prop_toy.gd", &["push_from", "_wake", "stand_on"]);
const TOY_PUSH: u32 = 1;
const TOY_WAKE: u32 = 2;
const TOY_STAND: u32 = 4;

/// `GSPropBodyBox.LostMode`.
const LAST_REST: i64 = 1;
const REMOVE: i64 = 2;
/// How far a person's weight is looked for, past a toy's own radius.
const STAND_REACH: f64 = 3.0;

/// The awake cap a box's rules leave to the machine: fewer without threads, where physics shares the drawing thread.
static MACHINE_CAP: LazyLock<usize> = LazyLock::new(|| {
    let os = Os::singleton();
    if !os.has_feature("web") || os.has_feature("threads") {
        24
    } else {
        8
    }
});

/// What a hinged toy is made of, read when the box's list changes.
#[derive(Clone, Copy)]
struct Hinge {
    size: Vector3,
    pivot: Vector3,
    axes: Vector3,
    spinner: bool,
    /// How much of a push it takes: a seat all of it, a heavy bag half.
    give: f64,
}

struct Held {
    id: InstanceId,
    toy: Toy,
    hinge: Option<Hinge>,
    own_stand: bool,
}

/// The people of one call, as the box's methods take them.
struct Crowd<'a> {
    feet: &'a [Vector3],
    velocities: &'a [Vector3],
    radii: &'a [f64],
    heights: &'a [f64],
}

impl Crowd<'_> {
    /// Person `i`; a list shorter than the people repeats its last entry.
    fn person(&self, i: usize) -> Option<Person> {
        let of = |all: &[f64]| all.get(i).or(all.last()).copied();
        Some(Person {
            feet: v(*self.feet.get(i)?),
            velocity: v(*self.velocities.get(i)?),
            radius: of(self.radii)?,
            height: of(self.heights)?,
        })
    }
}

/// A toy a person reached whose turn needs its node: a hinge to turn, or its own script to ask.
struct Reach {
    node: Gd<Node3D>,
    body: Gd<RigidBody3D>,
    radius: f64,
    hinge: Option<Hinge>,
    scripted: bool,
    /// Pushed already; only its `touched_at` is left.
    done: bool,
}

/// The box's rules this tick; `None` while they are off or another end simulates.
struct Rules {
    scale: f64,
    cap: usize,
}

fn read<T: FromGodot>(of: &Gd<impl Inherits<Object>>, name: &str) -> Option<T> {
    of.upcast_ref().get(name).try_to_relaxed().ok()
}

fn number(of: &Gd<impl Inherits<Object>>, name: &str) -> f64 {
    read(of, name).unwrap_or_default()
}

/// A number a script may have written as either kind.
fn gs_number(of: &Variant) -> Option<f64> {
    of.try_to::<f64>()
        .ok()
        .or_else(|| of.try_to::<i64>().ok().map(|n| n as f64))
}

fn rules_of(of: &Gd<Object>) -> Option<Rules> {
    if !read::<bool>(of, "authoritative")? {
        return None;
    }
    let Some(rules) = read::<Gd<Object>>(of, "rules") else {
        return Some(Rules {
            scale: 1.0,
            cap: *MACHINE_CAP,
        });
    };
    if !read::<bool>(&rules, "enabled")? {
        return None;
    }
    let cap = read::<i64>(&rules, "max_awake").unwrap_or_default();
    Some(Rules {
        scale: number(&rules, "push_scale"),
        cap: usize::try_from(cap)
            .ok()
            .filter(|c| *c > 0)
            .unwrap_or(*MACHINE_CAP),
    })
}

fn near(node: &Gd<Node3D>, body: &Gd<RigidBody3D>, at: Vector3, reach: f64) -> bool {
    let close = |p: Vector3| f64::from(p.distance_squared_to(at)) < reach * reach;
    close(node.get_global_position()) || close(body.get_global_position())
}

fn still(body: &mut Gd<RigidBody3D>) {
    body.set_linear_velocity(Vector3::ZERO);
    body.set_angular_velocity(Vector3::ZERO);
}

/// Where a hinged toy's angle is kept: its row in the swings, or its own script when it swings itself.
enum Turns {
    Row(Gd<GSSimToySwings>, i64),
    Script(Gd<Node3D>),
}

impl Turns {
    fn of(node: &Gd<Node3D>) -> Self {
        let row: i64 = read(node, "_row").unwrap_or(-1);
        match read::<Gd<GSSimToySwings>>(node, "_swings") {
            Some(swings) if row >= 0 => Self::Row(swings, row),
            _ => Self::Script(node.clone()),
        }
    }

    fn spin(&self) -> Vector3 {
        match self {
            Self::Row(swings, row) => swings.bind().spin_of(*row),
            Self::Script(node) => read(node, "_spin").unwrap_or(Vector3::ZERO),
        }
    }

    fn set_spin(&mut self, spin: Vector3) {
        match self {
            Self::Row(swings, row) => swings.bind_mut().set_spin(*row, spin),
            Self::Script(node) => node.set("_spin", &spin.to_variant()),
        }
    }

    fn load(&mut self, torque: Vector3) {
        match self {
            Self::Row(swings, row) => swings.bind_mut().add_torque(*row, torque),
            Self::Script(node) => {
                let had: Vector3 = read(node, "_torque").unwrap_or(Vector3::ZERO);
                node.set("_torque", &(had + torque).to_variant());
            }
        }
    }
}

impl Hinge {
    fn read(node: &mut Gd<Node3D>, kind: &str) -> Self {
        Self {
            size: read(node, "_size").unwrap_or(Vector3::ONE),
            pivot: read(node, "_pivot").unwrap_or(Vector3::ZERO),
            axes: node.call("_axes", &[]).try_to().unwrap_or(Vector3::ZERO),
            spinner: kind == "spinner",
            give: if kind == "swing" { 1.0 } else { 0.5 },
        }
    }

    /// A walk into a swing's seat, a hanging bag or a roundabout's rim. True when it turned.
    fn push(&self, reach: &Reach, person: &Person, scale: f64) -> bool {
        if self.spinner {
            return self.push_rim(reach, person);
        }
        let centre = reach.body.get_global_position();
        let Some((n, want)) = person.meet(v(centre), reach.radius, scale) else {
            return false;
        };
        let n = Vector3::new(n.x, n.y, n.z);
        let at = reach.node.get_global_transform();
        let from = centre - at * self.pivot;
        let mut turns = Turns::of(&reach.node);
        let spin = turns.spin();
        let have = f64::from((at.basis * spin).cross(from).dot(n));
        if want - have < 0.05 {
            return false;
        }
        let dv = n * ((want - have) as f32) * (self.give as f32);
        let w = from.cross(dv) / (f64::from(from.length_squared()).max(0.04) as f32);
        turns.set_spin(spin + (at.basis.inverse() * w) * self.axes);
        true
    }

    fn push_rim(&self, reach: &Reach, person: &Person) -> bool {
        let hub = reach.body.get_global_position();
        let (feet, hub_y) = (person.feet, f64::from(hub.y));
        let feet_y = f64::from(feet.y);
        if feet_y > hub_y + 0.1 || feet_y + person.height < hub_y - 0.1 {
            return false;
        }
        let from_hub = Vector3::new(feet.x - hub.x, 0.0, feet.z - hub.z);
        let dist = f64::from(from_hub.length());
        let r = f64::from(self.size.x) * 0.5;
        if dist < 0.01 || (dist - r).abs() > person.radius + 0.12 {
            return false;
        }
        let tangent = Vector3::UP.cross(from_hub / dist as f32);
        let flat = Vector3::new(person.velocity.x, 0.0, person.velocity.z);
        let along = f64::from(flat.dot(tangent));
        let mut turns = Turns::of(&reach.node);
        let mut spin = turns.spin();
        let rim = f64::from(spin.y) * r;
        // The rim already runs that way, at least as fast.
        let carried = along.abs() <= rim.abs() && (along > 0.0) == (rim > 0.0);
        if along.abs() < 0.3 || carried {
            return false;
        }
        let faster = ((along - rim) * 0.25) / r.max(0.1);
        spin.y = (f64::from(spin.y) + faster).clamp(-4.0, 4.0) as f32;
        turns.set_spin(spin);
        true
    }

    /// Somebody's weight on a see-saw or a wobbly platform. True when it bore them.
    fn bear(&self, reach: &Reach, feet: Vector3, mass: f64, gravity: f64) -> bool {
        let local = reach.body.get_global_transform().affine_inverse() * feet;
        let (x, y, z) = (f64::from(local.x), f64::from(local.y), f64::from(local.z));
        // The script kept these two in a Vector3, so they are rounded to single precision.
        let half_x = f64::from((f64::from(self.size.x) * 0.5 + 0.1) as f32);
        let half_z = f64::from((f64::from(self.size.z) * 0.5 + 0.25) as f32);
        if x.abs() > half_x || z.abs() > half_z || !(-0.15..=0.45).contains(&y) {
            return false;
        }
        let at = reach.node.get_global_transform();
        let torque =
            (feet - at * self.pivot).cross(Vector3::new(0.0, (-mass * gravity) as f32, 0.0));
        Turns::of(&reach.node).load((at.basis.inverse() * torque) * self.axes);
        true
    }
}

impl Held {
    /// What the box needs to know of a toy, or `None` for one that is gone or has no moving part.
    fn of(toy: &Variant, id: InstanceId, rest: Rest) -> Option<Self> {
        let mut node: Gd<Node3D> = toy.try_to().ok()?;
        let body: Gd<RigidBody3D> = read(&node, "body")?;
        let own = TOY.own(&node);
        let flag = |name: &str| read::<bool>(&node, name).unwrap_or_default();
        let name = read::<StringName>(&node, "kind")
            .unwrap_or_default()
            .to_string();
        let (driven, own_stand) = (flag("_driven"), own & TOY_STAND != 0);
        let bears = name == "seesaw" || name == "wobble";
        let mut kind = if driven { DRIVEN } else { 0 };
        if flag("pushable") && flag("authoritative") {
            kind |= if own & (TOY_PUSH | TOY_WAKE) != 0 {
                SCRIPTED
            } else {
                LOOSE
            };
        }
        let mass = read::<AnyDictionary>(&node, "def")
            .and_then(|def| def.get("mass"))
            .and_then(|mass| gs_number(&mass))
            .unwrap_or(1.0);
        if name == "ball" && mass < 3.0 {
            kind |= LIGHT;
        }
        if bears || own_stand {
            kind |= BEARS;
        }
        let size: Vector3 = read(&node, "_size").unwrap_or(Vector3::ONE);
        let hinged = driven || name == "spinner" || bears;
        let hinge = hinged.then(|| Hinge::read(&mut node, &name));
        let tips = name == "pin" || name == "barrel";
        let tip = if tips { f64::from(size.y) * 0.25 } else { 0.0 };
        let radius = number(&node, "_radius");
        Some(Self {
            id,
            toy: Toy::new(node, body, kind, radius, tip, rest),
            hinge,
            own_stand,
        })
    }

    fn reach(&self, scripted: bool, done: bool) -> Option<Reach> {
        Some(Reach {
            node: self.toy.node.clone(),
            body: self.toy.live_body()?.clone(),
            radius: self.toy.radius,
            hinge: self.hinge,
            scripted,
            done,
        })
    }
}

/// The id of a list entry's toy; `None` for one already freed, whose `Variant::object_id` panics.
fn live_id(toy: &Variant) -> Option<InstanceId> {
    toy.try_to::<Gd<Object>>().ok().map(|toy| toy.instance_id())
}

/// A box's toys as they were when it was last looked at.
#[derive(Default)]
struct Roster {
    /// The box's list, by instance id; `None` for an entry that is gone.
    listed: Vec<Option<InstanceId>>,
    toys: Vec<Held>,
    cell: f64,
}

impl Roster {
    /// Takes the box's list as it is now, each toy keeping its rest. True when it changed.
    fn follow(&mut self, of: &Gd<Object>) -> bool {
        let Some(toys) = read::<AnyArray>(of, "toys") else {
            return false;
        };
        let same = toys.len() == self.listed.len()
            && toys
                .iter_shared()
                .zip(&self.listed)
                .all(|(toy, id)| live_id(&toy) == *id);
        if same {
            return false;
        }
        let rests: Vec<(InstanceId, Rest)> =
            self.toys.drain(..).map(|h| (h.id, h.toy.rest)).collect();
        self.listed.clear();
        for toy in toys.iter_shared() {
            let id = live_id(&toy);
            self.listed.push(id);
            let Some(id) = id else { continue };
            let rest = rests.iter().find(|(of, _)| *of == id);
            let rest = rest.map(|(_, rest)| *rest).unwrap_or_default();
            self.toys.extend(Held::of(&toy, id, rest));
        }
        true
    }

    fn refresh(&mut self) {
        self.cell = self
            .toys
            .iter()
            .fold(8.0, |size: f64, held| size.max(4.0 + held.toy.radius));
        for held in &mut self.toys {
            held.toy.look(self.cell);
        }
    }

    /// The toys `person` walks into: the loose ones pushed, the others to be turned or asked.
    fn walk(&self, person: &Person, scale: f64) -> Vec<Reach> {
        let here = cell(person.feet, self.cell);
        let near = |held: &&Held| held.toy.around(here);
        self.toys
            .iter()
            .filter(near)
            .filter_map(|held| {
                if held.toy.kind & SCRIPTED != 0 {
                    held.reach(true, false)
                } else if held.toy.kind & LOOSE == 0 {
                    None
                } else if held.hinge.is_some() {
                    held.reach(false, false)
                } else if held.toy.push(person, scale) {
                    held.reach(false, true)
                } else {
                    None
                }
            })
            .collect()
    }

    fn bearing(&self, feet: Vector3) -> Vec<Reach> {
        let here = cell(v(feet), self.cell);
        self.toys
            .iter()
            .filter(|held| held.toy.kind & BEARS != 0 && held.toy.around(here))
            .filter_map(|held| held.reach(held.own_stand, false))
            .collect()
    }

    /// Every toy's rest and sleep this tick: those awake after it, and the lost ones, left as they are.
    fn tend(&mut self, bounds: &Bounds) -> (Vec<Gd<Node3D>>, Vec<InstanceId>) {
        let (mut awake, mut lost) = (Vec::new(), Vec::new());
        for held in &mut self.toys {
            let toy = &mut held.toy;
            let Some(body) = toy.live_body() else {
                continue;
            };
            let sleeps = body.is_sleeping();
            toy.at = body.get_global_position();
            if sleeps && toy.is_settled(bounds.kill_y) {
                continue;
            }
            if bounds.fall_limit > 0.0 && toy.rest.rested.is_none() {
                toy.rest.home_y = read::<Transform3D>(&toy.node, "rest")
                    .map_or(0.0, |rest| f64::from(rest.origin.y));
            }
            if toy.is_lost(bounds) {
                lost.push(held.id);
            } else if toy.tend(bounds) {
                awake.push(toy.node.clone());
            }
        }
        (awake, lost)
    }

    fn rest(&mut self, id: InstanceId) -> Option<&mut Rest> {
        let held = self.toys.iter_mut().find(|held| held.id == id)?;
        Some(&mut held.toy.rest)
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimToyBox {
    roster: RefCell<Roster>,
    /// The box's clock: seconds ticked.
    now: Cell<f64>,
    /// The physics frame the toys were last looked at in.
    looked: Cell<Option<u64>>,
    pushes: Cell<i64>,
}

#[godot_api]
impl GSSimToyBox {
    #[func]
    fn rolling(
        mut rule: Gd<Object>,
        box_: Gd<Object>,
        victims: AnyArray,
        delta: f64,
    ) -> Array<VarDictionary> {
        crate::calls::hit("GSSimToyBox.rolling");
        let _entered = crate::stock::entered(&rule, "scan");
        rolling_hits(&mut rule, &box_, &victims, delta)
            .into_iter()
            .collect()
    }

    /// One tick of [param toy_box] on the server: the clock, the toys at rest put to sleep, the lost ones told of
    /// (`lost`) and sent home, and the awake cap.
    #[func(gd_self)]
    fn advance(this: Gd<Self>, toy_box: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimToyBox.advance");
        this.bind().tick(toy_box, delta);
    }

    /// Everybody's capsule this tick: whatever they walk into is pushed or turned. A single radius or height is
    /// everybody's. How many pushes that was.
    #[func(gd_self)]
    fn push_people(
        this: Gd<Self>,
        toy_box: Gd<Object>,
        feet: PackedVector3Array,
        velocities: PackedVector3Array,
        radii: PackedFloat64Array,
        heights: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimToyBox.push_people");
        let crowd = Crowd {
            feet: feet.as_slice(),
            velocities: velocities.as_slice(),
            radii: radii.as_slice(),
            heights: heights.as_slice(),
        };
        this.bind().push_crowd(&toy_box, &crowd, false)
    }

    /// One person's capsule, for a box whose own `push_from` calls the stock one.
    #[func(gd_self)]
    fn push_person(
        this: Gd<Self>,
        toy_box: Gd<Object>,
        feet: Vector3,
        velocity: Vector3,
        radius: f64,
        height: f64,
    ) -> i64 {
        let _entered = crate::stock::entered(&toy_box, "push_from");
        crate::calls::hit("GSSimToyBox.push_person");
        let crowd = Crowd {
            feet: &[feet],
            velocities: &[velocity],
            radii: &[radius],
            heights: &[height],
        };
        this.bind().push_crowd(&toy_box, &crowd, true)
    }

    /// The weight of everybody whose feet are on something, [param mass] kg each. How many toys took it.
    #[func(gd_self)]
    fn stand_people(
        this: Gd<Self>,
        toy_box: Gd<Object>,
        feet: PackedVector3Array,
        mass: f64,
    ) -> i64 {
        crate::calls::hit("GSSimToyBox.stand_people");
        this.bind().stand_crowd(&toy_box, feet.as_slice(), mass)
    }

    /// The box's clock, which a toy's `touched_at` is on.
    #[func]
    pub(crate) fn clock(&self) -> f64 {
        crate::calls::hit("GSSimToyBox.clock");
        self.now.get()
    }

    /// Whether [param toy] has lain still anywhere since it was added.
    #[func]
    pub(crate) fn rested(&self, toy: Gd<Object>) -> bool {
        crate::calls::hit("GSSimToyBox.rested");
        let id = toy.instance_id();
        let mut roster = self.roster.borrow_mut();
        roster.rest(id).is_some_and(|rest| rest.rested.is_some())
    }

    /// The box was emptied: nothing it remembers of a toy is true any more.
    #[func]
    fn forget(&self) {
        crate::calls::hit("GSSimToyBox.forget");
        *self.roster.borrow_mut() = Roster::default();
        self.looked.set(None);
    }

    /// Pushes given since this was made.
    #[func]
    fn pushes(&self) -> i64 {
        crate::calls::hit("GSSimToyBox.pushes");
        self.pushes.get()
    }
}

impl GSSimToyBox {
    /// The box's list and where its toys are, looked at once a physics frame.
    fn look(&self, of: &Gd<Object>) {
        let changed = self.roster.borrow_mut().follow(of);
        let frame = Engine::singleton().get_physics_frames();
        if changed || self.looked.get() != Some(frame) {
            self.roster.borrow_mut().refresh();
            self.looked.set(Some(frame));
        }
    }

    fn touch(&self, reach: &mut Reach) {
        if reach.node.is_instance_valid() {
            let now = self.now.get();
            reach.node.set("touched_at", &now.to_variant());
        }
    }

    /// `stock_only`: the call came from the box's own `push_from`, which is not asked again.
    fn push_crowd(&self, of: &Gd<Object>, crowd: &Crowd, stock_only: bool) -> i64 {
        let Some(rules) = rules_of(of) else {
            return 0;
        };
        let own = !stock_only && BOX.own(of) & OWN_PUSH != 0;
        let mut n = 0;
        for i in 0..crowd.feet.len().min(crowd.velocities.len()) {
            let Some(person) = crowd.person(i) else {
                break;
            };
            let (feet, velocity) = (crowd.feet[i], crowd.velocities[i]);
            let (radius, height) = (person.radius, person.height);
            if own {
                let args = [
                    feet.to_variant(),
                    velocity.to_variant(),
                    radius.to_variant(),
                    height.to_variant(),
                ];
                let mut of = of.clone();
                n += of
                    .call("push_from", &args)
                    .try_to_relaxed::<i64>()
                    .unwrap_or_default();
                continue;
            }
            self.look(of);
            let reached = self.roster.borrow().walk(&person, rules.scale);
            for mut reach in reached {
                // A script asked before it may have freed it.
                let moved = reach.done
                    || reach.node.is_instance_valid()
                        && reach.body.is_instance_valid()
                        && near(&reach.node, &reach.body, feet, 4.0 + reach.radius)
                        && if reach.scripted {
                            let args = [
                                feet.to_variant(),
                                velocity.to_variant(),
                                radius.to_variant(),
                                height.to_variant(),
                                rules.scale.to_variant(),
                            ];
                            reach.node.call("push_from", &args).booleanize()
                        } else {
                            reach
                                .hinge
                                .is_some_and(|h| h.push(&reach, &person, rules.scale))
                        };
                if moved {
                    self.touch(&mut reach);
                    self.pushes.set(self.pushes.get() + 1);
                    n += 1;
                }
            }
        }
        n
    }

    fn stand_crowd(&self, of: &Gd<Object>, feet: &[Vector3], mass: f64) -> i64 {
        if feet.is_empty() || rules_of(of).is_none() {
            return 0;
        }
        self.look(of);
        let gravity = number(of, "gravity");
        let mut n = 0;
        for &at in feet {
            let reached = self.roster.borrow().bearing(at);
            for mut reach in reached {
                if !reach.node.is_instance_valid()
                    || !reach.body.is_instance_valid()
                    || !near(&reach.node, &reach.body, at, STAND_REACH + reach.radius)
                {
                    continue;
                }
                let bore = if reach.scripted {
                    let args = [at.to_variant(), mass.to_variant(), gravity.to_variant()];
                    reach.node.call("stand_on", &args).booleanize()
                } else {
                    reach
                        .hinge
                        .is_some_and(|h| h.bear(&reach, at, mass, gravity))
                };
                if bore {
                    self.touch(&mut reach);
                    n += 1;
                }
            }
        }
        n
    }

    fn tick(&self, mut of: Gd<Object>, delta: f64) {
        self.now.set(self.now.get() + delta);
        self.looked.set(None);
        let Some(rules) = rules_of(&of) else {
            return;
        };
        let bounds = Bounds {
            delta,
            kill_y: number(&of, "kill_y"),
            fall_limit: number(&of, "fall_limit"),
            sleep_after: number(&of, "sleep_after"),
        };
        let (awake, lost) = {
            let mut roster = self.roster.borrow_mut();
            roster.follow(&of);
            roster.tend(&bounds)
        };
        for id in lost {
            self.send_home(&mut of, id);
        }
        rest_the_most(awake, rules.cap);
    }

    /// Tells of a lost toy, then applies the box's lost mode to it unless a listener took it out.
    fn send_home(&self, of: &mut Gd<Object>, id: InstanceId) {
        let Ok(mut toy) = Gd::<Node3D>::try_from_instance_id(id) else {
            return;
        };
        of.emit_signal("lost", &[toy.to_variant()]);
        let kept = || {
            read::<AnyArray>(of, "toys")
                .is_some_and(|toys| toys.iter_shared().any(|t| live_id(&t) == Some(id)))
        };
        if !toy.is_instance_valid() || !kept() {
            return;
        }
        let mode = read::<i64>(of, "lost_mode").unwrap_or_default();
        if mode == REMOVE {
            remove_toy(of, &toy.upcast());
            return;
        }
        let rested = self.roster.borrow_mut().rest(id).and_then(|rest| {
            rest.calm = 0.0;
            if mode != LAST_REST {
                rest.rested = None;
            }
            rest.rested
        });
        let (Some(at), Some(mut body)) = (rested, read::<Gd<RigidBody3D>>(&toy, "body")) else {
            toy.call("reset", &[]);
            return;
        };
        let home = read::<Transform3D>(&toy, "rest").unwrap_or_default();
        let spot = Transform3D::new(home.basis, at);
        still(&mut body);
        PhysicsServer3D::singleton().body_set_state(
            body.get_rid(),
            BodyState::TRANSFORM,
            &spot.to_variant(),
        );
        body.set_global_transform(spot);
        body.set_sleeping(true);
    }
}

/// Puts toys to sleep until no more than `cap` are awake: the longest untouched first, and among those the slowest, so a
/// ball in flight is the last to be stopped.
fn rest_the_most(awake: Vec<Gd<Node3D>>, cap: usize) {
    if awake.len() <= cap {
        return;
    }
    let mut by_age: Vec<(f64, f32, Gd<RigidBody3D>)> = awake
        .into_iter()
        .filter(|toy| toy.is_instance_valid())
        .filter_map(|toy| {
            let body: Gd<RigidBody3D> = read(&toy, "body")?;
            let speed = body.get_linear_velocity().length_squared();
            Some((number(&toy, "touched_at"), speed, body))
        })
        .collect();
    let over = by_age.len().saturating_sub(cap);
    by_age.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    for (_, _, body) in by_age.iter_mut().take(over) {
        still(body);
        body.set_sleeping(true);
    }
}

/// The box's own `GSSimToyBox`; `None` for a box of an older gs-props, or one that overrides any of `hooks`.
fn native(of: &Gd<Object>, hooks: u32) -> Option<Gd<GSSimToyBox>> {
    if BOX.own(of) & hooks != 0 {
        return None;
    }
    read(of, "_native")
}

/// A hit on a gs-props toy, imparting a speed scaled by the toy's capped mass.
pub(crate) fn shot(
    toys: &mut Gd<Object>,
    collider: &Gd<Object>,
    point: Vector3,
    direction: Vector3,
    damage: f64,
) -> i64 {
    static BOX_SHOT: Stock = Stock::new("gs_prop_toy_box.gd", &["shot", "hit", "toy_of"]);
    static TOY_SHOT: Stock = Stock::new(
        "gs_prop_toy.gd",
        &[
            "hit",
            "_wake",
            "_nudge",
            "_axes",
            "_pivot_global",
            "_bump_count",
        ],
    );
    if !BOX_SHOT.extends(toys) || BOX_SHOT.own(toys) != 0 {
        return toys
            .call("shot", vslice![*collider, point, direction, damage])
            .try_to_relaxed()
            .unwrap_or(-1);
    }
    if damage <= 0.0
        || !collider.has_meta("gs_prop_toy")
        || !toys.get("authoritative").booleanize()
        || obj(toys, "rules").is_none_or(|rule| !rule.get("enabled").booleanize())
    {
        return -1;
    }
    let Ok(mut toy) = collider.get_meta("gs_prop_toy").try_to::<Gd<Object>>() else {
        return -1;
    };
    let mass = toy
        .get("def")
        .to::<VarDictionary>()
        .get("mass")
        .map_or(1.0, |v| float(&v));
    let impulse = (damage * 0.2).clamp(1.5, 9.0) * mass.clamp(0.25, 3.0);
    if !TOY_SHOT.extends(&toy) || TOY_SHOT.own(&toy) != 0 {
        if !toy
            .call("hit", vslice![point, direction, impulse])
            .booleanize()
        {
            return -1;
        }
    } else if !toy.get("authoritative").booleanize() {
        return -1;
    } else if toy.get("kind").to::<StringName>() == "bell" {
        let count = (toy.get("count").to::<i64>() + 1) % 256;
        toy.set("count", &count.to_variant());
    } else {
        let Ok(mut body) = toy.get("body").try_to::<Gd<RigidBody3D>>() else {
            return -1;
        };
        let push = direction.normalized_or_zero() * impulse as f32;
        if toy.get("_driven").booleanize() {
            let Ok(node) = toy.clone().try_cast::<Node3D>() else {
                return -1;
            };
            let arm = point - node.get_global_transform() * toy.get("_pivot").to::<Vector3>();
            let spin = arm.cross(push / mass.max(0.1) as f32) / arm.length_squared().max(0.04);
            let axes = match toy.get("kind").to_string().as_str() {
                "swing" => Vector3::RIGHT,
                "seesaw" => Vector3::BACK,
                "spinner" => Vector3::UP,
                "bag" | "wobble" => Vector3::new(1.0, 0.0, 1.0),
                _ => Vector3::ZERO,
            };
            let next = toy.get("_spin").to::<Vector3>()
                + (node.get_global_basis().inverse() * spin) * axes;
            toy.set("_spin", &next.to_variant());
        } else {
            if body.is_sleeping() {
                body.set_sleeping(false)
            }
            let offset = point - body.get_global_position();
            body.apply_impulse_ex(push).position(offset).done();
        }
    }
    toy.set("touched_at", &toys.get("_now"));
    toy.get("index").to()
}

/// `toy_box.advance(delta)`, without a script step.
pub(crate) fn remove_toy(body_box: &mut Gd<Object>, toy: &Gd<Object>) {
    if crate::zz_own::says_again(body_box, &["remove_toy", "_free_toy"]) {
        body_box.call("remove_toy", vslice![*toy]);
        return;
    }
    let mut toys = body_box.get("toys").to::<AnyArray>();
    let Some(index) = toys.iter_shared().position(|v| v == toy.to_variant()) else {
        return;
    };
    toys.remove(index);
    body_box.set("_launchers_of", &(-1i64).to_variant());
    for i in index..toys.len() {
        if let Ok(mut item) = toys.at(i).try_to::<Gd<Object>>()
            && item.is_instance_valid()
        {
            item.set("index", &(i as i64).to_variant());
        }
    }
    if let Some(mut swings) = obj(body_box, "_swings") {
        swings.call("drop", vslice![*toy]);
    }
    let Ok(mut node) = toy.clone().try_cast::<Node3D>() else {
        return;
    };
    if node
        .get_parent()
        .is_some_and(|parent| parent.instance_id() == body_box.instance_id())
    {
        body_box
            .clone()
            .cast::<godot::classes::Node>()
            .remove_child(&node);
        node.queue_free();
    }
}

pub(crate) fn advance(toy_box: &mut Gd<Object>, delta: f64) {
    match native(toy_box, OWN_ADVANCE) {
        Some(native) => native.bind().tick(toy_box.clone(), delta),
        None => {
            toy_box.call("advance", &[delta.to_variant()]);
        }
    }
}

/// `toy_box.push_all(...)`, without a script step.
pub(crate) fn push_all(
    toy_box: &mut Gd<Object>,
    feet: &PackedVector3Array,
    velocities: &PackedVector3Array,
    radii: &PackedFloat64Array,
    heights: &PackedFloat64Array,
) -> i64 {
    let Some(native) = native(toy_box, OWN_PUSH_ALL) else {
        let args = [
            feet.to_variant(),
            velocities.to_variant(),
            radii.to_variant(),
            heights.to_variant(),
        ];
        return toy_box.call("push_all", &args).try_to().unwrap_or_default();
    };
    let crowd = Crowd {
        feet: feet.as_slice(),
        velocities: velocities.as_slice(),
        radii: radii.as_slice(),
        heights: heights.as_slice(),
    };
    native.bind().push_crowd(toy_box, &crowd, false)
}

/// `toy_box.stand_all(feet, mass)`, without a script step.
pub(crate) fn stand_all(toy_box: &mut Gd<Object>, feet: &PackedVector3Array, mass: f64) -> i64 {
    if let Some(native) = native(toy_box, OWN_STAND_ALL | OWN_STAND) {
        return native.bind().stand_crowd(toy_box, feet.as_slice(), mass);
    }
    let own = BOX.own(toy_box);
    if own & OWN_STAND != 0 && own & OWN_STAND_ALL == 0 {
        let mut n = 0;
        for at in feet.as_slice() {
            let args = [at.to_variant(), mass.to_variant()];
            n += toy_box
                .call("stand_on", &args)
                .try_to_relaxed::<i64>()
                .unwrap_or_default();
        }
        return n;
    }
    let args = [feet.to_variant(), mass.to_variant()];
    toy_box
        .call("stand_all", &args)
        .try_to()
        .unwrap_or_default()
}
