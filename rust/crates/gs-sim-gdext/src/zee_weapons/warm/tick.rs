//! The cover holds for the equipped weapons. The remainder can be skipped
//! when the live view equips them first, or prepared one stage at a time.
use super::{AnyArray, GSSimZeeWarm, Node, Time, prepare};
use crate::stock::Stock;
use godot::classes::{ProjectSettings, ResourceLoader};
use godot::prelude::*;

type Warm = Gd<Node>;
type Obj = Gd<Object>;
static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open", "slice_msec"]);

pub(super) fn add(warm: &mut Warm, name: &str, amount: i64) {
    let total = warm.get(name).to::<i64>() + amount;
    warm.set(name, &total.to_variant());
}

fn count(warm: &Warm, key: &str) -> i64 {
    warm.get(key).to()
}

fn release(warm: &mut Warm) {
    if !warm.get("_holding").booleanize() {
        return;
    }
    warm.set("_holding", &false.to_variant());
    let held_built = warm.get("built");
    warm.set("held_built", &held_built);
    let spent = Time::singleton().get_ticks_msec() as i64 - count(warm, "_began_msec");
    warm.set("_held_msec", &spent.to_variant());
    let key = StringName::from("weapons");
    if let Ok(mut progress) = warm.get("_progress").try_to::<Obj>() {
        progress.call("finish", vslice![key]);
    }
    if let Ok(mut gate) = warm.get("_gate").try_to::<Obj>()
        && gate.is_instance_valid()
    {
        gate.call("release", vslice![key]);
    }
}

pub(super) fn report(warm: &Warm) {
    if let Ok(mut progress) = warm.get("_progress").try_to::<Obj>() {
        let total = warm.get("_arts").to::<AnyArray>().len() as i64;
        progress.call(
            "report",
            vslice![StringName::from("weapons"), count(warm, "_next"), total],
        );
    }
}

pub(super) fn to_play(warm: &mut Warm) {
    release(warm);
    let mut later = warm.get("_later").to::<AnyArray>();
    if warm.get("_threaded").booleanize() && !pending() {
        prepare::request(warm, &later);
    }
    warm.set("_arts", &later.duplicate_shallow().to_variant());
    later.clear();
    warm.set("_next", &0i64.to_variant());
    let wait_frames_value = warm.get("play_delay_frames");
    warm.set("_wait_frames", &wait_frames_value);
}

fn pending() -> bool {
    ProjectSettings::singleton()
        .get_setting("gs_cloud/late_groups/pending")
        .booleanize()
}

fn finish(this: &Gd<GSSimZeeWarm>, warm: &mut Warm) {
    let mut pending = warm.get("_pending").to::<VarDictionary>();
    let mut loader = ResourceLoader::singleton();
    for path in pending.keys_array().iter_shared() {
        crate::threaded_load::get(&mut loader, &path.to::<GString>());
    }
    pending.clear();
    for name in ["_held", "_jobs", "_redo"] {
        warm.get(name).to::<AnyArray>().clear();
    }
    if let Some(mut tree) = warm.get_tree_or_null() {
        let callback = this.callable("frame").bindv(&varray![&*warm]);
        if tree.is_connected("process_frame", &callback) {
            tree.disconnect("process_frame", &callback);
        }
    }
    if let Ok(mut spare) = warm.get("_spare").try_to::<Gd<Node>>()
        && spare.is_instance_valid()
    {
        spare.queue_free();
    }
    warm.set("_spare", &Variant::nil());
    if let Ok(mut live) = warm.get("_live").try_to::<Obj>()
        && live.is_instance_valid()
    {
        let callback = this.callable("equipped").bindv(&varray![&*warm]);
        if live.is_connected("model_ready", &callback) {
            live.disconnect("model_ready", &callback);
        }
    }
    warm.set("_live", &Variant::nil());
    release(warm);
    warm.queue_free();
}

fn budget(gate: &mut Obj, base: i64) -> i64 {
    if !GATE.extends(gate) || GATE.own(gate) & 2 != 0 {
        return gate.call("slice_msec", vslice![base]).to();
    }
    if open(gate) {
        return base;
    }
    let os = godot::classes::Os::singleton();
    let mut wide = gate.get("cover_slice_msec").to::<i64>();
    for arg in os
        .get_cmdline_args()
        .as_slice()
        .iter()
        .chain(os.get_cmdline_user_args().as_slice())
    {
        if let Some(value) = arg.to_string().strip_prefix("--cover-slice-msec=") {
            wide = value.parse().unwrap_or(0);
        }
    }
    if wide < 0 {
        wide = if os.has_feature("web") && !os.has_feature("threads") {
            24
        } else {
            0
        };
    }
    base.max(wide)
}

fn open(gate: &mut Obj) -> bool {
    if GATE.extends(gate) && GATE.own(gate) & 1 == 0 {
        gate.get("_state").to::<i64>() == 2
    } else {
        gate.call("is_open", &[]).booleanize()
    }
}

pub(super) fn play(this: &Gd<GSSimZeeWarm>, warm: &mut Warm, gate: &mut Obj) {
    if !open(gate) || pending() {
        let wait_frames_now = warm.get("play_delay_frames");
        warm.set("_wait_frames", &wait_frames_now);
        return;
    }
    if count(warm, "_wait_frames") > 0 {
        add(warm, "_wait_frames", -1);
        return;
    }
    if let Ok(stage) = warm.get("_play_warm").try_to::<Obj>()
        && stage.is_instance_valid()
        && stage.get("_started").booleanize()
        && !stage.get("_done").booleanize()
    {
        return;
    }
    if !warm.get("_jobs").to::<VarArray>().is_empty() {
        let until = Time::singleton().get_ticks_usec()
            + (warm.get("play_slice_msec").to::<f64>() * 1000.) as u64;
        prepare::step(warm, until);
        return;
    }
    let mut redo = warm.get("_redo").to::<VarArray>();
    let art = if let Some(art) = redo.pop() {
        art.to::<Obj>()
    } else {
        let arts = warm.get("_arts").to::<AnyArray>();
        let equipped = warm.get("_equipped").to::<VarDictionary>();
        let mut index = count(warm, "_next") as usize;
        let art = loop {
            let Some(row) = arts.get(index) else {
                finish(this, warm);
                return;
            };
            let art = row.to::<Obj>();
            if !equipped.contains_key(&art.get("model_path")) {
                break art;
            }
            index += 1;
            add(warm, "promoted", 1);
            add(warm, "_next", 1);
        };
        if !prepare::ready(warm, &art) {
            add(warm, "waits", 1);
            return;
        }
        add(warm, "_next", 1);
        if !warm.get("play_build").booleanize() {
            add(warm, "later_cached", prepare::cache(&art));
            return;
        }
        add(warm, "built", 1);
        add(warm, "later_built", 1);
        art
    };
    prepare::build(warm, art);
    let wait_frames = warm.get("play_gap_frames");
    warm.set("_wait_frames", &wait_frames);
}

pub(super) fn frame(this: &Gd<GSSimZeeWarm>, warm: &mut Warm) {
    add(warm, "frames", 1);
    let gate = warm
        .get("_gate")
        .try_to::<Obj>()
        .ok()
        .filter(Gd::is_instance_valid);
    let spare = warm
        .get("_spare")
        .try_to::<Obj>()
        .ok()
        .filter(Gd::is_instance_valid);
    let (Some(mut gate), Some(_)) = (gate, spare) else {
        finish(this, warm);
        return;
    };
    if !warm.get("_holding").booleanize() {
        play(this, warm, &mut gate);
        return;
    }
    let slice = budget(&mut gate, count(warm, "_slice_msec"));
    let until = Time::singleton().get_ticks_usec() + slice.max(1) as u64 * 1000;
    let first = count(warm, "_next");
    let arts = warm.get("_arts").to::<AnyArray>();
    let jobs = warm.get("_jobs").to::<VarArray>();
    let mut redo = warm.get("_redo").to::<VarArray>();
    while Time::singleton().get_ticks_usec() < until {
        if !jobs.is_empty() {
            prepare::step(warm, until);
            continue;
        }
        if let Some(art) = redo.pop() {
            prepare::build(warm, art.to());
            continue;
        }
        let Some(art) = arts.get(count(warm, "_next") as usize) else {
            break;
        };
        let art = art.to::<Obj>();
        if !prepare::ready(warm, &art) {
            add(warm, "waits", 1);
            break;
        }
        prepare::build(warm, art);
        add(warm, "_next", 1);
        add(warm, "built", 1);
    }
    if count(warm, "_next") as usize >= arts.len() && jobs.is_empty() && redo.is_empty() {
        to_play(warm);
        if warm.get("_arts").to::<AnyArray>().is_empty() {
            finish(this, warm);
        }
    } else if count(warm, "_next") != first {
        report(warm);
    }
}
