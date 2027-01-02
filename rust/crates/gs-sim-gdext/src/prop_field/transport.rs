//! The field node's single native path from a server tick to the client. Its script
//! supplies the map, optional effects and any custom transport.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use super::GSSimPropField;
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::classes::RigidBody3D;
use godot::prelude::*;

type Obj = Gd<Object>;
static FIELD: Stock = Stock::new(
    "gs_prop_phys_field.gd",
    &[
        "step",
        "publish",
        "receive",
        "_tell",
        "blast",
        "reset",
        "_hide_looks",
        "_explode",
        "_put_out",
        "_make_looks",
    ],
);
const STEP: u32 = 1;
const PUBLISH: u32 = 2;
const RECEIVE: u32 = 4;
const TELL: u32 = 8;

pub(crate) fn native(field: &Obj) -> Option<Gd<GSSimPropField>> {
    field.get("_native").try_to().ok()
}

fn custom(field: &Obj, hook: u32) -> bool {
    !FIELD.extends(field) || FIELD.own(field) & hook != 0
}

pub(crate) fn blast(field: &mut Obj, at: Vector3, radius: f64, amount: f64, force: f64, by: i64) {
    if custom(field, 16) {
        field.call("blast", vslice![at, radius, amount, force, by]);
        return;
    }
    if !field.get("_telling").booleanize()
        && let Some(mut core) = native(field)
    {
        core.bind_mut().blast(at, radius, amount, force, by)
    }
}

pub(crate) fn reset(field: &mut Obj) {
    if custom(field, 32) {
        field.call("reset", &[]);
        return;
    }
    if let Some(mut core) = native(field) {
        core.bind_mut().reset();
    }
    field.call("_hide_looks", &[]);
}

pub(crate) fn tell(field: &mut Obj) {
    if custom(field, TELL) {
        field.call("_tell", &[]);
    } else {
        tell_stock(field);
    }
}

fn put_out(field: &mut Obj, id: i64) {
    if custom(field, 256) {
        field.call("_put_out", vslice![id]);
        return;
    }
    if let Some(mut fire) = field
        .get("_fires")
        .to::<VarDictionary>()
        .remove(id)
        .and_then(|v| v.try_to::<Obj>().ok())
        .filter(Gd::is_instance_valid)
    {
        fire.call("put_out", &[]);
    }
}

fn explode(field: &mut Obj, id: i64, at: Vector3, by: i64, along: Vector3, seed: i64) {
    if custom(field, 128) {
        field.call("_explode", vslice![id, at, by, along, seed]);
        return;
    }
    put_out(field, id);
    let Some(row) = field
        .get("_rows")
        .to::<godot::builtin::AnyArray>()
        .get(id as usize)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let phys = row
        .get("phys")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let how = phys
        .get("explode")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let number = |key: &str, default: f64| {
        how.get(key)
            .map_or(default, |v| crate::game_frame::float(&v))
    };
    let radius = number("radius", 6.0);
    let draw = field.get("draw").booleanize()
        && ((obj(field, "look").is_some()
            && obj(field, "debris").is_some()
            && !custom(field, 512))
            || field.call("_make_looks", &[]).booleanize());
    if draw {
        if let Ok(blast) = field.get("draw_blast").try_to::<Callable>()
            && blast.is_valid()
        {
            blast.call(vslice![at, radius]);
        } else if let Some(mut look) = obj(field, "look") {
            look.call("play_blast", vslice![at, radius, field.get("blast_sound")]);
        }
        if let Some(body) = field
            .get("_bodies")
            .to::<godot::builtin::AnyArray>()
            .get(id as usize)
            .and_then(|v| v.try_to::<Gd<RigidBody3D>>().ok())
        {
            let material = phys
                .get("material")
                .map(|v| v.stringify())
                .unwrap_or_default();
            let extent = body.get("extent").to::<Vector3>();
            if matches!(
                material.to_string().as_str(),
                "wood" | "plastic" | "glass" | "stone"
            ) {
                if let Some(mut breaker) = obj(field, "breaker") {
                    breaker.call("burst", vslice![material, at, Vector3::UP, extent.length()]);
                }
            } else if let Some(mut debris) = obj(field, "debris") {
                let from = Transform3D::new(body.get_global_basis().orthonormalized(), at);
                let tint = field
                    .get("_tints")
                    .to::<PackedColorArray>()
                    .get(id as usize)
                    .unwrap_or_default();
                debris.call("burst", vslice![from, extent, tint, along, seed]);
            }
        }
    }
    field.emit_signal(
        "exploded",
        vslice![
            id,
            at,
            number("damage", 150.),
            radius,
            number("force", 12.),
            by
        ],
    );
}

fn tell_stock(field: &mut Obj) {
    if field.get("_telling").booleanize() {
        return;
    }
    let Some(mut core) = native(field) else {
        return;
    };
    let events = core.bind_mut().events();
    if events.is_empty() {
        return;
    }
    let bodies = field.get("_bodies").try_to::<AnyArray>().ok();
    field.set("_telling", &true.to_variant());
    for event in events.iter_shared() {
        let Some(id) = event
            .get("id")
            .and_then(|v| v.try_to::<i64>().ok())
            .filter(|id| *id >= 0)
        else {
            continue;
        };
        let Some(body) = bodies
            .as_ref()
            .and_then(|list| list.get(id as usize))
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            continue;
        };
        let what = event
            .get("what")
            .unwrap_or_default()
            .stringify()
            .to_string();
        let at = event.get("at").unwrap_or_default();
        let by = event.get("by").unwrap_or_default();
        let id = id.to_variant();
        let along = event.get("along").unwrap_or_default();
        match what.as_str() {
            "exploded" => {
                explode(
                    field,
                    id.to(),
                    at.to(),
                    by.to(),
                    along.to(),
                    event.get("seed").map_or(0, |v| v.to()),
                );
            }
            "broke" => {
                put_out(field, id.to());
                if field.get("draw").booleanize()
                    && let Some(mut breaker) = obj(field, "breaker")
                {
                    let row = field.get("_rows").call("get", std::slice::from_ref(&id));
                    let phys = row.call("get", &["phys".to_variant()]);
                    let material = phys
                        .try_to::<AnyDictionary>()
                        .ok()
                        .and_then(|phys| phys.get("material"))
                        .map(|v| v.stringify().to_string())
                        .unwrap_or_default();
                    let material = match material.as_str() {
                        "metal" | "wood" | "plastic" | "glass" | "stone" => material.as_str(),
                        _ => "other",
                    };
                    let extent = body
                        .get("extent")
                        .try_to::<Vector3>()
                        .unwrap_or(Vector3::ONE);
                    breaker.call(
                        "burst",
                        &[
                            material.to_variant(),
                            at.clone(),
                            along,
                            (extent.length() * 0.6).to_variant(),
                        ],
                    );
                }
                field.emit_signal("broke", &[id, at, by]);
            }
            "ignited" => {
                field.call("_burn", std::slice::from_ref(&id));
                field.emit_signal("ignited", &[id, at, by]);
            }
            "out" | "lost" => {
                put_out(field, id.to());
                field.emit_signal(if what == "out" { "fire_out" } else { "lost" }, &[id]);
            }
            _ => {}
        }
    }
    field.set("_telling", &false.to_variant());
}

pub(crate) fn step(
    field: &mut Obj,
    delta: f64,
    feet: PackedVector3Array,
    velocities: PackedVector3Array,
    radii: PackedFloat64Array,
    heights: PackedFloat64Array,
) {
    if custom(field, STEP) {
        field.call("step", vslice![delta, feet, velocities, radii, heights]);
        return;
    }
    step_stock(field, delta, feet, velocities, radii, heights);
}

fn step_stock(
    field: &mut Obj,
    delta: f64,
    feet: PackedVector3Array,
    velocities: PackedVector3Array,
    radii: PackedFloat64Array,
    heights: PackedFloat64Array,
) {
    if !field.get("authoritative").booleanize() {
        return;
    }
    let Some(mut core) = native(field) else {
        return;
    };
    let wind = field.get("wind").try_to().unwrap_or(Vector3::ZERO);
    let waiting = core
        .bind_mut()
        .step(delta, feet, velocities, radii, heights, wind);
    if waiting > 0 {
        tell(field);
    }
}

fn send(transport: &Callable, bytes: PackedByteArray, reliable: bool) {
    if bytes.is_empty() {
        return;
    }
    #[cfg(all(feature = "present", feature = "motor", feature = "net_core"))]
    if crate::fatal_contact::send::props(transport, &bytes, reliable) {
        return;
    }
    transport.call(&[bytes.to_variant(), reliable.to_variant()]);
}

pub(crate) fn publish(field: &mut Obj) {
    if custom(field, PUBLISH) {
        field.call("publish", &[]);
    } else {
        publish_stock(field);
    }
}

fn publish_stock(field: &mut Obj) {
    if !field.get("authoritative").booleanize() {
        return;
    }
    let (Some(mut core), Ok(transport)) = (native(field), field.get("send").try_to::<Callable>())
    else {
        return;
    };
    if !transport.is_valid() {
        return;
    }
    let news = core.bind_mut().pack_events();
    send(&transport, news, true);
    let moves = core
        .bind_mut()
        .pack(field.get("send_bytes").try_to_relaxed().unwrap_or(1100));
    send(&transport, moves, false);
}

pub(crate) fn receive(field: &mut Obj, bytes: PackedByteArray) -> bool {
    if custom(field, RECEIVE) {
        return field.call("receive", &[bytes.to_variant()]).booleanize();
    }
    receive_stock(field, bytes)
}

fn receive_stock(field: &mut Obj, bytes: PackedByteArray) -> bool {
    let Some(mut core) = native(field) else {
        return false;
    };
    let waiting = core.bind_mut().receive(bytes);
    if waiting > 0 {
        tell(field)
    }
    waiting >= 0
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimPropFieldNode {
    base: Base<Node3D>,
}

#[godot_api]
impl GSSimPropFieldNode {
    #[func(gd_self)]
    fn _put_out(this: Gd<Self>, id: i64) {
        let field = this.upcast::<Object>();
        if let Some(mut fire) = field
            .get("_fires")
            .to::<VarDictionary>()
            .remove(id)
            .and_then(|v| v.try_to::<Obj>().ok())
            .filter(Gd::is_instance_valid)
        {
            fire.call("put_out", &[]);
        }
    }

    #[func(gd_self)]
    fn step(
        this: Gd<Self>,
        delta: f64,
        feet: PackedVector3Array,
        velocities: PackedVector3Array,
        radii: PackedFloat64Array,
        heights: PackedFloat64Array,
    ) {
        step_stock(&mut this.upcast(), delta, feet, velocities, radii, heights)
    }

    #[func(gd_self)]
    fn publish(this: Gd<Self>) {
        publish_stock(&mut this.upcast())
    }

    #[func(gd_self)]
    fn snapshot(this: Gd<Self>) -> PackedByteArray {
        native(&this.upcast())
            .map(|mut core| core.bind_mut().snapshot())
            .unwrap_or_default()
    }

    #[func(gd_self)]
    fn receive(this: Gd<Self>, bytes: PackedByteArray) -> bool {
        receive_stock(&mut this.upcast(), bytes)
    }

    #[func(gd_self)]
    fn _tell(this: Gd<Self>) {
        tell_stock(&mut this.upcast())
    }

    #[func(gd_self)]
    fn blast(
        this: Gd<Self>,
        at: Vector3,
        radius: f64,
        damage: f64,
        #[opt(default = 12.0)] force: f64,
        #[opt(default = 0)] by: i64,
    ) {
        let field = this.upcast::<Object>();
        if !field.get("_telling").booleanize()
            && let Some(mut core) = native(&field)
        {
            core.bind_mut().blast(at, radius, damage, force, by);
        }
    }

    #[func(gd_self)]
    fn ignite(
        this: Gd<Self>,
        id: i64,
        #[opt(default = 0)] by: i64,
        #[opt(default = 0.0)] seconds: f64,
    ) {
        if let Some(mut core) = native(&this.upcast()) {
            core.bind_mut().ignite(id, by, seconds);
        }
    }

    #[func(gd_self)]
    fn hurt(this: Gd<Self>, id: i64, damage: f64, #[opt(default = 0)] by: i64) {
        if let Some(mut core) = native(&this.upcast()) {
            core.bind_mut().hurt(id, damage, by);
        }
    }

    #[func(gd_self)]
    fn push(
        this: Gd<Self>,
        id: i64,
        impulse: Vector3,
        #[opt(default=Vector3::ZERO)] offset: Vector3,
    ) {
        if let Some(mut core) = native(&this.upcast()) {
            core.bind_mut().push(id, impulse, offset);
        }
    }
}

#[derive(GodotClass)]
#[class(base=RigidBody3D,init)]
pub struct GSSimPropBody {
    base: Base<RigidBody3D>,
}

fn body_core(body: &Gd<Object>) -> Option<(Gd<GSSimPropField>, i64)> {
    Some((
        body.get("native").try_to().ok()?,
        body.get("id").try_to().ok()?,
    ))
}

#[godot_api]
impl GSSimPropBody {
    #[func(gd_self)]
    fn shot(this: Gd<Self>, damage: f64, point: Vector3, direction: Vector3, attacker: i64) {
        if let Some((mut core, id)) = body_core(&this.upcast()) {
            core.bind_mut().shot(id, point, direction, damage, attacker);
        }
    }

    #[func(gd_self)]
    fn hurt(
        this: Gd<Self>,
        damage: f64,
        #[opt(default=Vector3::ZERO)] _point: Vector3,
        #[opt(default=&StringName::default())] _kind: StringName,
        #[opt(default = 0)] attacker: i64,
    ) {
        if let Some((mut core, id)) = body_core(&this.upcast()) {
            core.bind_mut().hurt(id, damage, attacker);
        }
    }

    #[func(gd_self)]
    fn is_broken(this: Gd<Self>) -> bool {
        body_core(&this.upcast()).is_none_or(|(core, id)| core.bind().is_gone(id))
    }
}
