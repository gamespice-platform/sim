//! One immutable pickup table per contact version. Only the first reader loads it.
use super::lists::GSSimBotLists;
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;
type Obj = Gd<Object>;

static WORLD: Stock = Stock::new("gs_bot_world.gd", &["drop_table", "drops", "prepare_drops"]);

fn integer(o: &Obj, name: &str) -> i64 {
    o.get(name).try_to().unwrap_or_default()
}
fn hook(o: &Obj, name: &str) -> Callable {
    o.get(name).try_to().unwrap_or_else(|_| Callable::invalid())
}

pub(crate) fn prepare(world: &mut Obj) {
    if WORLD.own(world) & 4 != 0 {
        world.call("prepare_drops", &[]);
        return;
    }
    world.set("_drop_ready", &(-2i64).to_variant());
    let version = integer(world, "contacts_version");
    if version < 0 {
        return;
    }
    if WORLD.own(world) & 1 != 0 {
        world.call("drop_table", &[]);
    } else {
        table(world);
    }
    world.set("_drop_ready", &version.to_variant());
}

pub(crate) fn table(world: &mut Obj) -> Option<Obj> {
    let version = integer(world, "contacts_version");
    if version >= 0 && version == integer(world, "_drop_ready") {
        return obj(world, "_drop_table");
    }
    let mut lock = obj(world, "_drop_lock")?;
    lock.call("lock", &[]);
    let result = load(world, version);
    lock.call("unlock", &[]);
    result
}

fn load(world: &mut Obj, version: i64) -> Option<Obj> {
    let current = obj(world, "_drop_table");
    if version >= 0
        && current
            .as_ref()
            .is_some_and(|t| integer(t, "version") == version)
    {
        return current;
    }
    let source = hook(world, "drop_table_fn");
    let packed = if source.is_valid() {
        source.call(&[])
    } else if let Some(mut packer) = obj(world, "_drop_packer")
        && hook(world, "drops_fn") == hook(world, "_stock_drop_fn")
    {
        pack(world, &mut packer).unwrap_or_else(|| {
            varray![
                &PackedInt64Array::new(),
                &PackedVector3Array::new(),
                &PackedFloat64Array::new()
            ]
            .to_variant()
        })
    } else {
        Variant::nil()
    };
    let columns = if let Ok(columns) = packed.try_to::<AnyArray>() {
        if let Some(mut current) = current.clone()
            && godot::global::is_same(&packed, &current.get("packed"))
        {
            current.set("version", &version.to_variant());
            return Some(current);
        }
        columns
    } else {
        let drops = if let Some(drops) = super::world::fc_drops(world) {
            drops
        } else if WORLD.own(world) & 2 != 0 {
            world.call("drops", &[])
        } else {
            let ask = hook(world, "drops_fn");
            if ask.is_valid() {
                ask.call(&[])
            } else {
                Variant::nil()
            }
        };
        GSSimBotLists::drops(
            drops
                .try_to()
                .unwrap_or_else(|_| crate::any_dict::no_array()),
        )
        .upcast_any_array()
    };
    let mut next = obj(world, "_drop_spare").or_else(|| {
        obj(world, "_drop_type")?
            .call("new", &[])
            .try_to::<Obj>()
            .ok()
    })?;
    world.set("_drop_spare", &current.to_variant());
    next.set("version", &version.to_variant());
    for (i, field) in ["ids", "at", "rows"].into_iter().enumerate() {
        next.set(field, &columns.at(i));
    }
    next.set("packed", &packed);
    world.set("_drop_table", &next.to_variant());
    Some(next)
}

fn definition(catalogue: &mut Obj, name: &StringName) -> Option<Obj> {
    static CATALOGUE: Stock = Stock::new("gs_weapon_catalogue.gd", &["get_def"]);
    if !CATALOGUE.extends(catalogue) || CATALOGUE.own(catalogue) != 0 {
        return catalogue
            .call("get_def", &[name.to_variant()])
            .try_to()
            .ok();
    }
    if !catalogue.get("_indexed").booleanize() {
        catalogue.call("index", &[]);
    }
    catalogue
        .get("_by_id")
        .try_to::<godot::builtin::AnyDictionary>()
        .ok()?
        .get(&name.to_variant())?
        .try_to()
        .ok()
}

fn score(def: &Obj) -> f64 {
    let tuning = obj(def, "tuning");
    let value = |key: &str, default: f64| {
        tuning
            .as_ref()
            .map(|t| t.get(key))
            .filter(|v| !v.is_nil())
            .map_or(default, |v| float(&v))
    };
    (value("damage", 10.) * value("pellets", 1.) * 20.
        / num(def, "use_interval_ticks").max(1.)
        / 240.)
        .clamp(0., 1.)
}

fn row(def: &mut Obj, rated: &mut Dictionary<Obj, f64>, rater: &Callable) -> PackedFloat64Array {
    static DEF: Stock = Stock::new("gs_weapon_def.gd", &["reserve_cap"]);
    let infinite = def.get("infinite_reserve").booleanize();
    let full = if infinite {
        0
    } else {
        let reserve = if DEF.extends(def) && DEF.own(def) == 0 {
            let cap = integer(def, "reserve_max");
            if cap > 0 {
                cap
            } else {
                integer(def, "reserve")
            }
        } else {
            def.call("reserve_cap", &[]).try_to().unwrap_or_default()
        };
        integer(def, "magazine") + reserve
    };
    let value = rated.get(&*def).unwrap_or_else(|| {
        let value = if rater.is_valid() {
            float(&rater.call(&[def.to_variant()]))
        } else {
            score(def)
        };
        rated.set(&*def, value);
        value
    });
    PackedFloat64Array::from(
        &[
            num(def, "slot"),
            value,
            full as f64,
            if infinite { 1. } else { 0. },
        ][..],
    )
}

fn definitions_hold(packer: &Obj, cat: &mut Obj) -> bool {
    let defs = crate::any_dict::element(&packer.get("defs"));
    let revisions = crate::any_dict::element(&packer.get("revs"));
    defs.iter_shared().all(|(name, previous)| {
        let Some(id) = name.try_to_relaxed::<StringName>().ok() else {
            return false;
        };
        let def = definition(cat, &id);
        previous == def.to_variant()
            && def.is_none_or(|d| d.get("revision") == revisions.get_or_nil(&name))
    })
}

/// Fatal Contact's drop set and catalogue, read from its game rather than asked of its Callables.
fn fc_sources(world: &Obj) -> Option<(Obj, Obj)> {
    let mut game = obj(world, "game")?;
    let drops = obj(&game, "weapon_drops")?;
    #[cfg(feature = "motor")]
    let players = crate::fc_tick::who::players(&mut game);
    #[cfg(not(feature = "motor"))]
    let players = game.get("_players").call("values", &[]);
    let first = players
        .try_to::<AnyArray>()
        .ok()?
        .iter_shared()
        .next()?
        .try_to::<Obj>()
        .ok()?;
    Some((drops, obj(&obj(&first, "arsenal")?, "catalogue")?))
}

fn asked_sources(packer: &Obj) -> Option<(Obj, Obj)> {
    let ask = |name: &str| hook(packer, name).call(&[]).try_to::<Obj>().ok();
    let drops = ask("drops_source")?;
    Some((drops, obj(&ask("arsenal_source")?, "catalogue")?))
}

/// The columns of what lies about, the very same array while nothing the last pack read changed; ids
/// and rows are kept and only the positions re-read when nothing but those moved.
fn pack(world: &Obj, packer: &mut Obj) -> Option<Variant> {
    let fc = world.get("_fc_drop_source").booleanize();
    let (mut drops, mut catalogue) = if fc {
        fc_sources(world)?
    } else {
        asked_sources(packer)?
    };
    // Fatal Contact's rater is the stock score kept a tick in `_rated`.
    let rater = if fc {
        Callable::invalid()
    } else {
        hook(packer, "rater")
    };
    let drops_id = drops.instance_id().to_i64();
    let cat_id = catalogue.instance_id().to_i64();
    let keyed = drops.has_method("revision");
    #[cfg(feature = "weapon")]
    let clock = crate::weapon_ticks::drops::rows(&drops);
    let revision = if !keyed {
        -1
    } else {
        #[cfg(feature = "weapon")]
        if let Some(ref clock) = clock {
            crate::drop_reach::current_revision(&mut drops, clock)
        } else {
            drops.call("revision", &[]).try_to_relaxed().unwrap_or(-1)
        }
        #[cfg(not(feature = "weapon"))]
        drops.call("revision", &[]).try_to_relaxed().unwrap_or(-1)
    };
    let moves = keyed && drops.has_method("contents_revision") && drops.has_method("positions_of");
    static BODIES: Stock = Stock::new("gs_weapon_drops_bodies.gd", &["contents_revision"]);
    let contents = if !moves {
        -1
    } else if BODIES.extends(&drops) && BODIES.own(&drops) == 0 {
        integer(&drops, "_contents_revision")
    } else {
        drops
            .call("contents_revision", &[])
            .try_to_relaxed()
            .unwrap_or(-1)
    };
    let packed = packer.get("packed");
    if keyed
        && !packed.is_nil()
        && drops_id == integer(packer, "_drops_id")
        && cat_id == integer(packer, "_catalogue_id")
        && definitions_hold(packer, &mut catalogue)
    {
        if revision == integer(packer, "_rev") {
            return Some(packed);
        }
        if moves && contents == integer(packer, "_contents") {
            let last = packed.try_to::<VarArray>().ok()?;
            let ids = last.at(0).try_to::<PackedInt64Array>().ok()?;
            #[cfg(feature = "weapon")]
            let at = if let Some(clock) = clock {
                clock.bind().positions_of(ids.clone())
            } else {
                drops
                    .call("positions_of", &[ids.to_variant()])
                    .try_to()
                    .ok()?
            };
            #[cfg(not(feature = "weapon"))]
            let at = drops
                .call("positions_of", &[ids.to_variant()])
                .try_to::<PackedVector3Array>()
                .ok()?;
            if at.len() == ids.len() {
                let flip = 1 - integer(packer, "_flip_at");
                let mut next = packer
                    .get("_flip")
                    .try_to::<VarArray>()
                    .ok()?
                    .at(flip as usize)
                    .try_to::<VarArray>()
                    .ok()?;
                next.set(0, &ids.to_variant());
                next.set(1, &at.to_variant());
                next.set(2, &last.at(2));
                packer.set("_flip_at", &flip.to_variant());
                packer.set("packed", &next.to_variant());
                packer.set("_rev", &revision.to_variant());
                let moves_now = (integer(packer, "moves") + 1).to_variant();
                packer.set("moves", &moves_now);
                return Some(next.to_variant());
            }
        }
    }
    let mut rated = world
        .get("_rated")
        .try_to::<Dictionary<Obj, f64>>()
        .unwrap_or_default();
    let mut defs = packer
        .get("defs")
        .try_to::<Dictionary<StringName, Obj>>()
        .ok()?;
    let mut revs = packer
        .get("revs")
        .try_to::<Dictionary<StringName, Variant>>()
        .ok()?;
    let mut rows = packer
        .get("rows")
        .try_to::<Dictionary<StringName, PackedFloat64Array>>()
        .ok()?;
    defs.clear();
    revs.clear();
    rows.clear();
    let read = Callable::from_fn("weapon_row", move |args: &[&Variant]| {
        let name = StringName::from(&args[0].stringify());
        let Some(mut def) = definition(&mut catalogue, &name) else {
            return PackedFloat64Array::new();
        };
        defs.set(&name, &def);
        revs.set(&name, &def.get("revision"));
        let result = row(&mut def, &mut rated, &rater);
        rows.set(&name, &result);
        result
    });
    static DROPS: Stock = Stock::new("gs_weapon_drops.gd", &["snapshot"]);
    #[cfg(feature = "weapon")]
    let snapshot = if DROPS.extends(&drops) && DROPS.own(&drops) == 0 {
        crate::weapon_ticks::mirror::snapshot(&mut drops).upcast_any_array()
    } else {
        drops.call("snapshot", &[]).try_to().ok()?
    };
    #[cfg(not(feature = "weapon"))]
    let snapshot = drops.call("snapshot", &[]).try_to().ok()?;
    let fresh = crate::bot_drops::GSSimBotDrops::pack(snapshot, read);
    let value = if fresh.len() == 3 {
        fresh.to_variant()
    } else {
        Variant::nil()
    };
    let full_packs = (integer(packer, "full_packs") + 1).to_variant();
    packer.set("full_packs", &full_packs);
    packer.set(
        "packed",
        &if keyed { value.clone() } else { Variant::nil() },
    );
    packer.set(
        "_drops_id",
        &(if keyed { drops_id } else { 0 }).to_variant(),
    );
    packer.set(
        "_catalogue_id",
        &(if keyed { cat_id } else { 0 }).to_variant(),
    );
    packer.set("_rev", &revision.to_variant());
    packer.set("_contents", &contents.to_variant());
    Some(value)
}
