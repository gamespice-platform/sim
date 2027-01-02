//! What an objective, its manager and capture the flag tell a client, and how the client takes it.
//!
//! The functions with a script method's name behind them (`body`) are what that method does; the rest first ask whether
//! a game's script has its own. The keys and their order are the ones clients already read.

use super::drive::GSSimObjectiveTick;
use super::own;
use crate::any_dict;
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;

const HOOKS: &[&str] = &[
    "to_wire",
    "_to_wire",
    "apply_wire",
    "_apply_wire",
    "progress",
    "progressing_team",
    "id",
    "kind",
    "capture_area",
    "attacking_team",
    "required",
];
const TO_WIRE: u32 = 1;
const PUT: u32 = 1 << 1;
const APPLY: u32 = 1 << 2;
const TAKE: u32 = 1 << 3;
const PROGRESS: u32 = 1 << 4;
const TEAM: u32 = 1 << 5;
const ID: u32 = 1 << 6;
const KIND: u32 = 1 << 7;
const AREA: u32 = 1 << 8;
const ATTACKING: u32 = 1 << 9;
const REQUIRED: u32 = 1 << 10;

const CAPTURE: usize = 0;
const BOMB: usize = 1;
const PAYLOAD: usize = 2;
const FLAG: usize = 3;
const RESCUE: usize = 4;
const HOLDOUT: usize = 5;

/// In the order of `own::kind`.
static KINDS: [Stock; 7] = [
    Stock::new("gs_objective_capture.gd", HOOKS),
    Stock::new("gs_objective_bomb.gd", HOOKS),
    Stock::new("gs_objective_payload.gd", HOOKS),
    Stock::new("gs_objective_flag.gd", HOOKS),
    Stock::new("gs_objective_rescue.gd", HOOKS),
    Stock::new("gs_objective_holdout.gd", HOOKS),
    Stock::new("gs_objective.gd", HOOKS),
];
static MANAGER: Stock = Stock::new("gs_objective_manager.gd", &["to_wire", "apply_wire"]);
static CTF: Stock = Stock::new(
    "gs_objective_ctf.gd",
    &["to_wire", "to_json_wire", "apply_wire"],
);
static SET: Stock = Stock::new("gs_objective_set.gd", &["objective"]);

/// `GSObjectiveFlag.State.CARRIED`.
const CARRIED: i64 = 1;
/// `GSObjectiveBomb.State`.
const PLANTING: i64 = 2;
const PLANTED: i64 = 3;
const DEFUSING: i64 = 4;

/// Each kind's own part of a row: the key on the wire, the script's field and what it is.
#[derive(Clone, Copy)]
enum Is {
    Int,
    Float,
    Bool,
    Text,
    Place,
}
type Field = (&'static str, &'static str, Is);
const CAPTURE_PART: &[Field] = &[
    ("c", "_capturing_team", Is::Int),
    ("b", "_blocked", Is::Bool),
    ("r", "_remaining", Is::Float),
    ("tt", "_total", Is::Float),
];
const BOMB_PART: &[Field] = &[
    ("s", "state", Is::Int),
    ("c", "carrier", Is::Text),
    ("at", "at", Is::Place),
    ("fu", "_fuse_left", Is::Float),
    ("ac", "_actor", Is::Text),
    ("ap", "_actor_ticks", Is::Float),
    ("at2", "_actor_total", Is::Float),
];
const PAYLOAD_PART: &[Field] = &[
    ("d", "distance", Is::Float),
    ("fd", "floor_distance", Is::Float),
    ("sl", "speed_level", Is::Int),
    ("pu", "_pushers", Is::Int),
    ("rc", "_receding", Is::Bool),
];
const FLAG_PART: &[Field] = &[
    ("s", "state", Is::Int),
    ("c", "carrier", Is::Text),
    ("at", "at", Is::Place),
    ("rl", "return_left", Is::Int),
    ("ct", "_carrier_team", Is::Int),
    ("n", "captures", Is::Int),
    ("dp", "dropper", Is::Text),
    ("pd", "pickup_delay_left", Is::Int),
];

fn part(kind: usize) -> &'static [Field] {
    match kind {
        CAPTURE => CAPTURE_PART,
        BOMB => BOMB_PART,
        PAYLOAD => PAYLOAD_PART,
        FLAG => FLAG_PART,
        _ => &[],
    }
}

/// `int(v)`.
fn int(v: &Variant) -> i64 {
    match v.get_type() {
        VariantType::STRING | VariantType::STRING_NAME => v.stringify().to_int(),
        _ => super::whole(v.clone()),
    }
}

/// `float(v)`.
fn num(v: &Variant) -> f64 {
    v.try_to::<f64>().unwrap_or_else(|_| int(v) as f64)
}

/// A position as sent (`Vector3`), or as JSON carries it (three numbers).
fn place(v: &Variant) -> Option<Vector3> {
    if let Ok(at) = v.try_to::<Vector3>() {
        return Some(at);
    }
    let row = any_dict::array(v.try_to::<AnyArray>().ok()?);
    let axis = |i: usize| row.get(i).map(|n| num(&n) as f32);
    Some(Vector3::new(axis(0)?, axis(1)?, axis(2)?))
}

fn whole(of: &Obj, name: &str) -> i64 {
    int(&of.get(name))
}

fn float(of: &Obj, name: &str) -> f64 {
    num(&of.get(name))
}

fn dict(of: &Obj, name: &str) -> VarDictionary {
    any_dict::element(&of.get(name))
}

/// The addon's kind of `objective`, and which hooks a game's script has of its own.
fn known(objective: &Obj) -> (usize, u32) {
    let kind = own::kind(objective);
    (kind, KINDS[kind].own(objective))
}

/// The team `def` gives an objective to: the first that may capture it, else the one it starts with.
fn rule_team(objective: &Obj) -> i64 {
    let Some(def) = obj(objective, "def") else {
        return 0;
    };
    def.get("capturable_by")
        .try_to::<PackedInt32Array>()
        .ok()
        .and_then(|teams| teams.get(0))
        .map_or_else(|| whole(&def, "initial_team"), i64::from)
}

fn required(objective: &mut Obj, own: u32) -> i64 {
    if own & REQUIRED != 0 {
        return int(&objective.call("required", &[]));
    }
    let Some(def) = obj(objective, "def") else {
        return 0;
    };
    let set = whole(&def, "rescue_required");
    if set > 0 {
        return set;
    }
    int(&def.get("rescue_followers").call("size", &[]))
}

fn flag_progress(objective: &mut Obj, own: u32) -> f64 {
    if whole(objective, "state") != CARRIED {
        return 0.0;
    }
    let area = if own & AREA != 0 {
        objective.call("capture_area", &[]).try_to::<Obj>().ok()
    } else {
        obj(objective, "def")
            .and_then(|def| obj(&def, "flag_capture_area").or_else(|| obj(&def, "area")))
    };
    let Some(centre) = area.and_then(|a| a.get("centre").try_to::<Vector3>().ok()) else {
        return 0.0;
    };
    let spot = |name: &str| place(&objective.get(name)).unwrap_or(Vector3::ZERO);
    let total = f64::from(spot("_home").distance_to(centre));
    if total <= 0.0 {
        return 0.0;
    }
    let left = f64::from(spot("at").distance_to(centre));
    (1.0 - left / total).clamp(0.0, 1.0)
}

fn holdout_progress(objective: &mut Obj) -> f64 {
    let ticks = obj(objective, "def").map_or(0, |def| whole(&def, "holdout_ticks"));
    if ticks <= 0 {
        return 0.0;
    }
    let (mut best, mut who) = (0.0, 0);
    for (team, left) in dict(objective, "clocks").iter_shared() {
        let done = (1.0 - num(&left) / ticks as f64).clamp(0.0, 1.0);
        if done > best {
            best = done;
            who = int(&team);
        }
    }
    objective.set("_leader", &who.to_variant());
    best
}

/// The body of `progress`.
fn progress_body(objective: &mut Obj, kind: usize, own: u32) -> f64 {
    match kind {
        CAPTURE => {
            if whole(objective, "_capturing_team") <= 0 {
                return 0.0;
            }
            let total = float(objective, "_total").max(1.0);
            (1.0 - float(objective, "_remaining") / total).clamp(0.0, 1.0)
        }
        BOMB => match whole(objective, "state") {
            PLANTING | DEFUSING => {
                let total = float(objective, "_actor_total").max(1.0);
                (float(objective, "_actor_ticks") / total).clamp(0.0, 1.0)
            }
            PLANTED => {
                let fuse = obj(objective, "def").map_or(0, |def| whole(&def, "bomb_fuse_ticks"));
                (1.0 - float(objective, "_fuse_left") / fuse.max(1) as f64).clamp(0.0, 1.0)
            }
            _ => 0.0,
        },
        PAYLOAD => (float(objective, "distance") / float(objective, "_total")).clamp(0.0, 1.0),
        FLAG => flag_progress(objective, own),
        RESCUE => {
            let need = required(objective, own);
            if need <= 0 {
                return 0.0;
            }
            (whole(objective, "_rescued") as f64 / need as f64).clamp(0.0, 1.0)
        }
        HOLDOUT => holdout_progress(objective),
        _ => 0.0,
    }
}

fn progress(objective: &mut Obj, kind: usize, own: u32) -> f64 {
    if own & PROGRESS != 0 {
        return num(&objective.call("progress", &[]));
    }
    progress_body(objective, kind, own)
}

/// The body of `progressing_team`.
fn team_body(objective: &mut Obj, kind: usize, own: u32) -> i64 {
    match kind {
        CAPTURE => whole(objective, "_capturing_team"),
        BOMB => match whole(objective, "state") {
            PLANTING if own & ATTACKING != 0 => int(&objective.call("attacking_team", &[])),
            PLANTING => rule_team(objective),
            DEFUSING => whole(objective, "_defusing_team"),
            _ => 0,
        },
        PAYLOAD => whole(objective, "_pushing_team"),
        FLAG => whole(objective, "_carrier_team"),
        RESCUE => rule_team(objective),
        HOLDOUT => {
            progress(objective, kind, own);
            whole(objective, "_leader")
        }
        _ => 0,
    }
}

/// The body of `_to_wire`: the kind's own part.
fn put_body(objective: &Obj, kind: usize, out: &mut VarDictionary) {
    for (key, field, _) in part(kind) {
        out.set(*key, &objective.get(*field));
    }
    if kind == RESCUE {
        let mut packed = VarDictionary::new();
        for (id, entry) in dict(objective, "followers").iter_shared() {
            let entry = any_dict::element(&entry);
            let of = |key: &str| entry.get(key).unwrap_or_default();
            let row = varray![int(&of("state")), &of("at"), &of("leader").stringify()];
            packed.set(&id.stringify(), &row);
        }
        out.set("fw", &packed);
        out.set("rn", whole(objective, "_rescued"));
    } else if kind == HOLDOUT {
        let mut packed = VarDictionary::new();
        for (team, left) in dict(objective, "clocks").iter_shared() {
            packed.set(&team.stringify(), int(&left));
        }
        out.set("cl", &packed);
    }
}

/// The body of `to_wire`: one objective's row.
fn row_body(objective: &mut Obj, kind: usize, own: u32) -> VarDictionary {
    let def = obj(objective, "def");
    let id = if own & ID != 0 {
        objective.call("id", &[]).stringify()
    } else {
        def.as_ref()
            .map_or_else(GString::new, |def| def.get("id").stringify())
    };
    let what = if own & KIND != 0 {
        int(&objective.call("kind", &[]))
    } else {
        def.as_ref().map_or(0, |def| whole(def, "kind"))
    };
    let mut out = VarDictionary::new();
    out.set("id", &id);
    out.set("k", what);
    out.set("p", whole(objective, "phase"));
    out.set("o", whole(objective, "owner_team"));
    out.set("f", progress(objective, kind, own));
    let team = if own & TEAM != 0 {
        int(&objective.call("progressing_team", &[]))
    } else {
        team_body(objective, kind, own)
    };
    out.set("t", team);
    out.set("l", objective.get("locked").booleanize());
    if own & PUT != 0 {
        objective.call("_to_wire", &[out.to_variant()]);
    } else {
        put_body(objective, kind, &mut out);
    }
    out
}

/// The body of `_apply_wire`. What the row does not name keeps its value.
fn take_body(objective: &mut Obj, kind: usize, row: &VarDictionary) {
    for (key, field, is) in part(kind) {
        let Some(sent) = row.get(*key) else {
            continue;
        };
        let value = match is {
            Is::Int => int(&sent).to_variant(),
            Is::Float => num(&sent).to_variant(),
            Is::Bool => sent.booleanize().to_variant(),
            Is::Text => sent.stringify().to_variant(),
            Is::Place => match place(&sent) {
                Some(at) => at.to_variant(),
                None => continue,
            },
        };
        objective.set(*field, &value);
    }
    if kind == RESCUE {
        if let Some(count) = row.get("rn") {
            objective.set("_rescued", &int(&count).to_variant());
        }
        let mut followers = dict(objective, "followers");
        for (id, sent) in any_dict::element(&row.get("fw").unwrap_or_default()).iter_shared() {
            let Ok(sent) = sent.try_to::<AnyArray>().map(any_dict::array) else {
                continue;
            };
            let at = sent.get(1).unwrap_or_default();
            let mut entry = VarDictionary::new();
            entry.set("state", int(&sent.get(0).unwrap_or_default()));
            entry.set("at", &place(&at).map_or(at, |at| at.to_variant()));
            entry.set("leader", &sent.get(2).unwrap_or_default().stringify());
            followers.set(&StringName::from(&id.stringify()), &entry);
        }
    } else if kind == HOLDOUT {
        let mut clocks = dict(objective, "clocks");
        clocks.clear();
        for (team, left) in any_dict::element(&row.get("cl").unwrap_or_default()).iter_shared() {
            clocks.set(int(&team.stringify().to_variant()), int(&left));
        }
    }
}

/// The body of `apply_wire`.
fn take_row_body(objective: &mut Obj, kind: usize, own: u32, row: &VarDictionary) {
    for (key, field) in [("p", "phase"), ("o", "owner_team")] {
        if let Some(sent) = row.get(key) {
            objective.set(field, &int(&sent).to_variant());
        }
    }
    if let Some(sent) = row.get("l") {
        objective.set("locked", &sent.booleanize().to_variant());
    }
    if own & TAKE != 0 {
        objective.call("_apply_wire", &[row.to_variant()]);
    } else {
        take_body(objective, kind, row);
    }
}

/// The body of the manager's `to_wire`.
fn manager_body(manager: &Obj) -> VarDictionary {
    let mut rows = VarArray::new();
    let set = obj(manager, "objectives");
    let all = set.and_then(|set| set.get("objectives").try_to::<AnyArray>().ok());
    for objective in all.iter().flat_map(|all| all.iter_shared()) {
        let Ok(mut objective) = objective.try_to::<Obj>() else {
            continue;
        };
        let (kind, own) = known(&objective);
        rows.push(&if own & TO_WIRE != 0 {
            objective.call("to_wire", &[])
        } else {
            row_body(&mut objective, kind, own).to_variant()
        });
    }
    let mut out = VarDictionary::new();
    out.set("t", whole(manager, "_tick"));
    out.set("o", &rows);
    out
}

/// `manager.to_wire()`.
pub(crate) fn manager_wire(manager: &mut Obj) -> VarDictionary {
    if MANAGER.own(manager) & 1 != 0 {
        return any_dict::element(&manager.call("to_wire", &[]));
    }
    manager_body(manager)
}

/// The body of the manager's `apply_wire`.
fn take_manager_body(manager: &mut Obj, wire: &VarDictionary) {
    let Some(mut set) = obj(manager, "objectives") else {
        return;
    };
    if let Some(tick) = wire.get("t") {
        manager.set("_tick", &int(&tick).to_variant());
    }
    let Some(rows) = wire
        .get("o")
        .and_then(|rows| rows.try_to::<AnyArray>().ok())
    else {
        return;
    };
    let by_id = (SET.own(&set) == 0).then(|| dict(&set, "_by_id"));
    for row in rows.iter_shared() {
        let row = any_dict::element(&row);
        let id = StringName::from(&row.get("id").map_or_else(GString::new, |id| id.stringify()));
        let found = match &by_id {
            Some(by_id) => by_id.get(&id).unwrap_or_default(),
            None => set.call("objective", &[id.to_variant()]),
        };
        let Ok(mut objective) = found.try_to::<Obj>() else {
            continue;
        };
        let (kind, own) = known(&objective);
        if own & APPLY != 0 {
            objective.call("apply_wire", &[row.to_variant()]);
        } else {
            take_row_body(&mut objective, kind, own, &row);
        }
    }
}

/// `manager.apply_wire(wire)`.
pub(crate) fn take_manager(manager: &mut Obj, wire: &VarDictionary) {
    if MANAGER.own(manager) & 2 != 0 {
        manager.call("apply_wire", &[wire.to_variant()]);
    } else {
        take_manager_body(manager, wire);
    }
}

/// The body of capture the flag's `to_wire`.
fn ctf_body(ctf: &Obj) -> VarDictionary {
    let mut scores = VarDictionary::new();
    for (team, score) in dict(ctf, "scores").iter_shared() {
        scores.set(&team.stringify(), &score);
    }
    let mut out = obj(ctf, "manager").map_or_else(VarDictionary::new, |mut m| manager_wire(&mut m));
    let mut state = VarDictionary::new();
    state.set("s", &scores);
    state.set("w", whole(ctf, "winner"));
    state.set("f", ctf.get("finished").booleanize());
    state.set("lt", whole(ctf, "live_ticks"));
    out.set("ctf", &state);
    out
}

/// `v` as JSON can carry it: every position is three numbers.
fn plain(v: &Variant) -> Variant {
    if let Ok(at) = v.try_to::<Vector3>() {
        return varray![f64::from(at.x), f64::from(at.y), f64::from(at.z)].to_variant();
    }
    if v.get_type() == VariantType::DICTIONARY {
        return plain_dict(&any_dict::element(v)).to_variant();
    }
    if v.get_type() == VariantType::ARRAY
        && let Ok(all) = v.try_to::<AnyArray>()
    {
        let all: VarArray = all.iter_shared().map(|x| plain(&x)).collect();
        return all.to_variant();
    }
    v.clone()
}

fn plain_dict(d: &VarDictionary) -> VarDictionary {
    let mut out = VarDictionary::new();
    for (key, value) in d.iter_shared() {
        out.set(&key, &plain(&value));
    }
    out
}

/// The body of `to_json_wire`.
fn ctf_json_body(ctf: &mut Obj) -> VarDictionary {
    if CTF.own(ctf) & 1 != 0 {
        return plain_dict(&any_dict::element(&ctf.call("to_wire", &[])));
    }
    plain_dict(&ctf_body(ctf))
}

/// `ctf.to_json_wire()`.
pub(crate) fn ctf_json_wire(ctf: &mut Obj) -> VarDictionary {
    if CTF.own(ctf) & 2 != 0 {
        return any_dict::element(&ctf.call("to_json_wire", &[]));
    }
    ctf_json_body(ctf)
}

/// The body of capture the flag's `apply_wire`.
fn take_ctf_body(ctf: &mut Obj, wire: &VarDictionary) {
    let Some(mut manager) = obj(ctf, "manager") else {
        return;
    };
    take_manager(&mut manager, wire);
    let state = any_dict::element(&wire.get("ctf").unwrap_or_default());
    let mut scores = dict(ctf, "scores");
    scores.clear();
    for (team, score) in any_dict::element(&state.get("s").unwrap_or_default()).iter_shared() {
        scores.set(int(&team.stringify().to_variant()), int(&score));
    }
    for (key, field) in [("w", "winner"), ("lt", "live_ticks")] {
        if let Some(sent) = state.get(key) {
            ctf.set(field, &int(&sent).to_variant());
        }
    }
    if let Some(sent) = state.get("f") {
        ctf.set("finished", &sent.booleanize().to_variant());
    }
}

/// `ctf.apply_wire(wire)`.
pub(crate) fn take_ctf(ctf: &mut Obj, wire: &VarDictionary) {
    if CTF.own(ctf) & 4 != 0 {
        ctf.call("apply_wire", &[wire.to_variant()]);
    } else {
        take_ctf_body(ctf, wire);
    }
}

/// The script methods' bodies.
#[godot_api(secondary)]
impl GSSimObjectiveTick {
    #[func]
    fn wire_progress(mut objective: Gd<Object>) -> f64 {
        let (kind, own) = known(&objective);
        progress_body(&mut objective, kind, own)
    }

    #[func]
    fn wire_team(mut objective: Gd<Object>) -> i64 {
        let (kind, own) = known(&objective);
        team_body(&mut objective, kind, own)
    }

    #[func]
    fn wire_row(mut objective: Gd<Object>) -> VarDictionary {
        let (kind, own) = known(&objective);
        row_body(&mut objective, kind, own)
    }

    #[func]
    fn wire_put(objective: Gd<Object>, out: AnyDictionary) {
        let kind = own::kind(&objective);
        any_dict::edit(out, |out| put_body(&objective, kind, out));
    }

    #[func]
    fn wire_take_row(mut objective: Gd<Object>, row: AnyDictionary) {
        let (kind, own) = known(&objective);
        take_row_body(&mut objective, kind, own, &any_dict::read(row));
    }

    #[func]
    fn wire_take(mut objective: Gd<Object>, row: AnyDictionary) {
        let kind = own::kind(&objective);
        take_body(&mut objective, kind, &any_dict::read(row));
    }

    #[func]
    fn wire_manager(manager: Gd<Object>) -> VarDictionary {
        manager_body(&manager)
    }

    #[func]
    fn wire_take_manager(mut manager: Gd<Object>, wire: AnyDictionary) {
        take_manager_body(&mut manager, &any_dict::read(wire));
    }

    #[func]
    fn wire_ctf(ctf: Gd<Object>) -> VarDictionary {
        ctf_body(&ctf)
    }

    #[func]
    fn wire_ctf_json(mut ctf: Gd<Object>) -> VarDictionary {
        ctf_json_body(&mut ctf)
    }

    #[func]
    fn wire_take_ctf(mut ctf: Gd<Object>, wire: AnyDictionary) {
        take_ctf_body(&mut ctf, &any_dict::read(wire));
    }
}
