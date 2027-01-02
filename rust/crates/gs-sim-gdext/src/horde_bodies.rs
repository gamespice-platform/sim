//! `GSSimHordeBodies`: the whole of Zombie Zone's body loop (`zz_horde.gd`'s `_tick_bodies`). It holds every zombie's
//! body from one roster change to the next, gives each its pace and its move, and stops only at a row a script has to
//! see: a body with a script of its own, or one the stuck watch looks at. What a body is told and what is left on it
//! stay members of its script, so a brain, a pin or a mod reads and writes them as before.

use godot::builtin::VarDictionary;
use godot::classes::CharacterBody3D;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_zombie::body::{Body, step, turn_to, waits};

use crate::roster_tick::{field, is, put};
use crate::survivors::GSSimWaterBoxes;
use crate::zombie_body::{Held, Walker, gv, v3};
use crate::zz_stuck::{Act, GSSimStuckRescue, Rescue, measure};

/// `enrol`: no script of its own overrides a step of this body.
const PLAIN: u8 = 1;
/// `enrol`: a special, which keeps the mutants' pace.
const SPECIAL: u8 = 2;
/// `next`: the script has to tick this row.
const TICK: i64 = 1;
/// `next`: the stuck watch wants something done about this row ([method GSSimHordeBodies.rescue_act]).
const LOOK: i64 = 2;
/// `ZzZombieBody.Anim.ATTACK`.
const ATTACK: i64 = 3;
/// How fast a body turns to the prop it tears at, radians a second.
const STRIKE_TURN: f64 = std::f64::consts::TAU;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The members read and written here, made once.
        #[allow(non_snake_case)]
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    _waited, stride, flying, hovering, hover_velocity, push, anchored, climb_top, climb_speed, wish, cheap_step,
    ticks_since_leap, last_floor_at, landed_this_tick, speed_scale, limb_mask, limb_speed_scale, radius, height, mirror,
    brain, bashing, anim,
}

struct Row {
    held: Held,
    object: Gd<Object>,
    plain: bool,
    special: bool,
    /// `runner_roll`, NaN for a brain without one.
    roll: f64,
    radius: f64,
    height: f64,
    mirror: bool,
    /// `limb_mask` when `limbs` was asked for.
    mask: i64,
    limbs: f64,
    /// `landed_this_tick` may be true.
    landed: bool,
    /// When the stuck watch was last shown this row.
    looked: Option<f64>,
    npc: Option<Gd<Object>>,
    /// The prop it tears at, told each tick by `GSSimPropField.crowd` and taken by `begin`.
    strike: Option<Vec3>,
    /// The yaw it was last turned to at a prop: its brain turns it to its quarry in between.
    yaw: Option<f64>,
}

/// What one tick is run with.
#[derive(Default)]
struct Told {
    delta: f64,
    count: i64,
    speed: f64,
    /// A pace box is on: the sprinters' pace, the mutants' pace, and the rolls under which a common sprints.
    boxes: Option<(f64, f64, f64)>,
    water: Option<(Gd<GSSimWaterBoxes>, f64, f64)>,
    now: f64,
    look_every: Option<f64>,
}

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimHordeBodies {
    k: Names,
    ids: Vec<Option<InstanceId>>,
    rows: Vec<Option<Row>>,
    told: Told,
    at: usize,
    rescue: Option<Rescue>,
    act: Option<Act>,
}

#[godot_api]
impl IRefCounted for GSSimHordeBodies {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            k: Names::new(),
            ids: Vec::new(),
            rows: Vec::new(),
            told: Told::default(),
            at: 0,
            rescue: None,
            act: None,
        }
    }
}

#[godot_api]
impl GSSimHordeBodies {
    /// Whether [param npcs] are the ones enrolled, in the same order.
    #[func]
    pub(crate) fn holds(&self, npcs: AnyArray) -> bool {
        crate::calls::hit("GSSimHordeBodies.holds");
        npcs.len() == self.ids.len()
            && self
                .ids
                .iter()
                .enumerate()
                .all(|(i, id)| id.is_some_and(|id| is(&npcs.at(i), id)))
    }

    /// Takes the living [param npcs] and each one's body: null where it has none of the horde's own, which no tick then
    /// touches. [param flags] hold 1 for a body no script overrides and 2 for a special, [param rolls] the roll that
    /// makes a sprinter (NaN without). A body lifts itself over a lip of [param step_up] metres.
    #[func]
    pub(crate) fn enrol(
        &mut self,
        npcs: AnyArray,
        bodies: Array<Option<Gd<CharacterBody3D>>>,
        flags: PackedByteArray,
        rolls: PackedFloat64Array,
        step_up: f64,
    ) {
        crate::calls::hit("GSSimHordeBodies.enrol");
        let mut old: std::collections::HashMap<InstanceId, Row> = std::mem::take(&mut self.rows)
            .into_iter()
            .flatten()
            .map(|row| (row.held.body.instance_id_unchecked(), row))
            .collect();
        self.ids = npcs
            .iter_shared()
            .map(|npc| npc.object_id_unchecked())
            .collect();
        self.at = usize::MAX;
        let k = &self.k;
        self.rows = bodies
            .iter_shared()
            .enumerate()
            .map(|(i, body)| {
                let body = body.filter(|b| b.is_instance_valid())?;
                let object = body.clone().upcast::<Object>();
                let had = old.remove(&body.instance_id());
                let looked = had.as_ref().and_then(|r| r.looked);
                let strike = had.as_ref().and_then(|r| r.strike);
                let yaw = had.as_ref().and_then(|r| r.yaw);
                let bits = flags.get(i).unwrap_or(0);
                Some(Row {
                    plain: bits & PLAIN != 0,
                    special: bits & SPECIAL != 0,
                    roll: rolls.get(i).unwrap_or(f64::NAN),
                    radius: field(&object, &k.radius).unwrap_or(0.32),
                    height: field(&object, &k.height).unwrap_or(1.75),
                    mirror: field(&object, &k.mirror).unwrap_or(false),
                    mask: -1,
                    limbs: 1.0,
                    landed: true,
                    looked,
                    npc: npcs.at(i).try_to().ok(),
                    strike,
                    yaw,
                    held: had.map_or_else(|| Held::new(body, step_up), |r| r.held),
                    object,
                })
            })
            .collect();
    }

    /// Starts a tick of [param count] ticks of [param delta] seconds at [param speed] times each body's own pace, with
    /// the stuck watch shown a row every [param look_every] seconds of [param now] (never when negative). The rows are
    /// then run by [method next]. A body that [method GSSimPropField.crowd] has at a prop, and whose brain is `bashing`,
    /// is stood there first, turned to it and swinging.
    #[func]
    pub(crate) fn begin(&mut self, delta: f64, count: i64, speed: f64, now: f64, look_every: f64) {
        crate::calls::hit("GSSimHordeBodies.begin");
        self.told = Told {
            delta,
            count,
            speed,
            now,
            look_every: (look_every >= 0.0).then_some(look_every),
            ..Told::default()
        };
        self.at = 0;
        self.rescue = None;
        self.act = None;
        self.strike(delta * count as f64);
    }

    /// This tick's stuck watch: [param survivors] is `ZzHorde._survivors`, [param live] how many infected are left and
    /// [param sleeper] the kind that is left alone while it sits.
    #[func]
    pub(crate) fn begin_rescue(
        &mut self,
        watch: Gd<GSSimStuckRescue>,
        survivors: VarDictionary,
        live: i64,
        sleeper: StringName,
    ) {
        crate::calls::hit("GSSimHordeBodies.begin_rescue");
        self.rescue = Some(Rescue {
            watch,
            survivors,
            live,
            sleeper,
        });
    }

    /// What the watch wants done about the row [method next] just gave with its look bit: [action, metres to the
    /// nearest survivor, that survivor's id].
    #[func]
    pub(crate) fn rescue_act(&self) -> VarArray {
        crate::calls::hit("GSSimHordeBodies.rescue_act");
        self.act.as_ref().map_or_else(VarArray::new, |act| {
            varray![
                &act.action.to_variant(),
                &act.distance.to_variant(),
                &act.target.to_variant()
            ]
        })
    }

    /// This tick's pace boxes: a common whose roll is under [param share] goes [param sprint] times its pace, a special
    /// [param mutant] times.
    #[func]
    pub(crate) fn begin_boxes(&mut self, sprint: f64, mutant: f64, share: f64) {
        crate::calls::hit("GSSimHordeBodies.begin_boxes");
        self.told.boxes = Some((sprint, mutant, share));
    }

    /// This tick's water: the pace of a body that wades and of one in the deep.
    #[func]
    pub(crate) fn begin_water(&mut self, water: Gd<GSSimWaterBoxes>, wade: f64, deep: f64) {
        crate::calls::hit("GSSimHordeBodies.begin_water");
        self.told.water = Some((water, wade, deep));
    }

    /// Runs rows until one a script has to see: four times its row, plus 1 when the script ticks that body itself (its
    /// pace too), plus 2 when the stuck watch is due a look at it. -1 when every row has had its tick.
    #[func]
    pub(crate) fn next(&mut self) -> i64 {
        crate::calls::hit("GSSimHordeBodies.next");
        while let Some(row) = self.rows.get_mut(self.at) {
            let at = self.at as i64;
            self.at += 1;
            let Some(row) = row else { continue };
            if !row.held.body.is_instance_valid() {
                continue;
            }
            let mut asks = 0;
            if row.plain {
                run(&self.k, row, &self.told);
            } else {
                asks |= TICK;
            }
            if self.told.look_every.is_some_and(|every| {
                row.looked
                    .is_none_or(|then| self.told.now - then >= every || self.told.now < then)
            }) {
                row.looked = Some(self.told.now);
                if let (Some(rescue), Some(npc)) = (self.rescue.as_mut(), row.npc.as_ref()) {
                    let anchored = field(&row.object, &self.k.anchored).unwrap_or(false);
                    let at = row.held.body.get_global_position();
                    self.act = measure(rescue, npc, anchored, at, self.told.now);
                    if self.act.is_some() {
                        asks |= LOOK;
                    }
                }
            }
            if asks != 0 {
                return at * 4 + asks;
            }
        }
        -1
    }
}

impl GSSimHordeBodies {
    /// Poses the bodies at a prop, after every brain has thought and before any body moves.
    fn strike(&mut self, delta: f64) {
        let k = &self.k;
        for (id, row) in self.ids.iter().zip(&mut self.rows) {
            let Some(row) = row else { continue };
            let from = row.yaw.take();
            let Some(at) = row.strike.take() else {
                continue;
            };
            if !row.held.body.is_instance_valid()
                || field(&row.object, &k.flying).unwrap_or(false)
                || !id.is_some_and(|id| bashes(k, id))
            {
                continue;
            }
            put(&mut row.object, &k.wish, Vector3::ZERO);
            put(&mut row.object, &k.anim, ATTACK);
            let here = row.held.body.get_global_position();
            let to = gv(at) - here;
            if to.x.hypot(to.z) < 0.001 {
                continue;
            }
            let from = from.unwrap_or_else(|| {
                let back = row.held.body.get_global_basis().col_c();
                f64::from(back.x).atan2(f64::from(back.z))
            });
            let yaw = turn_to(
                from,
                f64::from(-to.x).atan2(f64::from(-to.z)),
                STRIKE_TURN * delta,
            );
            row.yaw = Some(yaw);
            let ahead = Vector3::new(-yaw.sin() as f32, 0.0, -yaw.cos() as f32);
            row.held.body.look_at(here + ahead);
        }
    }

    /// Shows `f` every body still there: its script, the body, its radius, its height and the prop it is to tear at.
    #[cfg(feature = "prop_field")]
    pub(crate) fn each(
        &mut self,
        mut f: impl FnMut(&mut Gd<Object>, &Gd<CharacterBody3D>, f64, f64, &mut Option<Vec3>),
    ) {
        for row in self.rows.iter_mut().flatten() {
            if row.held.body.is_instance_valid() {
                f(
                    &mut row.object,
                    &row.held.body,
                    row.radius,
                    row.height,
                    &mut row.strike,
                );
            }
        }
    }
}

/// Whether the brain of the npc `id` tears at what is in its way: not one staggered, frozen or driven by a player.
fn bashes(k: &Names, id: InstanceId) -> bool {
    Gd::<Object>::try_from_instance_id(id)
        .ok()
        .and_then(|npc| field::<Gd<Object>>(&npc, &k.brain))
        .and_then(|brain| field(&brain, &k.bashing))
        .unwrap_or(false)
}

pub(crate) fn limb_scale(body: &Gd<Object>, attack: bool) -> f64 {
    static BODY: crate::stock::Stock = crate::stock::Stock::new(
        "zz_zombie_body.gd",
        &["limb_speed_scale", "limb_attack_scale"],
    );
    static LIMBS: crate::stock::Stock =
        crate::stock::Stock::new("gs_npc_limbs.gd", &["speed_scale", "attack_scale"]);
    let bit = if attack { 2 } else { 1 };
    if BODY.own(body) & bit != 0 {
        let method = if attack {
            "limb_attack_scale"
        } else {
            "limb_speed_scale"
        };
        return body
            .clone()
            .call(method, &[])
            .try_to_relaxed()
            .unwrap_or(1.0);
    }
    let Ok(mut limbs) = body.get("limbs").try_to::<Gd<Object>>() else {
        return 1.0;
    };
    if !LIMBS.extends(&limbs) || LIMBS.own(&limbs) & bit != 0 {
        let method = if attack {
            "attack_scale"
        } else {
            "speed_scale"
        };
        return limbs.call(method, &[]).try_to_relaxed().unwrap_or(1.0);
    }
    let gone = limbs.get("_gone").to::<VarDictionary>();
    let defs = limbs.get("defs").to::<VarDictionary>();
    let field = if attack { "attack" } else { "slow" };
    let mut scale = 1.0;
    for key in gone.keys_array().iter_shared() {
        if let Some(row) = defs
            .get(&key)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        {
            scale *= row
                .get(field)
                .and_then(|v| v.try_to_relaxed::<f64>().ok())
                .unwrap_or(1.0);
        }
    }
    if attack { scale } else { scale.max(0.2) }
}

fn pace(k: &Names, row: &mut Row, told: &Told) -> f64 {
    let boxed = told.boxes.map_or(1.0, |(sprint, mutant, share)| {
        if row.special {
            mutant
        } else if row.roll < share {
            sprint
        } else {
            1.0
        }
    });
    let mask: i64 = field(&row.object, &k.limb_mask).unwrap_or(0);
    if mask != row.mask {
        row.mask = mask;
        row.limbs = limb_scale(&row.object, false);
    }
    let water = told.water.as_ref().map_or(1.0, |(boxes, wade, deep)| {
        match boxes.bind().depth(row.held.body.get_global_position()) {
            2 => *deep,
            1 => *wade,
            _ => 1.0,
        }
    });
    told.speed * boxed * row.limbs * water
}

/// `zz_zombie_body.gd`'s `tick`.
fn run(k: &Names, row: &mut Row, told: &Told) {
    let pace = pace(k, row, told);
    let o = &mut row.object;
    put(o, &k.speed_scale, pace);
    if row.landed {
        row.landed = false;
        put(o, &k.landed_this_tick, false);
    }
    let waited = field::<i64>(o, &k._waited).unwrap_or(0) + told.count;
    let ticks_since_leap = field::<i64>(o, &k.ticks_since_leap).unwrap_or(0) + told.count;
    put(o, &k.ticks_since_leap, ticks_since_leap);
    let stride = field(o, &k.stride).unwrap_or(1);
    let flying = field(o, &k.flying).unwrap_or(false);
    let hovering = field(o, &k.hovering).unwrap_or(false);
    let push = v3(field(o, &k.push).unwrap_or_default());
    if waits(waited, stride, flying, hovering, push) {
        put(o, &k._waited, waited);
        return;
    }
    put(o, &k._waited, 0_i64);
    let vector = |o: &Gd<Object>, name| -> Vec3 { v3(field(o, name).unwrap_or_default()) };
    let body = Body {
        velocity: v3(row.held.body.get_velocity()),
        wish: vector(o, &k.wish),
        pace,
        push,
        held: row.mirror || field(o, &k.anchored).unwrap_or(false),
        hover: hovering.then(|| vector(o, &k.hover_velocity)),
        flying,
        ticks_since_leap,
        climb_top: field(o, &k.climb_top).unwrap_or(f64::NEG_INFINITY),
        climb_speed: field(o, &k.climb_speed).unwrap_or(0.0),
        cheap: field(o, &k.cheap_step).unwrap_or(false),
    };
    let mut no_step = row.held.no_step;
    let mut walker = Walker {
        held: &mut row.held,
        radius: row.radius,
        height: row.height,
    };
    let left = step(
        &mut walker,
        &body,
        told.delta * waited as f64,
        waited,
        &mut no_step,
    );
    row.held.no_step = no_step;
    row.held.body.set_velocity(gv(left.velocity));
    if left.stood {
        put(o, &k.last_floor_at, row.held.body.get_global_position());
    }
    if left.push != push {
        put(o, &k.push, gv(left.push));
    }
    if left.flying != flying {
        put(o, &k.flying, left.flying);
    }
    if left.landed {
        row.landed = true;
        put(o, &k.landed_this_tick, true);
    }
    if left.topped {
        put(o, &k.climb_top, f64::NEG_INFINITY);
    }
}
