//! Arena pack's watched reload: take the magazine out, compose the support hand's motion and cue the gun's sounds.
use super::{aw_view, rig_hooks::GSSimRigHooks, sounds, world_shot};
use crate::feed_cover::GSSimFeedCover;
use crate::reload_seq::GSSimReloadSequence;
use crate::stock::Stock;
use crate::world_awake::GSSimWorldAwake;
use crate::world_reload::GSSimWorldReload;
use godot::classes::{MeshInstance3D, Script, Skeleton3D};
use godot::prelude::*;
type Obj = Gd<Object>;
type Gun = Gd<Node3D>;
static RELOAD: Stock = Stock::new(
    "aw_world_model_reload.gd",
    &[
        "_open_sequence",
        "_close_sequence",
        "_compose_reload",
        "_hand_over_cover",
        "_in_holder_space",
    ],
);
static FIT: Stock = Stock::new("aw_world_model_fit.gd", &["_detach_magazine"]);
static HEARD: Stock = Stock::new("aw_world_model.gd", &["_hear_reload"]);
static VOICE: Stock = Stock::new("aw_reload_heard.gd", &["begin"]);
const DRIVER: &str = "res://addons/fc_weapons/view/aw_world_reload.gd";
const PARTS: &str = "res://addons/fc_weapons/view/aw_reload_parts.gd";
const CARVE: &str = "res://addons/fc_weapons/view/aw_mag_carve.gd";
const AUDIO: &str = "res://addons/fc_weapons/view/aw_reload_heard.gd";

fn node(model: &Gun, key: &str) -> Option<Gun> {
    model.get(key).try_to().ok()
}
fn child(root: &Gun, name: &GString) -> Option<Gun> {
    root.find_child_ex(name)
        .owned(false)
        .done()?
        .try_cast()
        .ok()
}
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}

pub(super) fn detach(model: &mut Gun) {
    if !FIT.extends(model) || FIT.own(model) != 0 {
        model.call("_detach_magazine", &[]);
        return;
    }
    stock_detach(model)
}

fn stock_detach(model: &mut Gun) {
    if !model.get("_mag").is_nil() || !model.get("_support_local").to::<Vector3>().is_finite() {
        return;
    }
    let (Some(weapon), Ok(art)) = (node(model, "_weapon"), model.get("_art").try_to::<Obj>())
    else {
        return;
    };
    let hide = art.get("hide_during_reload").to::<StringName>();
    let mag = if hide.is_empty() {
        let Some(mut carve) = script(CARVE) else {
            return;
        };
        let path = art.get("model_path");
        let area = carve
            .call("recall", &vslice![path, art.get("reload")])
            .to::<Aabb>();
        if area.size == Vector3::ZERO {
            return;
        }
        let key = carve.call("key_of", &vslice![path, area]);
        let whole = carve.call("takes_whole", &vslice![path]);
        let Some(holder) = node(model, "_holder") else {
            return;
        };
        carve
            .call(
                "carve",
                &vslice![weapon, holder, Transform3D::IDENTITY, area, key, whole],
            )
            .try_to::<Gun>()
            .ok()
    } else {
        let dressed = model.get("_dressed").to::<VarDictionary>();
        let own = child(&weapon, &GString::from(&hide));
        let mag = own.and_then(|own| {
            let hidden = dressed
                .get("hidden")
                .is_some_and(|v| v.to::<VarArray>().contains(&own.to_variant()));
            if hidden {
                dressed
                    .get("magazine")?
                    .try_to::<Gun>()
                    .ok()
                    .filter(Gd::is_instance_valid)
            } else {
                Some(own)
            }
        });
        model.set("_mag_own", &mag.is_some().to_variant());
        mag
    };
    model.set("_mag", &mag.to_variant());
    if let Some(mag) = mag {
        model.set("_mag_local", &mag.get_transform().to_variant());
        if hide.is_empty() {
            model.call("_apply_shadows", &[]);
        }
    }
}

fn local(model: &mut Gun, part: &Gun) -> Transform3D {
    if RELOAD.own(model) & 16 != 0 {
        return model.call("_in_holder_space", &vslice![part]).to();
    }
    let mut at = Transform3D::IDENTITY;
    let mut node = Some(part.clone().upcast::<Node>());
    let holder = node_id(model, "_holder");
    while let Some(parent) = node {
        if Some(parent.instance_id()) == holder {
            break;
        }
        if let Ok(piece) = parent.clone().try_cast::<Node3D>() {
            at = piece.get_transform() * at
        }
        node = parent.get_parent();
    }
    at
}

fn node_id(model: &Gun, key: &str) -> Option<InstanceId> {
    node(model, key).map(|node| node.instance_id())
}

fn centre(mag: &Gun) -> Vector3 {
    let mut bounds = None;
    let mut queue = vec![(mag.clone().upcast::<Node>(), Transform3D::IDENTITY)];
    while let Some((node, at)) = queue.pop() {
        if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>()
            && mesh.get_mesh().is_some()
        {
            let part = at * mesh.get_aabb();
            bounds = Some(bounds.map_or(part, |old: Aabb| old.merge(part)));
        }
        for child in node.get_children().iter_shared() {
            let part = child
                .clone()
                .try_cast::<Node3D>()
                .map_or(at, |node| at * node.get_transform());
            queue.push((child, part));
        }
    }
    bounds.map_or(Vector3::ZERO, |box_| box_.position + box_.size * 0.5)
}

fn compose(model: &mut Gun, def: &Obj, weapon: &Gun, art: &Obj, mag: Option<&Gun>) -> Option<Obj> {
    if RELOAD.own(model) & 4 != 0 {
        return model.call("_compose_reload", &vslice![def]).try_to().ok();
    }
    let support = model.get("_support_local").to::<Vector3>();
    if !support.is_finite() || model.get("_round_native").booleanize() {
        return None;
    }
    let mut script = script("res://addons/fc_weapons/view/aw_reload_sequence.gd")?;
    if script.call("style_of", &vslice![art]).to::<StringName>() == "generic" {
        return None;
    }
    let to_aim = weapon.get_transform();
    let muzzle = to_aim * world_shot::local_muzzle(model, art);
    let rows = art
        .get("reload")
        .to::<VarDictionary>()
        .get("anchors")
        .map_or_else(VarDictionary::new, |v| v.to());
    let well = mag
        .filter(|_| !rows.contains_key("well"))
        .map(|mag| local(model, mag) * centre(mag));
    let mut anchors = script
        .call(
            "anchors_for",
            &vslice![
                Vector3::ZERO,
                support,
                muzzle,
                well,
                rows,
                Transform3D::IDENTITY
            ],
        )
        .to::<VarDictionary>();
    anchors.set(StringName::from("to_aim"), to_aim);
    anchors.set(StringName::from("model_scale"), to_aim.basis.get_scale().x);
    let mut seq = script.call("new", &[]).try_to::<Obj>().ok()?;
    seq.set("drop_always", &true.to_variant());
    let magazine = def.get("magazine").to::<i64>().max(1);
    let left = if def.get("reload_per_round").booleanize() {
        magazine - 1
    } else {
        0
    };
    seq.call("compose", &vslice![art, anchors, magazine, left]);
    (!seq.get("phases").to::<VarArray>().is_empty()).then_some(seq)
}

fn driver(model: &Gun) -> Option<Gd<Node>> {
    let mut class = script(DRIVER)?;
    if let Ok(driver) = class.get("_shared").try_to::<Gd<Node>>()
        && driver.is_instance_valid()
    {
        return Some(driver);
    }
    class
        .call("shared", &vslice![model.get_tree()])
        .try_to()
        .ok()
}

fn hand(model: &Gun, on: bool) {
    if let Ok(ticker) = model.get("_awake_by").try_to::<Obj>()
        && let Ok(mut awake) = ticker.get("awake").try_to::<Gd<GSSimWorldAwake>>()
    {
        awake
            .bind_mut()
            .set_reload_hand(model.get("_awake_slot").to(), on)
    }
}

fn cover(
    model: &mut Gun,
    weapon: &Gun,
    core: &mut Gd<GSSimWorldReload>,
    slot: i64,
    row: &VarDictionary,
) {
    if RELOAD.own(model) & 8 != 0 {
        model.call("_hand_over_cover", &vslice![core]);
        return;
    }
    let Some(cover) = row
        .get("cover")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    GSSimFeedCover::lift(Some(weapon.clone()), cover.clone());
    let Some(lid) = child(weapon, &"feed_cover".into()) else {
        return;
    };
    model.set("_seq_covered", &true.to_variant());
    let coords = cover.get("hinge").map_or_else(VarArray::new, |v| v.to());
    let value = |i| {
        coords
            .get(i)
            .map_or(0.0, |v| v.try_to_relaxed::<f32>().unwrap_or_default())
    };
    let pivot = Vector3::new(value(0), value(1), value(2));
    let open = cover
        .get("open")
        .map_or(0.0, |v| v.try_to_relaxed::<f64>().unwrap_or_default());
    core.bind_mut().set_cover(slot, lid.clone(), pivot, open);
    let Some(mount) =
        child(weapon, &"socket_optic".into()).filter(|node| node.has_meta("aw_optic_rest"))
    else {
        return;
    };
    let mut body = Transform3D::IDENTITY;
    let mut up = lid.get_parent();
    while let Some(parent) = up {
        if parent.instance_id() == weapon.instance_id() {
            break;
        }
        if let Ok(node) = parent.clone().try_cast::<Node3D>() {
            body = node.get_transform() * body
        }
        up = parent.get_parent();
    }
    let rest = mount.get_meta("aw_optic_rest").to();
    core.bind_mut().set_optic(slot, mount, rest, body);
}

fn drum(weapon: &Gun, core: &mut Gd<GSSimWorldReload>, slot: i64, row: &VarDictionary) {
    let Some(drum) = row
        .get("drum")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let Some(piece) = drum.get("node").and_then(|v| child(weapon, &v.stringify())) else {
        return;
    };
    let breaks = drum.contains_key("hinge");
    let Some(line) = drum
        .get(if breaks { "hinge" } else { "axis" })
        .and_then(|v| v.try_to::<VarArray>().ok())
    else {
        return;
    };
    if line.len() < 2 {
        return;
    }
    let x = line.at(0).try_to_relaxed::<f32>().unwrap_or_default();
    let y = line.at(1).try_to_relaxed::<f32>().unwrap_or_default();
    let (pivot, axis) = if breaks {
        (Vector3::new(0.0, x, y), Vector3::RIGHT)
    } else {
        (Vector3::new(x, y, 0.0), Vector3::BACK)
    };
    let rest = piece.get_transform();
    core.bind_mut().set_drum(slot, piece, rest, pivot, axis);
}

pub(super) fn open(model: &mut Gun) -> bool {
    if !RELOAD.extends(model) || RELOAD.own(model) & 1 != 0 {
        return model.call("_open_sequence", &[]).booleanize();
    }
    stock_open(model).is_some()
}

fn stock_open(model: &mut Gun) -> Option<()> {
    close(model);
    let def = aw_view::model_definition(model.upcast_ref())?;
    let ticks = def.get("reload_ticks").to::<i64>();
    if ticks <= 0 || !model.is_inside_tree() {
        return None;
    }
    let driver = driver(model)?;
    let mut core = driver.get("core").try_to::<Gd<GSSimWorldReload>>().ok()?;
    let weapon = node(model, "_weapon")?;
    let mut holder = node(model, "_holder")?;
    let art = model.get("_art").try_to::<Obj>().ok()?;
    let mag = node(model, "_mag");
    let mut seq = compose(model, &def, &weapon, &art, mag.as_ref())?;
    let twin = if seq.get("_composed").booleanize() && !seq.get("_own_samplers").booleanize() {
        seq.clone().try_cast::<GSSimReloadSequence>().ok()?
    } else {
        seq.call("native_sequence", &[])
            .try_to::<Gd<GSSimReloadSequence>>()
            .ok()?
    };
    let mut factory = script(PARTS)?;
    let mut parts = VarArray::new();
    let mut attached = model.get("_seq_parts").to::<Array<Gun>>();
    for prop in seq.get("props").to::<VarArray>().iter_shared() {
        let row = prop.to::<VarDictionary>();
        let part = if mag.is_some() && row.get("own").is_some_and(|v| v.booleanize()) {
            None
        } else {
            factory
                .call("build", &[row.at("part")])
                .try_to::<Gun>()
                .ok()
        };
        if let Some(mut part) = part.clone() {
            part.set_visible(false);
            holder.add_child(&part);
            attached.push(&part);
        }
        parts.push(&part.to_variant());
    }
    let rate = def.get("authored_tick_rate").to::<i64>();
    let period = (ticks as f64 / if rate > 0 { rate as f64 } else { 64.0 }).max(0.4);
    let person =
        crate::aw_world_ticks::person(model).filter(|_| model.get("_person_grips").booleanize());
    model.set("_seq_driver", &driver.to_variant());
    let slot = core.bind_mut().open(
        model.clone(),
        holder,
        person.clone(),
        twin,
        parts,
        seq.get("prop_scale").to(),
        period,
        def.get("reload_per_round").booleanize(),
    );
    model.set("_seq_slot", &slot.to_variant());
    if let Some(mag) = mag {
        let seated = local(model, &mag);
        let carried = Transform3D::new(seated.basis, seated.basis * (-centre(&mag)));
        core.bind_mut()
            .set_own(slot, mag, model.get("_mag_local").to(), carried);
    }
    if let Some(person) = person
        && crate::aw_world_ticks::arm_reach(model, &person) > 0.0
        && let Ok(skeleton) = model.get("_arm_skeleton").try_to::<Gd<Skeleton3D>>()
        && let Some(shoulder) = model.get("_arm_bones").to::<PackedInt32Array>().get(0)
    {
        core.bind_mut()
            .set_arm(slot, skeleton, shoulder, model.get("_arm_rest").to());
    }
    let row = art.get("reload").to::<VarDictionary>();
    cover(model, &weapon, &mut core, slot, &row);
    drum(&weapon, &mut core, slot, &row);
    hand(model, true);
    Some(())
}

pub(super) fn close(model: &mut Gun) {
    if !RELOAD.extends(model) || RELOAD.own(model) & 2 != 0 {
        model.call("_close_sequence", &[]);
        return;
    }
    stock_close(model)
}

fn stock_close(model: &mut Gun) {
    let slot = model.get("_seq_slot").to::<i64>();
    if slot < 0 {
        return;
    }
    if let Ok(driver) = model.get("_seq_driver").try_to::<Gd<Node>>()
        && driver.is_instance_valid()
        && let Ok(mut core) = driver.get("core").try_to::<Gd<GSSimWorldReload>>()
    {
        core.bind_mut().close(slot);
    }
    model.set("_seq_slot", &(-1i64).to_variant());
    let mut parts = model.get("_seq_parts").to::<Array<Gun>>();
    for mut part in parts.iter_shared() {
        if part.is_instance_valid() {
            part.queue_free()
        }
    }
    parts.clear();
    if model.get("_seq_covered").booleanize()
        && let Some(weapon) = node(model, "_weapon").filter(Gd::is_instance_valid)
    {
        GSSimFeedCover::seat(Some(weapon));
    }
    model.set("_seq_covered", &false.to_variant());
    hand(model, false);
}

pub(super) fn hear(model: &mut Gun) {
    if !HEARD.extends(model) || HEARD.own(model) != 0 {
        model.call("_hear_reload", &[]);
        return;
    }
    stock_hear(model)
}

fn stock_hear(model: &mut Gun) {
    let mut heard = if let Ok(heard) = model.get("_heard").try_to::<Gd<Node>>() {
        heard
    } else {
        let Some(mut class) = script(AUDIO) else {
            return;
        };
        let Ok(heard) = class.call("new", &[]).try_to::<Gd<Node>>() else {
            return;
        };
        model.set("_heard", &heard.to_variant());
        model.add_child(&heard);
        heard
    };
    let id = model.get("_id").to::<StringName>();
    let art = model.get("_art");
    if !VOICE.extends(&heard) || VOICE.own(&heard) != 0 {
        heard.call("begin", &vslice![model, id, art]);
        return;
    }
    begin(&mut heard, model, id, art)
}

fn begin(heard: &mut Gd<Node>, model: &mut Gun, id: StringName, art: Variant) {
    let fields = [
        ("_gun", model.to_variant()),
        ("_id", id.to_variant()),
        ("_clock", 0.0f64.to_variant()),
        ("_next", 0i64.to_variant()),
        ("_plan", VarArray::new().to_variant()),
        ("_shell_at", f64::INFINITY.to_variant()),
        ("_in_at", f64::INFINITY.to_variant()),
    ];
    for (name, value) in fields {
        heard.set(name, &value)
    }
    let def = aw_view::model_definition(model.upcast_ref())
        .filter(|def| def.get("reload_ticks").to::<i64>() > 0);
    heard.set_process(def.is_some());
    let Some(def) = def else { return };
    let rate = def.get("authored_tick_rate").to::<i64>();
    let rate = if rate > 0 { rate as f64 } else { 64.0 };
    let seconds = def.get("reload_ticks").to::<i64>() as f64 / rate;
    heard.set("_seconds", &seconds.to_variant());
    if def.get("reload_per_round").booleanize() {
        heard.set("_shell_every", &seconds.to_variant());
        heard.set(
            "_shell_at",
            &(def.get("reload_start_ticks").to::<i64>() as f64 / rate).to_variant(),
        );
        return;
    }
    let plans = heard
        .get_script()
        .map_or_else(VarDictionary::new, |script| script.get("_plans").to());
    let plan = plans.get(&id).unwrap_or_else(|| {
        heard.call("_plan_for", &vslice![id, art, def.get("magazine"), seconds])
    });
    heard.set("_plan", &plan);
    if plan.to::<VarArray>().is_empty() {
        if let Some(mut fx) = world_shot::world_fx(model) {
            sounds::play(
                &mut fx,
                &id,
                model.get_global_position(),
                sounds::Handling::Reload("reload_out".into()),
            );
        }
        heard.set("_in_at", &(seconds * 0.9).to_variant());
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_hear_reload(mut model: Gun) {
        stock_hear(&mut model)
    }
    #[func]
    fn aw_begin_audio(mut heard: Gd<Node>, mut model: Gun, id: StringName, art: Variant) {
        begin(&mut heard, &mut model, id, art)
    }
    #[func]
    fn aw_detach_magazine(mut model: Gun) {
        stock_detach(&mut model)
    }
    #[func]
    fn aw_open_sequence(mut model: Gun) -> bool {
        stock_open(&mut model).is_some()
    }
    #[func]
    fn aw_close_sequence(mut model: Gun) {
        stock_close(&mut model)
    }
}
