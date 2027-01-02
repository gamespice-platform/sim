//! A change of ambience. Store the new listener first, then fire OnPlay and
//! resolve the proxy's own numbered positions for the sound event.

use crate::map_volumes::GSSimMapVolumes;
use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::map_entities::{event, key, origin, output};
use crate::map_queue::resolve;
use crate::stock::Stock;

type Obj = Gd<Object>;
static SCAPE: Stock = Stock::new("gs_map_soundscape.gd", &["positions", "resolved_name"]);
static VOLUMES: Stock = Stock::new("gs_map_volumes.gd", &["_hear"]);
static IO: Stock = Stock::new("gs_map_io.gd", &["find"]);

fn find(io: &mut Obj, target: GString) -> VarArray {
    if IO.own(io) != 0 {
        return io
            .call("find", &[target.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    resolve(io, target, Variant::nil(), Variant::nil())
}

fn proxy(io: &mut Obj, node: &Obj) -> VarArray {
    if node
        .get("classname")
        .to_string()
        .eq_ignore_ascii_case("env_soundscape_proxy")
    {
        return find(io, key(node, "mainsoundscapename"));
    }
    VarArray::new()
}

fn name(io: &mut Obj, node: &Obj) -> GString {
    if SCAPE.own(node) & 2 != 0 {
        return node
            .clone()
            .call("resolved_name", &[io.to_variant()])
            .stringify();
    }
    proxy(io, node)
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .find(|v| SCAPE.extends(v))
        .unwrap_or_else(|| node.clone())
        .get("scape")
        .stringify()
}

fn positions(io: &mut Obj, node: &Obj) -> Array<Vector3> {
    if SCAPE.own(node) & 1 != 0 {
        return node
            .clone()
            .call("positions", &[io.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    let src = proxy(io, node)
        .get(0)
        .and_then(|v| v.try_to::<Obj>().ok())
        .unwrap_or_else(|| node.clone());
    let mut points = Array::new();
    for i in 0..8 {
        let target = key(&src, &format!("position{i}"));
        if target.is_empty() {
            continue;
        }
        if let Some(mut point) = find(io, target).get(0).and_then(|v| v.try_to::<Obj>().ok()) {
            points.push(origin(&mut point, io));
        }
    }
    points
}

pub(crate) fn hear(owner: &mut Obj, info: &AnyDictionary, best: Option<Obj>) {
    if VOLUMES.own(owner) != 0 || !VOLUMES.extends(owner) {
        owner.call("_hear", vslice![*info, best]);
        return;
    }
    let Ok(mut io) = owner.get("io").try_to::<Obj>() else {
        return;
    };
    let id = info.get(&"id".to_variant()).unwrap_or_default();
    let body = info.get(&"body".to_variant()).unwrap_or_default();
    owner
        .get("_heard")
        .to::<VarDictionary>()
        .set(&id, &best.to_variant());
    let data = if let Some(node) = best {
        output(&mut io, &node, "OnPlay", body.clone(), GString::new());
        vdict! {"body" => &body,"name" => &name(&mut io,&node),"entity" => &node,"positions" => &positions(&mut io,&node)}
    } else {
        vdict! {"body" => &body,"name" => "","entity" => &Variant::nil(),"positions" => &VarArray::new()}
    };
    event(&mut io, "soundscape", data);
}

#[godot_api(secondary)]
impl GSSimMapVolumes {
    #[func]
    fn sound_name(mut io: Obj, node: Obj) -> GString {
        crate::calls::hit("GSSimMapVolumes.sound_name");
        let _entered = crate::stock::entered(&node, "resolved_name");
        name(&mut io, &node)
    }
    #[func]
    fn sound_positions(mut io: Obj, node: Obj) -> Array<Vector3> {
        crate::calls::hit("GSSimMapVolumes.sound_positions");
        let _entered = crate::stock::entered(&node, "positions");
        positions(&mut io, &node)
    }
}
