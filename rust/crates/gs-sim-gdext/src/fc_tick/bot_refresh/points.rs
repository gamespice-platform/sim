//! Bot goals from the live flag and point state.
use super::*;
use godot::builtin::AnyDictionary;
type Obj = Gd<Object>;
static FLAG: Stock = Stock::new(
    "gs_objective_flag.gd",
    &["home_team", "capture_area_for", "position"],
);
static SET: Stock = Stock::new("gs_objective_set.gd", &["flags", "objective"]);
static MANAGER: Stock = Stock::new("gs_objective_manager.gd", &["objective"]);
static CTF: Stock = Stock::new("gs_objective_ctf.gd", &["flags"]);
static CAPTURE: Stock = Stock::new("gs_objective_capture.gd", &["progressing_team"]);
static POINT: Stock = Stock::new("gs_bot_objective.gd", &["set_point"]);
fn objects(parent: &Obj) -> Vec<Obj> {
    path(parent, &["manager", "objectives"])
        .and_then(|set| {
            set.get("objectives")
                .try_to::<godot::builtin::AnyArray>()
                .ok()
        })
        .map_or_else(Vec::new, |array| {
            array
                .iter_shared()
                .filter_map(|p| p.try_to().ok())
                .collect()
        })
}
fn open(points: &[Obj], p: &Obj, side: i64) -> bool {
    if int(&p.get("owner_team")) == side {
        return false;
    }
    let Some(def) = super::super::object(p, "def") else {
        return false;
    };
    let Some(required) = def.get("requires_owned").to::<AnyDictionary>().get(side) else {
        return true;
    };
    let Ok(required) = required.try_to::<godot::builtin::AnyArray>() else {
        return false;
    };
    required.iter_shared().all(|id| {
        points.iter().any(|p| {
            int(&p.get("owner_team")) == side
                && super::super::object(p, "def")
                    .is_some_and(|def| def.get("id").stringify() == id.stringify())
        })
    })
}
pub(super) fn hill(objectives: &Obj) -> Option<Obj> {
    let mut manager = super::super::object(objectives, "manager")?;
    if objectives.get("layout").stringify() != "cp" {
        let mut set = super::super::object(&manager, "objectives")?;
        let id = StringName::from("hill");
        if MANAGER.own(&manager) != 0 {
            return as_object(&manager.call("objective", vslice![id]));
        }
        if SET.own(&set) & 2 != 0 {
            return as_object(&set.call("objective", vslice![id]));
        }
        return as_object(&set.get("_by_id").to::<AnyDictionary>().get(&id)?);
    }
    let points = objects(objectives)
        .into_iter()
        .filter(|p| super::super::object(p, "def").is_some_and(|def| int(&def.get("kind")) == 0))
        .collect::<Vec<_>>();
    let mut held = [0i64; 3];
    for p in &points {
        let team = if CAPTURE.own(p) != 0 {
            int(&p.clone().call("progressing_team", &[]))
        } else {
            int(&p.get("_capturing_team"))
        };
        if team > 0 {
            return Some(p.clone());
        }
        if let Some(count) = held.get_mut(int(&p.get("owner_team")) as usize) {
            *count += 1;
        }
    }
    let leader = if held[2] > held[1] { 2 } else { 1 };
    for side in [leader, 3 - leader] {
        if let Some(point) = points.iter().find(|p| open(&points, p, side)) {
            return Some(point.clone());
        }
    }
    None
}

pub(super) fn aim(objective: &mut Obj, game: &Obj, point: &Obj) {
    let Some(def) = super::super::object(point, "def") else {
        return;
    };
    let Some(area) = super::super::object(&def, "area") else {
        return;
    };
    let mut at = vec3(&area.get("centre"));
    let mut radius = float(&area.get("radius"));
    if let Some(rounds) = path(game, &["map_io", "rounds"])
        && let Some(mut bombs) = super::super::object(&rounds, "bombs")
    {
        let index = rounds
            .get("_points")
            .to::<AnyDictionary>()
            .get(&def.get("id"))
            .map_or(-1, |v| int(&v));
        static BOMB: Stock = Stock::new("fc_map_bombs.gd", &["goal"]);
        let mut result = Variant::nil();
        if BOMB.own(&bombs) != 0 {
            result = bombs.call("goal", vslice![index]);
        } else {
            #[cfg(feature = "volumes")]
            if let Ok(native) = bombs
                .get("_native")
                .try_to::<Gd<crate::map_bombs::GSSimMapBombs>>()
            {
                result = native.bind().goal(index);
            }
        }
        if let Ok(target) = result.try_to::<Vector3>() {
            at = target;
            radius = 1.;
        }
    }
    let owner = int(&point.get("owner_team"));
    if !POINT.extends(objective) || POINT.own(objective) != 0 {
        objective.call("set_point", vslice![at, radius, owner]);
        return;
    }
    objective.set("point", &at.to_variant());
    objective.set("point_radius", &radius.max(1.).to_variant());
    objective.set("point_owner", &owner.to_variant());
    objective.set("active", &true.to_variant());
}
pub(super) fn flags(ctf: &mut Obj) -> Variant {
    if CTF.own(ctf) != 0 {
        return ctf.call("flags", &[]);
    }
    let Some(mut set) = path(ctf, &["manager", "objectives"]) else {
        return VarArray::new().to_variant();
    };
    // The set's own list, never one made here: `capture_area_for` takes an `Array[GSObjectiveFlag]`, and an override
    // refuses an untyped one. The script only runs when the objectives have changed since it was filled.
    if SET.extends(&set)
        && SET.own(&set) & 1 == 0
        && int(&set.get("_flags_of")) == size(&set.get("objectives"))
    {
        return set.get("_flags");
    }
    set.call("flags", &[])
}
pub(super) fn home(flag: &mut Obj) -> i64 {
    if FLAG.own(flag) & 1 != 0 {
        return int(&flag.call("home_team", &[]));
    }
    super::super::object(flag, "def").map_or(0, |def| int(&def.get("initial_team")))
}
pub(super) fn capture(other: &Obj, home: &Obj, team: i64, flags: &Variant) -> Option<Obj> {
    if FLAG.own(other) & 2 != 0 {
        return as_object(
            &other
                .clone()
                .call("capture_area_for", vslice![team, *flags]),
        );
    }
    let def = super::super::object(other, "def")?;
    if def.get("flag_capture_at_own_stand").booleanize() {
        return path(home, &["def", "area"]);
    }
    super::super::object(&def, "flag_capture_area").or_else(|| super::super::object(&def, "area"))
}
pub(super) fn position(flag: &Obj) -> Variant {
    if FLAG.own(flag) & 4 != 0 {
        flag.clone().call("position", &[])
    } else {
        flag.get("at")
    }
}
