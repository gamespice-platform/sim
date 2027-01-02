//! The main thread packs a world's contacts once per version. Workers read the same
//! snapshot, with contact views resolved only for the rows they actually see.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Os;
use godot::prelude::*;

use super::lists::GSSimBotLists;
use crate::bot_contact_table::GSSimBotContactTable;
use crate::bots::GSSimBotSenses;
use crate::names::{names, read, read_array, read_dict, write};
use crate::stock::Stock;

type Obj = Gd<Object>;
type Table = Gd<GSSimBotContactTable>;
type Senses = Gd<GSSimBotSenses>;

static WORLD: Stock = Stock::new(
    "gs_bot_world.gd",
    &[
        "table",
        "senses",
        "sensed_at",
        "prune_sight_blockers",
        "sound_rows",
        "last_sound",
        "pair_sight_on",
        "sight_stamp",
        "sight_callable",
        "line_of_sight",
        "waypoints",
        "projectile_speed",
        "walkable_near",
    ],
);
const TABLE: u32 = 1;
const SENSES: u32 = 1 << 1;
const SENSED_AT: u32 = 1 << 2;
const PRUNE: u32 = 1 << 3;
const SOUNDS: u32 = 1 << 4;
const LAST: u32 = 1 << 5;
const PAIR: u32 = 1 << 6;
const STAMP: u32 = 1 << 7;
const SIGHT: u32 = 1 << 8;
const LINE: u32 = 1 << 9;
const WAYPOINTS: u32 = 1 << 10;
const PROJECTILE: u32 = 1 << 11;

names!(Keys {
    contacts_version, contact_table, version, senses = "_senses", senses_version = "_senses_version",
    grid = "sight_grid", sensed = "_sensed", sensed_table = "_sensed_table",
    handed_version = "_handed_version", handed_sensed = "_handed_sensed",
    handed_ids = "_handed_ids", handed_points = "_handed_points", handed_teams = "_handed_teams",
    handed_alive = "_handed_alive", handed_eyes = "_handed_eyes", handed_positions = "_handed_positions",
    ids, points, teams, alive, eyes, positions, sight_blockers, sight_seq = "_blocker_seq",
    pairs = "pair_sight", sound_rows = "_sound_rows", seq = "_seq", line_of_sight_fn
});
thread_local! { static KEYS: Keys = Keys::default(); }

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotWorld {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimBotWorld {
    #[func(gd_self)]
    fn stock_sound(this: Gd<Self>, position: Vector3, loudness: f64, source: i64, now: f64) {
        sound(&mut this.upcast(), position, loudness, source, now)
    }

    #[func(gd_self)]
    fn stock_drop_table(this: Gd<Self>) -> Option<Obj> {
        super::drop_table::table(&mut this.upcast())
    }

    #[func(gd_self)]
    fn stock_prepare_drops(this: Gd<Self>) {
        super::drop_table::prepare(&mut this.upcast())
    }

    #[func(gd_self)]
    fn table(this: Gd<Self>) -> Option<Table> {
        stock_table(&this.upcast())
    }

    #[func(gd_self)]
    fn senses(this: Gd<Self>, all: AnyArray) -> Option<Senses> {
        prepare(&mut this.upcast(), Some(all))
    }

    #[func(gd_self)]
    fn sensed(this: Gd<Self>) -> VarArray {
        let world = this.upcast::<Object>();
        KEYS.with(|k| {
            if let Ok(table) = world.get(&k.sensed_table).try_to::<Table>() {
                GSSimBotContactTable::contacts(table)
            } else {
                read(&world, &k.sensed)
            }
        })
    }

    #[func(gd_self)]
    fn sensed_at(this: Gd<Self>, index: i64) -> Variant {
        stock_seen(&this.upcast(), index)
    }

    #[func(gd_self)]
    fn prune_sight_blockers(this: Gd<Self>, now: f64) {
        prune_stock(&this.upcast(), now);
    }

    #[func(gd_self)]
    fn sight_stamp(this: Gd<Self>) -> i64 {
        stock_stamp(&this.upcast())
    }

    #[func(gd_self)]
    fn pair_sight_on(this: Gd<Self>) -> bool {
        KEYS.with(|k| read(&this, &k.pairs))
    }

    #[func(gd_self)]
    fn last_sound(this: Gd<Self>) -> i64 {
        KEYS.with(|k| read(&this, &k.seq))
    }

    #[func(gd_self)]
    fn sound_rows(this: Gd<Self>) -> PackedFloat64Array {
        KEYS.with(|k| read(&this, &k.sound_rows))
    }

    #[func(gd_self)]
    fn stock_line_of_sight(this: Gd<Self>, from: Vector3, to: Vector3) -> bool {
        KEYS.with(|k| {
            let blockers = this
                .get(&k.sight_blockers)
                .try_to::<AnyDictionary>()
                .unwrap_or_else(|_| crate::any_dict::no_dict());
            if !blockers.is_empty() && GSSimBotLists::hidden(blockers, from, to) {
                return false;
            }
            let ray: Callable = this
                .get(&k.line_of_sight_fn)
                .try_to()
                .unwrap_or_else(|_| Callable::invalid());
            !ray.is_valid() || ray.call(&[from.to_variant(), to.to_variant()]).booleanize()
        })
    }
}

fn stock_table(world: &Obj) -> Option<Table> {
    KEYS.with(|k| {
        let table = world.get(&k.contact_table).try_to::<Table>().ok()?;
        (table.get(&k.version) == world.get(&k.contacts_version)).then_some(table)
    })
}

pub(crate) fn table(world: &mut Obj) -> Option<Obj> {
    if WORLD.own(world) & TABLE != 0 || !WORLD.extends(world) {
        return world.call("table", &[]).try_to().ok();
    }
    stock_table(world).map(|table| table.upcast())
}

pub(crate) fn senses(world: &mut Obj) -> Option<Senses> {
    if WORLD.own(world) & SENSES != 0 || !WORLD.extends(world) {
        let all = if table(world).is_some() {
            VarArray::new().to_variant()
        } else {
            contacts(world)
        };
        return world.call("senses", &[all]).try_to().ok();
    }
    prepare(world, None)
}

fn prepare(world: &mut Obj, supplied: Option<AnyArray>) -> Option<Senses> {
    let os = Os::singleton();
    if os.get_thread_caller_id() != os.get_main_thread_id() {
        return None;
    }
    KEYS.with(|k| {
        let mut senses = world.get(&k.senses).try_to::<Senses>().unwrap_or_else(|_| {
            let made = GSSimBotSenses::new_gd();
            write(world, &k.senses, made.clone());
            made
        });
        let version = read::<i64>(world, &k.contacts_version);
        if version >= 0 && read::<i64>(world, &k.senses_version) == version {
            return Some(senses);
        }
        let current = table(world);
        let mut scan = senses.bind_mut();
        scan.set_grid_cell(read(world, &k.grid));
        if let Some(table) = current {
            write(world, &k.sensed_table, table.clone());
            write(world, &k.sensed, VarArray::new());
            scan.load_contacts(
                read(&table, &k.ids),
                read(&table, &k.points),
                read(&table, &k.teams),
                read(&table, &k.alive),
            );
            scan.load_eyes(read(&table, &k.eyes));
            scan.load_positions(read(&table, &k.positions));
        } else {
            world.set(&k.sensed_table, &Variant::nil());
            if version >= 0 && read::<i64>(world, &k.handed_version) == version {
                let handed = world.get(&k.handed_sensed);
                world.set(&k.sensed, &handed);
                scan.load_contacts(
                    read(world, &k.handed_ids),
                    read(world, &k.handed_points),
                    read(world, &k.handed_teams),
                    read(world, &k.handed_alive),
                );
                scan.load_eyes(read(world, &k.handed_eyes));
                scan.load_positions(read(world, &k.handed_positions));
            } else {
                // A game's own `contacts` may ask these senses.
                drop(scan);
                let all = supplied.unwrap_or_else(|| {
                    contacts(world)
                        .try_to()
                        .unwrap_or_else(|_| crate::any_dict::no_array())
                });
                let rows = GSSimBotLists::bodies(all);
                world.set(&k.sensed, &rows.at(0));
                scan = senses.bind_mut();
                scan.load_contacts(
                    rows.at(1).to(),
                    rows.at(2).to(),
                    rows.at(3).to(),
                    rows.at(4).to(),
                );
                scan.load_eyes(rows.at(5).to());
                scan.load_positions(rows.at(6).to());
            }
        }
        drop(scan);
        write(world, &k.handed_version, -2_i64);
        write(world, &k.handed_sensed, VarArray::new());
        write(world, &k.senses_version, version);
        Some(senses)
    })
}

fn stock_seen(world: &Obj, index: i64) -> Variant {
    KEYS.with(|k| {
        if let Ok(table) = world.get(&k.sensed_table).try_to::<Table>() {
            GSSimBotContactTable::contact(table, index).to_variant()
        } else {
            read_array(world, &k.sensed)
                .get(index as usize)
                .unwrap_or_default()
        }
    })
}

pub(crate) fn seen(world: &mut Obj, index: i64) -> Variant {
    if WORLD.own(world) & SENSED_AT != 0 || !WORLD.extends(world) {
        world.call("sensed_at", &[index.to_variant()])
    } else {
        stock_seen(world, index)
    }
}

fn prune_stock(world: &Obj, now: f64) {
    KEYS.with(|k| {
        let blockers = read_dict(world, &k.sight_blockers);
        if !blockers.is_empty() {
            GSSimBotLists::clear_ended(crate::any_dict::read(blockers), now);
        }
    });
}

pub(crate) fn prune(world: &mut Obj, now: f64) {
    if WORLD.own(world) & PRUNE != 0 {
        world.call("prune_sight_blockers", &[now.to_variant()]);
    } else {
        prune_stock(world, now);
    }
}

fn stock_stamp(world: &Obj) -> i64 {
    KEYS.with(|k| {
        read::<i64>(world, &k.sight_seq) * 4096 + read_dict(world, &k.sight_blockers).len() as i64
    })
}

pub(crate) fn stamp(world: &mut Obj) -> i64 {
    if WORLD.own(world) & STAMP != 0 {
        world.call("sight_stamp", &[]).try_to().unwrap_or_default()
    } else {
        stock_stamp(world)
    }
}

pub(crate) fn pairs(world: &mut Obj) -> bool {
    if WORLD.own(world) & PAIR != 0 {
        world.call("pair_sight_on", &[]).booleanize()
    } else {
        KEYS.with(|k| read(world, &k.pairs))
    }
}

pub(crate) fn sound_rows(world: &mut Obj) -> PackedFloat64Array {
    if WORLD.own(world) & SOUNDS != 0 {
        world.call("sound_rows", &[]).try_to().unwrap_or_default()
    } else {
        KEYS.with(|k| read(world, &k.sound_rows))
    }
}

pub(crate) fn last_sound(world: &mut Obj) -> i64 {
    if WORLD.own(world) & LAST != 0 {
        world.call("last_sound", &[]).try_to().unwrap_or_default()
    } else {
        KEYS.with(|k| read(world, &k.seq))
    }
}

pub(crate) fn sight(world: &mut Obj) -> Callable {
    let own = WORLD.own(world);
    #[cfg(all(feature = "motor", feature = "pvs"))]
    if fc_stock(world, "sight_callable")
        && fc_stock(world, "line_of_sight")
        && let Ok(sight) = world
            .get("_sight")
            .try_to::<Gd<crate::fc_tick::bot_sight::GSSimFcSight>>()
    {
        return sight.bind().callable(world.clone());
    }
    if own & SIGHT != 0 {
        world
            .call("sight_callable", &[])
            .try_to()
            .unwrap_or_else(|_| Callable::invalid())
    } else if own & LINE != 0 {
        world.callable("line_of_sight")
    } else {
        world.callable("stock_line_of_sight")
    }
}

/// Whether `world` is Fatal Contact's own and runs its `hook` as the game declares it.
#[cfg(feature = "motor")]
fn fc_stock(world: &Obj, hook: &str) -> bool {
    crate::fc_tick::bot_nav::FC_WORLD.keeps(world, hook)
}

pub(crate) fn walkable(world: &mut Obj, at: Vector3) -> Vector3 {
    #[cfg(feature = "motor")]
    if fc_stock(world, "walkable_near")
        && let Ok(nav) = world
            .get("_ways")
            .try_to::<Gd<crate::fc_tick::bot_nav::GSSimFcBotNav>>()
    {
        return nav.bind().walkable_near(world.clone(), at);
    }
    if WORLD.own(world) & (1 << 12) != 0 {
        return world
            .call("walkable_near", &[at.to_variant()])
            .try_to()
            .unwrap_or(Vector3::INF);
    }
    let hook = world.get("walkable_fn").to::<Callable>();
    if hook.is_valid() {
        hook.call(&[at.to_variant()])
            .try_to()
            .unwrap_or(Vector3::INF)
    } else {
        Vector3::INF
    }
}

pub(crate) fn waypoints(world: &mut Obj) -> PackedVector3Array {
    #[cfg(feature = "motor")]
    if fc_stock(world, "waypoints")
        && let Ok(nav) = world
            .get("_ways")
            .try_to::<Gd<crate::fc_tick::bot_nav::GSSimFcBotNav>>()
    {
        return nav
            .bind()
            .waypoints(world.clone())
            .try_to()
            .unwrap_or_default();
    }
    if WORLD.own(world) & WAYPOINTS != 0 {
        return world.call("waypoints", &[]).try_to().unwrap_or_default();
    }
    let hook = world
        .get("waypoints_fn")
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid);
    let mut points = hook
        .and_then(|hook| hook.call(&[]).try_to::<PackedVector3Array>().ok())
        .unwrap_or_default();
    if let Ok(extra) = world.get("extra_waypoints").try_to::<PackedVector3Array>() {
        points.extend_array(&extra);
    }
    points
}

/// The world's contacts, null when its script has to be asked.
#[cfg(feature = "motor")]
pub(crate) fn fc_contacts(world: &Obj) -> Option<Variant> {
    if !fc_stock(world, "contacts") {
        return None;
    }
    let nav = world
        .get("_ways")
        .try_to::<Gd<crate::fc_tick::bot_nav::GSSimFcBotNav>>()
        .ok()?;
    Some(nav.bind().contacts(world.clone()))
}

#[cfg(not(feature = "motor"))]
pub(crate) fn fc_contacts(_world: &Obj) -> Option<Variant> {
    None
}

/// The pickups lying about, null when the world's script has to be asked.
#[cfg(feature = "motor")]
pub(crate) fn fc_drops(world: &Obj) -> Option<Variant> {
    if !fc_stock(world, "drops") {
        return None;
    }
    let nav = world
        .get("_ways")
        .try_to::<Gd<crate::fc_tick::bot_nav::GSSimFcBotNav>>()
        .ok()?;
    Some(nav.bind().drops(world.clone()))
}

#[cfg(not(feature = "motor"))]
pub(crate) fn fc_drops(_world: &Obj) -> Option<Variant> {
    None
}

/// `world.contacts()`.
fn contacts(world: &mut Obj) -> Variant {
    fc_contacts(world).unwrap_or_else(|| world.call("contacts", &[]))
}

pub(crate) fn projectile_speed(world: &mut Obj, me: Variant) -> f64 {
    #[cfg(feature = "motor")]
    if fc_stock(world, "projectile_speed")
        && let Ok(nav) = world
            .get("_ways")
            .try_to::<Gd<crate::fc_tick::bot_nav::GSSimFcBotNav>>()
    {
        return nav.bind().projectile_speed(world.clone(), me);
    }
    if WORLD.own(world) & PROJECTILE != 0 {
        return crate::game_frame::float(&world.call("projectile_speed", &[me]));
    }
    world
        .get("projectile_speed_fn")
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
        .map_or(0.0, |hook| crate::game_frame::float(&hook.call(&[me])))
}

pub(crate) fn route(world: &Obj, from: Vector3, to: Vector3, team: i64) -> Option<Variant> {
    #[cfg(feature = "motor")]
    {
        use crate::fc_tick::bot_nav::GSSimFcBotNav;
        if world.get("_fc_drop_source").booleanize() && fc_stock(world, "route_detail_as") {
            let nav = world.get("_ways").try_to::<Gd<GSSimFcBotNav>>().ok()?;
            return Some(nav.bind().route_detail_as(world.clone(), from, to, team));
        }
    }
    static BASE: Stock = Stock::new(
        "gs_bot_world.gd",
        &["route_detail_as", "route_detail", "route"],
    );
    if !BASE.extends(world) || BASE.own(world) != 0 {
        return None;
    }
    let ends = [from.to_variant(), to.to_variant()];
    let detail = world.get("route_detail_fn").try_to::<Callable>().ok()?;
    if detail.is_valid() {
        return Some(detail.call(&ends));
    }
    let path = world.get("route_fn").try_to::<Callable>().ok()?;
    let points = if path.is_valid() {
        path.call(&ends).try_to::<PackedVector3Array>().ok()?
    } else {
        PackedVector3Array::new()
    };
    let mut rides = PackedInt32Array::new();
    rides.resize(points.len());
    rides.fill(-1);
    Some(vdict! {"points" => &points, "rides" => &rides}.to_variant())
}

pub(crate) fn ladder(world: &Obj, ride: i32) -> Option<Variant> {
    static BASE: Stock = Stock::new("gs_bot_world.gd", &["ladder"]);
    static LINKS: Stock = Stock::new("gs_bot_links.gd", &["ladder_of"]);
    if !BASE.extends(world) || BASE.own(world) != 0 {
        return None;
    }
    let hook = world.get("ladder_fn").try_to::<Callable>().ok()?;
    if !hook.is_valid() {
        return Some(VarDictionary::new().to_variant());
    }
    let links = hook.object()?;
    if !LINKS.extends(&links) || LINKS.own(&links) != 0 || hook.method_name()? != "ladder_of" {
        return None;
    }
    let rows = links.get("ladders").try_to::<Array<VarDictionary>>().ok()?;
    let index = ride - 5_000_000;
    Some(
        if index >= 0
            && (index as usize) < rows.len()
            && rows.at(index as usize).contains_key("from")
        {
            rows.at(index as usize).to_variant()
        } else {
            VarDictionary::new().to_variant()
        },
    )
}

pub(crate) fn wall(world: &mut Obj, from: Vector3, dir: Vector3, reach: f64) -> VarDictionary {
    #[cfg(all(feature = "motor", feature = "pvs"))]
    if fc_stock(world, "wall_ahead")
        && let Ok(sight) = world
            .get("_sight")
            .try_to::<Gd<crate::fc_tick::bot_sight::GSSimFcSight>>()
    {
        return sight.bind().wall_ahead(world.clone(), from, dir, reach);
    }
    static WALL: Stock = Stock::new("gs_bot_world.gd", &["wall_ahead"]);
    let asked = vslice![from, dir, reach];
    if WALL.own(world) != 0 {
        return crate::any_dict::element(&world.call("wall_ahead", asked));
    }
    let hook = world
        .get("wall_fn")
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid());
    if hook.is_valid() {
        crate::any_dict::element(&hook.call(asked))
    } else {
        VarDictionary::new()
    }
}

pub(crate) fn emit(world: &mut Obj, at: Vector3, loudness: f64, source: i64, now: f64) {
    static SOUND: Stock = Stock::new("gs_bot_world.gd", &["emit_sound"]);
    if SOUND.own(world) != 0 {
        world.call("emit_sound", vslice![at, loudness, source, now]);
    } else {
        sound(world, at, loudness, source, now);
    }
}

fn sound(world: &mut Obj, at: Vector3, loudness: f64, source: i64, now: f64) {
    let seq = world
        .get("_seq")
        .try_to_relaxed::<i64>()
        .unwrap_or_default()
        + 1;
    let rows = GSSimBotLists::sound(
        world.get("sounds").try_to().unwrap_or_default(),
        world.get("_sound_rows").try_to().unwrap_or_default(),
        seq,
        source,
        at,
        loudness,
        now,
        1.,
    );
    world.set("_seq", &seq.to_variant());
    world.set("_sound_rows", &rows.to_variant());
}
