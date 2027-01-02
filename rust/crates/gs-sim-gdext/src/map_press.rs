//! A swept box alone cannot tell a rider in a hollow lift from someone crushed by a part.
//! Keep the part bounds and each body's contact and damage clocks with its mover.

use godot::builtin::AnyDictionary;
use godot::classes::{CollisionShape3D, ConvexPolygonShape3D, Node3D};
use godot::prelude::*;

use crate::stock::Stock;

type Obj = Gd<Object>;

const SKIN: f32 = 0.05;
const HURT_PERIOD: f64 = 0.25;
const BLOCK_TICKS: i64 = gs_sim_movers::pose::BLOCK_TICKS;

static MOVER: Stock = Stock::new(
    "gs_map_mover_node.gd",
    &["_blocked", "_freed", "_move_to", "fire", "key_float"],
);
static IO: Stock = Stock::new("gs_map_io.gd", &["carry_body", "move_body", "damage"]);

fn whole(value: &Variant) -> i64 {
    value.try_to_relaxed().unwrap_or_default()
}

fn field(info: &AnyDictionary, key: &str) -> Variant {
    info.get(key).unwrap_or_default()
}

fn size(info: &AnyDictionary, name: &str, default: f32) -> f32 {
    field(info, name)
        .try_to_relaxed::<f64>()
        .map_or(default, |value| value as f32)
}

fn parts(model: &Gd<Node3D>) -> Array<Aabb> {
    let mut out = Array::new();
    let mut model = model.clone();
    let bodies = model
        .find_children_ex("*")
        .type_("AnimatableBody3D")
        .recursive(false)
        .owned(false)
        .done();
    for mut body in bodies
        .iter_shared()
        .filter_map(|b| b.try_cast::<Node3D>().ok())
    {
        let shapes = body
            .find_children_ex("*")
            .type_("CollisionShape3D")
            .recursive(false)
            .owned(false)
            .done();
        for shape in shapes
            .iter_shared()
            .filter_map(|s| s.try_cast::<CollisionShape3D>().ok())
        {
            let Some(hull) = shape
                .get_shape()
                .and_then(|s| s.try_cast::<ConvexPolygonShape3D>().ok())
            else {
                continue;
            };
            let points = hull.get_points();
            let Some((&first, rest)) = points.as_slice().split_first() else {
                continue;
            };
            let mut bounds = Aabb::new(first, Vector3::ZERO);
            for point in rest {
                bounds = bounds.expand(*point);
            }
            let local = shape.get_transform() * bounds;
            out.push(body.get_transform() * local);
        }
    }
    out
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapPress {
    parts: Array<Aabb>,
    steps: VarDictionary,
    hurt_at: VarDictionary,
}

#[godot_api]
impl GSSimMapPress {
    #[func]
    fn build_parts(model: Gd<Node3D>) -> Array<Aabb> {
        crate::calls::hit("GSSimMapPress.build_parts");
        parts(&model)
    }

    #[func]
    fn count(&mut self, model: Option<Gd<Node3D>>, info: AnyDictionary) -> i64 {
        crate::calls::hit("GSSimMapPress.count");
        let id = field(&info, "id");
        if !self.in_part(model, &info) {
            self.steps.remove(&id);
            return 0;
        }
        let n = self.steps.get(&id).map_or(BLOCK_TICKS, |v| whole(&v) + 1);
        self.steps.set(&id, n);
        n
    }

    #[func]
    fn may_hurt(&mut self, io: Obj, id: Variant) -> bool {
        crate::calls::hit("GSSimMapPress.may_hurt");
        let now = whole(&io.get("now"));
        let period = (HURT_PERIOD * whole(&io.get("rate")) as f64).round() as i64;
        let last = self.hurt_at.get(&id).map_or(-1_000_000, |v| whole(&v));
        if now - last < period {
            return false;
        }
        self.hurt_at.set(&id, now);
        true
    }

    #[func]
    fn forget(&mut self, id: Variant) {
        crate::calls::hit("GSSimMapPress.forget");
        self.steps.remove(&id);
        self.hurt_at.remove(&id);
    }
}

impl GSSimMapPress {
    fn in_part(&mut self, model: Option<Gd<Node3D>>, info: &AnyDictionary) -> bool {
        let Some(model) = model else {
            return true;
        };
        if self.parts.is_empty() {
            self.parts = parts(&model);
        }
        if self.parts.is_empty() {
            return true;
        }
        let feet = field(info, "position")
            .try_to::<Vector3>()
            .unwrap_or_default();
        let feet = model.get_transform().affine_inverse() * feet;
        let r = (size(info, "radius", 0.4) - SKIN).max(0.01);
        let tall = (size(info, "height", 1.8) - 2.0 * SKIN).max(0.01);
        let body = Aabb::new(
            feet + Vector3::new(-r, SKIN, -r),
            Vector3::new(2.0 * r, tall, 2.0 * r),
        );
        self.parts
            .iter_shared()
            .any(|part| part.intersects_exclude_borders(body))
    }
}

fn callback(io: &Obj, name: &str) -> Option<Callable> {
    io.get(name)
        .try_to::<Callable>()
        .ok()
        .filter(|c| c.is_valid())
}

fn missing(io: &Obj, name: &str) {
    let counts = io.get("missing_callables");
    let key = name.to_variant();
    let n = whole(&counts.call("get", std::slice::from_ref(&key)));
    counts.call("set", &[key, (n + 1).to_variant()]);
}

pub(crate) fn carry(io: &mut Obj, body: Variant, speed: Vector3, mover: &Variant) {
    if IO.own(io) & 1 != 0 || !IO.extends(io) {
        io.call("carry_body", &[body, speed.to_variant(), mover.clone()]);
    } else {
        stock_carry(io, body, speed, mover);
    }
}

pub(crate) fn stock_carry(io: &mut Obj, body: Variant, speed: Vector3, mover: &Variant) {
    if let Some(carry) = callback(io, "carry_fn") {
        crate::map_entities::send(&carry, &[body, speed.to_variant(), mover.clone()]);
    } else if IO.own(io) & 2 != 0 {
        io.call("move_body", &[body, speed.to_variant()]);
    } else if let Some(move_body) = callback(io, "move_fn") {
        crate::map_entities::send(&move_body, &[body, speed.to_variant()]);
    } else {
        missing(io, "move_body");
    }
}

fn damage(io: &mut Obj, body: Variant, amount: f64, node: &Obj) {
    let args = [
        body,
        amount.to_variant(),
        "crush".to_variant(),
        node.to_variant(),
    ];
    if IO.own(io) & 4 != 0 || !IO.extends(io) {
        io.call("damage", &args);
    } else if let Some(damage) = callback(io, "damage_fn") {
        crate::map_entities::send(&damage, &args);
    } else {
        missing(io, "damage");
    }
}

fn press(node: &Obj) -> Option<Gd<GSSimMapPress>> {
    node.get("_press_on").try_to().ok()
}

pub(crate) fn freed(node: &mut Obj, id: &Variant) {
    if MOVER.own(node) & 2 != 0 || !MOVER.extends(node) {
        node.call("_freed", std::slice::from_ref(id));
    } else if let Some(mut press) = press(node) {
        press.bind_mut().forget(id.clone());
    }
}

pub(crate) fn blocked(node: &mut Obj, io: &mut Obj, info: AnyDictionary, steps: i64) {
    if MOVER.own(node) & 1 != 0 || !MOVER.extends(node) {
        node.call(
            "_blocked",
            &[io.to_variant(), info.to_variant(), steps.to_variant()],
        );
        return;
    }
    blocked_stock(node, io, info);
}

pub(crate) fn blocked_stock(node: &mut Obj, io: &mut Obj, info: AnyDictionary) {
    let Some(mut press) = press(node) else {
        return;
    };
    let model = node.get("node").try_to::<Gd<Node3D>>().ok();
    let count = press.bind_mut().count(model, info.clone());
    if count == 0 {
        return;
    }
    let amount = if MOVER.own(node) & 16 != 0 {
        node.call("key_float", &["dmg".to_variant()])
            .try_to_relaxed::<f64>()
            .unwrap_or_default()
    } else {
        node.get("keys")
            .call("get", &["dmg".to_variant()])
            .stringify()
            .to_float()
    };
    let body = field(&info, "body");
    if amount > 0.0 && press.bind_mut().may_hurt(io.clone(), field(&info, "id")) {
        damage(io, body.clone(), amount, node);
    }
    if count != BLOCK_TICKS {
        return;
    }
    let opening = node.get("_to").try_to_relaxed::<f64>().unwrap_or_default() >= 1.0;
    let output = if opening {
        "OnBlockedOpening"
    } else {
        "OnBlockedClosing"
    };
    if MOVER.own(node) & 8 != 0 {
        node.call("fire", &[io.to_variant(), output.to_variant(), body]);
    } else {
        crate::map_queue::fire(io, node.clone(), output.into(), body, GString::new());
    }
    let Ok(record) = node.get("mover").try_to::<Obj>() else {
        return;
    };
    let kind = record.get("kind").to_string();
    if matches!(kind.as_str(), "slide" | "rotate" | "plat")
        && record
            .get("wait")
            .try_to_relaxed::<f64>()
            .unwrap_or_default()
            >= 0.0
    {
        let target = if opening { 0.0 } else { 1.0 };
        if MOVER.own(node) & 4 != 0 {
            node.call("_move_to", &[io.to_variant(), target.to_variant()]);
        } else {
            crate::map_movers::move_to(node, io, target);
        }
    }
}
