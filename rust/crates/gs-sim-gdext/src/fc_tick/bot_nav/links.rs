//! Fatal Contact's edge pass, one slice or stage per process frame.
use super::{GSSimFcBotNav, Probe};
use crate::{
    game_frame::obj,
    gs_bot::{join, spread},
    stock::Stock,
};
use godot::{classes::Engine, prelude::*};
type Obj = Gd<Object>;
fn set(o: &mut Obj, name: &str, value: impl ToGodot) {
    o.set(name, &value.to_variant());
}
fn i(o: &Obj, name: &str) -> i64 {
    o.get(name).try_to().unwrap_or_default()
}
fn flag(o: &Obj, name: &str) -> bool {
    o.get(name).booleanize()
}
fn deadline(world: &Obj, start: i64) -> i64 {
    let slice = obj(world, "_join_config").map_or(6000, |s| i(&s, "join_slice_usec"));
    if slice > 0 { start + slice } else { 0 }
}

impl GSSimFcBotNav {
    pub(super) fn links(&self, mut world: Obj, mut nav: Obj) -> Option<Obj> {
        let frame = Engine::singleton().get_process_frames() as i64;
        let mut stage = i(&world, "_link_stage");
        let mut probe = self.probe.at(&world);
        if stage == 0 {
            if flag(&world, "join_edges") {
                if !flag(&world, "_joining") {
                    set(&mut world, "_joining", true);
                    let edges = world.call("_make_edges", &[nav.to_variant()]);
                    world.set("_edges", &edges);
                }
                if i(&world, "_join_frame") == frame {
                    return None;
                }
                set(&mut world, "_join_frame", frame);
                let start = Probe::now();
                let mut edges = obj(&world, "_edges")?;
                let done = join::step(&mut edges, &mut nav, deadline(&world, start));
                if let Some(probe) = probe.as_mut() {
                    probe.add("bot_nav_join", start);
                }
                set(&mut world, "_joining", !done);
                if !done {
                    return None;
                }
            } else {
                world.set("_edges", &Variant::nil());
            }
            stage = 1;
            set(&mut world, "_link_stage", stage);
        }
        if i(&world, "_join_frame") == frame {
            return None;
        }
        set(&mut world, "_join_frame", frame);
        let start = Probe::now();
        let (section, done) = match stage {
            1 => {
                world.set("_ladders", &Variant::nil());
                set(&mut world, "ladder_fn", Callable::invalid());
                if flag(&world, "join_edges") {
                    ledges(&mut world, &mut nav);
                }
                ("bot_nav_ledges", false)
            }
            2 => {
                if flag(&world, "_link_busy") && !join::settled(&mut nav) {
                    if let Some(probe) = probe.as_mut() {
                        probe.add("bot_nav_ledges", start);
                    }
                    return None;
                }
                set(&mut world, "_link_busy", false);
                set(&mut world, "extra_waypoints", spread::roam(&nav));
                ("bot_nav_roam", false)
            }
            _ => ("bot_nav_ladders", ladders(&mut world, &mut nav, start)),
        };
        if let Some(probe) = probe.as_mut() {
            probe.add(section, start);
        }
        if !done {
            if stage < 3 {
                set(&mut world, "_link_stage", stage + 1);
            }
            return None;
        }
        set(&mut world, "_surf_looked", true);
        let start = Probe::now();
        let result = world.call("_load_surf", &[nav.to_variant()]);
        if let Some(probe) = probe.as_mut() {
            probe.add("bot_surf_load", start);
        }
        result.try_to().ok()
    }
}

fn ledges(world: &mut Obj, nav: &mut Obj) {
    let Some(map) = obj(world, "game").and_then(|game| obj(&game, "map")) else {
        return;
    };
    let tags = map
        .get("spawn_tags")
        .try_to::<PackedStringArray>()
        .unwrap_or_default();
    let count = map
        .get("spawns")
        .try_to::<godot::builtin::AnyArray>()
        .map_or(0, |spawns| spawns.len());
    static MAP: Stock = Stock::new("fc_map_imported.gd", &["spawn_tag"]);
    if !((0..count).any(|index| {
        if MAP.own(&map) != 0 {
            return !map
                .clone()
                .call("spawn_tag", &[(index as i64).to_variant()])
                .stringify()
                .is_empty();
        }
        tags.get(index).is_some_and(|tag| !tag.is_empty())
    })) {
        return;
    }
    set(nav, "_batching", true);
    let rides = nav
        .get("_rides")
        .try_to::<Array<VarDictionary>>()
        .unwrap_or_default();
    let count = rides.len();
    for index in 0..count {
        let ride = rides.at(index);
        let id = ride
            .get_or_nil("id")
            .try_to_relaxed::<i64>()
            .unwrap_or_default();
        let from = ride
            .get_or_nil("from")
            .try_to::<Vector3>()
            .unwrap_or_default();
        let to = ride
            .get_or_nil("to")
            .try_to::<Vector3>()
            .unwrap_or_default();
        if id < 5_000_000 && (1.0..=2.2).contains(&(f64::from(from.y) - f64::from(to.y))) {
            join::add_ride(nav, to, from, 5_000_000 + id, 3.);
        }
    }
    join::release(nav, true);
    set(world, "_link_busy", true);
}

fn ladders(world: &mut Obj, nav: &mut Obj, start: i64) -> bool {
    let mut links = if let Some(links) = obj(world, "_ladder_join") {
        links
    } else {
        let Some(mechanics) = obj(world, "game")
            .and_then(|game| obj(&game, "map"))
            .and_then(|map| obj(&map, "mechanics"))
        else {
            return true;
        };
        let boxes = mechanics
            .get("ladders")
            .try_to::<Array<Aabb>>()
            .unwrap_or_default();
        if boxes.is_empty() {
            return true;
        }
        let Some(mut class) = obj(world, "_link_type") else {
            return true;
        };
        let Ok(mut links) = class.call("new", &[]).try_to::<Obj>() else {
            return true;
        };
        set(&mut links, "drops", false);
        let mut rows = Array::<VarDictionary>::new();
        for bounds in boxes.iter_shared() {
            rows.push(&vdict! {"box" => bounds});
        }
        set(&mut links, "ladders", rows);
        set(world, "_ladder_join", links.clone());
        set(world, "_link_busy", true);
        links
    };
    if !join::step(&mut links, nav, deadline(world, start)) {
        return false;
    }
    let joined = crate::any_dict::element(&links.get("joined"));
    if joined
        .get_or_nil("ladders")
        .try_to_relaxed::<i64>()
        .unwrap_or_default()
        > 0
    {
        set(world, "_ladders", links.clone());
        set(
            world,
            "ladder_fn",
            Callable::from_object_method(&links, "ladder_of"),
        );
    }
    world.set("_ladder_join", &Variant::nil());
    set(world, "_link_busy", false);
    true
}
