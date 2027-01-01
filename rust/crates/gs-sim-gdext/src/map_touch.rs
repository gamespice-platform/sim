//! What a tick of a map's volume does for the bodies in it (gs-map's `GSMapVolumeNode`): whether it is on, the way into
//! the frame of what carries it, whom its spawnflags and its filter admit, and who came in, left and stays. The script
//! runs for an entry, an exit and an output that fires. `GSSimMapFilter` is the filter entities' answer (`GSMapFilter`).

use std::collections::HashSet;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_math::Xform;

use crate::map_movers::{Carrier, Now, transform, v3, vector};
use crate::stock::Stock;

static ENTITY: Stock = Stock::new("gs_map_entity.gd", &["body_inside"]);
static TRIGGER: Stock = Stock::new("gs_map_trigger.gd", &["body_inside", "_activate"]);
static PUSH: Stock = Stock::new("gs_map_push.gd", &["velocity"]);
static FILTER: Stock = Stock::new("gs_map_filter.gd", &["passes", "team_based"]);
const PASSES: u32 = 1;
const TEAM_BASED: u32 = 2;

/// The kinds a spawnflag and a filter pick the bodies of; every other volume admits all.
const TRIGGER_KINDS: [&str; 7] = [
    "multiple",
    "once",
    "teleport",
    "push",
    "hurt",
    "gravity",
    "soundscape",
];
/// How deep a filter_multi asks other filters, and how many it names.
const MAX_DEPTH: i64 = 4;
const SUB_FILTERS: usize = 20;

pub(crate) fn flag(o: &Gd<Object>, name: &str) -> bool {
    o.get(name).try_to_relaxed().unwrap_or(false)
}

pub(crate) fn text(o: &Gd<Object>, name: &str) -> GString {
    o.get(name).try_to_relaxed().unwrap_or_default()
}

fn whole(v: &Variant) -> i64 {
    v.try_to::<i64>()
        .or_else(|_| v.try_to::<f64>().map(|f| f as i64))
        .unwrap_or_else(|_| v.stringify().to_int())
}

fn entry(info: &AnyDictionary, key: &str) -> Option<Variant> {
    info.get(&key.to_variant())
}

/// `str(o.<table>.get(key, ""))`.
fn entry_text(o: &Gd<Object>, table: &str, key: &str) -> Option<GString> {
    let table = o.get(table).try_to::<AnyDictionary>().ok()?;
    entry(&table, key).map(|v| v.stringify())
}

/// `GSMapEntity.key(name)`: a key of the map's entity, "" without one.
pub(crate) fn key(entity: &Gd<Object>, name: &str) -> GString {
    entry_text(entity, "keys", name).unwrap_or_default()
}

/// `GSMapIO.find(name)[0]`: the first living entity of that name, else of that class.
fn movers_above(io: &mut Gd<Object>, parent: &GString) -> Variant {
    let mut seen = HashSet::new();
    let mut chain = VarArray::new();
    let mut name = parent.to_string().trim().to_owned();
    while let Some(first) = name.split(',').find(|s| !s.is_empty()) {
        if !seen.insert(first.to_lowercase()) {
            break;
        }
        let Some(node) = find_first(io, &GString::from(first)) else {
            break;
        };
        if !node.get("motion_rev").is_nil() {
            chain.push(&node.to_variant());
        }
        name = node.get("parentname").to_string();
    }
    chain.to_variant()
}

fn find_first(io: &mut Gd<Object>, name: &GString) -> Option<Gd<Object>> {
    let plain = name.to_string().to_lowercase();
    if plain.starts_with('!') || plain.contains('*') {
        let found = crate::map_queue::resolve(io, name.clone(), Variant::nil(), Variant::nil());
        return found.get(0)?.try_to().ok();
    }
    let living = |e: Variant| {
        e.try_to::<Gd<Object>>()
            .ok()
            .filter(|entity| flag(entity, "alive"))
    };
    let named = io
        .get("_by_name")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|names| entry(&names, &plain))
        .and_then(|list| list.try_to::<AnyArray>().ok())
        .and_then(|list| list.iter_shared().find_map(living));
    if named.is_some() {
        return named;
    }
    let all = io.get("entities").try_to::<AnyArray>().ok()?;
    all.iter_shared()
        .filter_map(living)
        .find(|e| text(e, "classname").to_string().to_lowercase() == plain)
}

/// Admits everyone and counts it: the host's info does not say, or the class is none this knows.
fn admit_unknown(io: &Gd<Object>, class: &str) -> bool {
    let counts = io.get("unhandled");
    if let Ok(held) = counts.try_to::<AnyDictionary>() {
        let name = format!("filter|{class}").to_variant();
        let seen = held.get(&name).map_or(0, |n| whole(&n));
        counts.call("set", &[name, (seen + 1).to_variant()]);
    }
    true
}

/// The Negated key: a number (1 flips) or the choice's text ("Disallow entities that match criteria" flips).
fn negated(filter: &Gd<Object>) -> bool {
    let said = key(filter, "negated").to_string();
    let said = GString::from(said.trim_matches(|c| c <= ' '));
    if said.is_valid_float() {
        return said.to_float() != 0.0;
    }
    said.to_string().to_lowercase().starts_with("disallow")
}

/// The filters a filter_multi names that are in the map.
fn named_filters(filter: &Gd<Object>, io: &Gd<Object>) -> impl Iterator<Item = Gd<Object>> + use<> {
    let (filter, mut io) = (filter.clone(), io.clone());
    (1..=SUB_FILTERS).filter_map(move |i| {
        let name = key(&filter, &format!("filter{i:02}"));
        if name.is_empty() {
            return None;
        }
        find_first(&mut io, &name)
    })
}

pub(crate) fn stock_passes(
    filter: &Gd<Object>,
    io: &Gd<Object>,
    info: &AnyDictionary,
    depth: i64,
) -> bool {
    let class = text(filter, "classname").to_string().to_lowercase();
    let wild = |of: &str, pattern: &str| {
        let said = entry(info, of).map_or_else(GString::new, |v| v.stringify());
        said.matchn_glob(&key(filter, pattern))
    };
    let same =
        |of: &str, number: &str| entry(info, of).map(|v| whole(&v) == key(filter, number).to_int());
    let matched = match class.as_str() {
        "filter_activator_name" => Some(wild("name", "filtername")),
        "filter_activator_class" => Some(wild("class", "filterclass")),
        "filter_activator_team" => same("team", "filterteam"),
        "filter_activator_tfteam" => same("team", "teamnum"),
        "filter_damage_type" => same("damage_type", "damagetype"),
        "filter_multi" => {
            let any = key(filter, "filtertype").to_string() == "1";
            // Any of them, or all: the first answer that is not the default settles it.
            let settled = depth < MAX_DEPTH
                && named_filters(filter, io)
                    .any(|mut sub| entity_passes(io, &mut sub, info, depth + 1) == any);
            Some(settled == any)
        }
        _ => None,
    };
    match matched {
        Some(matched) => matched != negated(filter),
        None => admit_unknown(io, &class),
    }
}

/// Any filter entity against a body: a filter answers, another class admits everyone and is counted.
fn entity_passes(
    io: &Gd<Object>,
    filter: &mut Gd<Object>,
    info: &AnyDictionary,
    depth: i64,
) -> bool {
    if !FILTER.extends(filter) {
        let class = text(filter, "classname").to_string().to_lowercase();
        return admit_unknown(io, &class);
    }
    if FILTER.own(filter) & PASSES != 0 {
        let args = [io.to_variant(), info.to_variant(), depth.to_variant()];
        return filter.call("passes", &args).booleanize();
    }
    stock_passes(filter, io, info, depth)
}

fn stock_team_based(filter: &Gd<Object>, io: &Gd<Object>, depth: i64) -> bool {
    let class = text(filter, "classname").to_string().to_lowercase();
    match class.as_str() {
        "filter_activator_team" | "filter_activator_tfteam" => true,
        "filter_multi" => {
            depth < MAX_DEPTH
                && named_filters(filter, io).any(|mut sub| team_based(&mut sub, io, depth + 1))
        }
        _ => false,
    }
}

/// Whether a filter's answer depends on the body's team.
fn team_based(filter: &mut Gd<Object>, io: &Gd<Object>, depth: i64) -> bool {
    if !FILTER.extends(filter) {
        return false;
    }
    if FILTER.own(filter) & TEAM_BASED != 0 {
        let args = [io.to_variant(), depth.to_variant()];
        return filter.call("team_based", &args).booleanize();
    }
    stock_team_based(filter, io, depth)
}

/// What an entity does each tick for a body that stays.
#[derive(Clone, Copy, PartialEq)]
enum Stays {
    Nothing,
    /// A trigger: it fires when its wait is over.
    Fires,
    /// A class with a rule of its own.
    Asks,
}

/// Where a volume is carried to: the way out of its brushes' frame, and the way in.
pub(crate) struct Carried {
    frame: Xform,
    pub(crate) inv: Transform3D,
}

/// A volume's rules, beside its brushes.
pub(crate) struct Rules {
    volume: Option<Gd<Object>>,
    entity: Option<Gd<Object>>,
    kind: String,
    stays: Stays,
    /// The parent its chain was found for, the movers it hangs from (nearest first), the way back from their pose when
    /// it was attached, and whether the node's `_inv` is not the identity.
    parent: GString,
    chain: Vec<Carrier>,
    detach: Xform,
    turned: bool,
}

fn carriers(chain: &Variant) -> Vec<Carrier> {
    let chain = chain.try_to::<AnyArray>().ok();
    chain
        .iter()
        .flat_map(|c| c.iter_shared())
        .filter_map(|m| m.try_to::<Gd<Object>>().ok())
        .map(Carrier::new)
        .collect()
}

/// The movers' motion since the map was built, composed nearest first.
fn pose(chain: &mut [Carrier], now: &Now) -> Xform {
    let mut t = Xform::IDENTITY;
    for m in chain {
        if let Some(moved) = m.pose(now) {
            t = moved.mul(&t);
        }
    }
    t
}

impl Rules {
    pub(crate) fn read(node: &Gd<Object>) -> Self {
        let volume = node.get("volume").try_to::<Gd<Object>>().ok();
        let entity = node.get("entity").try_to::<Gd<Object>>().ok();
        let stays = match &entity {
            None => Stays::Nothing,
            Some(e) if TRIGGER.extends(e) && TRIGGER.own(e) == 0 => Stays::Fires,
            Some(e) if ENTITY.own(e) == 0 => Stays::Nothing,
            Some(_) => Stays::Asks,
        };
        let attach: Option<Transform3D> = node.get("_attach").try_to().ok();
        Self {
            kind: volume
                .as_ref()
                .map_or_else(String::new, |v| text(v, "kind").to_string()),
            stays,
            parent: text(node, "_parent_of"),
            chain: carriers(&node.get("_chain")),
            detach: attach.map_or(Xform::IDENTITY, |t| {
                crate::map_movers::xform(t).affine_inverse()
            }),
            turned: true,
            volume,
            entity,
        }
    }

    /// Whether the volume does anything now: its entity is alive and enabled.
    pub(crate) fn active(&self) -> bool {
        match (&self.entity, &self.volume) {
            (Some(e), _) => flag(e, "alive") && flag(e, "enabled"),
            (None, Some(v)) => !flag(v, "disabled"),
            (None, None) => false,
        }
    }

    fn parent_now(&self) -> GString {
        match (&self.entity, &self.volume) {
            (Some(e), _) => text(e, "parentname"),
            (None, Some(v)) => entry_text(v, "record", "parentname").unwrap_or_default(),
            (None, None) => GString::new(),
        }
    }

    /// Whether its parent is not the one its chain was found for.
    pub(crate) fn moved_house(&self) -> bool {
        self.entity.is_some() && self.parent_now() != self.parent
    }

    /// A volume parented to a door, lift, train or spinner goes where it goes: the brushes stay in their own frame and
    /// each body is looked at from it. The movers above it are found again when the parent changes. `None` when nothing
    /// carries it.
    pub(crate) fn follow(&mut self, node: &mut Gd<Object>, now: &Now) -> Option<Carried> {
        let parent = self.parent_now();
        if parent != self.parent {
            let above = movers_above(&mut now.runtime(), &parent);
            self.chain = carriers(&above);
            node.set("_parent_of", &parent.to_variant());
            let chain = node.get("_chain");
            chain.call("clear", &[]);
            if let Ok(movers) = above.try_to::<AnyArray>() {
                for mover in movers.iter_shared() {
                    chain.call("append", &[mover]);
                }
            }
            let read = |o: &Option<Gd<Object>>| {
                o.as_ref()
                    .and_then(|o| entry_text(o, "record", "parentname"))
            };
            let original = read(&self.volume)
                .or_else(|| read(&self.entity))
                .unwrap_or_default();
            let lower = |s: &GString| s.to_string().to_lowercase();
            // SetParent: the volume keeps where it is now and moves from here.
            let attach = if lower(&parent) == lower(&original) {
                Xform::IDENTITY
            } else {
                pose(&mut self.chain, now)
            };
            node.set("_attach", &transform(&attach).to_variant());
            self.detach = attach.affine_inverse();
            self.parent = parent;
        }
        if self.chain.is_empty() {
            if self.turned {
                self.turned = false;
                node.set("_inv", &Transform3D::IDENTITY.to_variant());
            }
            return None;
        }
        let frame = pose(&mut self.chain, now).mul(&self.detach);
        let inv = transform(&frame.affine_inverse());
        self.turned = true;
        node.set("_inv", &inv.to_variant());
        Some(Carried { frame, inv })
    }

    /// The bodies of `who` its spawnflags and its filter let count, in order.
    fn admitted<'a>(
        &self,
        io: &mut Gd<Object>,
        list: &'a [AnyDictionary],
        who: &[i32],
    ) -> Vec<&'a AnyDictionary> {
        let mut admitted: Vec<_> = who.iter().map(|&i| &list[i as usize]).collect();
        let Some(volume) = &self.volume else {
            return admitted;
        };
        if admitted.is_empty() || !TRIGGER_KINDS.contains(&self.kind.as_str()) {
            return admitted;
        }
        let flags = whole(&volume.get("spawnflags")) & 15;
        if flags != 0 {
            admitted.retain(|info| {
                let kind = entry(info, "kind").map(|k| k.stringify().to_string());
                flags
                    & match kind.as_deref() {
                        Some("npc") => 2,
                        Some("pushable") => 4,
                        Some("physics") => 8,
                        _ => 1,
                    }
                    != 0
            });
        }
        let name = text(volume, "filter");
        if admitted.is_empty() || name.is_empty() {
            return admitted;
        }
        let Some(mut filter) = find_first(io, &name) else {
            return admitted;
        };
        // A body with no team (free for all) is never hurt by a volume that answers by team: nobody is killed in a
        // spawn that only one team may hurt.
        if self.kind == "hurt"
            && admitted.iter().any(|info| entry(info, "team").is_none())
            && team_based(&mut filter, io, 0)
        {
            admitted.retain(|info| entry(info, "team").is_some());
        }
        admitted.retain(|info| entity_passes(io, &mut filter, info, 0));
        admitted
    }

    /// One tick for the bodies `who` that touch a brush: the node's `inside` follows them, its `_enter` and `_leave`
    /// run for who came and went, and who stays fires the trigger and is pushed. Whether anybody is inside after.
    pub(crate) fn step(
        &self,
        node: &mut Gd<Object>,
        io: &mut Gd<Object>,
        list: &[AnyDictionary],
        who: &[i32],
        carried: Option<&Carried>,
    ) -> bool {
        let Ok(mut inside) = node.get("inside").try_to::<VarDictionary>() else {
            return false;
        };
        let id_key = "id".to_variant();
        let mut now_in = VarDictionary::new();
        if self.active() {
            for info in self.admitted(io, list, who) {
                now_in.set(&info.get(&id_key).unwrap_or_default(), &info.to_variant());
            }
        } else if self.entity.as_ref().is_some_and(|e| !flag(e, "alive")) {
            // Switched off, those inside leave; killed, nobody is told.
            inside.clear();
        }
        if now_in.is_empty() && inside.is_empty() {
            return false;
        }
        let io_arg = io.to_variant();
        let here: Vec<(Variant, Variant)> = now_in.iter_shared().collect();
        for (id, info) in &here {
            if !inside.contains_key(id) {
                inside.set(id, info);
                crate::map_triggers::volume_edge(io, node, info, true);
            }
        }
        if inside.len() > here.len() || here.iter().any(|(id, _)| !inside.contains_key(id)) {
            for id in inside.keys_array().iter_shared() {
                if now_in.contains_key(&id) {
                    continue;
                }
                if let Some(gone) = inside.remove(&id) {
                    crate::map_triggers::volume_edge(io, node, &gone, false);
                }
            }
        }
        for (id, info) in &here {
            // An output the entry fired may have disabled the volume.
            if inside.contains_key(id) {
                inside.set(id, info);
                self.stay(io, &io_arg, info, carried);
            }
        }
        !inside.is_empty()
    }

    fn stay(
        &self,
        io: &mut Gd<Object>,
        io_arg: &Variant,
        info: &Variant,
        carried: Option<&Carried>,
    ) {
        let body = || {
            info.try_to::<AnyDictionary>()
                .ok()
                .and_then(|info| entry(&info, "body"))
                .unwrap_or_default()
        };
        if let Some(mut entity) = self.entity.clone() {
            match self.stays {
                Stays::Nothing => {}
                Stays::Fires => {
                    let waits = whole(&io.get("now")) < whole(&entity.get("_blocked_until"));
                    if !waits && self.active() {
                        crate::map_triggers::activate(io, &mut entity, body());
                    }
                }
                Stays::Asks => {
                    entity.call("body_inside", &[io_arg.clone(), info.clone()]);
                }
            }
        }
        if self.kind != "push" {
            return;
        }
        let mut push = self.push();
        // A parent that turned the volume turned its push.
        if let Some(carried) = carried {
            push = vector(carried.frame.basis_xform(v3(push)));
        }
        if push != Vector3::ZERO {
            crate::map_entities::move_body(io, body(), push.to_variant());
        }
    }

    /// The push now: the entity's, which inputs change, else the volume's.
    fn push(&self) -> Vector3 {
        let of = |o: &Gd<Object>| {
            let way: Vector3 = o.get("direction").try_to().unwrap_or_default();
            way * o.get("speed").try_to_relaxed::<f64>().unwrap_or(0.0) as f32
        };
        match (&self.entity, &self.volume) {
            (Some(e), _) if PUSH.extends(e) => {
                if PUSH.own(e) == 0 {
                    of(e)
                } else {
                    let said = e.clone().call("velocity", &[]);
                    said.try_to().unwrap_or_default()
                }
            }
            (_, Some(v)) => of(v),
            _ => Vector3::ZERO,
        }
    }
}

/// Whether the filter that volume [param node] names lets the body [param info] in; no filter, or none found, does.
pub(crate) fn volume_passes(node: &Gd<Object>, io: &mut Gd<Object>, info: &AnyDictionary) -> bool {
    let Ok(volume) = node.get("volume").try_to::<Gd<Object>>() else {
        return true;
    };
    let name = text(&volume, "filter");
    name.is_empty()
        || find_first(io, &name).is_none_or(|mut filter| entity_passes(io, &mut filter, info, 0))
}

/// Whether the volume of `node` lets the body `info` count, by its spawnflags and its filter.
pub(crate) fn volume_admits(node: &Gd<Object>, io: &mut Gd<Object>, info: &AnyDictionary) -> bool {
    !Rules::read(node)
        .admitted(io, std::slice::from_ref(info), &[0])
        .is_empty()
}

/// The answers of a map's filter entities.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
struct GSSimMapFilter {}

#[godot_api]
impl GSSimMapFilter {
    /// Whether the body or hit [param info] passes [param filter], a GSMapFilter of the runtime [param io].
    #[func]
    fn passes(filter: Gd<Object>, io: Gd<Object>, info: AnyDictionary, depth: i64) -> bool {
        crate::calls::hit("GSSimMapFilter.passes");
        stock_passes(&filter, &io, &info, depth)
    }

    /// Whether the answer of [param filter] depends on the body's team.
    #[func]
    fn team_based(filter: Gd<Object>, io: Gd<Object>, depth: i64) -> bool {
        crate::calls::hit("GSSimMapFilter.team_based");
        stock_team_based(&filter, &io, depth)
    }
}
