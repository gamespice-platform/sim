//! `gs_bot_links.gd` as a walker asks it: the nearest button, trigger or teleport it can reach on foot, and the
//! teleports a button has opened since. Reading a map's entities stays in the script, once a map.

use super::{join, navigation};
use crate::any_dict::element;
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;

const TELEPORT_ID: i64 = 1_000_000;
/// Metres a button may be used from, and a shot button shot from.
const USE_REACH: f32 = 1.6;
const SHOOT_REACH: f32 = 3.0;
/// How far from the point asked for a path may end and still have reached it.
const ARRIVES: f32 = 1.0;

static VOLUME: Stock = Stock::new("gs_map_volume_node.gd", &["active"]);

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimBotLinks {}

#[godot_api]
impl GSSimBotLinks {
    #[func]
    fn next_gadget(
        links: Obj,
        nav: Obj,
        feet: Vector3,
        done: VarDictionary,
        any: bool,
        within: f64,
    ) -> VarDictionary {
        next_gadget(&links, &nav, feet, &done, any, within)
    }

    #[func]
    fn next_teleport(links: Obj, nav: Obj, feet: Vector3, taken: VarDictionary) -> VarDictionary {
        next_teleport(&links, &nav, feet, &taken)
    }

    #[func]
    fn at_gadget(gadget: VarDictionary, feet: Vector3, radius: f64, height: f64) -> bool {
        at_gadget(&gadget, feet, radius as f32, height as f32)
    }

    #[func]
    fn refresh(mut links: Obj, mut nav: Obj, destinations: Variant) -> i64 {
        refresh(&mut links, &mut nav, &destinations)
    }
}

fn rows(of: &Obj, name: &str) -> Array<VarDictionary> {
    of.get(name).try_to().unwrap_or_default()
}

fn room(row: &VarDictionary) -> Aabb {
    row.get_or_nil("box").try_to().unwrap_or_default()
}

fn node_of(row: &VarDictionary) -> Option<Obj> {
    row.get_or_nil("node").try_to().ok()
}

fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}

/// `GSMapVolumeNode.active`; any other node is asked, and one that cannot say is not.
fn active(node: &Obj) -> bool {
    if VOLUME.extends(node) && VOLUME.own(node) == 0 {
        return match node.get("entity").try_to::<Obj>() {
            Ok(entity) => flag(&entity, "alive") && flag(&entity, "enabled"),
            Err(_) => node
                .get("volume")
                .try_to::<Obj>()
                .is_ok_and(|volume| !flag(&volume, "disabled")),
        };
    }
    node.has_method("active") && node.clone().call("active", &[]).booleanize()
}

/// Whether a gadget can fire now: a trigger volume that is enabled, a button that is neither locked nor gone.
fn available(gadget: &VarDictionary) -> bool {
    let Some(node) = node_of(gadget) else {
        return true;
    };
    if gadget.get_or_nil("kind").stringify() == "walk" {
        return active(&node);
    }
    !flag(&node, "locked") && flag(&node, "alive")
}

/// Whether a body at `feet` is where a gadget fires: inside a trigger's volume, or within reach of a button.
fn at_gadget(gadget: &VarDictionary, feet: Vector3, radius: f32, height: f32) -> bool {
    let bounds = room(gadget);
    let chest = feet + Vector3::new(0.0, 0.9, 0.0);
    match gadget.get_or_nil("kind").stringify().to_string().as_str() {
        "shoot" => bounds.grow(SHOOT_REACH).contains_point(chest),
        "use" => bounds.grow(USE_REACH).contains_point(chest),
        _ => bounds.grow(0.1).intersects(Aabb::new(
            feet - Vector3::new(radius, 0.0, radius),
            Vector3::new(radius * 2.0, height, radius * 2.0),
        )),
    }
}

/// The mesh point a body stands on to fire a gadget, if the mesh gets there.
fn stand(nav: &Obj, gadget: &VarDictionary) -> Option<Vector3> {
    let bounds = room(gadget);
    if gadget.get_or_nil("kind").stringify() == "walk" {
        return Some(join::entry(nav, bounds, 0.0)).filter(|at| at.is_finite());
    }
    let near = navigation::closest(nav, bounds.position + bounds.size * 0.5);
    at_gadget(gadget, near, 0.35, 1.8).then_some(near)
}

/// The metres walked from `feet` to `at`; none when the path ends short. `None` too for an empty path unless `beside`
/// lets a body already there do without one.
fn walk(nav: &Obj, feet: Vector3, at: Vector3, beside: bool) -> Option<f64> {
    let path = navigation::path(nav, feet, at);
    let path = path.as_slice();
    if beside && path.len() < 2 && feet.distance_to(at) > ARRIVES {
        return None;
    }
    match path.last() {
        Some(end) if end.distance_to(at) > ARRIVES => return None,
        None if !beside => return None,
        _ => {}
    }
    Some(
        path.windows(2)
            .map(|leg| f64::from(leg[0].distance_to(leg[1])))
            .sum(),
    )
}

/// The nearest gadget not in `done` whose teleport is still disabled (`any`: every gadget), within `within` metres of
/// walking: its row with `at` (the mesh point) and `metres`, or an empty one.
pub(crate) fn next_gadget(
    links: &Obj,
    nav: &Obj,
    feet: Vector3,
    done: &VarDictionary,
    any: bool,
    within: f64,
) -> VarDictionary {
    let shut: Vec<i32> = rows(links, "later")
        .iter_shared()
        .filter_map(|l| l.get_or_nil("entity").try_to::<i64>().ok())
        .map(|entity| entity as i32)
        .collect();
    let mut best: Option<(VarDictionary, Vector3)> = None;
    let mut best_metres = within;
    for gadget in rows(links, "gadgets").iter_shared() {
        let wanted = || {
            gadget
                .get_or_nil("feeds")
                .try_to::<PackedInt32Array>()
                .is_ok_and(|feeds| feeds.as_slice().iter().any(|e| shut.contains(e)))
        };
        if done.contains_key(&gadget.get_or_nil("index"))
            || !(any || wanted())
            || !available(&gadget)
        {
            continue;
        }
        let Some(at) = stand(nav, &gadget) else {
            continue;
        };
        if let Some(metres) = walk(nav, feet, at, true).filter(|m| *m < best_metres) {
            best_metres = metres;
            best = Some((gadget, at));
        }
    }
    let Some((gadget, at)) = best else {
        return VarDictionary::new();
    };
    let mut row = gadget.duplicate_shallow();
    row.set("at", at);
    row.set("metres", best_metres);
    row
}

/// The nearest joined teleport not in `taken` that a body at `feet` can walk to, shaped like a gadget; or an empty row.
pub(crate) fn next_teleport(
    links: &Obj,
    nav: &Obj,
    feet: Vector3,
    taken: &VarDictionary,
) -> VarDictionary {
    let attached = element(&links.get("_attached"));
    let mut best = VarDictionary::new();
    let mut best_metres = f64::INFINITY;
    for (i, teleport) in rows(links, "teleports").iter_shared().enumerate() {
        let i = i as i64;
        if taken.contains_key(TELEPORT_ID + i) || !attached.contains_key(i) {
            continue;
        }
        let Ok(at) = teleport.get_or_nil("from").try_to::<Vector3>() else {
            continue;
        };
        if let Some(metres) = walk(nav, feet, at, false).filter(|m| *m < best_metres) {
            best_metres = metres;
            best = vdict! {
                "index" => TELEPORT_ID + i, "kind" => "teleport", "box" => room(&teleport), "at" => at, "metres" => metres,
            };
        }
    }
    best
}

/// Takes in the teleports a button has enabled since the map was read, and joins them. Returns how many are new.
pub(crate) fn refresh(links: &mut Obj, nav: &mut Obj, destinations: &Variant) -> i64 {
    let mut later = rows(links, "later");
    let mut fresh = 0;
    let mut at = 0;
    while at < later.len() {
        let Some(node) = node_of(&later.at(at)).filter(active) else {
            at += 1;
            continue;
        };
        let _ = later.remove(at);
        let before = rows(links, "teleports").len();
        links.call("_add_teleport", &[node.to_variant(), destinations.clone()]);
        fresh += (rows(links, "teleports").len() - before) as i64;
    }
    if fresh > 0 {
        while !join::step(links, nav, 0) {}
    }
    fresh
}
