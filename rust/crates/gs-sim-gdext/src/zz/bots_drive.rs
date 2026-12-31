//! What a Zombie Zone stand-in sees, aims at and fires on (`zz_bots.gd`): the team read once a drive, one bot's memory,
//! aim and command, and the tests between them. `bots_steer.rs` walks it, `bots_loot.rs` arms it, `bots.rs` decides.

use std::cell::RefCell;
use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Script;
use godot::obj::InstanceId;
use godot::prelude::*;

use super::bots_loot::Item;
use super::hazards::{field, number, point, put, real, whole};
use crate::brain::GSSimBotMind;
use crate::sight::{GSSimSightRay, SightQuery};
use crate::threat::{GSSimBotThreat, LOOKS, Smoke, smoke, smoked};
use crate::zz_line::GSSimZzLine;
use crate::zz_survivor::{is_alive, is_pinned, is_up, motor_state, object, read, stand};

pub(super) const JUMP: i64 = 1;
pub(super) const WALK: i64 = 8;
pub(super) const FIRE: i64 = 32;
pub(super) const RELOAD: i64 = 128;

pub(super) const ACT_USE: i64 = 1;
pub(super) const ACT_HEAL: i64 = 2;
pub(super) const ACT_PILLS: i64 = 4;
pub(super) const ACT_DEPLOY: i64 = 8;

pub(super) const FAR: Vector3 = Vector3::INF;
/// How far a stand-in goes for a friend who is down.
const DOWNED_REACH: f32 = 40.0;
/// A life: down (`ZzPlayer.Life.DOWN`).
const DOWN: i64 = 1;
/// How long what is known of the weapons and barricades is kept: a server may change its content while it runs.
const FACTS_FOR: f64 = 5.0;
/// A zombie's height when its definition states none.
const TALL: f64 = 1.7;

pub(super) fn flat(of: Vector3) -> Vector3 {
    Vector3::new(of.x, 0.0, of.z)
}

pub(super) fn unit(of: Vector3) -> Vector3 {
    of.try_normalized().unwrap_or(Vector3::ZERO)
}

/// Three numbers of a map document (`ZzMapDoc.v3`), or a vector.
pub(super) fn v3(of: &Variant) -> Vector3 {
    if let Ok(at) = of.try_to::<Vector3>() {
        return at;
    }
    let Ok(three) = of.try_to::<AnyArray>() else {
        return Vector3::ZERO;
    };
    let part = |i: usize| three.get(i).as_ref().and_then(number).unwrap_or(0.0) as f32;
    Vector3::new(part(0), part(1), part(2))
}

/// The entries of a list, those that are tables.
pub(super) fn tables(of: &Variant) -> Vec<VarDictionary> {
    let list = of.try_to::<AnyArray>();
    list.map(|list| {
        list.iter_shared()
            .filter_map(|entry| entry.try_to().ok())
            .collect()
    })
    .unwrap_or_default()
}

pub(super) fn text(of: Option<Variant>) -> String {
    of.map(|v| v.to_string()).unwrap_or_default()
}

/// One weapon as the stand-ins judge it.
#[derive(Clone)]
pub(super) struct Fact {
    pub known: bool,
    pub explosive: bool,
    pub rating: f64,
    pub slot: i64,
}

/// What outlives a drive.
#[derive(Default)]
pub(super) struct Kept {
    pub paths_left: i64,
    pub budget_tick: Option<i64>,
    pub facts: HashMap<String, Fact>,
    pub primary: Option<Vec<i64>>,
    pub boxes: HashMap<String, Aabb>,
    until: f64,
}

/// A survivor, read once a drive.
#[derive(Clone)]
pub(super) struct Row {
    pub who: Gd<Object>,
    pub feet: Vector3,
    pub standing: bool,
    pub up: bool,
    pub pinned: bool,
    pub bot: bool,
}

/// The view and buttons a stand-in asks for this tick.
pub(super) struct Cmd {
    pub on: Gd<Object>,
    pub yaw: f64,
    pub pitch: f64,
    pub walk: Vector2,
    pub buttons: i64,
}

impl Cmd {
    pub fn load(on: Gd<Object>) -> Self {
        Self {
            yaw: field(&on, "yaw"),
            pitch: field(&on, "pitch"),
            walk: read(&on, "move"),
            buttons: read(&on, "buttons"),
            on,
        }
    }

    pub fn store(&mut self) {
        self.on.set("yaw", &self.yaw.to_variant());
        self.on.set("pitch", &self.pitch.to_variant());
        self.on.set("move", &self.walk.to_variant());
        self.on.set("buttons", &self.buttons.to_variant());
    }

    pub fn press(&mut self, button: i64, down: bool) {
        if down {
            self.buttons |= button;
        } else {
            self.buttons &= !button;
        }
    }

    pub fn right(&self) -> Vector3 {
        let yaw = self.yaw.to_radians();
        Vector3::new(yaw.cos() as f32, 0.0, -yaw.sin() as f32)
    }

    pub fn forward(&self) -> Vector3 {
        let yaw = self.yaw.to_radians();
        Vector3::new(-yaw.sin() as f32, 0.0, -yaw.cos() as f32)
    }

    /// Walks along `heading`, whatever the view is on.
    pub fn head(&mut self, heading: Vector3) {
        self.walk = if heading.length() < 0.01 {
            Vector2::ZERO
        } else {
            let of = Vector2::new(heading.dot(self.right()), heading.dot(self.forward()));
            of.limit_length(Some(1.0))
        };
    }
}

/// A stand-in's `GSBotAim`: its settings and what it is on stay on the script object, the sums are gs-sim's.
pub(super) struct Aim {
    script: Gd<Object>,
    mind: Gd<GSSimBotMind>,
    profile: Gd<Object>,
    pub target: i64,
}

impl Aim {
    pub fn of(memory: &VarDictionary) -> Option<Self> {
        let script = object(memory.get("aim")?)?;
        let mind = script.get("_n").try_to().ok()?;
        let profile = object(object(script.get("settings"))?.get("profile"))?;
        Some(Self {
            target: read(&script, "target_id"),
            script,
            mind,
            profile,
        })
    }

    fn of_profile(&self, name: &str) -> f64 {
        field(&self.profile, name)
    }

    fn at(&self, name: &str) -> f64 {
        field(&self.script, name)
    }

    fn note(&mut self, name: &str, value: f64) {
        self.script.set(name, &value.to_variant());
    }

    /// The twelve numbers `track` and `trigger` read after their own.
    fn packed(&self) -> [f64; 12] {
        let burst = self.at("burst_k");
        [
            self.of_profile("prediction"),
            self.of_profile("track_lag"),
            self.of_profile("overshoot"),
            self.of_profile("aim_floor"),
            self.of_profile("aim_settle"),
            self.of_profile("fire_cone"),
            self.of_profile("turn_smooth"),
            self.of_profile("turn_rate"),
            self.of_profile("max_range") * self.at("reach_k"),
            self.of_profile("burst_range"),
            self.of_profile("burst") * burst,
            self.of_profile("burst_pause") / burst,
        ]
    }

    /// The view the controller really has, which a stand-in's aim goes on from.
    pub fn view_from(&mut self, yaw: f64, pitch: f64) {
        if yaw.is_nan() {
            return;
        }
        self.note("yaw", yaw);
        self.note("pitch", if pitch.is_nan() { 0.0 } else { pitch });
    }

    fn off(&self, eye: Vector3, at: Vector3) -> f64 {
        let (yaw, pitch) = (self.at("yaw"), self.at("pitch"));
        self.mind.bind().shot_error(yaw, pitch, eye, at)
    }

    fn engage(&mut self, id: i64, eye: Vector3, at: Vector3, now: f64) {
        let same = id == self.target;
        let gap = now - self.at("last_seen_at");
        if same && gap <= 0.25 {
            self.note("last_seen_at", now);
            return;
        }
        let resumed = same && gap <= self.of_profile("memory").min(1.5);
        let off = if eye.distance_to(at) > 0.01 {
            self.off(eye, at)
        } else {
            0.0
        };
        let reaction = self.of_profile("reaction");
        let react_jitter = self.of_profile("react_jitter");
        let notice = self.of_profile("notice");
        let aim_error = self.of_profile("aim_error");
        let react = self.mind.bind_mut().engage(
            resumed,
            now,
            off,
            reaction,
            react_jitter,
            notice,
            aim_error,
        );
        self.target = id;
        self.script.set("target_id", &id.to_variant());
        self.note("last_seen_at", now);
        self.note("react_at", react);
        if !resumed {
            for name in ["engaged_at", "seen_at"] {
                self.note(name, now);
            }
            for name in ["first_shot_at", "first_shot_error"] {
                self.note(name, f64::NAN);
            }
        }
    }

    fn turned(&mut self, view: &PackedFloat64Array) -> (f64, f64) {
        let yaw = view.get(0).unwrap_or(0.0);
        let pitch = view.get(1).unwrap_or(0.0);
        self.note("yaw", yaw);
        self.note("pitch", pitch);
        (yaw, pitch)
    }

    fn track(
        &mut self,
        eye: Vector3,
        at: Vector3,
        velocity: Vector3,
        now: f64,
        dt: f64,
    ) -> (f64, f64) {
        if self.script.get("aim_solver") != self.script.get("_solver_had") {
            static AIM: crate::stock::Stock =
                crate::stock::Stock::new("gs_bot_aim.gd", &["_solver_ready"]);
            if AIM.extends(&self.script) && AIM.own(&self.script) == 0 {
                let solver = self.script.get("aim_solver");
                self.mind.bind_mut().set_aim_solver(solver.to());
                self.script.set("_solver_had", &solver);
            } else {
                self.script.call("_solver_ready", &[]);
            }
        }
        let mut io = vec![
            self.at("yaw"),
            self.at("pitch"),
            self.at("engaged_at"),
            now,
            dt,
            0.0,
        ];
        io.extend(self.packed());
        let view = self
            .mind
            .bind_mut()
            .track(eye, at, velocity, PackedFloat64Array::from(io));
        self.turned(&view)
    }

    pub fn look(&mut self, eye: Vector3, at: Vector3, dt: f64) -> (f64, f64) {
        let (from_yaw, from_pitch) = (self.at("yaw"), self.at("pitch"));
        let prediction = self.of_profile("prediction");
        let turn_smooth = self.of_profile("turn_smooth");
        let turn_rate = self.of_profile("turn_rate");
        let view = self.mind.bind_mut().look(
            from_yaw,
            from_pitch,
            eye,
            at,
            dt,
            prediction,
            turn_smooth,
            turn_rate,
        );
        self.turned(&view)
    }

    fn trigger(&mut self, now: f64, distance: f64) -> bool {
        let mut io = vec![self.at("yaw"), self.at("pitch"), self.at("react_at")];
        io.extend(self.packed());
        self.mind
            .bind_mut()
            .trigger(now, distance, PackedFloat64Array::from(io))
    }

    fn note_shot(&mut self, eye: Vector3, at: Vector3, now: f64) {
        if self.at("first_shot_at").is_nan() {
            let off = self.off(eye, at);
            self.note("first_shot_at", now);
            self.note("first_shot_error", off);
        }
    }
}

/// One stand-in deciding.
pub(super) struct Bot {
    pub who: Gd<Object>,
    pub feet: Vector3,
    pub eye: Vector3,
    pub memory: VarDictionary,
    pub cmd: Cmd,
    pub aim: Option<Aim>,
    pub aiming: bool,
    pub dt: f64,
}

impl Bot {
    pub fn new(who: Gd<Object>, memory: VarDictionary, cmd: Cmd) -> Self {
        let (feet, eye) = stand(&who).unwrap_or_default();
        Self {
            feet,
            eye,
            aim: Aim::of(&memory),
            memory,
            cmd,
            aiming: false,
            dt: 0.0,
            who,
        }
    }

    pub fn act(&mut self, act: i64, on: bool) {
        let had: i64 = read(&self.who, "actions");
        let now = if on { had | act } else { had & !act };
        self.who.set("actions", &now.to_variant());
    }

    pub fn shove(&mut self, held: bool) {
        self.who.set("shove_held", &held.to_variant());
    }

    pub fn using(&self) -> String {
        self.who.get("using").to_string()
    }

    pub fn note(&mut self, name: &str, value: impl ToGodot) {
        put(&mut self.memory, name, value.to_variant());
    }

    pub fn drop(&mut self, name: &str) {
        self.memory.remove(name);
    }

    /// A place in the memory; [`FAR`] when there is none.
    pub fn place(&self, name: &str) -> Vector3 {
        match self.memory.get(name) {
            Some(_) => point(&self.memory, name),
            None => FAR,
        }
    }

    pub fn time(&self, name: &str, or: f64) -> f64 {
        real(&self.memory, name, or)
    }

    pub fn number(&self, name: &str, or: i64) -> i64 {
        match self.memory.get(name) {
            Some(_) => whole(&self.memory, name),
            None => or,
        }
    }

    pub fn arsenal(&self) -> Option<Gd<Object>> {
        object(object(self.who.get("weapons"))?.get("arsenal"))
    }

    /// The definition of the weapon in hand (`GSWeaponRig.current_def`).
    pub fn held(&self) -> Option<Gd<Object>> {
        let weapons = object(self.who.get("weapons"))?;
        object(crate::held_slot::current_def(&weapons))
    }

    /// Looks at a place that is nothing to shoot.
    pub fn look(&mut self, at: Vector3) {
        let (eye, dt) = (self.eye, self.dt);
        if let Some(aim) = &mut self.aim {
            let (yaw, pitch) = aim.look(eye, at, dt);
            self.cmd.yaw = yaw;
            self.cmd.pitch = pitch;
        }
    }

    pub fn aim(&mut self, at: Vector3) {
        self.look(at);
        self.cmd.pitch = self.cmd.pitch.clamp(-89.0, 89.0);
        self.aiming = true;
    }
}

/// One drive: the team and the game as they are this tick.
pub(super) struct Drive {
    pub owner: Gd<Object>,
    pub game: Gd<Object>,
    pub horde: Option<Gd<Object>>,
    pub config: Gd<Object>,
    pub rows: Vec<Row>,
    /// The players of [`Self::rows`], as the natives beside this one take them.
    team: AnyArray,
    /// The feet of the people at the keyboard who are up.
    pub people: Vec<Vector3>,
    /// Whether a mod answers who is on the team and where its stand-ins stand.
    pub hooked: bool,
    pub tick: i64,
    pub now: f64,
    pub survival: bool,
    pub idle: bool,
    ray: Option<Gd<GSSimSightRay>>,
    clouds: Vec<Smoke>,
    query: SightQuery,
    line: Gd<GSSimZzLine>,
    crowd: Option<(Gd<GSSimBotThreat>, Variant)>,
    pub kept: Kept,
    conf: RefCell<HashMap<&'static str, f64>>,
    /// The one everybody follows this drive, once somebody asked: a row, or nobody.
    pub leader: Option<Option<usize>>,
    pub stocked: Option<Vec<Vector3>>,
    pub looked: bool,
    /// Whether there is a graph to walk by, once somebody asked.
    pub nav: Option<bool>,
    /// The areas on the ground: what they are, where and how wide.
    pub areas: Vec<Area>,
    /// The stand-ins in the order of their seats, once somebody asked.
    pub seats: Option<Vec<InstanceId>>,
    /// What lies about, once somebody asked.
    pub items: Option<Vec<Item>>,
    /// The weapons people dropped, once somebody asked: which, and where.
    pub drops: Option<Vec<(Variant, Vector3)>>,
}

/// An area of acid, fire, shock or healing.
pub(super) struct Area {
    pub kind: String,
    pub at: Vector3,
    pub radius: f64,
}

pub(super) fn part(owner: &mut Gd<Object>, npc: &Gd<Object>, head: bool) -> Vector3 {
    let mask = if head { 128 } else { 64 };
    if !super::bots::BOTS.extends(owner) || super::bots::BOTS.own(owner) & mask != 0 {
        let name = if head { "_head_point" } else { "_aim_point" };
        return read_point(owner.call(name, vslice![npc]));
    }
    let height = object(npc.get("def"))
        .and_then(|def| def.get("meta").try_to::<VarDictionary>().ok())
        .map_or(TALL, |meta| real(&meta, "height", TALL));
    Drive::place_of(npc) + Vector3::UP * (height * LOOKS[usize::from(head)]) as f32
}

fn clear_world(game: &mut Gd<Object>, from: Vector3, to: Vector3) -> bool {
    #[cfg(all(feature = "volumes", feature = "survivors"))]
    return super::boards::clear(game, from, to);
    #[cfg(not(all(feature = "volumes", feature = "survivors")))]
    game.call("clear_between", vslice![from, to]).booleanize()
}

pub(super) fn visible(
    owner: &mut Gd<Object>,
    game: &Gd<Object>,
    flashed: bool,
    eye: Vector3,
    at: Vector3,
) -> bool {
    static SENSES: crate::stock::Stock =
        crate::stock::Stock::new("gs_npc_senses.gd", &["sight_blocked", "packed_blockers"]);
    if !super::bots::BOTS.extends(owner) || super::bots::BOTS.own(owner) & 16 != 0 {
        return owner
            .call("_sees_from", vslice![flashed, eye, at])
            .booleanize();
    }
    if flashed {
        return false;
    }
    if let Some(mut senses) = object(game.get("horde")).and_then(|h| object(h.get("senses"))) {
        let blocked = if !SENSES.extends(&senses) || SENSES.own(&senses) != 0 {
            senses.call("sight_blocked", vslice![eye, at]).booleanize()
        } else {
            smoke(Some(senses))
                .iter()
                .any(|&cloud| smoked(cloud, eye, at))
        };
        if blocked {
            return false;
        }
    }
    clear_world(&mut game.clone(), eye, at)
}

impl Drive {
    /// `ray` is the world's walls, or null where a mod answers what a stand-in sees.
    pub fn gather(
        owner: Gd<Object>,
        ray: Option<Gd<GSSimSightRay>>,
        mut kept: Kept,
    ) -> Option<Self> {
        let game = object(owner.get("game"))?;
        let hooked = owner.get("_team_hooked").booleanize();
        let horde = object(game.get("horde"));
        let now = crate::zz_asks::now(&game);
        if now >= kept.until || now < kept.until - FACTS_FOR {
            kept.facts.clear();
            kept.boxes.clear();
            kept.primary = None;
            kept.until = now + FACTS_FOR;
        }
        let team: AnyArray = if hooked {
            owner.clone().call("_team", &[]).try_to().ok()?
        } else {
            crate::zz_asks::survivors_array(&game)
        };
        let rows: Vec<Row> = team
            .iter_shared()
            .filter_map(object)
            .map(|who| {
                let up = is_up(&who);
                Row {
                    feet: stand(&who).unwrap_or_default().0,
                    standing: up && !read::<bool>(&who, "watching"),
                    up,
                    pinned: is_pinned(&who),
                    bot: read(&who, "is_bot"),
                    who,
                }
            })
            .collect();
        let crowd = horde.as_ref().and_then(|horde| {
            let native = horde.get("threat_native").try_to().ok()?;
            let grid = horde.get("crowd");
            (horde.get("crowd_native").booleanize() && !grid.is_nil()).then_some((native, grid))
        });
        let senses = horde.as_ref().and_then(|horde| object(horde.get("senses")));
        Some(Self {
            config: object(game.get("config"))?,
            people: rows
                .iter()
                .filter(|row| row.standing && !row.bot)
                .map(|row| row.feet)
                .collect(),
            rows,
            team,
            hooked,
            tick: read(&game, "_tick"),
            now,
            survival: crate::zz_asks::is_survival(&game),
            // `Phase.IDLE` is the first of them.
            idle: read::<i64>(&game, "phase") == 0,
            clouds: if ray.is_some() {
                smoke(senses)
            } else {
                Vec::new()
            },
            ray,
            query: SightQuery::default(),
            line: owner.get("_line").try_to().ok()?,
            crowd,
            kept,
            conf: RefCell::default(),
            leader: None,
            stocked: None,
            looked: false,
            nav: None,
            areas: areas(&game),
            seats: None,
            items: None,
            drops: None,
            horde,
            game,
            owner,
        })
    }

    /// A setting, read once a drive; a switch is 0 or 1.
    pub fn conf(&self, name: &'static str) -> f64 {
        *self.conf.borrow_mut().entry(name).or_insert_with(|| {
            let of = self.config.get(name);
            number(&of).unwrap_or_else(|| f64::from(u8::from(of.booleanize())))
        })
    }

    pub fn on(&self, name: &'static str) -> bool {
        self.conf(name) != 0.0
    }

    pub fn ask(&mut self, name: &str, with: &[Variant]) -> Variant {
        self.owner.call(name, with)
    }

    pub fn is_down(row: &Row) -> bool {
        read::<i64>(&row.who, "life") == DOWN
    }

    /// Whether this stand-in is one of those who go to `friend`: on a survival map only the nearest few do.
    pub fn answers(&self, bot: &Bot, friend: &Row) -> bool {
        let helpers = self.conf("bot_helpers");
        let mine = bot.feet.distance_to(friend.feet);
        if !self.survival || helpers <= 0.0 || f64::from(mine) <= self.conf("bot_helper_radius") {
            return true;
        }
        let nearer = self.rows.iter().filter(|row| {
            row.who != friend.who
                && row.who != bot.who
                && row.up
                && !row.pinned
                && row.feet.distance_to(friend.feet) < mine
        });
        (nearer.count() as f64) < helpers
    }

    fn nearest(&self, bot: &Bot, reach: f32, wanted: impl Fn(&Row) -> bool) -> Option<Row> {
        self.rows
            .iter()
            .filter(|row| row.who != bot.who && wanted(row))
            .map(|row| (bot.feet.distance_to(row.feet), row))
            .filter(|(gap, _)| *gap < reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, row)| row.clone())
    }

    pub fn pinned_friend(&self, bot: &Bot) -> Option<Row> {
        self.nearest(bot, f32::INFINITY, |row| row.pinned && is_alive(&row.who))
    }

    pub fn downed_friend(&self, bot: &Bot) -> Option<Row> {
        self.nearest(bot, DOWNED_REACH, |row| !row.pinned && Self::is_down(row))
    }

    // -- Sight.

    /// The zombie this stand-in minds most (`GSSimZzSight.look`, one look for everyone who decides this tick).
    pub fn threat(&mut self, bot: &Bot) -> Option<Gd<Object>> {
        if !self.looked || !bot.memory.contains_key("threat_until") {
            let one = varray![&bot.who];
            super::bots::look_team(&mut self.owner, one.upcast_any_array(), self.ray.clone());
        }
        object(bot.memory.get("threat")?)
    }

    pub fn place_of(npc: &Gd<Object>) -> Vector3 {
        let alive = npc.get("alive").booleanize();
        let node = npc.get("node").try_to::<Gd<Node3D>>();
        match node {
            Ok(node) if alive => node.get_global_position(),
            _ => Vector3::ZERO,
        }
    }

    pub fn kind_of(npc: &Gd<Object>) -> String {
        object(npc.get("def"))
            .map(|def| def.get("id").to_string())
            .unwrap_or_default()
    }

    fn part(&mut self, npc: &Gd<Object>, head: bool) -> Vector3 {
        part(&mut self.owner, npc, head)
    }

    pub fn aim_point(&mut self, npc: &Gd<Object>) -> Vector3 {
        self.part(npc, false)
    }

    pub fn sees(&mut self, bot: &Bot, at: Vector3) -> bool {
        let flashed = read::<bool>(&bot.who, "flashed");
        let Some(ray) = &self.ray else {
            return visible(&mut self.owner, &self.game, flashed, bot.eye, at);
        };
        if flashed || self.clouds.iter().any(|&cloud| smoked(cloud, bot.eye, at)) {
            return false;
        }
        let conf = ray.bind().conf();
        conf.clear_to(&mut self.query, bot.eye, at)
    }

    /// Whether nothing solid is between two places, smoke or not.
    pub fn clear(&mut self, from: Vector3, to: Vector3) -> bool {
        let Some(ray) = &self.ray else {
            return clear_world(&mut self.game, from, to);
        };
        let conf = ray.bind().conf();
        conf.clear_to(&mut self.query, from, to)
    }

    /// The chest, or the head where only that shows.
    fn shot_point(&mut self, bot: &Bot, npc: &Gd<Object>) -> Vector3 {
        let chest = self.part(npc, false);
        if self.sees(bot, chest) {
            return chest;
        }
        let head = self.part(npc, true);
        if self.sees(bot, head) { head } else { chest }
    }

    pub fn crowd(&mut self, bot: &Bot, reach: f64) -> i32 {
        let Some((native, grid)) = &mut self.crowd else {
            return 0;
        };
        let Ok(grid) = grid.try_to() else {
            return 0;
        };
        native.bind_mut().commons(grid, bot.feet, reach)
    }

    // -- Shooting.

    pub fn aim_at(&mut self, bot: &mut Bot, npc: &Gd<Object>) {
        bot.aiming = true;
        let at = self.shot_point(bot, npc);
        let id: i64 = read(npc, "instance_id");
        let was = bot.place("target_at");
        let (eye, dt, now) = (bot.eye, bot.dt, self.now);
        bot.note("target_at", at);
        let Some(aim) = &mut bot.aim else {
            return;
        };
        let velocity = if aim.target == id && was.is_finite() && dt > 0.0 {
            (at - was) / dt as f32
        } else {
            Vector3::ZERO
        };
        aim.engage(id, eye, at, now);
        let (yaw, pitch) = aim.track(eye, at, velocity, now, dt);
        bot.cmd.yaw = yaw;
        bot.cmd.pitch = pitch.clamp(-89.0, 89.0);
    }

    /// Whether a round of the weapon in hand goes through who it hits.
    fn passes_bodies(&self, bot: &Bot, held: &Gd<Object>) -> bool {
        let on = |of: &Gd<Object>, name| of.get(name).booleanize();
        let through = object(self.game.get("combat")).is_some_and(|combat| {
            on(&combat, "penetration_enabled") && on(&combat, "penetration_players")
        });
        if !through {
            return false;
        }
        bot.arsenal()
            .filter(|arsenal| arsenal.has_method("round_for"))
            .and_then(|arsenal| {
                #[cfg(feature = "weapon")]
                return crate::gs_weapon::fired::loaded_round(&arsenal, &held.get("id").to());
                #[cfg(not(feature = "weapon"))]
                object(arsenal.clone().call("round_for", &[held.get("id")]))
            })
            .is_some_and(|round| field(&round, "penetration") > 0.0)
    }

    pub fn friend_in_way(&mut self, bot: &Bot, at: Vector3) -> bool {
        let level = object(self.game.get("combat"))
            .and_then(|combat| object(combat.get("rules")))
            .and_then(|mut rules| {
                static RULES: crate::stock::Stock =
                    crate::stock::Stock::new("gs_damage_rules.gd", &["pass_through_level"]);
                if !RULES.extends(&rules) || RULES.own(&rules) != 0 {
                    return rules.call("pass_through_level", &[]).try_to::<i64>().ok();
                }
                Some(if rules.get("pass_through_team_mates").booleanize() {
                    2
                } else {
                    i64::from(rules.get("pass_through_team_mate_at_muzzle").booleanize())
                })
            })
            .unwrap_or(1);
        if level >= 2 {
            return false;
        }
        let (eye, mut to, mut flies) = (bot.eye, at, 0.0);
        if let Some(held) = bot.held() {
            if self.passes_bodies(bot, &held) {
                let reach = f64::from(eye.distance_to(at)) + self.conf("bot_penetration_reach");
                to = eye + unit(at - eye) * reach as f32;
            }
            flies = object(held.get("tuning")).map_or(0.0, |tuning| field(&tuning, "max_range"));
        }
        let ray = self
            .ray
            .clone()
            .or_else(|| super::bots::wall_ray(&self.game));
        let clear = if ray.is_some() {
            Callable::invalid()
        } else {
            self.game.callable("clear_between")
        };
        GSSimZzLine::friend_in_way(
            self.line.clone(),
            bot.who.clone(),
            self.team.clone(),
            eye,
            to,
            flies,
            level,
            self.config.clone(),
            ray,
            clear,
        )
    }

    pub fn fire_ok(&mut self, bot: &mut Bot, npc: &Gd<Object>) -> bool {
        let id: i64 = read(npc, "instance_id");
        if read::<bool>(&bot.who, "flashed") || bot.aim.as_ref().is_none_or(|aim| aim.target != id)
        {
            return false;
        }
        if let Some(held) = bot.held()
            && self.fact(&held.get("id")).explosive
            && f64::from(bot.feet.distance_to(Self::place_of(npc))) < self.conf("bot_blast_safe")
        {
            return false;
        }
        let marked = bot.place("target_at");
        let at = if marked.is_finite() {
            marked
        } else {
            self.aim_point(npc)
        };
        let (eye, now) = (bot.eye, self.now);
        let ready = bot
            .aim
            .as_mut()
            .is_some_and(|aim| aim.trigger(now, f64::from(eye.distance_to(at))));
        if !ready || self.friend_in_way(bot, at) {
            return false;
        }
        if let Some(aim) = &mut bot.aim {
            aim.note_shot(eye, at, now);
        }
        true
    }

    /// Cache a weapon assessment over the team drive.
    pub fn fact(&mut self, id: &Variant) -> Fact {
        let name = id.to_string();
        if let Some(fact) = self.kept.facts.get(&name) {
            return fact.clone();
        }
        let told = super::bots::loadout::facts(&mut self.owner, id);
        let fact = Fact {
            known: !told.is_empty(),
            explosive: told.get("explosive").is_some_and(|v| v.booleanize()),
            rating: real(&told, "rating", 0.0),
            slot: whole(&told, "slot"),
        };
        self.kept.facts.insert(name, fact.clone());
        fact
    }

    /// A new command that looks where the survivor looks.
    pub fn command(who: &Gd<Object>, commands: &mut Gd<Script>) -> Option<Cmd> {
        let mut cmd = Cmd::load(commands.call("new", &[]).try_to().ok()?);
        if let Some(state) = object(who.get("controller")).and_then(|c| motor_state(&c)) {
            cmd.yaw = field(&state, "yaw");
            cmd.pitch = field(&state, "pitch");
        }
        Some(cmd)
    }
}

fn areas(game: &Gd<Object>) -> Vec<Area> {
    let Some(hazards) = object(game.get("hazards")) else {
        return Vec::new();
    };
    let areas: Result<AnyDictionary, _> = hazards.get("areas").try_to();
    let Ok(areas) = areas else {
        return Vec::new();
    };
    tables(&areas.values_array().to_variant())
        .iter()
        .map(|area| Area {
            kind: text(area.get("kind")),
            at: point(area, "at"),
            radius: real(area, "radius", 0.0),
        })
        .collect()
}

pub(super) fn read_point(of: Variant) -> Vector3 {
    of.try_to().unwrap_or(FAR)
}
