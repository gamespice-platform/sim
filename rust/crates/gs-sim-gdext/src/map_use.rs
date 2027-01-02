//! The map's use key. Aim and press share the entity lookup and the same state
//! predicate, including a second ray behind a static copy of a moving brush.

use crate::map_io::GSSimMapIo;
use godot::builtin::AnyArray;
use godot::classes::{CollisionObject3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

use crate::map_charges as charges;
use crate::map_entities::{accept, key, output};
use crate::map_movers::{flag, number, whole};
use crate::stock::Stock;

type Obj = Gd<Object>;
static RULES: Stock = Stock::new(
    "gs_map_use.gd",
    &[
        "aim",
        "_entity_of",
        "_label",
        "hold_time",
        "press_entity",
        "release",
        "in_reach",
    ],
);
static MOVER: Stock = Stock::new(
    "gs_map_mover_node.gd",
    &["touched", "use_state", "use_state_for"],
);
static IO: Stock = Stock::new("gs_map_io.gd", &["entity_of", "use"]);
static ENTITY: Stock = Stock::new(
    "gs_map_entity.gd",
    &["use_state_for", "use_state", "touched"],
);

fn lookup(io: &Obj, index: i64) -> Option<Obj> {
    if IO.own(io) & 1 != 0 {
        return io
            .clone()
            .call("entity_of", &[index.to_variant()])
            .try_to()
            .ok();
    }
    io.get("_by_index")
        .to::<VarDictionary>()
        .get(index)?
        .try_to()
        .ok()
}

fn entity(rules: &Obj, world: &Obj, io: &Obj, mut node: Gd<Node>) -> Option<Obj> {
    if RULES.own(rules) & 2 != 0 {
        return rules
            .clone()
            .call("_entity_of", &[node.to_variant()])
            .try_to()
            .ok();
    }
    while node.instance_id() != world.instance_id() {
        if node.has_meta("map_entity") {
            return lookup(io, node.get_meta("map_entity").try_to().ok()?);
        }
        if node.has_meta("model") {
            let model = node.get_meta("model");
            let mut table = rules.get("_by_model").to::<VarDictionary>();
            if table.is_empty() {
                let list = io.get("entities").try_to::<AnyArray>().ok()?;
                for entry in list.iter_shared() {
                    let Ok(mover) = entry.try_to::<Obj>() else {
                        continue;
                    };
                    if !MOVER.extends(&mover) {
                        continue;
                    }
                    let model = key(&mover, "model").to_string();
                    if let Some(id) = model.strip_prefix('*') {
                        table.set(id.parse::<i64>().unwrap_or_default(), &entry);
                    }
                }
            }
            return table.get(&model)?.try_to().ok();
        }
        node = node.get_parent()?;
    }
    None
}

fn record(node: &Obj) -> Option<Obj> {
    MOVER
        .extends(node)
        .then(|| node.get("mover").try_to::<Obj>().ok())
        .flatten()
}

fn button(record: &Obj) -> bool {
    record.get("kind").to_string().ends_with("button")
}

fn state(node: &Obj, team: i64) -> StringName {
    if charges::target(node) {
        return charges::state(node, team);
    }
    if MOVER.extends(node) && MOVER.own(node) & 6 == 0 {
        return mover_state(node);
    }
    if ENTITY.own(node) & 3 != 0 {
        return node
            .clone()
            .call("use_state_for", &[team.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    StringName::default()
}

fn mover_state(node: &Obj) -> StringName {
    let Some(record) = record(node) else {
        return StringName::default();
    };
    if !flag(node, "alive") || !flag(&record, "use") {
        return StringName::default();
    }
    if flag(node, "locked") {
        return "locked".into();
    }
    if button(&record) && flag(node, "_in") && !flag(&record, "toggle") {
        return "pressed".into();
    }
    "ready".into()
}

fn duration(rules: &Obj, state: &StringName) -> f64 {
    if RULES.own(rules) & 8 != 0 {
        return rules
            .clone()
            .call("hold_time", &[state.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    match state.to_string().as_str() {
        "plant" => number(rules, "plant_time"),
        "defuse" => number(rules, "defuse_time"),
        _ => 0.0,
    }
}

fn label(rules: &Obj, node: &Obj, state: &StringName) -> GString {
    if RULES.own(rules) & 4 != 0 {
        return rules
            .clone()
            .call("_label", vslice![*node, *state])
            .stringify();
    }
    let text = match state.to_string().as_str() {
        "plant" => "Plant the charge",
        "defuse" => "Defuse the charge",
        "locked" => "Locked",
        "pressed" => "",
        _ if record(node).is_some_and(|m| !button(&m)) => "Open",
        _ => "Use",
    };
    if duration(rules, state) > 0.0 {
        GString::from(&format!("Hold to {}", text.to_lowercase()))
    } else {
        text.into()
    }
}

fn aimed(
    rules: &Obj,
    mut space: Gd<PhysicsDirectSpaceState3D>,
    from: Vector3,
    dir: Vector3,
    exclude: Array<Rid>,
    team: i64,
) -> Option<VarDictionary> {
    if dir == Vector3::ZERO {
        return None;
    }
    let world = rules.get("_world").try_to::<Obj>().ok()?;
    let io = world.get("io").try_to::<Obj>().ok()?;
    let reach = number(rules, "reach") as f32;
    let mut ray =
        PhysicsRayQueryParameters3D::create(from, from + dir.normalized() * (reach + 4.0))?;
    ray.set_collision_mask((whole(rules, "mask") | whole(rules, "_use_layer")) as u32);
    ray.set_exclude(&exclude);
    let hit = space.intersect_ray(&ray);
    let body = hit.get("collider")?.try_to::<Gd<Node>>().ok()?;
    let at = hit.get("position")?.try_to::<Vector3>().ok()?;
    let (node, at) = if let Some(node) = entity(rules, &world, &io, body.clone()) {
        (node, at)
    } else {
        let mut skip = exclude.duplicate_shallow();
        skip.push(body.try_cast::<CollisionObject3D>().ok()?.get_rid());
        ray.set_exclude(&skip);
        let again = space.intersect_ray(&ray);
        let next = again.get("position")?.try_to::<Vector3>().ok()?;
        if from.distance_to(next) > from.distance_to(at) + 0.5 {
            return None;
        }
        (
            entity(rules, &world, &io, again.get("collider")?.try_to().ok()?)?,
            next,
        )
    };
    let state = state(&node, team);
    if state == StringName::default() {
        return None;
    }
    let distance = from.distance_to(at);
    Some(
        vdict! {"index" => &node.get("index"),"entity" => &node,"state" => &state,"distance" => distance,
        "in_range" => distance<=reach,"label" => &label(rules,&node,&state),"at" => at},
    )
}

pub(crate) fn aim(
    rules: &Obj,
    space: Gd<PhysicsDirectSpaceState3D>,
    from: Vector3,
    dir: Vector3,
    exclude: Array<Rid>,
    team: i64,
) -> VarDictionary {
    if RULES.own(rules) & 1 != 0 || !RULES.extends(rules) {
        return rules
            .clone()
            .call("aim", vslice![space, from, dir, exclude, team])
            .try_to()
            .unwrap_or_default();
    }
    aimed(rules, space, from, dir, exclude, team).unwrap_or_default()
}

fn stock_reach(rules: &Obj, info: &VarDictionary) -> bool {
    info.get("distance")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .is_some_and(|d| d <= number(rules, "reach"))
        && info
            .get("state")
            .is_some_and(|state| !state.stringify().is_empty())
}

pub(crate) fn in_reach(rules: &Obj, info: &VarDictionary) -> bool {
    if RULES.own(rules) & 64 != 0 || !RULES.extends(rules) {
        return rules
            .clone()
            .call("in_reach", &[info.to_variant()])
            .booleanize();
    }
    stock_reach(rules, info)
}

fn touch(io: &mut Obj, node: &mut Obj, actor: Variant) -> bool {
    if charges::target(node) {
        return charges::touched(io, node, actor);
    }
    if MOVER.extends(node) && MOVER.own(node) & 1 == 0 {
        return mover_touch(io, node, actor);
    }
    ENTITY.own(node) & 4 != 0 && node.call("touched", vslice![*io, actor, true]).booleanize()
}

fn mover_touch(io: &mut Obj, node: &mut Obj, actor: Variant) -> bool {
    let Some(record) = record(node) else {
        return false;
    };
    if !flag(node, "alive") || !flag(&record, "use") {
        return false;
    }
    if flag(node, "locked") {
        output(
            io,
            node,
            if button(&record) {
                "OnUseLocked"
            } else {
                "OnLockedUse"
            },
            actor,
            GString::new(),
        );
    } else if button(&record) {
        crate::map_orders::press(io, node, &record, actor);
    } else if number(node, "_to") < 1.0 || flag(&record, "toggle") || number(&record, "wait") < 0.0
    {
        accept(
            io,
            node,
            &"Toggle".to_variant(),
            &"".to_variant(),
            &actor,
            &Variant::nil(),
        );
    }
    true
}

pub(crate) fn use_index(io: &mut Obj, index: i64, actor: Variant) -> bool {
    lookup(io, index).is_some_and(|mut node| operate(io, &mut node, actor))
}

fn operate(io: &mut Obj, node: &mut Obj, actor: Variant) -> bool {
    if IO.own(io) & 2 != 0 || !IO.extends(io) {
        let result = io.call("use", &[node.get("index"), actor]);
        return result.try_to::<Obj>().is_ok_and(|r| flag(&r, "ok"));
    }
    if !flag(io, "authoritative") || !touch(io, node, actor) {
        return false;
    }
    crate::map_io::settle(io);
    true
}

fn press(
    rules: &Obj,
    index: i64,
    user: Variant,
    actor: Variant,
    at: Vector3,
    team: i64,
) -> VarDictionary {
    let invalid = || vdict! {"error" => format!("entity {index} cannot be used"),"invalid" => true};
    let Some(mut io) = rules
        .get("_world")
        .try_to::<Obj>()
        .ok()
        .and_then(|w| w.get("io").try_to::<Obj>().ok())
    else {
        return invalid();
    };
    let Some(mut node) = lookup(&io, index) else {
        return invalid();
    };
    let state = state(&node, team);
    if state == StringName::default() {
        return invalid();
    }
    let key = GString::from(&format!("{}:{index}", user.stringify()));
    let mut ready = rules.get("_next_ok").to::<VarDictionary>();
    let now = whole(&io, "now");
    if now
        < ready
            .get(&key)
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(-1)
    {
        return vdict! {"error" => "cooling down"};
    }
    if state == "pressed" {
        return vdict! {"error" => "still in"};
    }
    ready.set(
        &key,
        now + crate::map_queue::ticks_for(&mut io, number(rules, "cooldown")),
    );
    let actor = if actor.is_nil() { user.clone() } else { actor };
    let seconds = duration(rules, &state);
    if seconds > 0.0 && charges::target(&node) {
        if node
            .get("_hold_of")
            .to::<VarDictionary>()
            .contains_key(&user)
        {
            return vdict! {"error" => "at it already"};
        }
        rules
            .get("_holding")
            .to::<VarDictionary>()
            .set(&user, &node);
        let check = rules.get("hold_fn").to::<Callable>();
        #[cfg(feature = "motor")]
        let near = crate::fc_map_use::hold_owner(&check);
        #[cfg(not(feature = "motor"))]
        let near = None;
        let still = if check.is_valid() && near.is_none() {
            check.bindv(&varray![&user, &node])
        } else {
            Callable::invalid()
        };
        charges::hold(&mut io, &mut node, user, actor, team, seconds, still, near);
        return vdict! {"entity" => &node};
    }
    io.set("user_team", &team.to_variant());
    let ok = operate(&mut io, &mut node, actor);
    io.set("user_team", &0.to_variant());
    if !ok {
        return invalid();
    }
    let effect = rules.get("effect_fn").to::<Callable>();
    if effect.is_valid() {
        let kind = if state == "locked" {
            "locked"
        } else if record(&node).is_some_and(|m| flag(&m, "toggle")) {
            "toggle"
        } else {
            "press"
        };
        effect.call(vslice![StringName::from(kind), node, at]);
    }
    VarDictionary::new()
}

pub(crate) fn press_entity(
    rules: &mut Obj,
    index: i64,
    user: Variant,
    actor: Variant,
    at: Vector3,
    team: i64,
) {
    if RULES.own(rules) & 16 != 0 || !RULES.extends(rules) {
        rules.call("press_entity", vslice![index, user, actor, at, team]);
    } else {
        press(rules, index, user, actor, at, team);
    }
}

pub(crate) fn release(rules: &mut Obj, user: Variant) {
    if RULES.own(rules) & 32 != 0 || !RULES.extends(rules) {
        rules.call("release", &[user]);
        return;
    }
    release_stock(rules, user);
}

fn release_stock(rules: &Obj, user: Variant) {
    let mut holding = rules.get("_holding").to::<VarDictionary>();
    if let Some(mut node) = holding.get(&user).and_then(|v| v.try_to::<Obj>().ok()) {
        charges::release(&mut node, &user);
        holding.remove(&user);
    }
}

#[godot_api(secondary)]
impl GSSimMapIo {
    #[func]
    fn aim_use(
        &self,
        rules: Obj,
        space: Gd<PhysicsDirectSpaceState3D>,
        from: Vector3,
        dir: Vector3,
        exclude: Array<Rid>,
        team: i64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimMapIo.aim_use");
        aimed(&rules, space, from, dir, exclude, team).unwrap_or_default()
    }
    #[func]
    fn press_use(
        &self,
        rules: Obj,
        index: i64,
        user: Variant,
        actor: Variant,
        at: Vector3,
        team: i64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimMapIo.press_use");
        press(&rules, index, user, actor, at, team)
    }
    #[func]
    fn release_use(&self, rules: Obj, user: Variant) {
        crate::calls::hit("GSSimMapIo.release_use");
        release_stock(&rules, user)
    }
    #[func]
    fn reach_use(&self, rules: Obj, info: VarDictionary) -> bool {
        crate::calls::hit("GSSimMapIo.reach_use");
        stock_reach(&rules, &info)
    }
    #[func]
    fn mover_touch(&self, mut io: Obj, mut node: Obj, actor: Variant) -> bool {
        crate::calls::hit("GSSimMapIo.mover_touch");
        let _entered = crate::stock::entered(&node, "touched");
        mover_touch(&mut io, &mut node, actor)
    }
    #[func]
    fn mover_state(&self, node: Obj) -> StringName {
        crate::calls::hit("GSSimMapIo.mover_state");
        mover_state(&node)
    }
    #[func]
    fn use_entity(&self, mut io: Obj, index: i64, actor: Variant) -> bool {
        crate::calls::hit("GSSimMapIo.use_entity");
        let _entered = crate::stock::entered(&io, "use");
        lookup(&io, index).is_some_and(|mut node| operate(&mut io, &mut node, actor))
    }
}
