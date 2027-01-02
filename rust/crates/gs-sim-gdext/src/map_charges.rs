//! Bomb targets share the map clock. A held key and a lit fuse have independent serial numbers.
//! A stale queued input must never act on a later charge.

use crate::map_io::GSSimMapIo;
use godot::classes::GeometryInstance3D;
use godot::prelude::*;

use crate::map_entities::{enable, event, key, origin, output, report, set_active};
use crate::map_movers::{flag, number, whole};
use crate::map_queue::{resolve, schedule};
use crate::stock::Stock;

type Obj = Gd<Object>;
const FUSE: f64 = 20.0;
static BOMB: Stock = Stock::new(
    "gs_map_bomb_target.gd",
    &[
        "use_state_for",
        "use_state",
        "bombing_team",
        "touched",
        "hold",
        "let_go",
        "_input",
        "_held",
        "_explode",
        "_set_armed",
        "_set_spent",
        "_data",
        "wins",
        "_view_changed",
    ],
);
static IO: Stock = Stock::new("gs_map_io.gd", &["find"]);

pub(crate) fn target(node: &Obj) -> bool {
    BOMB.extends(node)
}

pub(crate) fn state(node: &Obj, team: i64) -> StringName {
    if BOMB.own(node) & 7 != 0 {
        return node
            .clone()
            .call("use_state_for", &[team.to_variant()])
            .try_to_relaxed()
            .unwrap_or_default();
    }
    stock_state(node, team)
}

fn stock_state(node: &Obj, team: i64) -> StringName {
    if !flag(node, "alive") || !flag(node, "enabled") || flag(node, "spent") {
        return StringName::default();
    }
    if flag(node, "armed") {
        if team == 0 || whole(node, "planted_by") != team {
            return "defuse".into();
        }
    } else {
        let side = key(node, "bombing_team").to_float() as i64;
        if team == 0 || side == 0 || side == team {
            return "plant".into();
        }
    }
    StringName::default()
}

fn set(node: &mut Obj, io: &mut Obj, name: &str, on: bool) {
    if flag(node, name) == on {
        return;
    }
    node.set(name, &on.to_variant());
    if name == "armed" {
        report(io, node, "planted_by", node.get("planted_by"));
    }
    report(io, node, name, on.to_variant());
}

fn wins(io: &mut Obj, node: &Obj) -> i64 {
    let target = key(node, "target_control_point");
    if target.is_empty() {
        return -1;
    }
    let found = if IO.own(io) & 1 != 0 {
        io.call("find", &[target.to_variant()])
            .try_to::<VarArray>()
            .unwrap_or_default()
    } else {
        resolve(io, target, Variant::nil(), Variant::nil())
    };
    found
        .get(0)
        .and_then(|v| v.try_to::<Obj>().ok())
        .map_or(-1, |point| whole(&point, "index"))
}

fn announce(io: &mut Obj, node: &mut Obj, name: &str, actor: Variant) {
    let data = vdict! {"entity" => &node.get("index"),"name" => &node.get("targetname"),"origin" => origin(node,io),
    "team" => &node.get("planted_by"),"point" => wins(io,node),"add_seconds" => key(node,"add_timer_seconds").to_float(),
    "fuse" => FUSE,"by" => &actor};
    event(io, name, data);
}

pub(crate) fn touched(io: &mut Obj, node: &mut Obj, actor: Variant) -> bool {
    if BOMB.own(node) & 0x1e0f != 0 {
        return node.call("touched", vslice![*io, actor, true]).booleanize();
    }
    touch_stock(io, node, actor)
}

fn touch_stock(io: &mut Obj, node: &mut Obj, actor: Variant) -> bool {
    let team = whole(io, "user_team");
    if state(node, team) == StringName::default() {
        return false;
    }
    if flag(node, "armed") {
        set(node, io, "armed", false);
        output(io, node, "OnBombDefused", actor.clone(), GString::new());
        output(io, node, "OnBombDisarmed", actor.clone(), GString::new());
        announce(io, node, "bomb_defused", actor);
    } else {
        let side = if team != 0 {
            team
        } else {
            key(node, "bombing_team").to_float() as i64
        };
        node.set("planted_by", &side.to_variant());
        set(node, io, "armed", true);
        let n = whole(node, "_fuse") + 1;
        node.set("_fuse", &n.to_variant());
        schedule(
            io,
            node.clone(),
            "__fuse".into(),
            GString::from(&n.to_string()),
            FUSE,
        );
        output(io, node, "OnBombPlanted", actor.clone(), GString::new());
        announce(io, node, "bomb_planted", actor);
    }
    true
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(crate) fn hold(
    io: &mut Obj,
    node: &mut Obj,
    user: Variant,
    actor: Variant,
    team: i64,
    seconds: f64,
    still: Callable,
    near: Option<Obj>,
) {
    if BOMB.own(node) & 16 != 0 {
        node.call("hold", vslice![*io, user, actor, team, seconds, still]);
        return;
    }
    hold_stock(io, node, user, actor, team, seconds, still, near)
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn hold_stock(
    io: &mut Obj,
    node: &mut Obj,
    user: Variant,
    actor: Variant,
    team: i64,
    seconds: f64,
    still: Callable,
    near: Option<Obj>,
) {
    let n = whole(node, "_hold") + 1;
    node.set("_hold", &n.to_variant());
    let mut by_user = node.get("_hold_of").to::<VarDictionary>();
    by_user.set(&user, n);
    let mut holds = node.get("_holds").to::<VarDictionary>();
    let entry = vdict! {"user" => &user,"team" => team,"still" => &still,"activator" => &actor.to_variant(),
    "state" => &state(node,team),"fuse" => &node.get("_fuse"),"near" => &near.to_variant()};
    holds.set(n, &entry);
    schedule(
        io,
        node.clone(),
        "__held".into(),
        GString::from(&n.to_string()),
        seconds,
    );
}

pub(crate) fn release(node: &mut Obj, user: &Variant) -> bool {
    if BOMB.own(node) & 32 != 0 {
        return node.call("let_go", std::slice::from_ref(user)).booleanize();
    }
    release_stock(node, user)
}

fn release_stock(node: &Obj, user: &Variant) -> bool {
    let mut by_user = node.get("_hold_of").to::<VarDictionary>();
    let Some(serial) = by_user.remove(user) else {
        return false;
    };
    node.get("_holds").to::<VarDictionary>().remove(&serial);
    true
}

fn finish(io: &mut Obj, node: &mut Obj, n: i64) {
    let holds = node.get("_holds").to::<VarDictionary>();
    let Some(job) = holds.get(n).and_then(|v| v.try_to::<VarDictionary>().ok()) else {
        return;
    };
    let user = job.at("user");
    release(node, &user);
    let team = job.at("team").to::<i64>();
    if state(node, team).to_variant() != job.at("state") || node.get("_fuse") != job.at("fuse") {
        return;
    }
    let still = job.at("still").to::<Callable>();
    #[cfg(feature = "motor")]
    if let Ok(fc) = job.at("near").try_to::<Obj>() {
        if !crate::fc_map_use::near(&fc, user.try_to().unwrap_or_default(), node) {
            return;
        }
    } else if still.is_valid() && !still.call(&[]).booleanize() {
        return;
    }
    #[cfg(not(feature = "motor"))]
    if still.is_valid() && !still.call(&[]).booleanize() {
        return;
    }
    io.set("user_team", &team.to_variant());
    touched(io, node, job.at("activator"));
    io.set("user_team", &0.to_variant());
}

fn explode(io: &mut Obj, node: &mut Obj, actor: Variant) {
    set(node, io, "armed", false);
    set(node, io, "spent", true);
    output(io, node, "OnBombExploded", actor.clone(), GString::new());
    announce(io, node, "bomb_exploded", actor.clone());
    crate::map_shots::effect(io, "explosion", node, true);
    let damage = vdict! {"origin" => origin(node,io),"radius" => 200.0*number(io,"unit_scale"),"amount" => 150.0,
    "kind" => "blast","source" => &*node,"activator" => &actor};
    io.get("area_damage").call("append", &[damage.to_variant()]);
}

pub(crate) fn input(
    io: &mut Obj,
    node: &mut Obj,
    name: &str,
    param: &GString,
    actor: &Variant,
) -> Option<bool> {
    if !target(node) || BOMB.own(node) & 0x1fff != 0 {
        return None;
    }
    Some(input_stock(io, node, name, param, actor))
}

fn input_stock(io: &mut Obj, node: &mut Obj, name: &str, param: &GString, actor: &Variant) -> bool {
    let n = param.to_string().parse::<i64>().unwrap_or_default();
    match name {
        "__held" => finish(io, node, n),
        "__fuse" => {
            if flag(node, "armed") && flag(node, "enabled") && n == whole(node, "_fuse") {
                explode(io, node, actor.clone());
            }
        }
        "enable" => {
            set(node, io, "spent", false);
            enable(io, node, true);
        }
        "disable" => {
            set(node, io, "armed", false);
            enable(io, node, false);
        }
        _ => return false,
    }
    true
}

pub(crate) fn view(node: &Obj) {
    let Ok(model) = node.get("node").try_to::<Gd<Node3D>>() else {
        return;
    };
    set_active(model.clone(), state(node, 0) != StringName::default());
    let alpha = if flag(node, "armed") { 0.0 } else { 0.65 };
    for child in model.get_children().iter_shared() {
        if let Ok(mut mesh) = child.try_cast::<GeometryInstance3D>() {
            mesh.set_transparency(alpha);
        }
    }
}

#[godot_api(secondary)]
impl GSSimMapIo {
    #[func]
    fn charge_state(&self, node: Obj, team: i64) -> StringName {
        crate::calls::hit("GSSimMapIo.charge_state");
        stock_state(&node, team)
    }
    #[func]
    fn charge_touch(&self, mut io: Obj, mut node: Obj, actor: Variant) -> bool {
        crate::calls::hit("GSSimMapIo.charge_touch");
        touch_stock(&mut io, &mut node, actor)
    }
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn charge_hold(
        &self,
        mut io: Obj,
        mut node: Obj,
        user: Variant,
        actor: Variant,
        team: i64,
        seconds: f64,
        still: Callable,
    ) {
        crate::calls::hit("GSSimMapIo.charge_hold");
        hold_stock(&mut io, &mut node, user, actor, team, seconds, still, None);
    }
    #[func]
    fn charge_release(&self, node: Obj, user: Variant) -> bool {
        crate::calls::hit("GSSimMapIo.charge_release");
        release_stock(&node, &user)
    }
    #[func]
    fn charge_input(
        &self,
        mut io: Obj,
        mut node: Obj,
        name: GString,
        param: GString,
        actor: Variant,
    ) -> bool {
        crate::calls::hit("GSSimMapIo.charge_input");
        input_stock(&mut io, &mut node, &name.to_string(), &param, &actor)
    }
    #[func]
    fn charge_wins(&self, mut io: Obj, node: Obj) -> i64 {
        crate::calls::hit("GSSimMapIo.charge_wins");
        wins(&mut io, &node)
    }
    #[func]
    fn charge_view(&self, node: Obj) {
        crate::calls::hit("GSSimMapIo.charge_view");
        view(&node)
    }
}
