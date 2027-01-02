//! Brush template copies are registered synchronously, before the next
//! output can move or remove them. Their wire slots are never recycled.
pub(crate) mod rounds;
mod sound;
use super::{GSSimZzMechanics, entries, flag, object, point, read, whole};
use crate::any_dict::AnyPush as _;
use crate::{
    game_frame::obj,
    map_entities::{key, origin},
    map_queue::resolve,
    stock::Stock,
    zz::hazards::table,
    zz_tick::{Obj, as_obj, int, rows},
};
use godot::classes::{CollisionShape3D, Node, Node3D, PhysicsBody3D, Shape3D, StaticBody3D};
use godot::prelude::*;

static MECH: Stock = Stock::new(
    "zz_mechanics.gd",
    &[
        "_on_logic_event",
        "_copy_made",
        "_set_pair",
        "_body_named",
        "apply_copy",
        "_drop_copy",
        "_on_logic_state",
        "_show_copy",
        "_solidify_copy",
        "_make_copy_mover",
        "_source_mover",
        "_copy_base",
        "_note_unsupported",
        "copy_mover_index",
    ],
);
static IO: Stock = Stock::new("gs_map_io.gd", &["entity_of", "find"]);
static WORLD: Stock = Stock::new("mesh_core.gd", &["hull_shapes", "model_origin"]);
static MOVER: Stock = Stock::new("gs_map_mover.gd", &["rest_fraction"]);
static MAP: Stock = Stock::new("zz_map.gd", &["apply_copy"]);
const MAX_COPIES: i64 = 256;

fn entity(io: &mut Obj, id: i64) -> Option<Obj> {
    if IO.own(io) & 1 != 0 {
        return as_obj(&io.call("entity_of", vslice![id]));
    }
    table(io, "_by_index").get(id).and_then(object)
}

fn body(owner: &mut Obj, name: GString) -> Option<Gd<PhysicsBody3D>> {
    if MECH.own(owner) & 8 != 0 {
        return owner.call("_body_named", vslice![name]).try_to().ok();
    }
    if name.is_empty() {
        return None;
    }
    let mut io = obj(owner, "_logic")?;
    let found = if IO.own(&io) & 2 != 0 {
        rows(&io.call("find", vslice![name]))
    } else {
        resolve(&mut io, name, Variant::nil(), Variant::nil())
            .iter_shared()
            .collect()
    };
    for target in found {
        let Some(node) = as_obj(&target)
            .and_then(|entity| obj(&entity, "node"))
            .and_then(|n| n.try_cast::<Node>().ok())
        else {
            continue;
        };
        if let Ok(body) = node.clone().try_cast::<PhysicsBody3D>() {
            return Some(body);
        }
        for child in node
            .find_children_ex("*")
            .type_("PhysicsBody3D")
            .recursive(true)
            .owned(false)
            .done()
            .iter_shared()
        {
            if let Ok(body) = child.try_cast::<PhysicsBody3D>() {
                return Some(body);
            }
        }
    }
    None
}

fn pair(owner: &mut Obj, data: &VarDictionary) {
    if MECH.own(owner) & 4 != 0 {
        owner.call("_set_pair", vslice![*data]);
        return;
    }
    let a = body(owner, data.at("a").stringify());
    let b = body(owner, data.at("b").stringify());
    let (Some(mut a), Some(b)) = (a, b) else {
        super::input::note(owner, "collision_pair without bodies".to_owned());
        return;
    };
    if flag(data, "collide") {
        a.remove_collision_exception_with(&b)
    } else {
        a.add_collision_exception_with(&b)
    }
}

fn template(owner: &mut Obj, data: &VarDictionary) {
    if MECH.own(owner) & 2 != 0 {
        owner.call("_copy_made", vslice![*data]);
        return;
    }
    let Some(mut io) = obj(owner, "_logic") else {
        return;
    };
    let Some(source) = entity(&mut io, whole(data, "source")) else {
        return;
    };
    let model = key(&source, "model").to_string();
    let Some(model) = model.strip_prefix('*') else {
        return;
    };
    let mut offset = Vector3::ZERO;
    let maker = data.get("maker").map_or(-1, |v| v.to::<i64>());
    if maker >= 0
        && let (Some(mut maker), Some(mut template)) = (
            entity(&mut io, maker),
            entity(&mut io, whole(data, "template")),
        )
    {
        offset = origin(&mut maker, &io) - origin(&mut template, &io);
    }
    apply(
        owner,
        whole(data, "entity"),
        model.parse().unwrap_or_default(),
        offset,
        true,
        &source.get("classname").to_string(),
        -1,
    );
}

fn logic(owner: &mut Obj, kind: &str, data: &VarDictionary) {
    match kind {
        "template_spawn" => template(owner, data),
        "collision_pair" => pair(owner, data),
        _ => {}
    }
    owner.emit_signal("logic_event", vslice![kind, *data]);
}

pub(crate) fn callback(owner: &mut Obj, method: &StringName, args: &[Variant]) -> bool {
    if *method != "_on_logic_event" || !MECH.extends(owner) || MECH.own(owner) & 1 != 0 {
        return false;
    }
    let [kind, data] = args else { return false };
    let Ok(data) = data.try_to::<VarDictionary>() else {
        return false;
    };
    logic(owner, &kind.to_string(), &data);
    true
}

fn mover(owner: &mut Obj, copy: &mut VarDictionary, source: &VarDictionary, wanted: i64) {
    if MECH.own(owner) & 512 != 0 {
        owner.call("_make_copy_mover", vslice![*copy, *source, wanted]);
        return;
    }
    let mut movers = table(owner, "_cmovers");
    let base = if MECH.own(owner) & 2048 != 0 {
        owner.call("_copy_base", &[]).to()
    } else {
        int(owner, "_toggle_base") + crate::zz_asks::list(owner, "_toggles").len() as i64
    };
    let server = read::<bool>(owner, "authoritative");
    let next = int(owner, "_copy_next");
    let index = if server { base + next } else { wanted };
    if movers.len() >= MAX_COPIES as usize
        || !(base..base + MAX_COPIES).contains(&index)
        || movers.contains_key(index)
    {
        return;
    }
    if server {
        owner.set("_copy_next", &(next + 1).to_variant());
    }
    let mut row = source.duplicate_shallow();
    let offset = point(copy, "offset");
    let mut zone = row.at("zone").to::<Aabb>();
    zone.position += offset;
    let id = whole(copy, "id");
    let rest = if row.at("kind").stringify() == "path" {
        0.
    } else {
        object(row.at("mv")).map_or(0., |mut mv| {
            if MOVER.own(&mv) != 0 {
                mv.call("rest_fraction", &[]).to()
            } else {
                if read::<bool>(&mv, "start_open") {
                    1.
                } else {
                    0.
                }
            }
        })
    };
    row.set("entity", id);
    row.set("idx", index);
    row.set("origin", point(source, "origin") + offset);
    row.set("zone", zone);
    row.set("body", &Variant::nil());
    row.set("node", &Variant::nil());
    row.set("posed", -1.);
    row.set("from", rest);
    row.set("dir", 0i64);
    row.set("start", int(owner, "_last_tick"));
    row.set("locked", &source.at("initial_locked"));
    row.set("ready", 0i64);
    row.set("close_at", -1i64);
    row.set("copy", true);
    movers.set(index, &row);
    if let Ok(mut native) = owner.get("native").try_to::<Gd<GSSimZzMechanics>>() {
        native.bind_mut().changed();
    }
    table(owner, "_by_entity").set(id, &vdict! {"type"=>&StringName::from("cmover"),"i"=>index});
    copy.set("mover", index);
}

fn slot(owner: &Obj, index: i64) -> Option<VarDictionary> {
    table(owner, "_cmovers").get(index)?.try_to().ok()
}

fn show(owner: &mut Obj, copy: &mut VarDictionary) {
    if MECH.own(owner) & 128 != 0 {
        owner.call("_show_copy", vslice![*copy]);
        return;
    }
    if !copy.at("node").is_nil() {
        return;
    }
    let Some(from) = table(owner, "_model_nodes")
        .get(whole(copy, "model"))
        .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
    else {
        return;
    };
    let Some(mut parent) = from.get_parent() else {
        return;
    };
    let Some(mut made) = from
        .duplicate_node_ex()
        .done_or_null()
        .and_then(|n| n.try_cast::<Node3D>().ok())
    else {
        return;
    };
    made.set_name(&format!("Copy{}", whole(copy, "id")));
    made.set_visible(true);
    parent.add_child(&made);
    made.set_position(from.get_position() + point(copy, "offset"));
    copy.set("node", &made);
    if let Some(mut mover) = slot(owner, whole(copy, "mover")) {
        mover.set("node", &made);
        owner.set("_posed_tick", &i64::from(i32::MIN).to_variant());
    }
}

fn solid(owner: &mut Obj, copy: &mut VarDictionary) {
    if MECH.own(owner) & 256 != 0 {
        owner.call("_solidify_copy", vslice![*copy]);
        return;
    }
    let Some(mut world) = obj(owner, "_world") else {
        return;
    };
    let model = whole(copy, "model");
    let cached = if WORLD.extends(&world) && WORLD.own(&world) == 0 {
        table(&world, "_hull_cache").get(format!("{model}:"))
    } else {
        None
    };
    let shapes = cached.unwrap_or_else(|| world.call("hull_shapes", vslice![model]));
    let shapes = rows(&shapes);
    if shapes.is_empty() {
        return;
    }
    let Some(mut parent) = owner.clone().try_cast::<Node>().ok() else {
        return;
    };
    let mut body = StaticBody3D::new_alloc();
    body.set_name(&format!("CopyBody{}", whole(copy, "id")));
    for entry in shapes {
        let Some(shape) = crate::any_dict::element(&entry)
            .get("shape")
            .and_then(|v| v.try_to::<Gd<Shape3D>>().ok())
        else {
            continue;
        };
        let mut child = CollisionShape3D::new_alloc();
        child.set_shape(&shape);
        body.add_child(&child);
    }
    parent.add_child(&body);
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain",
        feature = "crowd",
        feature = "npc_director",
        feature = "npc_ai_think",
        feature = "volumes"
    ))]
    let placed = if let Some(physics) = obj(owner, "_copy_physics") {
        crate::zz_horde_tick::birth::layer(physics, &mut body.clone().upcast(), "world");
        true
    } else {
        false
    };
    #[cfg(not(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain",
        feature = "crowd",
        feature = "npc_director",
        feature = "npc_ai_think",
        feature = "volumes"
    )))]
    let placed = false;
    if !placed
        && let Ok(put) = owner.get("_put_on").try_to::<Callable>()
        && put.is_valid()
    {
        put.call(vslice![body]);
    }
    let index = whole(copy, "mover");
    if let Some(mut mover) = slot(owner, index) {
        body.set_position(point(&mover, "origin"));
        mover.set("body", &body);
        table(owner, "_by_body").set(body.instance_id().to_i64(), index);
        owner.set("_posed_tick", &i64::from(i32::MIN).to_variant());
    } else {
        let origin = table(owner, "_copy_origins").get(model).map_or_else(
            || world.call("model_origin", vslice![model]).to(),
            |v| v.to::<Vector3>(),
        );
        body.set_position(origin + point(copy, "offset"));
    }
    copy.set("body", &body);
}

fn drop_copy(owner: &mut Obj, id: i64, tell: bool) {
    if MECH.own(owner) & 32 != 0 {
        owner.call("_drop_copy", vslice![id, tell]);
        return;
    }
    let Some(copy) = table(owner, "_copies")
        .remove(id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let index = whole(&copy, "mover");
    if index != -1 {
        table(owner, "_cmovers").remove(index);
        if let Ok(mut native) = owner.get("native").try_to::<Gd<GSSimZzMechanics>>() {
            native.bind_mut().changed();
        }
        table(owner, "_told").remove(index);
        table(owner, "_by_entity").remove(id);
        if let Some(body) = object(copy.at("body")) {
            table(owner, "_by_body").remove(body.instance_id().to_i64());
        }
    }
    for name in ["node", "body"] {
        if let Ok(mut node) = copy.at(name).try_to::<Gd<Node>>()
            && node.is_instance_valid()
        {
            node.queue_free();
        }
    }
    if tell && read::<bool>(owner, "authoritative") {
        owner.emit_signal(
            "copy_changed",
            vslice![id, whole(&copy, "model"), point(&copy, "offset"), false],
        );
    }
}

pub(crate) fn copy_index(owner: &mut Obj, id: i64) -> i64 {
    if MECH.own(owner) & 8192 != 0 {
        return owner.call("copy_mover_index", vslice![id]).to();
    }
    table(owner, "_copies")
        .get(id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .map_or(-1, |c| whole(&c, "mover"))
}

fn apply(
    owner: &mut Obj,
    id: i64,
    model: i64,
    offset: Vector3,
    alive: bool,
    class: &str,
    wanted: i64,
) {
    if MECH.own(owner) & 16 != 0 {
        owner.call(
            "apply_copy",
            vslice![id, model, offset, alive, class, wanted],
        );
        return;
    }
    if !alive {
        drop_copy(owner, id, true);
        return;
    }
    let mut copies = table(owner, "_copies");
    if copies.contains_key(id) {
        return;
    }
    let mut copy = vdict! {"id"=>id,"model"=>model,"offset"=>offset,"node"=>&Variant::nil(),"body"=>&Variant::nil(),"mover"=>-1i64};
    copies.set(id, &copy);
    let source = if MECH.own(owner) & 1024 != 0 {
        owner.call("_source_mover", vslice![model]).try_to().ok()
    } else {
        entries(owner, "_movers")
            .into_iter()
            .find(|row| whole(row, "model") == model && !row.contains_key("door"))
    };
    if let Some(source) = source {
        mover(owner, &mut copy, &source, wanted);
    }
    show(owner, &mut copy);
    let server = read::<bool>(owner, "authoritative");
    let solid_class = matches!(
        class.to_lowercase().as_str(),
        "func_breakable" | "func_brush" | "func_wall" | "func_physbox" | "func_physbox_multiplayer"
    );
    if obj(owner, "_world").is_some() && (whole(&copy, "mover") != -1 || (server && solid_class)) {
        solid(owner, &mut copy);
    }
    if server {
        owner.emit_signal("copy_changed", vslice![id, model, offset, true]);
    }
}

pub(crate) fn map_copy(
    map: &mut Obj,
    id: i64,
    model: i64,
    offset: Vector3,
    alive: bool,
    index: i64,
) {
    if !MAP.extends(map) || MAP.own(map) != 0 {
        map.call("apply_copy", vslice![id, model, offset, alive, index]);
        return;
    }
    if let Some(mut owner) = obj(map, "mechanics") {
        apply(&mut owner, id, model, offset, alive, "", index);
    } else if let Ok(mut pending) = map
        .get("_pending_copies")
        .try_to::<godot::builtin::AnyArray>()
    {
        pending.push(&varray![id, model, offset, alive, index].to_variant());
    }
}

#[godot_api(secondary)]
impl GSSimZzMechanics {
    #[func]
    fn show_copy(mut owner: Obj, mut copy: VarDictionary) {
        show(&mut owner, &mut copy);
    }
    #[func]
    fn logic_event(mut owner: Obj, kind: GString, data: VarDictionary) {
        logic(&mut owner, &kind.to_string(), &data);
    }
    #[func]
    fn apply_copy(
        mut owner: Obj,
        id: i64,
        model: i64,
        offset: Vector3,
        alive: bool,
        class: GString,
        index: i64,
    ) {
        let _entered = crate::stock::entered(&owner, "apply_copy");
        apply(
            &mut owner,
            id,
            model,
            offset,
            alive,
            &class.to_string(),
            index,
        );
    }
    #[func]
    fn drop_copy(mut owner: Obj, id: i64, tell: bool) {
        let _entered = crate::stock::entered(&owner, "_drop_copy");
        drop_copy(&mut owner, id, tell);
    }
    #[func]
    fn map_copy(mut map: Obj, id: i64, model: i64, offset: Vector3, alive: bool, index: i64) {
        let _entered = crate::stock::entered(&map, "apply_copy");
        map_copy(&mut map, id, model, offset, alive, index)
    }
    #[func]
    fn copy_index(mut owner: Obj, id: i64) -> i64 {
        let _entered = crate::stock::entered(&owner, "copy_mover_index");
        copy_index(&mut owner, id)
    }
    #[func]
    fn logic_state(&self, node: Obj, key: GString, value: Variant, _tick: i64, mut owner: Obj) {
        if key == "alive" && !value.booleanize() {
            drop_copy(&mut owner, int(&node, "index"), true);
        }
    }
}
