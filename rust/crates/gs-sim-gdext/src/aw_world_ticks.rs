//! One ticker per tree. Models enter it once, sleep off-list, and return only for a change.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::{Engine, MeshInstance3D, ProjectSettings, Skeleton3D};
use godot::prelude::*;

use crate::game_frame::{num, obj};
use crate::names::{names, read, read_array, write};
use crate::stock::Stock;
use crate::world_awake::GSSimWorldAwake;

type Gun = Gd<Node3D>;
type Ticker = Gd<Node>;
type Awake = Gd<GSSimWorldAwake>;
static MODEL: Stock = Stock::new(
    "aw_world_model.gd",
    &[
        "_runs_stopped",
        "_person",
        "_show_in_hand",
        "_tell_arm",
        "_awake_rest",
        "_wake",
        "_clear_magazine",
        "_pull_awake",
        "_tell_parts",
        "_run_stopped",
        "_unpark",
        "set_ticking",
        "_nothing_moves",
    ],
);
names!(Keys {
    central = "_central", wanted = "_tick_wanted", parked = "_parked", ticked = "_ticked_frame",
    models = "_models", late = "_late", idle = "_idle", idle_by = "_idle_by",
    awake_by = "_awake_by", slot = "_awake_slot", waking = "_waking", count = "_waking_count",
    owner = "_owner_cache", owner_ok = "_owner_ok", grips = "_person_grips", cache = "person_cache",
    swing, hold = "set_hold", support = "set_support_grip", weapon = "_weapon", attachments = "_attachments",
    spent = "_spent", deferred = "_deferred", wait = "_late_wait", reload = "_reloading",
    blend = "_reload_blend", magazine = "_mag", carry = "_carry", wall = "wall_response",
    skeleton = "_arm_skeleton", bones = "_arm_bones", rest = "_arm_rest", support_sent = "_support_sent",
    own_mag = "_mag_own", mag_local = "_mag_local", by_hand
});
thread_local! { static KEYS: Keys = Keys::default(); }

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimAwWorldModelNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimAwWorldModelNode {
    fn process(&mut self, _delta: f64) {
        if Engine::singleton().is_editor_hint() {
            return;
        }
        let mut model = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        KEYS.with(|k| {
            if !read::<bool>(&model, &k.wanted) && !runs_stopped(&mut model, k) {
                model.set_process(false);
                return;
            }
            let Some(ticks) = ticker(&model) else {
                return;
            };
            model.set_process(false);
            if !read::<bool>(&model, &k.central) {
                write(&mut model, &k.central, true);
                queue(&ticks, &model, k);
            }
        });
    }
}

#[godot_api]
impl GSSimAwWorldModelNode {
    #[func(gd_self)]
    fn _runs_stopped(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "_runs_stopped");
        let mut model = this.upcast::<Node3D>();
        KEYS.with(|k| runs_stopped(&mut model, k))
    }

    #[func(gd_self)]
    fn _person(this: Gd<Self>) -> Option<Gd<Object>> {
        let _entered = crate::stock::entered(&this, "_person");
        person(&mut this.upcast())
    }

    #[func(gd_self)]
    fn _arm_reach(this: Gd<Self>, owner: Gd<Object>) -> f64 {
        arm_reach(&mut this.upcast(), &owner)
    }

    #[func(gd_self)]
    fn _tell_parts(this: Gd<Self>) {
        tell_parts_stock(&this.upcast());
    }

    #[func(gd_self)]
    fn _wake(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_wake");
        KEYS.with(|k| wake(&mut this.upcast(), k));
    }

    #[func(gd_self)]
    fn _show_in_hand(this: Gd<Self>, shown: bool) {
        let _entered = crate::stock::entered(&this, "_show_in_hand");
        show(&mut this.upcast(), shown);
    }
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimAwWorldTicks {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimAwWorldTicks {
    fn process(&mut self, delta: f64) {
        let ticks = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        KEYS.with(|k| {
            let frame = Engine::singleton().get_process_frames() as i64;
            let mut late = read_array(&ticks, &k.late);
            if !late.is_empty() && !pending() {
                let waiting = late.iter_shared().collect::<Vec<_>>();
                late.clear();
                for row in waiting {
                    if let Ok(mut model) = row.try_to::<Gun>() {
                        wake(&mut model, k);
                    }
                }
            }
            step_resting(&ticks, frame, k);
            let Some(awake) = core(&ticks) else { return };
            if let Ok(mut spares) = ticks.get("_spares").try_to::<Gd<godot::classes::Script>>()
                && spares.get("wanted").booleanize()
                && num(&spares.clone().upcast(), "built_frame") as i64 != frame
            {
                crate::port_arena_weapons::spares::pump(&mut spares);
            }
            GSSimWorldAwake::frame(awake, delta);
        });
    }
}

#[godot_api]
impl GSSimAwWorldTicks {
    #[func(gd_self)]
    fn read_awake(this: Gd<Self>, mut model: Gun, slot: i64, left: bool) {
        if let Some(awake) = core(&this.upcast()) {
            KEYS.with(|k| pull(&awake, &mut model, slot, left, k));
        }
    }

    #[func(gd_self)]
    fn _drop_awake(this: Gd<Self>, mut model: Gun, slot: i64) {
        let ticks = this.upcast();
        KEYS.with(|k| drop_slot(&ticks, &mut model, slot, k));
    }

    #[func(gd_self)]
    fn advance_awake(this: Gd<Self>, delta: f64) {
        if let Some(awake) = core(&this.upcast()) {
            GSSimWorldAwake::frame(awake, delta);
        }
    }

    #[func(gd_self)]
    fn hand_step(this: Gd<Self>, mut model: Gun) {
        let ticks: Ticker = this.upcast();
        KEYS.with(|k| {
            if obj(&model.clone().upcast(), "_awake_by")
                .is_some_and(|owner| owner.instance_id() == ticks.instance_id())
            {
                return;
            }
            wake(&mut model, k);
            hand_over(&ticks, &mut model, k);
        });
    }
}

fn ticker(model: &Gun) -> Option<Ticker> {
    use godot::classes::node::ProcessMode;
    let mut tree = model.get_tree_or_null()?;
    let key = "fc_weapons_world_ticks";
    if tree.has_meta(key)
        && let Ok(ticks) = tree.get_meta(key).try_to::<Ticker>()
    {
        return Some(ticks);
    }
    let mut script = model.get("_ticker_type").try_to::<Gd<Object>>().ok()?;
    let mut ticks = script.call("new", &[]).try_to::<Ticker>().ok()?;
    ticks.set_name("AwWorldTicks");
    ticks.set_process_mode(ProcessMode::ALWAYS);
    crate::tree_root::of(&tree)?.call_deferred("add_child", &[ticks.to_variant()]);
    tree.set_meta(key, &ticks.to_variant());
    Some(ticks)
}

fn core(ticks: &Ticker) -> Option<Awake> {
    ticks.get("awake").try_to().ok()
}

fn pending() -> bool {
    ProjectSettings::singleton()
        .get_setting("gs_cloud/late_groups/pending")
        .try_to_relaxed::<bool>()
        .unwrap_or(false)
}

fn runs_stopped(model: &mut Gun, k: &Keys) -> bool {
    if MODEL.own(model) & 1 != 0 {
        return model.call("_runs_stopped", &[]).booleanize();
    }
    model.is_visible_in_tree()
        && (read::<bool>(model, &k.deferred)
            || (read::<bool>(model, &k.wait) && model.get(&k.weapon).is_nil())
            || read::<bool>(model, &k.reload)
            || read::<f64>(model, &k.blend) > 0.0
            || !model.get(&k.magazine).is_nil())
}

fn queue(ticks: &Ticker, model: &Gun, k: &Keys) {
    let mut models: Array<Option<Gd<Node>>> = read(ticks, &k.models);
    models.push(model);
}

fn step_resting(ticks: &Ticker, frame: i64, k: &Keys) {
    let rows = read_array(ticks, &k.models);
    if rows.is_empty() {
        return;
    }
    let mut models: Array<Option<Gd<Node>>> = read(ticks, &k.models);
    let listed = rows.len();
    let mut kept = 0;
    for index in 0..listed {
        let Ok(node) = rows.at(index).try_to::<Gd<Node>>() else {
            continue;
        };
        if !node.is_instance_valid() {
            continue;
        }
        let Ok(mut model) = node.clone().try_cast::<Node3D>() else {
            continue;
        };
        if !read::<bool>(&model, &k.central) || !model.get(&k.awake_by).is_nil() {
            continue;
        }
        if !read::<bool>(&model, &k.wanted) && !runs_stopped(&mut model, k) {
            write(&mut model, &k.parked, true);
            continue;
        }
        if !model.is_inside_tree() {
            idle(ticks, &mut model, k);
            continue;
        }
        if model.can_process() {
            write(&mut model, &k.ticked, frame);
            if hand_over(ticks, &mut model, k) {
                continue;
            }
        }
        if kept != index {
            models.set(kept, &node);
        }
        kept += 1;
    }
    // A deferred build can add a gun while we visit the previous entries.
    for index in listed..models.len() {
        if let Ok(node) = rows.at(index).try_to::<Gd<Node>>() {
            models.set(kept, &node);
        } else {
            continue;
        }
        kept += 1;
    }
    models.resize(kept, Gd::<Node>::null_arg());
}

fn idle(ticks: &Ticker, model: &mut Gun, k: &Keys) {
    write(model, &k.idle_by, ticks.clone());
    let mut idle: VarDictionary = read(ticks, &k.idle);
    idle.set(model.instance_id().to_i64(), true);
}

fn hand_over(ticks: &Ticker, model: &mut Gun, k: &Keys) -> bool {
    if read::<bool>(model, &k.wait) {
        if pending() {
            let mut late: Array<Option<Gd<Node>>> = read(ticks, &k.late);
            if !late.contains(&*model) {
                late.push(&*model);
            }
        } else {
            crate::gs_weapon::aw_build::late(model);
        }
    }
    if read::<bool>(model, &k.deferred) {
        crate::gs_weapon::aw_build::deferred(model);
        if read::<bool>(model, &k.deferred) {
            return false;
        }
    }
    if !model.get("_built").booleanize()
        || model.get("_holder").is_nil()
        || model.get(&k.weapon).is_nil()
    {
        idle(ticks, model, k);
        return true;
    }
    let person = person(model);
    if let Some(owner) = &person {
        let carry = owner.get("carry");
        let current = model.get(&k.carry);
        if carry != current || (!current.is_nil() && model.get("_carry_for") != model.get("_id")) {
            crate::gs_weapon::aw_hold::tell(model, Some(owner.clone()));
        }
    } else {
        model.set(&k.carry, &Variant::nil());
    }
    if person.is_none() && !read::<bool>(model, &k.wall) && !read::<bool>(model, &k.wait) {
        idle(ticks, model, k);
        return true;
    }
    let Some(mut awake) = core(ticks) else {
        return false;
    };
    let mut waking: Array<Option<Gd<Node>>> = read(ticks, &k.waking);
    if waking.is_empty() {
        awake.bind_mut().set_shared_keys(
            model.get("_support_keys_native").to(),
            model.get("_inspect_keys_native").to(),
        );
    }
    let Some(slot) = open(&mut awake, model, person, k) else {
        return false;
    };
    if slot as usize >= waking.len() {
        waking.resize(slot as usize + 1, Gd::<Node>::null_arg());
    }
    waking.set(slot as usize, &*model);
    let count = read::<i64>(ticks, &k.count);
    write(&mut ticks.clone(), &k.count, count + 1);
    write(model, &k.awake_by, ticks.clone());
    write(model, &k.slot, slot);
    parts(&mut awake, model, slot, k);
    true
}

fn open(awake: &mut Awake, model: &mut Gun, person: Option<Gd<Object>>, k: &Keys) -> Option<i64> {
    let holder = model.get("_holder").try_to::<Gun>().ok()?;
    let weapon = model.get(&k.weapon).try_to::<Gun>().ok()?;
    let carry = model.get(&k.carry).try_to::<Gd<Object>>().ok();
    let two = model.get("_two_art").booleanize() && read::<bool>(model, &k.grips);
    let support = if two {
        model.get("_support_local").to()
    } else {
        Vector3::ZERO
    };
    let slot = awake.bind_mut().open(
        model.clone(),
        holder,
        weapon.clone(),
        person.clone(),
        carry.clone(),
        two,
        support,
        read(model, &k.support_sent),
    );
    if carry.is_none() {
        awake.bind_mut().set_free_hand(
            slot,
            model.get("wall_tilt_per_m").to(),
            model.get("_wall_amount").to(),
            model.get("_wall_was").to(),
        );
    }
    if let Some(owner) = &person {
        if !owner.has_signal("sprint_shown_changed") {
            awake.bind_mut().set_polled(slot);
        } else {
            let mut owner = owner.clone();
            let callback = model.callable("_on_person_sprint");
            if !owner.is_connected("sprint_shown_changed", &callback) {
                owner.connect("sprint_shown_changed", &callback);
            }
        }
        if two && arm_reach(model, owner) > 0.0 {
            bind_arm(awake, model, slot, k);
        }
    }
    if read::<bool>(model, &k.wall) {
        if !model.get("_wall_carrier_known").booleanize() {
            model.call("_know_wall_carrier", &[]);
        }
        let facing = person
            .and_then(|owner| owner.try_cast::<Node3D>().ok())
            .unwrap_or_else(|| model.clone());
        awake.bind_mut().set_wall_probe(
            slot,
            facing,
            model.get("_wall_carrier").to(),
            model.get("wall_mask").to(),
            model.get("wall_max_pull").to(),
            model.get("_muzzle_native").to(),
        );
    }
    bind_bipod(awake, model, &weapon, slot);
    let mut core = awake.bind_mut();
    core.set_art(
        slot,
        model.get("_rest_native").to(),
        model.get("_sprint_offset_native").to(),
        model.get("_sprint_rotation_native").to(),
    );
    if model.get("_round_native").booleanize() {
        core.set_reload_dip(slot, Vector3::new(0.0, -0.015, 0.005));
    }
    let mut values = [0.0; 22];
    for (index, key) in [
        "_action",
        "_action_seconds",
        "_action_hides",
        "_kick",
        "_reloading",
        "_reload_blend",
        "_reload_time",
        "_reload_period",
        "_inspect",
        "_inspect_shown",
        "_inspect_told",
        "_inspect_was_on",
        "_sprint",
        "_sprint_was_on",
        "wall_response",
        "wall_rate",
        "_wall_clock",
        "_wall_target",
        "_carry_wall",
        "_action_release",
        "_action_back",
        "_action_back_scale",
    ]
    .iter()
    .enumerate()
    {
        let value = model.get(*key);
        values[index] = value
            .try_to_relaxed::<f64>()
            .unwrap_or_else(|_| f64::from(u8::from(value.booleanize())));
    }
    if carry.is_none() {
        values[18] = model.get("_wall_amount").to();
    }
    core.set_state(
        slot,
        PackedFloat64Array::from(values.as_slice()),
        model.get("_action_keys_native").to(),
    );
    if model.get("_seq_slot").to::<i64>() >= 0 {
        core.set_reload_hand(slot, true);
    }
    Some(slot)
}

fn bind_bipod(awake: &mut Awake, model: &mut Gun, weapon: &Gun, slot: i64) {
    if model.get("_bipod_for") != weapon.to_variant() {
        model.set("_bipod_for", &weapon.to_variant());
        let bipod = weapon
            .find_child_ex("bipod")
            .owned(false)
            .done()
            .and_then(|node| node.try_cast::<Node3D>().ok());
        let rest = bipod
            .as_ref()
            .map_or(Transform3D::IDENTITY, |node| node.get_transform());
        let hinge = bipod
            .clone()
            .and_then(|node| node.try_cast::<MeshInstance3D>().ok())
            .and_then(|mesh| mesh.get_mesh())
            .map_or(Vector3::INF, |mesh| {
                let bounds = mesh.get_aabb();
                let size = bounds.size;
                rest * (bounds.position + Vector3::new(size.x * 0.5, size.y, size.z * 0.5))
            });
        model.set("_bipod", &bipod.to_variant());
        model.set("_bipod_rest", &rest.to_variant());
        model.set("_bipod_hinge", &hinge.to_variant());
    }
    if let Ok(bipod) = model.get("_bipod").try_to::<Gun>() {
        awake.bind_mut().set_bipod(
            slot,
            bipod,
            model.get("_bipod_rest").to(),
            model.get("_bipod_hinge").to(),
        );
    }
}

fn parts(awake: &mut Awake, model: &Gun, slot: i64, k: &Keys) {
    let mut core = awake.bind_mut();
    if model.get("_seq_slot").to::<i64>() < 0
        && let Ok(magazine) = model.get(&k.magazine).try_to::<Gun>()
    {
        core.set_magazine(slot, magazine, read(model, &k.mag_local));
    }
    core.set_parts(
        slot,
        (read::<bool>(model, &k.reload) || read::<f64>(model, &k.blend) > 0.0)
            && model.get("_round_native").booleanize(),
    );
}

pub(crate) fn person(model: &mut Gun) -> Option<Gd<Object>> {
    KEYS.with(|k| {
        if MODEL.own(model) & 2 != 0 {
            return model.call("_person", &[]).try_to().ok();
        }
        if let Ok(owner) = model.get(&k.owner).try_to::<Gd<Node>>()
            && ((read::<bool>(model, &k.owner_ok) && read::<bool>(model, &k.cache))
                || owner.is_ancestor_of(&*model))
        {
            write(model, &k.owner_ok, true);
            return Some(owner.upcast());
        }
        model.set(&k.owner, &Variant::nil());
        write(model, &k.owner_ok, false);
        let mut parent = model.get_parent();
        for _ in 0..10 {
            let node = parent?;
            if node.has_method(&k.swing) && node.has_method(&k.hold) {
                write(model, &k.owner, node.clone());
                write(model, &k.owner_ok, true);
                write(model, &k.grips, node.has_method(&k.support));
                return Some(node.upcast());
            }
            parent = node.get_parent();
        }
        None
    })
}

fn pull(awake: &Awake, model: &mut Gun, slot: i64, left: bool, k: &Keys) {
    if left {
        model.set(&k.awake_by, &Variant::nil());
        write(model, &k.slot, -1_i64);
    }
    let bound = awake.bind();
    let state = bound.state(slot);
    let values = state.as_slice();
    if values.is_empty() {
        return;
    }
    for (field, index) in [
        ("_action", 0),
        ("_kick", 3),
        ("_reload_blend", 5),
        ("_reload_time", 6),
        ("_inspect", 8),
        ("_inspect_shown", 9),
        ("_sprint", 12),
        ("_wall_clock", 16),
        ("_wall_target", 17),
    ] {
        model.set(field, &values[index].to_variant());
    }
    for (field, index) in [
        ("_inspect_told", 10),
        ("_inspect_was_on", 11),
        ("_sprint_was_on", 13),
    ] {
        model.set(field, &(values[index] != 0.0).to_variant());
    }
    if model.get(&k.carry).is_nil() {
        model.set("_wall_amount", &values[18].to_variant());
        model.set("_wall_was", &(values[18] > 0.0).to_variant());
        model.set("_carry_wall", &0.0.to_variant());
    } else {
        model.set("_carry_wall", &values[18].to_variant());
    }
    write(model, &k.support_sent, bound.support_sent(slot));
}

fn drop_slot(ticks: &Ticker, model: &mut Gun, slot: i64, k: &Keys) {
    let Some(mut awake) = core(ticks) else { return };
    let mut waking: Array<Option<Gd<Node>>> = read(ticks, &k.waking);
    if slot < 0
        || slot as usize >= waking.len()
        || read_array(ticks, &k.waking).at(slot as usize).is_nil()
    {
        return;
    }
    pull(&awake, model, slot, true, k);
    awake.bind_mut().close(slot);
    waking.set(slot as usize, Gd::<Node>::null_arg());
    let count = read::<i64>(ticks, &k.count);
    write(&mut ticks.clone(), &k.count, count - 1);
}

fn unrest(ticks: &Ticker, model: &mut Gun, k: &Keys) {
    let mut idle: VarDictionary = read(ticks, &k.idle);
    idle.remove(model.instance_id().to_i64());
    if read::<bool>(model, &k.wanted) {
        queue(ticks, model, k);
    } else {
        write(model, &k.parked, true);
    }
}

pub(crate) fn pull_awake(model: &mut Gun) {
    if MODEL.own(model) & 128 != 0 {
        model.call("_pull_awake", &[]);
        return;
    }
    KEYS.with(|k| {
        if let Ok(ticks) = model.get(&k.awake_by).try_to::<Ticker>()
            && let Some(awake) = core(&ticks)
        {
            let slot = read(model, &k.slot);
            pull(&awake, model, slot, false, k);
        }
    })
}

pub(crate) fn tell_parts(model: &mut Gun) {
    if MODEL.own(model) & 256 != 0 {
        model.call("_tell_parts", &[]);
        return;
    }
    tell_parts_stock(model);
}

fn tell_parts_stock(model: &Gun) {
    KEYS.with(|k| {
        if let Ok(ticks) = model.get(&k.awake_by).try_to::<Ticker>()
            && let Some(mut awake) = core(&ticks)
        {
            parts(&mut awake, model, read(model, &k.slot), k);
        }
    })
}

pub(crate) fn set_ticking(model: &mut Gun, on: bool) {
    if !MODEL.extends(model) || MODEL.own(model) & 2048 != 0 {
        model.call("set_ticking", vslice![on]);
        return;
    }
    KEYS.with(|k| {
        if !on && read::<bool>(model, &k.wanted) && !model.get(&k.awake_by).is_nil() {
            pull_awake(model);
            let still = if MODEL.own(model) & 4096 != 0 {
                model.call("_nothing_moves", &[]).booleanize()
            } else {
                model.get("_kick").to::<f64>() <= 0.00001
                    && model.get("_action").to::<f64>() >= 1.0
                    && model.get("_sprint").to::<f64>() <= 0.0
                    && !model.get("_sprint_was_on").booleanize()
                    && read::<f64>(model, &k.blend) <= 0.0
                    && !read::<bool>(model, &k.reload)
                    && model.get("_inspect_shown").to::<f64>() <= 0.0
                    && !model.get("_inspect_was_on").booleanize()
                    && model.get(&k.magazine).is_nil()
            };
            if !still
                || ["_wall_target", "_carry_wall", "_wall_amount"]
                    .iter()
                    .any(|name| model.get(*name).to::<f64>() != 0.0)
            {
                wake(model, k);
            }
        }
        write(model, &k.wanted, on);
        if !on
            && model.is_visible()
            && model.get("_built").booleanize()
            && !model.get("_holder").is_nil()
            && model.is_inside_tree()
        {
            crate::gs_weapon::aw_hold::rest(model);
        }
        if let Ok(ticks) = model.get(&k.awake_by).try_to::<Ticker>()
            && let Some(mut awake) = core(&ticks)
        {
            awake.bind_mut().set_on(read(model, &k.slot), on);
        } else if !read::<bool>(model, &k.central) {
            let active = on || runs_stopped(model, k);
            model.set_process(active);
        } else if on && read::<bool>(model, &k.parked) {
            write(model, &k.parked, false);
            if let Some(ticks) = ticker(model) {
                queue(&ticks, model, k)
            }
        }
    })
}

pub(crate) fn run_stopped(model: &mut Gun) {
    if MODEL.own(model) & 512 != 0 {
        model.call("_run_stopped", &[]);
        return;
    }
    KEYS.with(|k| {
        if read::<bool>(model, &k.wanted) || !runs_stopped(model, k) {
            return;
        }
        if !read::<bool>(model, &k.central) {
            model.set_process(true);
            return;
        }
        if !read::<bool>(model, &k.parked) {
            return;
        }
        if MODEL.own(model) & 1024 != 0 {
            model.call("_unpark", &[]);
            return;
        }
        write(model, &k.parked, false);
        if let Some(ticks) = ticker(model) {
            queue(&ticks, model, k)
        }
    })
}

fn wake(model: &mut Gun, k: &Keys) {
    if MODEL.own(model) & 32 != 0 {
        model.call("_wake", &[]);
        return;
    }
    if let Ok(ticks) = model.get(&k.awake_by).try_to::<Ticker>() {
        let slot = read(model, &k.slot);
        drop_slot(&ticks, model, slot, k);
        if read::<bool>(&ticks, &k.by_hand) {
            write(model, &k.central, false);
            model.set_process(true);
        } else {
            unrest(&ticks, model, k);
        }
    }
    if let Ok(ticks) = model.get(&k.idle_by).try_to::<Ticker>() {
        model.set(&k.idle_by, &Variant::nil());
        unrest(&ticks, model, k);
    }
}

pub(crate) fn lost(model: &mut Gun) {
    KEYS.with(|k| wake(model, k));
}

pub(crate) fn rest(model: &mut Gun, slot: i64) {
    if MODEL.own(model) & 16 != 0 {
        model.call("_awake_rest", &[]);
        return;
    }
    KEYS.with(|k| {
        let Ok(ticks) = model.get(&k.awake_by).try_to::<Ticker>() else {
            return;
        };
        let Some(awake) = core(&ticks) else { return };
        pull(&awake, model, slot, false, k);
        if model.get(&k.carry).is_nil()
            && !read::<bool>(model, &k.wall)
            && !read::<bool>(model, &k.deferred)
            && !read::<bool>(model, &k.wait)
            && person(model).is_none()
        {
            drop_slot(&ticks, model, slot, k);
            idle(&ticks, model, k);
        }
    });
}

pub(crate) fn show(model: &mut Gun, visible: bool) {
    if MODEL.own(model) & 4 != 0 {
        model.call("_show_in_hand", &[visible.to_variant()]);
        return;
    }
    KEYS.with(|k| {
        let shown = visible && !read::<bool>(model, &k.spent);
        let set = |mut part: Gun| {
            if part.is_visible() != shown {
                part.set_visible(shown);
            }
        };
        if let Ok(weapon) = model.get(&k.weapon).try_to::<Gun>() {
            set(weapon);
        }
        for part in read_array(model, &k.attachments).iter_shared() {
            if let Ok(part) = part.try_to::<Gun>() {
                set(part);
            }
        }
    });
}

pub(crate) fn magazine(model: &mut Gun) {
    KEYS.with(|k| {
        if MODEL.own(model) & 64 == 0 && model.get(&k.magazine).is_nil() {
            return;
        }
        if MODEL.own(model) & 64 != 0 || !read::<bool>(model, &k.own_mag) {
            model.call("_clear_magazine", &[]);
            return;
        }
        if let Ok(mut mag) = model.get(&k.magazine).try_to::<Gun>() {
            mag.set_transform(read(model, &k.mag_local));
        }
        model.set(&k.magazine, &Variant::nil());
        write(model, &k.own_mag, false);
    });
}

pub(crate) fn tell_arm(awake: &mut Awake, model: &mut Gun, slot: i64) {
    if MODEL.own(model) & 8 != 0 {
        model.call("_tell_arm", &[awake.to_variant(), slot.to_variant()]);
        return;
    }
    let Some(owner) = person(model) else { return };
    if arm_reach(model, &owner) <= 0.0 {
        return;
    }
    KEYS.with(|k| bind_arm(awake, model, slot, k));
}

fn bind_arm(awake: &mut Awake, model: &Gun, slot: i64, k: &Keys) {
    let Ok(skeleton) = model.get(&k.skeleton).try_to::<Gd<Skeleton3D>>() else {
        return;
    };
    let bones: PackedInt32Array = read(model, &k.bones);
    awake
        .bind_mut()
        .set_arm(slot, skeleton, i64::from(bones[0]), read(model, &k.rest));
}

pub(crate) fn arm_reach(model: &mut Gun, owner: &Gd<Object>) -> f64 {
    if !owner.has_method("skeleton") {
        return 0.0;
    }
    static FIGURE: Stock = Stock::new("gs_humanoid_figure.gd", &["skeleton"]);
    let skeleton = if FIGURE.extends(owner) && FIGURE.own(owner) == 0 {
        owner.get("_skeleton")
    } else {
        owner.clone().call("skeleton", &[])
    };
    let Ok(sk) = skeleton.try_to::<Gd<Skeleton3D>>() else {
        return 0.0;
    };
    KEYS.with(|k| {
        if model.get(&k.skeleton) != sk.to_variant() {
            let shoulder = sk.find_bone("UpperArm.L");
            let wrist = sk.find_bone("Middle1.L");
            write(model, &k.skeleton, sk.clone());
            write(
                model,
                &k.bones,
                PackedInt32Array::from([shoulder, wrist].as_slice()),
            );
            let mut length = 0.0;
            if shoulder >= 0 && wrist >= 0 {
                let mut bone = wrist;
                while bone >= 0 && bone != shoulder {
                    length += f64::from(sk.get_bone_rest(bone).origin.length());
                    bone = sk.get_bone_parent(bone);
                }
            }
            write(model, &k.rest, length);
        }
        read::<f64>(model, &k.rest)
            * 1.25
            * 0.93
            * f64::from(sk.get_global_transform().basis.get_scale().x)
    })
}
