//! Logic and math entities run in the same ordered delivery as their outputs.
use crate::map_entities::{key, output, report};
use crate::map_movers::{flag, number};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static BRANCH: Stock = Stock::new("gs_map_branch.gd", &["_input", "_test"]);
static COMPARE: Stock = Stock::new("gs_map_compare.gd", &["_input", "_compare"]);
static COUNTER: Stock = Stock::new(
    "gs_map_counter.gd",
    &["_input", "_assign", "_bounded", "_fmt"],
);
static CASE: Stock = Stock::new(
    "gs_map_case.gd",
    &["_input", "_case", "_filled", "_fire_case"],
);
static GLOBAL: Stock = Stock::new("gs_map_global.gd", &["_input", "_state"]);
static BLEND: Stock = Stock::new("gs_map_color_blend.gd", &["_input", "_rgb", "key_float"]);
static STREAM: Stock = Stock::new(
    "gs_random_stream.gd",
    &["next_range_i", "range_i_at", "unit_at", "at"],
);

fn stock(kind: &Stock, node: &Obj) -> bool {
    kind.extends(node) && kind.own(node) == 0
}

pub(crate) fn input(
    io: &mut Obj,
    node: &mut Obj,
    name: &str,
    param: &GString,
    actor: &Variant,
) -> Option<bool> {
    if stock(&BRANCH, node) {
        let value = match name {
            "setvalue" | "setvaluetest" => param.to_float() != 0.0,
            "toggle" | "toggletest" => !flag(node, "value"),
            "test" => flag(node, "value"),
            _ => return Some(false),
        };
        node.set("value", &value.to_variant());
        if name.ends_with("test") {
            output(
                io,
                node,
                if value { "OnTrue" } else { "OnFalse" },
                actor.clone(),
                GString::new(),
            );
        }
    } else if stock(&COMPARE, node) {
        match name {
            "setvalue" | "setvaluecompare" => node.set("value", &param.to_float().to_variant()),
            "setcomparevalue" => node.set("against", &param.to_float().to_variant()),
            "compare" => (),
            _ => return Some(false),
        }
        if name.ends_with("compare") {
            let value = number(node, "value");
            let against = number(node, "against");
            let event = if value < against {
                "OnLessThan"
            } else if value > against {
                "OnGreaterThan"
            } else {
                "OnEqualTo"
            };
            let text = value.to_variant().stringify();
            output(io, node, event, actor.clone(), text.clone());
            if value != against {
                output(io, node, "OnNotEqualTo", actor.clone(), text);
            }
        }
    } else if stock(&COUNTER, node) {
        return Some(counter(io, node, name, param.to_float(), actor));
    } else if stock(&CASE, node) {
        return Some(case(io, node, name, param, actor));
    } else if stock(&GLOBAL, node) {
        return Some(global(io, node, name, param, actor));
    } else if stock(&BLEND, node) {
        if name != "invalue" {
            return Some(false);
        }
        if flag(node, "enabled") {
            blend(io, node, param.to_float(), actor);
        }
    } else {
        return None;
    }
    Some(true)
}

fn format_value(value: f64) -> GString {
    if value == value.floor() {
        (value as i64).to_variant().stringify()
    } else {
        value.to_variant().stringify()
    }
}

fn counter(io: &mut Obj, node: &mut Obj, name: &str, param: f64, actor: &Variant) -> bool {
    let value = number(node, "value");
    let raw = match name {
        "add" => value + param,
        "subtract" => value - param,
        "multiply" => value * param,
        "divide" if param != 0.0 => value / param,
        "divide" => return true,
        "setvalue" | "setvaluenofire" => param,
        "sethitmax" | "sethitmin" => {
            node.set(
                if name == "sethitmax" { "_max" } else { "_min" },
                &param.to_variant(),
            );
            return true;
        }
        "getvalue" => {
            output(io, node, "OnGetValue", actor.clone(), format_value(value));
            return true;
        }
        _ => return false,
    };
    if !flag(node, "enabled") {
        return true;
    }
    let lo = number(node, "_min");
    let hi = number(node, "_max");
    let bounded = lo != 0.0 || hi != 0.0;
    // The engine's clampf asks the low bound first, which counts when only it is set.
    let value = match bounded {
        true if raw < lo => lo,
        true if raw > hi => hi,
        _ => raw,
    };
    node.set("value", &value.to_variant());
    report(io, node, "value", value.to_variant());
    if name == "setvaluenofire" {
        return true;
    }
    output(
        io,
        node,
        "OutValue",
        actor.clone(),
        format_value(number(node, "value")),
    );
    if number(node, "_min") != 0.0 || number(node, "_max") != 0.0 {
        for (field, hit, event) in [
            (
                "_hit_max",
                number(node, "value") >= number(node, "_max"),
                "OnHitMax",
            ),
            (
                "_hit_min",
                number(node, "value") <= number(node, "_min"),
                "OnHitMin",
            ),
        ] {
            let first = hit && !flag(node, field);
            node.set(field, &hit.to_variant());
            if first {
                output(io, node, event, actor.clone(), GString::new());
            }
        }
    }
    true
}

pub(crate) fn draw(stream: &mut Obj, count: usize) -> usize {
    if STREAM.own(stream) != 0 {
        return stream
            .call("next_range_i", vslice![0i64, count as i64 - 1])
            .try_to_relaxed::<i64>()
            .unwrap_or_default() as usize;
    }
    (crate::random::next_unit(stream) * count as f64) as usize
}

fn case(io: &mut Obj, node: &mut Obj, name: &str, param: &GString, actor: &Variant) -> bool {
    let text = |n: i64| key(node, &format!("case{n:02}"));
    if name == "invalue" {
        let target = param.to_string().trim().to_lowercase();
        let mut hit = false;
        for n in 1..=16 {
            let value = text(n);
            if value.len() != 0 && value.to_string().to_lowercase() == target {
                output(
                    io,
                    node,
                    &format!("OnCase{n:02}"),
                    actor.clone(),
                    param.clone(),
                );
                hit = true;
            }
        }
        if !hit {
            output(io, node, "OnDefault", actor.clone(), param.clone());
        }
        return true;
    }
    if !matches!(name, "pickrandom" | "pickrandomshuffle") {
        return false;
    }
    let shuffle = name == "pickrandomshuffle";
    let mut bag = if shuffle {
        node.get("_bag").to::<VarArray>()
    } else {
        VarArray::new()
    };
    if bag.is_empty() {
        for n in 1..=16 {
            if text(n).len() != 0 {
                bag.push(&(n as i64).to_variant());
            }
        }
        if bag.is_empty() {
            output(io, node, "OnDefault", actor.clone(), GString::new());
            return true;
        }
        let mut stream = crate::map_timers::stream(io, node);
        if shuffle {
            for i in (1..bag.len()).rev() {
                let j = draw(&mut stream, i + 1);
                let a = bag.at(i);
                let b = bag.at(j);
                bag.set(i, &b);
                bag.set(j, &a);
            }
        } else {
            let n = bag.at(draw(&mut stream, bag.len())).to::<i64>();
            output(io, node, &format!("OnCase{n:02}"), actor.clone(), text(n));
            return true;
        }
    }
    let n = bag.pop().unwrap().to::<i64>();
    output(io, node, &format!("OnCase{n:02}"), actor.clone(), text(n));
    true
}

fn global(io: &mut Obj, node: &Obj, name: &str, param: &GString, actor: &Variant) -> bool {
    let mut globals = io.get("globals").to::<VarDictionary>();
    let label = node
        .get("keys")
        .to::<VarDictionary>()
        .get("globalstate")
        .unwrap_or_else(|| node.get("targetname"));
    let mut state = globals
        .get(&label)
        .map(|v| v.to::<VarDictionary>())
        .unwrap_or_else(|| {
            let fresh = vdict! {"on"=>false,"counter"=>0i64};
            globals.set(&label, &fresh);
            fresh
        });
    let count = state.at("counter").to::<i64>();
    let on = state.at("on").booleanize();
    match name {
        "turnon" => state.set("on", true),
        "turnoff" => state.set("on", false),
        "toggle" => state.set("on", !on),
        "remove" => {
            globals.remove(&label);
            return true;
        }
        "setcounter" | "addtocounter" => {
            let delta = param.to_float() as i64;
            let next = if name == "setcounter" {
                delta
            } else {
                count.wrapping_add(delta)
            };
            state.set("counter", next);
            output(
                io,
                node,
                "OutCounter",
                actor.clone(),
                next.to_variant().stringify(),
            );
        }
        "getcounter" => {
            output(
                io,
                node,
                "OnGetCounter",
                actor.clone(),
                count.to_variant().stringify(),
            );
            return true;
        }
        _ => return false,
    }
    report(io, node, "global", state.duplicate_shallow().to_variant());
    true
}

fn blend(io: &mut Obj, node: &mut Obj, value: f64, actor: &Variant) {
    let lo = key(node, "inmin").to_float();
    let max = key(node, "inmax");
    let hi = if max.len() == 0 { 1.0 } else { max.to_float() };
    let t = if (lo - hi).abs() < (lo.abs() * 0.00001).max(0.00001) {
        0.0
    } else {
        ((value - lo) / (hi - lo)).clamp(0.0, 1.0)
    };
    let rgb = |field: &str, default: &str| {
        let text = node
            .get("keys")
            .to::<VarDictionary>()
            .get(field)
            .map_or_else(|| GString::from(default), |v| v.stringify());
        let channels = text
            .to_string()
            .split(' ')
            .filter(|s| !s.is_empty())
            .take(3)
            .map(|s| GString::from(s).to_float() as f32 / 255.0)
            .collect::<Vec<_>>();
        if channels.len() < 3 {
            Color::BLACK
        } else {
            Color::from_rgb(channels[0], channels[1], channels[2])
        }
    };
    let color = rgb("colormin", "0 0 0").lerp(rgb("colormax", "255 255 255"), t);
    let component = |x: f32| (f64::from(x) * 255.0).round() as i64;
    let text = GString::from(&format!(
        "{} {} {}",
        component(color.r),
        component(color.g),
        component(color.b)
    ));
    node.set("out_color", &color.to_variant());
    report(io, node, "out_color", text.to_variant());
    output(io, node, "OutColor", actor.clone(), text);
}
