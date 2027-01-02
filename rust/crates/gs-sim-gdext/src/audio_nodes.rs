//! Native engine entry points for ambience, positional body sounds and speech.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
pub(crate) mod follow;
use crate::{
    ambience::GSSimAmbience,
    audio::GSSimAudioSteps,
    audio_desk::GSSimAudioDesk,
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{
    classes::{Script, Time},
    prelude::*,
};
type Obj = Gd<Object>;
thread_local! {
    static REGISTRY: Option<Gd<Script>> = try_load::<Script>("res://addons/gs_core/core/gs_registry.gd").ok();
    static COST: Option<Gd<Script>> = try_load::<Script>("res://addons/gs_core/profile/gs_frame_cost.gd").ok();
}
fn manager(owner: &mut Gd<Node>) -> Option<Obj> {
    if let Ok(manager) = owner.get("manager").try_to::<Obj>() {
        return Some(manager);
    }
    let manager = REGISTRY.with(|script| {
        script
            .as_ref()?
            .get("_services")
            .try_to::<VarDictionary>()
            .ok()?
            .get(&StringName::from("gs_audio"))?
            .try_to::<Obj>()
            .ok()
    })?;
    owner.set("manager", &manager.to_variant());
    Some(manager)
}

fn charge(system: &str, run: impl FnOnce()) {
    let cost = COST.with(|script| {
        script
            .as_ref()
            .filter(|s| s.get("enabled").booleanize())
            .cloned()
    });
    let Some(cost) = cost else {
        run();
        return;
    };
    let start = Time::singleton().get_ticks_usec() as i64;
    run();
    let elapsed = Time::singleton().get_ticks_usec() as i64 - start;
    let key = StringName::from(system);
    let mut rows = cost.get("_rows").to::<VarDictionary>();
    let mut row: PackedInt64Array = rows
        .get(&key)
        .map_or_else(|| PackedInt64Array::from([0, 0, 0]), |v| v.to());
    row[0] += elapsed;
    row[1] += 1;
    row[2] = row[2].max(elapsed);
    rows.set(&key, &row);
    if cost.get("trace").booleanize() {
        crate::gs_core::frame_cost::trace(key.to_string(), start, elapsed);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimAmbienceNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimAmbienceNode {
    /// One frame's work with the caller's own delta (a suite that steps the clock).
    #[func(gd_self)]
    fn step_frame(this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimAmbienceNode.step_frame");
        ambience_frame(this.upcast(), delta);
    }
}
#[godot_api]
impl INode for GSSimAmbienceNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        ambience_frame(node, delta);
    }
}
fn ambience_frame(mut node: Gd<Node>, delta: f64) {
    static MOOD: Stock = Stock::new("gs_ambience.gd", &["advance"]);
    let mood = MOOD.extends(&node);
    if mood && MOOD.own(&node) != 0 {
        node.call("advance", vslice![delta]);
        return;
    }
    if manager(&mut node).is_none() {
        return;
    }
    let Ok(native) = node.get("_native").try_to::<Gd<GSSimAmbience>>() else {
        return;
    };
    if mood {
        native.bind().mood_step(node, delta);
    } else {
        native.bind().bed_step(node, delta);
    }
}

fn steps(owner: &mut Gd<Node>, native: &mut Gd<GSSimAudioSteps>, bodies: &VarDictionary) {
    let keys = bodies.keys_array();
    let mut state = PackedFloat64Array::new();
    let mut grounded = VarArray::new();
    for key in keys.iter_shared() {
        let row = bodies.at(&key).to::<VarDictionary>();
        let last = row.at("last").to::<Vector3>();
        for value in [
            last.x as f64,
            last.y as f64,
            last.z as f64,
            crate::game_frame::float(&row.at("travelled")),
            crate::game_frame::float(&row.at("air")),
            if row.at("grounded").booleanize() {
                1.
            } else {
                0.
            },
        ] {
            state.push(value);
        }
        let opts = row.at("opts").to::<VarDictionary>();
        grounded.push(&opts.get("grounded").unwrap_or_default());
    }
    owner.set("_native_keys", &keys.to_variant());
    native.bind_mut().steps_load(keys, state, grounded);
}

/// Who is in water, in the order of the keys the load kept.
fn wet_steps(owner: &mut Gd<Node>, native: &mut Gd<GSSimAudioSteps>) {
    let water = owner.get("_wet").to::<godot::builtin::AnyDictionary>();
    let mut wet = PackedByteArray::new();
    for key in owner.get("_native_keys").to::<VarArray>().iter_shared() {
        wet.push(
            water
                .get(&key)
                .map_or(0, |v| if v.booleanize() { 2 } else { 1 }),
        );
    }
    native.bind_mut().splash_load(wet);
}

fn slides(owner: &mut Gd<Node>, native: &mut Gd<GSSimAudioSteps>, bodies: &mut VarDictionary) {
    static SURF: Stock = Stock::new("gs_audio_surf.gd", &["_is_surfer"]);
    // The stock question about a surfer is answered by the probe; an override of it is asked.
    let probed = SURF.extends(owner) && SURF.own(owner) == 0;
    let mut keys = VarArray::new();
    let mut last = PackedVector3Array::new();
    let mut on = PackedByteArray::new();
    let mut sliding = VarArray::new();
    let mut surfers = PackedByteArray::new();
    for key in bodies.keys_array().iter_shared() {
        if key.try_to::<Gd<Node3D>>().is_err() {
            let row = bodies.at(&key);
            if let Ok(handle) = row.call("get", vslice!["handle", 0i64]).try_to::<i64>()
                && handle != 0
                && let Some(mut audio) = obj(&owner.clone().upcast(), "manager")
            {
                stop(&mut audio, handle);
            }
            bodies.remove(&key);
            continue;
        }
        let row = bodies.at(&key);
        let probe = row.call("get", vslice!["sliding"]);
        let surfer = probed
            && probe.to::<Callable>()
                == Callable::from_object_method(owner, "_is_surfer").bindv(&varray![&key]);
        keys.push(&key);
        last.push(row.call("get", vslice!["last"]).to::<Vector3>());
        on.push(u8::from(row.call("get", vslice!["on", false]).booleanize()));
        sliding.push(&probe);
        surfers.push(u8::from(surfer));
    }
    owner.set("_native_keys", &keys.to_variant());
    native
        .bind_mut()
        .slide_load(keys, last, on, sliding, surfers);
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimBodyAudioNode {
    base: Base<Node>,
    #[var(set=set_surf_rules)]
    surf_rules: Option<Gd<RefCounted>>,
    /// Names the ground for `surface_under()` asked outside the tick.
    pub(super) asker: Option<Gd<GSSimAudioSteps>>,
}
#[godot_api]
impl GSSimBodyAudioNode {
    #[func]
    fn set_surf_rules(&mut self, rules: Option<Gd<RefCounted>>) {
        crate::calls::hit("GSSimBodyAudioNode.set_surf_rules");
        if self.surf_rules == rules {
            return;
        }
        self.surf_rules = rules.clone();
        let mut owner = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        follow::update_surf(&mut owner, rules.map(Gd::upcast::<Object>));
    }
    /// One physics tick's work with the caller's own delta (a suite that steps the clock).
    #[func(gd_self)]
    fn step_frame(this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimBodyAudioNode.step_frame");
        body_frame(this.upcast(), delta);
    }
}
#[godot_api]
impl INode for GSSimBodyAudioNode {
    fn physics_process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        body_frame(node, delta);
    }
}
fn body_frame(mut node: Gd<Node>, delta: f64) {
    static STEPS: Stock = Stock::new(
        "gs_audio_footsteps.gd",
        &["_native_load", "_native_load_wet"],
    );
    static SLIDE: Stock = Stock::new("gs_audio_slide.gd", &["_native_load"]);
    let mut bodies = node.get("_bodies").to::<VarDictionary>();
    if bodies.is_empty() {
        return;
    }
    manager(&mut node);
    let Ok(mut native) = node.get("_native").try_to::<Gd<GSSimAudioSteps>>() else {
        return;
    };
    let walking = STEPS.extends(&node);
    if !node.get("_native_owns").booleanize() {
        if walking {
            let hooks = STEPS.own(&node);
            if hooks & 1 != 0 {
                node.call("_native_load", &[]);
            } else {
                steps(&mut node, &mut native, &bodies);
            }
            if hooks & 2 != 0 {
                node.call("_native_load_wet", &[]);
            } else {
                wet_steps(&mut node, &mut native);
            }
        } else if SLIDE.own(&node) != 0 {
            node.call("_native_load", &[]);
        } else {
            slides(&mut node, &mut native, &mut bodies);
        }
        node.set("_native_owns", &true.to_variant());
    }
    if walking {
        charge("footsteps", || {
            GSSimAudioSteps::steps_pass(native, node, delta)
        });
    } else {
        charge("slide_sounds", || {
            GSSimAudioSteps::slide_pass(native, node, delta)
        });
    }
}
static AUDIO: Stock = Stock::new(
    "gs_audio_manager.gd",
    &["is_playing", "play", "stop", "shape", "move"],
);
pub(crate) fn playing(manager: &mut Obj, handle: i64) -> bool {
    if !AUDIO.extends(manager) || AUDIO.own(manager) & 1 != 0 {
        return manager.call("is_playing", vslice![handle]).booleanize();
    }
    manager
        .get("_playing")
        .to::<VarDictionary>()
        .contains_key(handle)
}
pub(crate) fn stop(manager: &mut Obj, handle: i64) {
    if AUDIO.extends(manager) && AUDIO.own(manager) & 4 == 0 {
        if let Ok(desk) = manager.get("desk").try_to::<Gd<GSSimAudioDesk>>() {
            desk.bind().stop_voice(handle);
        }
    } else {
        manager.call("stop", vslice![handle]);
    }
}
/// The voice a native pass may shape and carry itself; None when this manager, its sink or the player is not the stock one.
pub(crate) fn voiced(manager: &Obj, handle: i64) -> Option<crate::audio_desk::pool::Voiced> {
    if !AUDIO.extends(manager) || AUDIO.own(manager) & 24 != 0 {
        return None;
    }
    let desk = manager.get("desk").try_to::<Gd<GSSimAudioDesk>>().ok()?;

    desk.bind().voiced(handle)
}
pub(crate) fn play(manager: &mut Obj, id: StringName, volume: f64) -> i64 {
    if !AUDIO.extends(manager) || AUDIO.own(manager) & 2 != 0 {
        return manager.call("play", vslice![id, volume]).to();
    }
    manager
        .get("desk")
        .try_to::<Gd<GSSimAudioDesk>>()
        .map_or(0, |desk| {
            desk.bind().start(id, Vector3::ZERO, false, volume, 1.)
        })
}

static VOICE: Stock = Stock::new(
    "gs_voice_queue.gd",
    &["tick", "_speaking", "_start", "_best", "_worst"],
);
fn speaking(node: &mut Obj, manager: &mut Obj) -> bool {
    if VOICE.own(node) & 2 != 0 {
        return node.call("_speaking", &[]).booleanize();
    }
    let handle = node.get("_handle").to::<i64>();
    handle != 0 && playing(manager, handle)
}
fn start(node: &mut Obj, manager: &mut Obj, id: StringName, priority: i64, volume: f64) -> bool {
    if VOICE.own(node) & 4 != 0 {
        return node
            .call("_start", vslice![id, priority, volume])
            .booleanize();
    }
    let handle = play(manager, id, volume);
    node.set("_handle", &handle.to_variant());
    node.set("_current_priority", &priority.to_variant());
    handle != 0
}
fn priority(row: &VarDictionary) -> i64 {
    row.at("priority").to()
}
fn pick(queue: &VarArray, highest: bool) -> usize {
    let mut best = 0;
    let mut rank = priority(&queue.at(0).to());
    for i in 1..queue.len() {
        let next = priority(&queue.at(i).to());
        if (highest && next > rank) || (!highest && next <= rank) {
            rank = next;
            best = i;
        }
    }
    best
}
fn tick(node: &mut Obj, delta: f64) {
    let now = num(node, "_now") + delta;
    node.set("_now", &now.to_variant());
    let Some(mut manager) = obj(node, "_manager") else {
        return;
    };
    let handle = node.get("_handle").to::<i64>();
    if handle != 0 && !playing(&mut manager, handle) {
        node.set("_handle", &0i64.to_variant());
        let gap = node.get("gap");
        node.set("_gap_left", &gap);
    }
    if speaking(node, &mut manager) {
        return;
    }
    let gap = (num(node, "_gap_left") - delta).max(0.);
    node.set("_gap_left", &gap.to_variant());
    if gap > 0. {
        return;
    }
    let mut queue = node.get("_queue").to::<VarArray>();
    while !queue.is_empty() {
        let index = if VOICE.own(node) & 8 != 0 {
            node.call("_best", &[]).to::<i64>() as usize
        } else {
            pick(&queue, true)
        };
        let entry = queue.remove(index).to::<VarDictionary>();
        if now - crate::game_frame::float(&entry.at("at")) > num(node, "max_wait") {
            continue;
        }
        if start(
            node,
            &mut manager,
            entry.at("id").to(),
            priority(&entry),
            crate::game_frame::float(&entry.at("volume")),
        ) {
            return;
        }
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimVoiceQueueNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimVoiceQueueNode {
    fn process(&mut self, delta: f64) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if VOICE.own(&node) & 1 != 0 {
            node.call("tick", vslice![delta]);
        } else {
            tick(&mut node, delta);
        }
    }
}
#[godot_api]
impl GSSimVoiceQueueNode {
    #[func(gd_self)]
    fn tick(this: Gd<Self>, delta: f64) {
        tick(&mut this.upcast(), delta);
    }
    #[func(gd_self)]
    fn is_speaking(this: Gd<Self>) -> bool {
        let mut node = this.upcast::<Object>();
        obj(&node, "_manager").is_some_and(|mut manager| speaking(&mut node, &mut manager))
    }
    #[func(gd_self)]
    fn queue_voice(this: Gd<Self>, id: StringName, rank: i64, volume: f64) -> StringName {
        let mut node = this.upcast::<Object>();
        let Some(mut manager) = obj(&node, "_manager") else {
            return StringName::from("dropped");
        };
        let active = speaking(&mut node, &mut manager);
        let interrupt = active
            && rank
                >= node.get("_current_priority").to::<i64>()
                    + node.get("interrupt_margin").to::<i64>();
        if interrupt || !active && num(&node, "_gap_left") <= 0. {
            if interrupt {
                stop(&mut manager, node.get("_handle").to());
                node.set("_handle", &0i64.to_variant());
            }
            let result = if !start(&mut node, &mut manager, id, rank, volume) {
                "dropped"
            } else if interrupt {
                "interrupted"
            } else {
                "playing"
            };
            return StringName::from(result);
        }
        let mut queue = node.get("_queue").to::<VarArray>();
        for entry in queue.iter_shared() {
            let mut row = entry.to::<VarDictionary>();
            if row.at("id").to::<StringName>() == id {
                row.set("priority", rank.max(priority(&row)));
                return StringName::from("duplicate");
            }
        }
        if queue.len() as i64 >= node.get("max_queued").to::<i64>() {
            let index = if VOICE.own(&node) & 16 != 0 {
                node.call("_worst", &[]).to::<i64>() as usize
            } else {
                pick(&queue, false)
            };
            if priority(&queue.at(index).to()) >= rank {
                return StringName::from("dropped");
            }
            queue.remove(index);
        }
        queue.push(
            &vdict! {"id"=>&id,"priority"=>rank,"volume"=>volume,"at"=>num(&node,"_now")}
                .to_variant(),
        );
        StringName::from("queued")
    }
}
