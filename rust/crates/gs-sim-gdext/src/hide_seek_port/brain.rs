//! `GSSimHideBrain`: Hide & Seek's stand-ins, whole (`HsBots`).
//!
//! `begin` gathers the tick once (the people, the clock, the profile, what was heard, the doors, the paths), `run`
//! thinks for every bot, and `finish` steps the commands round people, presses the doors' key and hands each command to
//! its controller. The thinking is `gs-sim-hide`. The script keeps the survey of a map and the hooks: a game that
//! overrides `_hide`, `_seek`, `_visible_prey` or `_goal_place_for` is asked per bot, through `turns`, `hide` and `seek`.

use std::collections::HashMap;

use godot::builtin::{Aabb, AnyArray, AnyDictionary};
use godot::classes::{
    NavigationMesh, NavigationPathQueryParameters3D, NavigationPathQueryResult3D,
    NavigationServer3D, PhysicsDirectSpaceState3D, Script,
};
use godot::prelude::*;
use gs_sim_brain::aim::{AimProfile, View, direction};
use gs_sim_brain::num::Stream;
use gs_sim_doors::state::Body as DoorBody;
use gs_sim_hide::{Goal, Me, Mind, Order, Profile, Scene, Shape, Tally, Turn, World};
use gs_sim_math::{Vec3, clampf, maxf, wrapf};
use gs_sim_seek::body::Body as Person;
use gs_sim_seek::godot_string_hash;
use gs_sim_seek::places::Spot;

#[path = "brain_tick.rs"]
mod tick;

use super::GSSimHideTick;
use crate::crowd_step::GSSimCrowdStep;
use crate::deathrun_port::{Names, Obj, VELOCITY, vec_of};
use crate::door_state::GSSimDoorState;
use crate::doors::GSSimDoorReach;
use crate::names::{held, names, read};
use crate::navpoly::GSSimNavPoly;
use crate::navroute::GSSimNavRoute;
use crate::player_rows::GSSimPlayerRows;
use crate::roster_tick::{field, put};
use crate::sight::GSSimSightRay;
use crate::traps::{out, v3};

const JUMP: i64 = 1;
const CROUCH: i64 = 2;
const SPRINT: i64 = 4;

const ON_GROUND: i64 = 0;
const IN_AIR: i64 = 1;
const MODE: usize = 9;

/// Above this many polygons the engine's own search gives up early unless told not to.
const POLYGON_LIMIT: i64 = 4096;

const HIDERS: i64 = 1;
const SEEKING: i64 = 2;

names!(Keys {
    is_bot,
    controller,
    state,
    tunables,
    yaw,
    pitch,
    modifiers,
    has_modifier,
    hold = "hs_hold",
    max_speed,
    crouch_speed_scale,
    stand_height,
    pitch_min,
    pitch_max,
    style,
    current_command,
    apply_command,
    walk = "move",
    buttons,
    place_at,
    clear_between = "_clear_between",
    taunts,
    auto_after,
    taunt_rows = "_state",
    since,
    mesh,
    map = "_map",
    grid_snap,
    poly_index = "_poly_index",
    poly_grid_for = "_poly_grid_for",
    route_search = "_route_search",
    is_ready,
    is_baked,
    preparing = "_preparing",
    joined,
    areas = "_areas",
    total_area = "_total_area",
    sight,
    fov,
    hearing,
    memory,
    aggression,
    map_knowledge,
    reaction,
    react_jitter,
    notice,
    aim_error,
    prediction,
    track_lag,
    overshoot,
    aim_floor,
    aim_settle,
    fire_cone,
    turn_smooth,
    turn_rate,
    max_range,
    burst_range,
    burst,
    burst_pause,
});

/// The bots' navigation, read once a tick.
#[derive(Default)]
struct Paths {
    nav: Option<Obj>,
    routes: Option<Gd<GSSimNavRoute>>,
    poly: Option<Gd<GSSimNavPoly>>,
    mesh: Option<Gd<NavigationMesh>>,
    map: Option<Rid>,
    polygons: i64,
    ready: bool,
    baked: bool,
    preparing: bool,
}

/// One bot's tick.
struct One {
    /// Its row in the bodies, and its mind's.
    body: usize,
    mind: usize,
    player: Obj,
    controller: Obj,
    command: Obj,
    side: i64,
    me: Me,
    view: View,
    order: Order,
}

/// What a bot is to do when it is its turn.
enum Ask {
    /// What its side and the phase say.
    Whatever,
    Hide,
    Seek(Option<Option<usize>>, Option<Goal>),
    EnsureSearch,
}

/// What the minds ask of the engine and the game.
struct Asked<'a> {
    keys: &'a Keys,
    game: Option<Obj>,
    /// The game overrides `_clear_between`, so it is asked instead of the rays.
    own_sight: bool,
    sight: &'a Gd<GSSimSightRay>,
    corners: &'a Gd<GSSimSightRay>,
    paths: &'a Paths,
    reach: &'a Option<Gd<GSSimDoorReach>>,
    door_reach: f64,
    people: &'a [Obj],
    who: &'a [Variant],
    now: f64,
    auto_after: f64,
    taunt_rows: &'a Option<VarDictionary>,
    spawns: &'a [(Vector3, f64)],
    eye: f64,
    taunted: &'a mut Vec<Variant>,
    moved: &'a mut Vec<(Variant, i64)>,
}

impl World for Asked<'_> {
    fn los(&mut self, a: Vec3, b: Vec3) -> bool {
        match (&mut self.game, self.own_sight) {
            (Some(game), true) => game
                .call(
                    &self.keys.clear_between,
                    &[out(a).to_variant(), out(b).to_variant(), true.to_variant()],
                )
                .booleanize(),
            _ => self.sight.bind().line(out(a), out(b)),
        }
    }

    fn corner(&mut self, a: Vec3, b: Vec3) -> bool {
        self.corners.bind().line(out(a), out(b))
    }

    fn head(&mut self, a: Vec3, b: Vec3) -> bool {
        self.sight.bind().line(out(a), out(b))
    }

    fn nav_ready(&self) -> bool {
        self.paths.ready
    }

    fn path(&mut self, from: Vec3, to: Vec3) -> Vec<Vec3> {
        if !self.paths.ready {
            return Vec::new();
        }
        let quick = self
            .paths
            .routes
            .as_ref()
            .map(|routes| routes.bind().path(out(from), out(to)))
            .filter(|path| !path.is_empty());
        let path = quick.unwrap_or_else(|| self.server_path(from, to));
        path.as_slice().iter().map(|at| v3(*at)).collect()
    }

    fn closest(&mut self, at: Vec3) -> Vec3 {
        if !self.paths.ready {
            return at;
        }
        if let Some(index) = &self.paths.poly {
            let near = index.bind().closest(out(at));
            if near.is_finite() {
                return v3(near);
            }
        }
        match self.paths.map {
            Some(map) => v3(NavigationServer3D::singleton().map_get_closest_point(map, out(at))),
            None => at,
        }
    }

    fn joined(&mut self, a: Vec3, b: Vec3) -> bool {
        if self.paths.mesh.is_none() {
            return true;
        }
        if self.paths.preparing {
            return false;
        }
        if let (Some(routes), true) = (&self.paths.routes, self.paths.ready) {
            return routes.bind().joined(out(a), out(b));
        }
        // No search for this mesh (a map with links of its own): the navigation's islands.
        self.paths.nav.clone().is_none_or(|mut nav| {
            nav.call(
                &self.keys.joined,
                &[out(a).to_variant(), out(b).to_variant()],
            )
            .booleanize()
        })
    }

    fn random_point(&mut self, stream: &mut Stream) -> Vec3 {
        let (Some(nav), Some(mesh), true) = (&self.paths.nav, &self.paths.mesh, self.paths.baked)
        else {
            return Vec3::ZERO;
        };
        let areas: PackedFloat32Array = read(nav, &self.keys.areas);
        let total: f64 = read(nav, &self.keys.total_area);
        let areas = areas.as_slice();
        if areas.is_empty() {
            return Vec3::ZERO;
        }
        let pick = stream.next_range_f(0.0, total);
        let polygon = areas
            .partition_point(|&area| f64::from(area) < pick)
            .min(areas.len() - 1);
        let polygon = mesh.get_polygon(polygon as i32);
        let corners = polygon.as_slice();
        let vertices = mesh.get_vertices();
        let last = corners.len() as i64 - 1;
        let fan = stream.next_range_i(1, (corners.len() as i64 - 2).max(1));
        let corner = |of: i64| {
            corners
                .get(of.clamp(0, last.max(0)) as usize)
                .and_then(|&v| vertices.get(v as usize))
                .map_or(Vec3::ZERO, v3)
        };
        let (a, b, c) = (corner(0), corner(fan), corner(fan + 1));
        let (mut u, mut v) = (stream.next_unit(), stream.next_unit());
        if u + v > 1.0 {
            (u, v) = (1.0 - u, 1.0 - v);
        }
        a + (b - a).scale(u) + (c - a).scale(v)
    }

    fn door_for(&mut self, eye: Vec3, aim: Vec3, reach: Option<f64>) -> Option<usize> {
        let doors = self.reach.as_ref()?;
        let found = doors
            .bind()
            .door_for(out(eye), out(aim), reach.unwrap_or(self.door_reach));
        usize::try_from(found).ok()
    }

    fn meter(&mut self, body: usize) -> f64 {
        if self.auto_after <= 0.0 {
            return 0.0;
        }
        // `GSPropTaunts.meter`: a hider the table does not know has only just begun.
        let since = self
            .taunt_rows
            .as_ref()
            .and_then(|rows| rows.get(&self.who[body]))
            .and_then(|row| row.try_to::<VarDictionary>().ok())
            .and_then(|row| row.get(&self.keys.since))
            .and_then(|since| since.try_to_relaxed::<f64>().ok())
            .unwrap_or(self.now);
        clampf(maxf(self.now - since, 0.0) / self.auto_after, 0.0, 1.0)
    }

    fn taunt(&mut self, body: usize) {
        self.taunted.push(self.who[body].clone());
    }

    fn place(&mut self, body: usize, spawn: usize) -> (Vec3, Vec3) {
        let mut player = self.people[body].clone();
        let Some(&(at, yaw)) = self.spawns.get(spawn) else {
            return (Vec3::ZERO, Vec3::ZERO);
        };
        player.call(&self.keys.place_at, &[at.to_variant(), yaw.to_variant()]);
        self.moved.push((self.who[body].clone(), spawn as i64));
        let feet = v3(at);
        (feet, feet + Vec3::new(0.0, self.eye as f32, 0.0))
    }
}

impl Asked<'_> {
    /// The engine's own search, for what the route search does not answer.
    fn server_path(&mut self, from: Vec3, to: Vec3) -> PackedVector3Array {
        let Some(map) = self.paths.map else {
            return PackedVector3Array::new();
        };
        let whole = self.paths.polygons > POLYGON_LIMIT && self.joined(from, to);
        let mut query = NavigationPathQueryParameters3D::new_gd();
        query.set_map(map);
        query.set_start_position(out(from));
        query.set_target_position(out(to));
        query.set("metadata_flags", &0i64.to_variant());
        if whole {
            query.set("path_search_max_polygons", &0i64.to_variant());
        }
        let result = NavigationPathQueryResult3D::new_gd();
        NavigationServer3D::singleton().query_path(&query, &result);
        result.get_path()
    }
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimHideBrain {
    #[init(val = Names::new())]
    names: Names,
    keys: Keys,
    #[init(val = GSSimPlayerRows::new_gd())]
    rows: Gd<GSSimPlayerRows>,
    #[init(val = GSSimSightRay::new_gd())]
    sight: Gd<GSSimSightRay>,
    #[init(val = GSSimSightRay::new_gd())]
    corners: Gd<GSSimSightRay>,
    #[init(val = GSSimCrowdStep::new_gd())]
    crowd: Gd<GSSimCrowdStep>,
    game: Option<Obj>,
    player_script: Option<Gd<Script>>,
    ears: Option<Gd<GSSimHideTick>>,
    #[init(val = Callable::invalid())]
    stream_keys: Callable,
    #[init(val = Callable::invalid())]
    factory: Callable,
    /// Two commands a bot, used in turn: the tick before's is never changed.
    commands: HashMap<i64, ([Obj; 2], bool)>,
    door_reach: f64,
    own_sight: bool,
    /// Bots' commands go through `apply_command`, because a script's hook may have written them.
    hooked: bool,
    legacy: bool,
    #[init(val = blank())]
    scene: Scene,
    spawns: Vec<(Vector3, f64)>,
    box_low: Vector3,
    box_high: Vector3,
    /// Who thinks, in the order they came, and each one's mind (out of its row while it thinks).
    minders: Vec<Variant>,
    minds: Vec<Option<Mind>>,
    tally: Tally,
    // The tick.
    on_tick: tick::TickState,
    tick: i64,
    bodies: Vec<Person>,
    ids: Vec<i64>,
    people: Vec<Obj>,
    who: Vec<Variant>,
    turns: Vec<One>,
    paths: Paths,
    door_state: Option<Gd<GSSimDoorState>>,
    reach: Option<Gd<GSSimDoorReach>>,
    auto_after: f64,
    taunt_rows: Option<VarDictionary>,
    taunted: Vec<Variant>,
    moved: Vec<(Variant, i64)>,
}

fn blank() -> Scene {
    Scene {
        now: 0.0,
        dt: 0.0,
        tick: 0,
        phase: 0,
        seconds_left: 0.0,
        search_pace: 0.0,
        shape: Shape {
            eye: 1.6,
            radius: 0.35,
            height: 1.8,
            step: 0.4,
        },
        profile: Profile {
            sight: 0.0,
            fov: 0.0,
            memory: 0.0,
            aggression: 0.0,
            map_knowledge: 0.0,
            reaction: 0.0,
            react_jitter: 0.0,
            notice: 0.0,
            aim_error: 0.0,
            aim: AimProfile {
                prediction: 0.0,
                track_lag: 0.0,
                overshoot: 0.0,
                aim_floor: 0.0,
                aim_settle: 0.0,
                fire_cone: 0.0,
                turn_smooth: 0.0,
                turn_rate: 0.0,
                max_range: 0.0,
                burst_range: 0.0,
                burst: 0.0,
                burst_pause: 0.0,
            },
        },
        surveyed: false,
        annotated: false,
        spots: Vec::new(),
        sweep: Vec::new(),
        pool: Vec::new(),
        chokepoints: Vec::new(),
        seeker_starts: Vec::new(),
        hider_spawns: Vec::new(),
        jump_feet: Vec::new(),
    }
}

fn number(of: &Obj, name: &StringName) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

/// Rows of `{"at", "exposure"}`.
fn spots_of(places: &VarDictionary, key: &str) -> Vec<Spot> {
    let Some(rows) = places
        .get(key)
        .and_then(|rows| rows.try_to::<AnyArray>().ok())
    else {
        return Vec::new();
    };
    rows.iter_shared()
        .filter_map(|row| {
            let row = row.try_to::<VarDictionary>().ok()?;
            Some(Spot {
                at: v3(row.get("at")?.try_to::<Vector3>().ok()?),
                exposure: row
                    .get("exposure")
                    .and_then(|v| v.try_to_relaxed::<f64>().ok())
                    .unwrap_or(0.0),
            })
        })
        .collect()
}

fn points_of(places: &VarDictionary, key: &str) -> Vec<Vec3> {
    places
        .get(key)
        .and_then(|points| points.try_to::<PackedVector3Array>().ok())
        .map(|points| points.as_slice().iter().map(|at| v3(*at)).collect())
        .unwrap_or_default()
}

fn goal_of(goal: &VarDictionary, now: f64) -> Option<Goal> {
    let at = goal.get("at")?.try_to::<Vector3>().ok()?;
    let number = |key: &str| goal.get(key).and_then(|v| v.try_to_relaxed::<f64>().ok());
    Some(Goal {
        at: v3(at),
        since: number("since"),
        picked_at: number("picked_at").unwrap_or(now),
        place: goal
            .get("place")
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .and_then(|v| usize::try_from(v).ok()),
    })
}

/// A point the script reads: infinite when there is none.
fn point(at: Option<Vec3>) -> Vector3 {
    at.map_or(Vector3::INF, out)
}

#[godot_api]
impl GSSimHideBrain {
    /// Once a game. [param shape] is the eye's height, the body's radius, height and step, and how far a door is used
    /// from, a seeker's pace, a crouched body's height and how far a detour looks. [param stream_keys] answers a player's two stream keys (the bot's own, its aim's); [param factory] makes
    /// two commands.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn set_up(
        &mut self,
        game: Obj,
        player_script: Option<Gd<Script>>,
        ears: Option<Gd<GSSimHideTick>>,
        shape: PackedFloat64Array,
        stream_keys: Callable,
        factory: Callable,
        own_sight: bool,
        hooked: bool,
    ) {
        crate::calls::hit("GSSimHideBrain.set_up");
        let of = |i: usize| shape.get(i).unwrap_or(0.0);
        self.scene.shape = Shape {
            eye: of(0),
            radius: of(1),
            height: of(2),
            step: of(3),
        };
        self.door_reach = of(4);
        self.on_tick.measure(of(5), of(6), of(7));
        self.game = Some(game);
        self.player_script = player_script;
        self.ears = ears;
        self.stream_keys = stream_keys;
        self.factory = factory;
        self.own_sight = own_sight;
        self.hooked = hooked;
        self.crowd.bind_mut().set_rules(1.1, 1.5, 2.0);
    }

    /// What the survey knows of the map: `spots`, `sweep` and `pool` (rows of `at` and `exposure`), `chokepoints`,
    /// `seeker_starts`, `jump_feet`, `hider_spawns` (points) with `hider_yaws`, `annotated`, `surveyed`, and `bounds`
    /// for the plain bots.
    #[func]
    fn set_places(&mut self, places: VarDictionary) {
        crate::calls::hit("GSSimHideBrain.set_places");
        let on = |key: &str| places.get(key).is_some_and(|v| v.booleanize());
        self.scene.spots = spots_of(&places, "spots");
        self.scene.sweep = spots_of(&places, "sweep");
        self.scene.pool = spots_of(&places, "pool");
        self.scene.chokepoints = points_of(&places, "chokepoints");
        self.scene.seeker_starts = points_of(&places, "seeker_starts");
        self.scene.hider_spawns = points_of(&places, "hider_spawns");
        self.scene.jump_feet = points_of(&places, "jump_feet");
        self.scene.annotated = on("annotated");
        self.scene.surveyed = on("surveyed");
        self.legacy = on("legacy");
        let yaws = places
            .get("hider_yaws")
            .and_then(|yaws| yaws.try_to::<PackedFloat64Array>().ok())
            .unwrap_or_default();
        self.spawns = self
            .scene
            .hider_spawns
            .iter()
            .enumerate()
            .map(|(i, at)| (out(*at), yaws.get(i).unwrap_or(0.0)))
            .collect();
        if let Some(bounds) = places.get("bounds").and_then(|b| b.try_to::<Aabb>().ok()) {
            self.box_low = bounds.position;
            self.box_high = bounds.position + bounds.size;
        }
    }

    /// The space the rays go through this tick: [param solid] stops a look, [param walls] (less the [param doors]' own
    /// bodies) a corner being cut.
    #[func]
    fn bind_space(
        &mut self,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        solid: i64,
        walls: i64,
        doors: Array<Rid>,
    ) {
        crate::calls::hit("GSSimHideBrain.bind_space");
        let far = (Vector3::ZERO, 0.0, 0.0);
        self.sight.bind_mut().bind(
            space.clone(),
            solid,
            Array::new(),
            None,
            None,
            0,
            far.0,
            far.1,
            far.2,
        );
        self.corners
            .bind_mut()
            .bind(space, walls, doors, None, None, 0, far.0, far.1, far.2);
    }

    /// Everything the bots' tick reads. False when there is nobody to think for.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn begin(
        &mut self,
        players: AnyDictionary,
        sides: AnyDictionary,
        profile: Obj,
        nav: Option<Obj>,
        door_state: Option<Gd<GSSimDoorState>>,
        reach: Option<Gd<GSSimDoorReach>>,
        tick: i64,
        rate: i64,
        phase: i64,
        seconds_left: f64,
        pace: f64,
    ) -> bool {
        crate::calls::hit("GSSimHideBrain.begin");
        self.turns.clear();
        self.tick = tick;
        let rate = rate.max(1);
        self.scene.now = tick as f64 / rate as f64;
        self.scene.dt = 1.0 / rate as f64;
        self.scene.tick = tick;
        self.scene.phase = phase;
        self.scene.seconds_left = seconds_left;
        self.scene.search_pace = pace;
        self.scene.profile = self.profile(&profile);
        self.door_state = door_state;
        self.reach = reach;

        if !players.values_array().iter_shared().any(|who| {
            who.try_to::<Obj>()
                .is_ok_and(|who| read(&who, &self.keys.is_bot))
        }) {
            return false;
        }
        if !self.gather(&players, &sides) {
            return false;
        }
        self.read_nav(nav);
        self.read_taunts();

        let hearing = number(&profile, &self.keys.hearing);
        let steps = tick % (rate / 4).max(1) == 0;
        let heard = match &mut self.ears {
            Some(ears) => ears
                .bind_mut()
                .listen(players, sides, steps, hearing, self.scene.now),
            None => VarDictionary::new(),
        };
        for body in 0..self.people.len() {
            self.enlist(body, &heard);
        }
        !self.turns.is_empty()
    }

    /// Every bot's thinking, for a game that overrides none of the hooks.
    #[func]
    fn run(&mut self) {
        crate::calls::hit("GSSimHideBrain.run");
        for turn in 0..self.turns.len() {
            self.think(turn, Ask::Whatever);
        }
    }

    /// The bots that think this tick, for a game that overrides a hook: rows of the player, its command and its side.
    #[func]
    fn turns(&self) -> VarArray {
        crate::calls::hit("GSSimHideBrain.turns");
        self.turns
            .iter()
            .map(|turn| varray![&turn.player, &turn.command, turn.side].to_variant())
            .collect()
    }

    /// One hider's tick, written onto its command.
    #[func]
    fn hide(&mut self, player: Obj) {
        crate::calls::hit("GSSimHideBrain.hide");
        if let Some(turn) = self.turn_of(&player) {
            self.think(turn, Ask::Hide);
        }
    }

    /// One seeker's tick. [param asked] says that [param prey] is an override's answer (nobody, when null); a filled
    /// [param place] is where an override sends it (`at`).
    #[func]
    fn seek(&mut self, player: Obj, asked: bool, prey: Option<Obj>, place: VarDictionary) {
        crate::calls::hit("GSSimHideBrain.seek");
        let Some(turn) = self.turn_of(&player) else {
            return;
        };
        let prey =
            asked.then(|| prey.and_then(|prey| self.people.iter().position(|who| *who == prey)));
        let place = goal_of(&place, self.scene.now);
        self.think(turn, Ask::Seek(prey, place));
    }

    /// Whom a seeker sees and would chase (`_visible_prey`).
    #[func]
    fn visible_prey(&mut self, player: Obj) -> Option<Obj> {
        crate::calls::hit("GSSimHideBrain.visible_prey");
        let turn = self.turn_of(&player)?;
        let found = self.with_turn(turn, |turn| turn.visible_prey())??;
        self.people.get(found).cloned()
    }

    /// Where a seeker would look next (`_goal_place_for`).
    #[func]
    fn goal_place(&mut self, player: Obj) -> VarDictionary {
        crate::calls::hit("GSSimHideBrain.goal_place");
        let Some(turn) = self.turn_of(&player) else {
            return VarDictionary::new();
        };
        self.think(turn, Ask::EnsureSearch);
        let Some(goal) = self.with_turn(turn, |turn| turn.goal_place()) else {
            return VarDictionary::new();
        };
        let mut row = VarDictionary::new();
        row.set("at", out(goal.at));
        row.set("picked_at", goal.picked_at);
        if let Some(since) = goal.since {
            row.set("since", since);
        }
        if let Some(place) = goal.place {
            row.set("place", place as i64);
        }
        row
    }

    /// The commands stepped round people, the doors' key, and every command given to its controller. Then the taunts
    /// the hiders chose, which the game answers by telling the script. Returns the hiders moved out of a pocket this
    /// tick, as pairs of the player and the spawn.
    #[func(gd_self)]
    fn finish(mut this: Gd<Self>) -> VarArray {
        crate::calls::hit("GSSimHideBrain.finish");
        let (game, taunted, moved) = {
            let mut brain = this.bind_mut();
            brain.hand_over();
            (
                brain.game.clone(),
                std::mem::take(&mut brain.taunted),
                std::mem::take(&mut brain.moved),
            )
        };
        if let Some(mut game) = game {
            for who in taunted {
                game.call("taunt", &[who]);
            }
        }
        moved
            .into_iter()
            .map(|(who, spawn)| varray![&who, spawn].to_variant())
            .collect()
    }

    /// A bot's mind as the suites and the console read it; empty for somebody who has none.
    #[func]
    fn state_of(&self, who: Variant) -> VarDictionary {
        crate::calls::hit("GSSimHideBrain.state_of");
        self.minders
            .iter()
            .position(|id| *id == who)
            .and_then(|row| self.minds[row].as_ref())
            .map_or_else(VarDictionary::new, state_row)
    }

    /// Every bot's, by player.
    #[func]
    fn states(&self) -> VarDictionary {
        crate::calls::hit("GSSimHideBrain.states");
        let mut rows = VarDictionary::new();
        for (who, mind) in self.minders.iter().zip(&self.minds) {
            if let Some(mind) = mind {
                rows.set(who, &state_row(mind));
            }
        }
        rows
    }

    /// `doors_shut`, `longest_stuck`, `longest_stuck_at` and `longest_stuck_who`.
    #[func]
    fn tally(&self) -> VarDictionary {
        crate::calls::hit("GSSimHideBrain.tally");
        let mut row = VarDictionary::new();
        row.set("doors_shut", self.tally.doors_shut);
        row.set("longest_stuck", self.tally.longest_stuck);
        row.set("longest_stuck_at", out(self.tally.longest_at));
        row.set("longest_stuck_who", self.tally.longest_who.as_str());
        row
    }

    #[func]
    fn forget(&mut self, who: Variant) {
        crate::calls::hit("GSSimHideBrain.forget");
        if let Some(row) = self.minders.iter().position(|id| *id == who) {
            self.minders.remove(row);
            self.minds.remove(row);
            // The tick's rows point into the minds.
            self.turns.clear();
        }
    }

    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimHideBrain.reset");
        self.minders.clear();
        self.minds.clear();
        self.turns.clear();
        self.commands.clear();
        self.taunted.clear();
        self.moved.clear();
        self.tally = Tally::default();
    }
}

fn state_row(mind: &Mind) -> VarDictionary {
    let mut row = VarDictionary::new();
    row.set("who", mind.who.as_str());
    row.set("mode", &StringName::from(mind.mode.name()));
    row.set("why", mind.why.as_str());
    row.set("moved_at", mind.moved_at);
    row.set("goal", point(mind.goal));
    row.set(
        "path",
        &mind
            .path
            .iter()
            .map(|at| out(*at))
            .collect::<PackedVector3Array>(),
    );
    row.set("corner", mind.corner as i64);
    row.set("path_at", mind.path_at);
    row.set("stuck_at", point(mind.stuck_at));
    row.set("stuck_count", mind.stuck_count);
    row.set("threat", point(mind.threat));
    row.set("threat_at", mind.threat_at);
    row.set("chasing", &mind.chasing.to_variant());
    row.set("last_seen", out(mind.last_seen));
    row.set("last_seen_at", mind.last_seen_at);
    row.set("sprint", mind.sprint);
    row.set("crouch", mind.crouch);
    let mut spot = VarDictionary::new();
    if let Some(held) = &mind.spot {
        spot.set("at", out(held.at));
        spot.set("exposure", held.exposure);
    }
    row.set("spot", &spot);
    row
}

impl GSSimHideBrain {
    fn profile(&self, from: &Obj) -> Profile {
        let k = &self.keys;
        let of = |name: &StringName| number(from, name);
        Profile {
            sight: of(&k.sight),
            fov: of(&k.fov),
            memory: of(&k.memory),
            aggression: of(&k.aggression),
            map_knowledge: of(&k.map_knowledge),
            reaction: of(&k.reaction),
            react_jitter: of(&k.react_jitter),
            notice: of(&k.notice),
            aim_error: of(&k.aim_error),
            aim: AimProfile {
                prediction: of(&k.prediction),
                track_lag: of(&k.track_lag),
                overshoot: of(&k.overshoot),
                aim_floor: of(&k.aim_floor),
                aim_settle: of(&k.aim_settle),
                fire_cone: of(&k.fire_cone),
                turn_smooth: of(&k.turn_smooth),
                turn_rate: of(&k.turn_rate),
                max_range: of(&k.max_range),
                burst_range: of(&k.burst_range),
                burst: of(&k.burst),
                burst_pause: of(&k.burst_pause),
            },
        }
    }

    /// The people, in the players' order, and the crowd the commands step round.
    fn gather(&mut self, players: &AnyDictionary, sides: &AnyDictionary) -> bool {
        let rows =
            self.rows
                .bind()
                .bodies(players.clone(), sides.clone(), self.player_script.clone());
        self.bodies.clear();
        self.ids.clear();
        self.people.clear();
        self.who.clear();
        if rows.is_empty() {
            return false;
        }
        let feet: PackedVector3Array = rows.at(0).to();
        let eyes: PackedVector3Array = rows.at(1).to();
        let looks: PackedFloat64Array = rows.at(2).to();
        let velocities: PackedVector3Array = rows.at(3).to();
        let crouches: PackedFloat64Array = rows.at(4).to();
        let flags: PackedInt32Array = rows.at(5).to();
        let teams: PackedInt32Array = rows.at(6).to();
        self.crowd
            .bind_mut()
            .load(feet.clone(), flags.clone(), 3, 1);
        let (feet, eyes, looks) = (feet.as_slice(), eyes.as_slice(), looks.as_slice());
        let (velocities, crouches) = (velocities.as_slice(), crouches.as_slice());
        let (flags, teams) = (flags.as_slice(), teams.as_slice());
        for (row, (id, player)) in players.iter_shared().enumerate() {
            let Ok(player) = player.try_to::<Obj>() else {
                return false;
            };
            self.bodies.push(Person {
                at: v3(feet[row]),
                eye: v3(eyes[row]),
                forward: direction(looks[row * 2], looks[row * 2 + 1]),
                velocity: v3(velocities[row]),
                crouch: crouches[row],
                alive: flags[row] & 1 != 0,
                watching: flags[row] & 2 != 0,
                caught: flags[row] & 4 != 0,
                marked: flags[row] & 8 != 0,
                side: teams[row],
            });
            self.ids.push(self.names.entity(&player));
            self.people.push(player);
            self.who.push(id);
        }
        true
    }

    fn read_nav(&mut self, nav: Option<Obj>) {
        let k = &self.keys;
        let Some(mut nav) = nav else {
            self.paths = Paths::default();
            return;
        };
        let mesh: Option<Gd<NavigationMesh>> = held(&nav, &k.mesh);
        let routes = nav
            .call(&k.route_search, &[])
            .try_to::<Option<Gd<GSSimNavRoute>>>()
            .ok()
            .flatten();
        let polygons = mesh
            .as_ref()
            .map_or(0, |mesh| i64::from(mesh.get_polygon_count()));
        // The index is of the mesh it was made for, and answers only where points snap to the grid.
        let poly = mesh.as_ref().and_then(|mesh| {
            let size = Vector2i::new(mesh.get_vertices().len() as i32, polygons as i32);
            let fits = read::<bool>(&nav, &k.grid_snap)
                && read::<Vector2i>(&nav, &k.poly_grid_for) == size;
            fits.then(|| held::<GSSimNavPoly>(&nav, &k.poly_index))
                .flatten()
        });
        self.paths = Paths {
            ready: nav.call(&k.is_ready, &[]).booleanize(),
            baked: nav.call(&k.is_baked, &[]).booleanize(),
            preparing: nav.call(&k.preparing, &[]).booleanize(),
            map: nav
                .get(&k.map)
                .try_to::<Rid>()
                .ok()
                .filter(|map| map.is_valid()),
            routes,
            poly,
            mesh,
            polygons,
            nav: Some(nav),
        };
    }

    fn read_taunts(&mut self) {
        let taunts: Option<Obj> = self
            .game
            .as_ref()
            .and_then(|game| held::<Object>(game, &self.keys.taunts));
        self.auto_after = taunts
            .as_ref()
            .map_or(0.0, |taunts| number(taunts, &self.keys.auto_after));
        self.taunt_rows = taunts.and_then(|taunts| field(&taunts, &self.keys.taunt_rows));
    }

    /// A bot's row for the tick: where it is, what it heard, a mind if it has none, and a command.
    fn enlist(&mut self, body: usize, heard: &VarDictionary) -> Option<()> {
        let k = &self.keys;
        let player = self.people[body].clone();
        let (alive, watching) = (self.bodies[body].alive, self.bodies[body].watching);
        if !read::<bool>(&player, &k.is_bot) || !alive || watching {
            return None;
        }
        let controller = held::<Object>(&player, &k.controller)?;
        let state = held::<Object>(&controller, &k.state)?;
        let tunables = held::<Object>(&controller, &k.tunables)?;
        let values = self.names.values(&player)?;
        let values = values.as_slice();
        let mode = values.get(MODE).copied().unwrap_or(0.0) as i64;
        let (yaw, pitch) = (crate::fps_state::value::<f64>(&state, "yaw"), number(&state, &k.pitch));
        let held_still = state.get(&k.modifiers).booleanize()
            && controller
                .clone()
                .call(&k.has_modifier, &[k.hold.to_variant()])
                .booleanize();
        let (feet, eye) = (self.bodies[body].at, self.bodies[body].eye);
        let id = self.who[body].clone();
        let name = id.to_string();

        let row = heard
            .get(&id)
            .and_then(|row| row.try_to::<VarDictionary>().ok());
        let part = |key: &str| row.as_ref().and_then(|row| row.get(key));
        let sound = part("heard")
            .and_then(|sound| sound.try_to::<VarDictionary>().ok())
            .and_then(|sound| {
                let at = sound.get("at")?.try_to::<Vector3>().ok()?;
                let loud = sound.get("loud")?.try_to_relaxed::<f64>().ok()?;
                Some((v3(at), loud))
            });
        let caught_at = part("caught_at")
            .and_then(|at| at.try_to::<Vector3>().ok())
            .map(v3);
        let door = part("door")
            .and_then(|door| door.try_to_relaxed::<i64>().ok())
            .and_then(|door| usize::try_from(door).ok());

        let spawns = self.scene.hider_spawns.len().max(1);
        let me = Me {
            body,
            at: feet,
            eye,
            aim: direction(yaw, pitch),
            velocity: values
                .get(VELOCITY..VELOCITY + 3)
                .map_or(Vec3::ZERO, vec_of),
            grounded: mode == ON_GROUND,
            airborne: mode == IN_AIR,
            held: held_still,
            max_speed: number(&tunables, &k.max_speed),
            crouch_scale: number(&tunables, &k.crouch_speed_scale),
            hull: number(&tunables, &k.stand_height),
            spawn_pick: godot_string_hash(&name) as usize % spawns,
            heard: sound,
            caught_at,
            door,
        };
        let view = View {
            yaw: if yaw.is_nan() { 0.0 } else { yaw },
            pitch: if pitch.is_nan() { 0.0 } else { pitch },
        };
        let order = Order {
            yaw,
            pitch,
            ..Order::default()
        };

        let mind = match self.minders.iter().position(|who| *who == id) {
            Some(row) => row,
            None => {
                let keys = self
                    .stream_keys
                    .call(std::slice::from_ref(&id))
                    .try_to::<PackedInt64Array>()
                    .unwrap_or_default();
                let key = |i: usize| keys.get(i).unwrap_or(0);
                self.minds
                    .push(Some(Mind::new(name, feet, self.scene.now, key(0), key(1))));
                self.minders.push(id);
                self.minds.len() - 1
            }
        };
        let command = self.next_command(self.ids[body])?;
        self.turns.push(One {
            body,
            mind,
            side: i64::from(self.bodies[body].side),
            player,
            controller,
            command,
            me,
            view,
            order,
        });
        // What a hook adds to is a whole command.
        self.write(self.turns.len() - 1);
        Some(())
    }

    fn next_command(&mut self, id: i64) -> Option<Obj> {
        if !self.commands.contains_key(&id) {
            let made = self.factory.call(&[]).try_to::<AnyArray>().ok()?;
            let first = made.get(0)?.try_to::<Obj>().ok()?;
            let second = made.get(1)?.try_to::<Obj>().ok()?;
            self.commands.insert(id, ([first, second], false));
        }
        let (pair, odd) = self.commands.get_mut(&id)?;
        *odd = !*odd;
        Some(pair[usize::from(*odd)].clone())
    }

    fn turn_of(&self, player: &Obj) -> Option<usize> {
        self.turns.iter().position(|turn| turn.player == *player)
    }

    /// One bot's thinking, and its order written onto its command.
    fn think(&mut self, turn: usize, ask: Ask) {
        // What a hook wrote before it handed on is kept, as it was when the script wrote on one command.
        if self.hooked {
            self.take_back(turn);
        }
        let (side, phase, legacy) = (self.turns[turn].side, self.scene.phase, self.legacy);
        let (low, high) = (v3(self.box_low), v3(self.box_high));
        self.with_turn(turn, |of| match ask {
            Ask::Whatever if phase == 0 => {}
            Ask::Whatever if legacy => {
                if side != HIDERS && phase == SEEKING {
                    of.legacy(low, high);
                }
            }
            Ask::Whatever if side == HIDERS => of.hide(),
            Ask::Whatever => {
                if phase == SEEKING {
                    of.seek(None, None);
                }
            }
            Ask::Hide => of.hide(),
            Ask::Seek(prey, place) => of.seek(prey, place),
            Ask::EnsureSearch => of.ensure_search(),
        });
        self.write(turn);
    }

    /// Lends a bot's mind and the tick's rows to `work`.
    fn with_turn<T>(&mut self, turn: usize, work: impl FnOnce(&mut Turn<'_>) -> T) -> Option<T> {
        let one = &mut self.turns[turn];
        let mut mind = self.minds.get_mut(one.mind)?.take()?;
        let doors = self.door_state.clone();
        let doors = doors.as_ref().map(|doors| doors.bind());
        let shape = self.scene.shape;
        let door_body = doors
            .as_ref()
            .and_then(|doors| GSSimDoorState::body(doors))
            .unwrap_or(DoorBody {
                radius: shape.radius,
                below: shape.step + 0.1,
                above: 0.95,
                look: 1.6,
            });
        let mut world = Asked {
            keys: &self.keys,
            game: self.game.clone(),
            own_sight: self.own_sight,
            sight: &self.sight,
            corners: &self.corners,
            paths: &self.paths,
            reach: &self.reach,
            door_reach: self.door_reach,
            people: &self.people,
            who: &self.who,
            now: self.scene.now,
            auto_after: self.auto_after,
            taunt_rows: &self.taunt_rows,
            spawns: &self.spawns,
            eye: shape.eye,
            taunted: &mut self.taunted,
            moved: &mut self.moved,
        };
        let mut lent = Turn {
            scene: &self.scene,
            doors: doors.as_ref().map_or(&[], |doors| doors.doors()),
            door_body,
            bodies: &mut self.bodies,
            ids: &self.ids,
            others: &self.minds,
            me: one.me,
            mind: &mut mind,
            order: &mut one.order,
            view: one.view,
            tally: &mut self.tally,
            world: &mut world,
        };
        let answer = work(&mut lent);
        // A hider moved to another spawn stands there for the rest of the tick.
        one.me = lent.me;
        self.minds[one.mind] = Some(mind);
        Some(answer)
    }

    fn write(&mut self, turn: usize) {
        let k = &self.keys;
        let one = &mut self.turns[turn];
        let order = &one.order;
        let button = |on: bool, bit: i64| if on { bit } else { 0 };
        let buttons =
            button(order.jump, JUMP) | button(order.crouch, CROUCH) | button(order.sprint, SPRINT);
        put(&mut one.command, &k.yaw, order.yaw);
        put(&mut one.command, &k.pitch, order.pitch);
        put(
            &mut one.command,
            &k.walk,
            Vector2::new(order.walk.0, order.walk.1),
        );
        put(&mut one.command, &k.buttons, buttons);
    }

    fn take_back(&mut self, turn: usize) {
        let k = &self.keys;
        let one = &mut self.turns[turn];
        one.order.yaw = number(&one.command, &k.yaw);
        one.order.pitch = number(&one.command, &k.pitch);
        let walk: Vector2 = read(&one.command, &k.walk);
        one.order.walk = (walk.x, walk.y);
        let buttons: i64 = read(&one.command, &k.buttons);
        one.order.jump = buttons & JUMP != 0;
        one.order.crouch = buttons & CROUCH != 0;
        one.order.sprint = buttons & SPRINT != 0;
    }

    fn hand_over(&mut self) {
        let mut bots = VarArray::new();
        let mut commands = VarArray::new();
        let mut slots = PackedInt32Array::new();
        let mut presses = PackedByteArray::new();
        for turn in &self.turns {
            bots.push(&turn.player.to_variant());
            commands.push(&turn.command.to_variant());
            slots.push(turn.body as i32);
            presses.push(u8::from(turn.order.use_now));
        }
        if let Some(ears) = &mut self.ears {
            ears.bind_mut().finish(
                bots.upcast_any_array(),
                commands.upcast_any_array(),
                slots,
                presses,
                Some(self.crowd.clone()),
                self.reach.clone(),
                self.door_state.clone(),
                self.tick,
                self.scene.now,
            );
        }
        let turns = std::mem::take(&mut self.turns);
        for mut turn in turns {
            self.give(&mut turn);
        }
    }

    /// `GSFpsController.apply_command`. A movement style, or a hook that wrote the command, goes through the script.
    fn give(&self, turn: &mut One) {
        let k = &self.keys;
        let styled = field::<Option<Obj>>(&turn.controller, &k.style)
            .flatten()
            .is_some();
        let tunables = held::<Object>(&turn.controller, &k.tunables);
        let (Some(tunables), false) = (tunables, styled || self.hooked) else {
            turn.controller
                .call(&k.apply_command, &[turn.command.to_variant()]);
            return;
        };
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        let (low, high) = (
            number(&tunables, &k.pitch_min),
            number(&tunables, &k.pitch_max),
        );
        let yaw = wrapf(finite(number(&turn.command, &k.yaw)), -180.0, 180.0);
        let pitch = clampf(finite(number(&turn.command, &k.pitch)), low, high);
        put(&mut turn.command, &k.yaw, yaw);
        put(&mut turn.command, &k.pitch, pitch);
        put(
            &mut turn.controller,
            &k.current_command,
            turn.command.clone(),
        );
    }
}
