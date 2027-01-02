//! A map entity takes a state key from the authority and shows it: no logic runs, nothing is fired.

use crate::map_io::GSSimMapIo;
use godot::builtin::{AnyArray, Basis, Quaternion};
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use crate::map_entities::{enabled_hooks, reparent, report, solid};
use crate::map_movers::flag;
use crate::stock::Stock;

type Obj = Gd<Object>;

static ENTITY: Stock = Stock::new(
    "gs_map_entity.gd",
    &["apply_state", "_apply", "reset_alive"],
);
static MOVER: Stock = Stock::new("gs_map_mover_node.gd", &[]);
static BREAKABLE: Stock = Stock::new("gs_map_breakable.gd", &[]);
static PHYSBOX: Stock = Stock::new("gs_map_physbox.gd", &[]);
static BRUSH: Stock = Stock::new("gs_map_toggle_brush.gd", &[]);
static NPC: Stock = Stock::new("gs_map_npc_stub.gd", &[]);
static BARRIER: Stock = Stock::new("gs_map_team_barrier.gd", &[]);
static BOMB: Stock = Stock::new("gs_map_bomb_target.gd", &[]);

/// A number of either kind, or none for anything else.
pub(super) fn real(value: &Variant) -> Option<f64> {
    value
        .try_to::<f64>()
        .ok()
        .or_else(|| value.try_to::<i64>().ok().map(|v| v as f64))
}

/// What GDScript's `int()` makes of a value: a decoded message may carry an index as a float or as text.
pub(super) fn int(value: &Variant) -> i64 {
    if let Ok(v) = value.try_to::<i64>() {
        v
    } else if let Ok(v) = value.try_to::<f64>() {
        v as i64
    } else if let Ok(v) = value.try_to::<bool>() {
        i64::from(v)
    } else {
        value.stringify().to_string().trim().parse().unwrap_or(0)
    }
}

/// Every element of `value` as a number, when it is an array of at least `least` numbers.
fn numbers(value: &Variant, least: usize) -> Option<Vec<f64>> {
    let list = value.try_to::<AnyArray>().ok()?;
    let out: Option<Vec<f64>> = list.iter_shared().map(|v| real(&v)).collect();
    out.filter(|v| v.len() >= least)
}

fn put(node: &mut Obj, name: &str, value: impl ToGodot) {
    node.set(name, &value.to_variant());
}

fn put_real(node: &mut Obj, name: &str, value: &Variant) -> bool {
    let Some(v) = real(value) else {
        return false;
    };
    put(node, name, v);
    true
}

fn mover_key(node: &mut Obj, key: &str, value: &Variant) -> bool {
    match key {
        "motion" => {
            let Some(m) = numbers(value, 4) else {
                return false;
            };
            put(node, "_from", m[0]);
            put(node, "_to", m[1]);
            put(node, "_t0", m[2] as i64);
            put(node, "_tt", m[3]);
        }
        "spin" => {
            let Some(m) = numbers(value, 4) else {
                return false;
            };
            put(node, "_a0", m[0]);
            put(node, "_v", m[1]);
            put(node, "_t0", m[2] as i64);
            put(node, "_last_dir", m[3]);
            put(node, "_vf", m.get(4).copied().unwrap_or(m[1]));
            put(node, "_acc", m.get(5).copied().unwrap_or(0.0));
        }
        "side" => {
            let Some(side) = real(value).filter(|v| v.is_finite()) else {
                return false;
            };
            if side != 0.0 {
                put(node, "_side", side.signum());
            }
        }
        "locked" => put(node, "locked", value.booleanize()),
        "in" => put(node, "_in", value.booleanize()),
        _ => return false,
    }
    true
}

fn breakable_key(node: &mut Obj, key: &str, value: &Variant) -> bool {
    match key {
        "health" => put_real(node, "health", value),
        "broken" => {
            let broken = value.booleanize();
            if flag(node, "broken")
                && !broken
                && let Ok(mut glass) = node.get("glass").try_to::<Obj>()
            {
                glass.call("mend", &[]);
            }
            put(node, "broken", broken);
            true
        }
        _ => false,
    }
}

fn physbox_key(io: &Obj, node: &mut Obj, key: &str, value: &Variant) -> bool {
    match key {
        "pose" => {
            let Some(a) = numbers(value, 7).filter(|a| a.len() == 7) else {
                return false;
            };
            let turn = Quaternion::new(a[3] as f32, a[4] as f32, a[5] as f32, a[6] as f32);
            // A forged all-zero turn cannot be normalised.
            if !turn.is_finite() || turn.length_squared() <= 0.0 {
                return false;
            }
            let at = Vector3::new(a[0] as f32, a[1] as f32, a[2] as f32);
            let pose = Transform3D::new(Basis::from_quaternion(turn.normalized()), at);
            put(node, "_pose_target", pose);
            if !flag(node, "_has_target")
                && let Ok(mut body) = node.get("body").try_to::<Gd<Node3D>>()
            {
                body.set_transform(pose);
            }
            put(node, "_has_target", true);
            true
        }
        "motion" => {
            put(node, "motion", value.booleanize());
            node.call("_apply_motion", &[io.get("authoritative")]);
            true
        }
        _ => breakable_key(node, key, value),
    }
}

/// The keys the addon's own classes carry; false for one `node`'s class does not know.
fn stock_key(io: &Obj, node: &mut Obj, key: &str, value: &Variant) -> bool {
    if MOVER.extends(node) {
        mover_key(node, key, value)
    } else if PHYSBOX.extends(node) {
        physbox_key(io, node, key, value)
    } else if BREAKABLE.extends(node) {
        breakable_key(node, key, value)
    } else if BRUSH.extends(node) {
        match key {
            "alpha" => put(node, "alpha", int(value)),
            "solidity" => put(node, "solidity", value.stringify()),
            _ => return false,
        }
        true
    } else if NPC.extends(node) {
        key == "health" && put_real(node, "health", value)
    } else if BARRIER.extends(node) {
        if key != "stops" {
            return false;
        }
        put(node, "stops", int(value));
        true
    } else if BOMB.extends(node) {
        match key {
            "planted_by" => put(node, "planted_by", int(value)),
            "armed" => put(node, "armed", value.booleanize()),
            "spent" => put(node, "spent", value.booleanize()),
            _ => return false,
        }
        true
    } else {
        false
    }
}

fn apply_stock(io: &mut Obj, node: &mut Obj, key: &str, value: &Variant, tick: i64) -> bool {
    let own = ENTITY.own(node);
    match key {
        "enabled" => {
            let on = value.booleanize();
            put(node, "enabled", on);
            enabled_hooks(io, node, on);
        }
        "alive" => {
            let on = value.booleanize();
            let alive = if own & 4 != 0 {
                node.call("reset_alive", &[on.to_variant()]).booleanize()
            } else {
                if on && !flag(node, "alive") {
                    show(node.get("node").try_to().ok(), true, true);
                }
                on
            };
            put(node, "alive", alive);
        }
        "color" => put(node, "color", value.stringify()),
        "parent" => {
            put(node, "parentname", value.stringify());
            reparent(io, node);
        }
        _ => {
            let took = if own & 2 != 0 {
                node.call("_apply", vslice![*io, key, *value, tick])
                    .booleanize()
            } else {
                stock_key(io, node, key, value)
            };
            if !took {
                return false;
            }
        }
    }
    report(io, node, key, value.clone());
    true
}

/// `node` takes one key of the authority's state; a class that overrides `apply_state` is asked itself.
pub(super) fn apply(io: &mut Obj, node: &mut Obj, key: &str, value: &Variant, tick: i64) -> bool {
    if ENTITY.own(node) & 1 != 0 || !ENTITY.extends(node) {
        return node
            .call("apply_state", vslice![*io, key, *value, tick])
            .booleanize();
    }
    apply_stock(io, node, key, value, tick)
}

/// Draws a model or not, and makes the bodies under it solid only when it is drawn and `firm`.
fn show(model: Option<Gd<Node>>, on: bool, firm: bool) {
    let Some(model) = model else {
        return;
    };
    if let Ok(mut drawn) = model.clone().try_cast::<Node3D>() {
        drawn.set_visible(on);
    }
    solid(model, on && firm);
}

#[godot_api(secondary)]
impl GSSimMapIo {
    /// Makes the entities of the map's records, in order.
    #[func]
    fn make_entities(&self, mut io: Obj, records: AnyArray) {
        for record in records.iter_shared() {
            if let Ok(record) = record.try_to::<VarDictionary>() {
                crate::map_runtime::make(&mut io, &record);
            }
        }
    }

    #[func]
    fn spawn_record(&self, mut io: Obj, record: VarDictionary) -> Obj {
        crate::map_runtime::spawn_stock(&mut io, record.duplicate_deep())
    }

    #[func]
    fn ticks_for(&self, io: Obj, delay: f64) -> i64 {
        crate::map_queue::stock_ticks(&io, delay)
    }

    #[func]
    fn effect(&self, mut io: Obj, kind: GString, node: Obj, on: bool) {
        crate::map_shots::stock_effect(&mut io, &kind.to_string(), &node, on);
    }

    #[func]
    fn carry_body(&self, mut io: Obj, body: Variant, speed: Vector3, mover: Variant) {
        crate::map_press::stock_carry(&mut io, body, speed, &mover);
    }

    /// Records a command entity's line; a client's own commands are only ever recorded.
    #[func]
    fn record_commands(&self, mut io: Obj, node: Obj, text: GString, client: bool) {
        crate::map_runtime::commands(&mut io, &node, &text, client);
    }

    #[func]
    fn apply_entity_state(
        &self,
        mut io: Obj,
        mut node: Obj,
        key: GString,
        value: Variant,
        tick: i64,
    ) -> bool {
        apply_stock(&mut io, &mut node, &key.to_string(), &value, tick)
    }

    /// The stock classes' own keys, for a class that overrides `_apply` and calls the one it extends.
    #[func]
    fn apply_entity_key(&self, io: Obj, mut node: Obj, key: GString, value: Variant) -> bool {
        stock_key(&io, &mut node, &key.to_string(), &value)
    }

    #[func]
    fn reparent_entity(&self, mut io: Obj, mut node: Obj) {
        let _entered = crate::stock::entered(&node, "_reparent_node");
        reparent(&mut io, &mut node);
    }

    #[func]
    fn show_model(model: Option<Gd<Node>>, on: bool, firm: bool) {
        show(model, on, firm);
    }

    #[func]
    fn solid_model(model: Option<Gd<Node>>, on: bool) {
        if let Some(model) = model {
            solid(model, on);
        }
    }
}
