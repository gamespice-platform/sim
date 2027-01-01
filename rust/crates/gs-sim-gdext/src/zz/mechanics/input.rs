//! Inputs from the use ray and from the map's output queue share the same
//! mover and volume state. The queue preserves the actor through nested fires.
use super::*;
use crate::game_frame::obj;
use crate::stock::Stock;
use crate::zz::hazards::table;
use crate::zz_tick::{Obj, flag as enabled, int};

static INPUT: Stock = Stock::new(
    "zz_mechanics.gd",
    &[
        "_own_input",
        "_apply_input",
        "_mover_input",
        "_volume_input",
        "_toggle_input",
        "_press",
        "_set_locked",
        "_open_to",
        "_toggle",
        "_set_toggle",
        "_set_push",
        "_logic_tick",
        "_copy_door_input",
        "_note_unsupported",
    ],
);
static PUSH: Stock = Stock::new("gs_map_push.gd", &["velocity"]);

pub(super) fn note(owner: &mut Obj, what: String) {
    let mut notes = table(owner, "_unsupported_seen");
    if notes.contains_key(what.as_str()) {
        return;
    }
    if INPUT.own(owner) & 8192 != 0 {
        owner.call("_note_unsupported", vslice![what.as_str()]);
    } else {
        notes.set(what.as_str(), true);
    }
}

fn changed(owner: &mut Obj, row: &VarDictionary) {
    let index = whole(row, "idx");
    table(owner, "_told").set(index, true);
    owner.emit_signal("state_changed", vslice![index]);
}

fn lock(owner: &mut Obj, row: &mut VarDictionary, value: bool) {
    if INPUT.own(owner) & 64 != 0 {
        owner.call("_set_locked", vslice![*row, value]);
        return;
    }
    if flag(row, "locked") == value {
        return;
    }
    row.set("locked", value);
    changed(owner, row);
}

fn open(owner: &mut Obj, row: &mut VarDictionary, dir: i64, tick: i64) {
    if INPUT.own(owner) & 128 != 0 {
        owner.call("_open_to", vslice![*row, dir, tick]);
        return;
    }
    if flag(row, "locked") {
        return;
    }
    let Some(mover) = Mover::read(row.clone(), whole(row, "idx")) else {
        return;
    };
    let old = whole(row, "dir");
    let fraction = mover.fraction(tick, rate_of(owner));
    if old == dir || old == 0 && ((dir > 0 && fraction >= 1.) || (dir < 0 && fraction <= 0.)) {
        return;
    }
    row.set("close_at", -1_i64);
    turn(owner, &mover, dir, tick);
}

fn toggle(owner: &mut Obj, row: &mut VarDictionary, tick: i64) {
    if INPUT.own(owner) & 256 != 0 {
        owner.call("_toggle", vslice![*row, tick]);
        return;
    }
    let dir = whole(row, "dir");
    let opening = dir > 0 || dir == 0 && real(row, "from", 0.) >= 1.;
    open(owner, row, if opening { -1 } else { 1 }, tick);
}

fn press(owner: &mut Obj, row: &mut VarDictionary, tick: i64) {
    if INPUT.own(owner) & 32 != 0 {
        owner.call("_press", vslice![*row, tick]);
        return;
    }
    if flag(row, "locked") || tick < whole(row, "ready") {
        return;
    }
    let wait = real(row, "wait", 0.);
    let ready = if wait < 0. {
        i32::MAX as i64
    } else {
        tick + (wait * rate_of(owner)).round() as i64
    };
    row.set("ready", ready);
    let entity = whole(row, "entity");
    fire(owner, entity, "OnPressed", tick);
    fire(owner, entity, "OnIn", tick);
}

fn mover(owner: &mut Obj, mut row: VarDictionary, name: &str, tick: i64) {
    if INPUT.own(owner) & 4 != 0 {
        owner.call("_mover_input", vslice![row, name, tick]);
        return;
    }
    let kind = row.get("kind").unwrap_or_default().stringify().to_string();
    let button = matches!(kind.as_str(), "button" | "rotate_button");
    match name {
        "lock" => lock(owner, &mut row, true),
        "unlock" => {
            lock(owner, &mut row, false);
            row.set("ready", 0_i64);
        }
        "press" | "use" | "trigger" => {
            if button {
                press(owner, &mut row, tick);
            } else {
                toggle(owner, &mut row, tick);
            }
        }
        "open" | "startforward" => {
            if !button {
                open(owner, &mut row, 1, tick);
            }
        }
        "close" | "startbackward" => {
            if !button {
                open(owner, &mut row, -1, tick);
            }
        }
        "toggle" => toggle(owner, &mut row, tick),
        "stop" => {
            if whole(&row, "dir") != 0
                && let Some(mover) = Mover::read(row.clone(), whole(&row, "idx"))
            {
                turn(owner, &mover, 0, tick);
            }
        }
        _ => {
            let class = row
                .get("mv")
                .and_then(object)
                .map_or_else(String::new, |mv| {
                    mv.get("classname").stringify().to_string()
                });
            note(owner, format!("{class} input {name}"));
        }
    }
}

fn push(owner: &mut Obj, row: &mut VarDictionary, velocity: Vector3) {
    if INPUT.own(owner) & 1024 != 0 {
        owner.call("_set_push", vslice![*row, velocity]);
        return;
    }
    let length = velocity.length();
    let speed = ((length * 10.).round() as i64).clamp(0, 4095);
    let yaw = (velocity.z.atan2(velocity.x).to_degrees().round() as i64).rem_euclid(360);
    let pitch = (((velocity.y / length.max(0.0001))
        .clamp(-1., 1.)
        .asin()
        .to_degrees()
        .round() as i64)
        + 90)
        .clamp(0, 180);
    let packed = (1 << 29) | speed | (yaw << 12) | (pitch << 21);
    if packed == whole(row, "packed") {
        return;
    }
    let yaw = (yaw as f32).to_radians();
    let pitch = ((pitch - 90) as f32).to_radians();
    let velocity = Vector3::new(
        pitch.cos() * yaw.cos(),
        pitch.sin(),
        pitch.cos() * yaw.sin(),
    ) * (speed as f32 / 10.);
    row.set("packed", packed);
    row.set("push", velocity);
    changed(owner, row);
}

fn switch(owner: &mut Obj, mut row: VarDictionary, name: &str, param: &Variant, volume: bool) {
    if INPUT.own(owner) & (if volume { 8 } else { 16 }) != 0 {
        if volume {
            owner.call("_volume_input", vslice![row, name]);
        } else {
            owner.call("_toggle_input", vslice![row, name, *param]);
        }
        return;
    }
    let kind = row.get("kind").unwrap_or_default().stringify().to_string();
    let value = match name {
        "enable" => true,
        "disable" => false,
        "turnon" if !volume => true,
        "turnoff" if !volume => false,
        "toggle" => !flag(&row, "enabled"),
        _ => {
            #[cfg(feature = "movers")]
            if !volume
                && let Some(mut io) = obj(owner, "_vol_io")
                && let Some(mut node) = table(&io, "_by_index")
                    .get(whole(&row, "entity"))
                    .and_then(object)
                && crate::map_entities::accept(
                    &mut io,
                    &mut node,
                    &name.to_variant(),
                    param,
                    &Variant::nil(),
                    &Variant::nil(),
                )
            {
                if PUSH.extends(&node) {
                    let velocity = if PUSH.own(&node) != 0 {
                        node.call("velocity", &[]).to()
                    } else {
                        read::<Vector3>(&node, "direction")
                            * number(&node.get("speed")).unwrap_or_default() as f32
                    };
                    push(owner, &mut row, velocity);
                }
                return;
            }
            note(
                owner,
                format!("{} input {name}", if volume { "volume" } else { &kind }),
            );
            return;
        }
    };
    if flag(&row, "enabled") == value {
        return;
    }
    if !volume && INPUT.own(owner) & 512 != 0 {
        owner.call("_set_toggle", vslice![row, value]);
        return;
    }
    row.set("enabled", value);
    if volume {
        return;
    }
    #[cfg(feature = "movers")]
    if let Some(mut io) = obj(owner, "_vol_io")
        && let Some(mut node) = table(&io, "_by_index")
            .get(whole(&row, "entity"))
            .and_then(object)
    {
        crate::map_entities::enable(&mut io, &mut node, value);
    }
    if matches!(kind.as_str(), "push" | "gravity") {
        changed(owner, &row);
    }
}

pub(super) fn apply(owner: &mut Obj, entity: i64, input: &str, param: &Variant, tick: i64) {
    if !INPUT.extends(owner) || INPUT.own(owner) & 2 != 0 {
        owner.call("_apply_input", vslice![entity, input, *param, tick]);
        return;
    }
    let Some(entry) = table(owner, "_by_entity")
        .get(entity)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        note(owner, format!("entity {entity}"));
        return;
    };
    let index = whole(&entry, "i");
    let name = input.to_lowercase();
    let kind = entry
        .get("type")
        .unwrap_or_default()
        .stringify()
        .to_string();
    let value = match kind.as_str() {
        "cmover" => table(owner, "_cmovers").get(index),
        "mover" if !enabled(owner, "_doors_only") => {
            crate::zz_asks::list(owner, "_movers").get(index as usize)
        }
        "volume" => crate::zz_asks::list(owner, "_volumes").get(index as usize),
        "toggle" => crate::zz_asks::list(owner, "_toggles").get(index as usize),
        _ => None,
    };
    let Some(row) = value.and_then(|v| v.try_to::<VarDictionary>().ok()) else {
        return;
    };
    if matches!(kind.as_str(), "mover" | "cmover") {
        mover(owner, row, &name, tick);
    } else {
        switch(owner, row, &name, param, kind == "volume");
    }
}

#[cfg(feature = "movers")]
fn copy_door(owner: &mut Obj, node: &Obj, input: &str, actor: &Variant) -> bool {
    if INPUT.own(owner) & 4096 != 0 {
        return owner
            .call("_copy_door_input", vslice![*node, input, *actor])
            .booleanize();
    }
    if !table(owner, "_copies").contains_key(int(node, "index"))
        || !matches!(
            node.get("classname").to_string().to_lowercase().as_str(),
            "func_door" | "func_door_rotating" | "func_movelinear"
        )
    {
        return false;
    }
    match input.to_lowercase().as_str() {
        "open" | "toggle" => {
            let Some(mut io) = obj(owner, "_logic") else {
                return false;
            };
            for output in ["OnOpen", "OnFullyOpen"] {
                crate::map_entities::output(&mut io, node, output, actor.clone(), GString::new());
            }
            true
        }
        "close" => true,
        _ => false,
    }
}

pub(crate) fn dispatch(call: &Callable, args: &[Variant]) -> Option<bool> {
    if call.get_bound_arguments_count() != 0 || call.method_name()? != "_own_input" {
        return None;
    }
    let mut owner = call.object()?;
    if !INPUT.extends(&owner) || INPUT.own(&owner) & 1 != 0 {
        return None;
    }
    let [node, input, param, actor, _] = args else {
        return None;
    };
    Some(own(&mut owner, &object(node.clone())?, input, param, actor))
}

fn own(owner: &mut Obj, node: &Obj, input: &Variant, param: &Variant, actor: &Variant) -> bool {
    let entity = int(&node, "index");
    if !table(&owner, "_by_entity").contains_key(entity) {
        #[cfg(feature = "movers")]
        return copy_door(owner, node, &input.to_string(), actor);
        #[cfg(not(feature = "movers"))]
        return owner
            .call("_copy_door_input", vslice![node, input, actor])
            .booleanize();
    }
    let keep = owner.get("_activator");
    if actor.try_to::<Vector3>().is_ok() {
        owner.set("_activator", actor);
    }
    let busy = int(&owner, "_logic_busy");
    owner.set("_logic_busy", &(busy + 1).to_variant());
    let tick = if INPUT.own(&owner) & 2048 != 0 {
        owner.call("_logic_tick", &[]).to()
    } else {
        int(&owner, "_logic_base") + obj(&owner, "_logic").map_or(0, |io| int(&io, "now"))
    };
    apply(owner, entity, &input.stringify().to_string(), param, tick);
    owner.set("_logic_busy", &busy.to_variant());
    owner.set("_activator", &keep);
    true
}

#[godot_api(secondary)]
impl GSSimZzMechanics {
    #[func]
    fn own_input(
        node: Obj,
        input: GString,
        param: GString,
        actor: Variant,
        _caller: Variant,
        mut owner: Obj,
    ) -> bool {
        own(
            &mut owner,
            &node,
            &input.to_variant(),
            &param.to_variant(),
            &actor,
        )
    }

    #[cfg(feature = "movers")]
    #[func]
    fn copy_door(mut owner: Obj, node: Obj, input: GString, actor: Variant) -> bool {
        let _entered = crate::stock::entered(&owner, "_copy_door_input");
        copy_door(&mut owner, &node, &input.to_string(), &actor)
    }
    #[func]
    fn input(mut owner: Obj, entity: i64, name: GString, param: GString, tick: i64) {
        let _entered = crate::stock::entered(&owner, "_apply_input");
        apply(
            &mut owner,
            entity,
            &name.to_string(),
            &param.to_variant(),
            tick,
        );
    }
}
