//! Music transitions and independent holders of the music bus.
use super::GSSimAudioDesk;
use crate::{
    audio_nodes,
    game_frame::{num, obj},
    stock::Stock,
};
use godot::classes::{AudioServer, Node, Os, Tween};
use godot::prelude::*;
type Obj = Gd<Object>;

static MANAGER: Stock = Stock::new(
    "gs_audio_manager.gd",
    &[
        "play_music",
        "stop_music",
        "_start",
        "_fade_in",
        "_fade_out",
        "_ramp",
        "_finish_fade",
        "duck",
        "unduck",
        "_apply_duck",
        "_tween_duck",
        "music_id",
    ],
);
static SINK: Stock = Stock::new("gs_audio_sink_godot.gd", &[]);
static MIXER: Stock = Stock::new("gs_audio_mixer.gd", &["db_for", "levels"]);

fn finish(manager: &mut Obj, handle: i64) {
    if MANAGER.own(manager) & 64 != 0 {
        manager.call("_finish_fade", vslice![handle]);
    } else {
        audio_nodes::stop(manager, handle);
    }
}

fn fade(manager: &mut Obj, handle: i64, seconds: f64, incoming: bool) {
    let bit = if incoming { 8 } else { 16 };
    if MANAGER.own(manager) & bit != 0 {
        manager.call(
            if incoming { "_fade_in" } else { "_fade_out" },
            vslice![handle, seconds],
        );
        return;
    }
    if seconds <= 0. || !obj(manager, "sink").is_some_and(|sink| SINK.extends(&sink)) {
        if !incoming {
            finish(manager, handle);
        }
        return;
    }
    if MANAGER.own(manager) & 32 != 0 {
        let (from, to) = if incoming { (-40., 0.) } else { (0., -40.) };
        manager.call("_ramp", vslice![handle, from, to, seconds]);
    }
    if incoming {
        return;
    }
    let Some(mut timer) = manager
        .clone()
        .try_cast::<Node>()
        .ok()
        .and_then(|node| node.get_tree_or_null())
        .map(|mut tree| tree.create_timer(seconds))
    else {
        return;
    };
    let id = manager.instance_id();
    timer.connect(
        "timeout",
        &Callable::from_fn("finish_music_fade", move |_| {
            if let Ok(mut manager) = Gd::<Object>::try_from_instance_id(id) {
                finish(&mut manager, handle);
            }
            Variant::nil()
        }),
    );
}

pub(crate) fn id(manager: &mut Obj) -> StringName {
    if !MANAGER.extends(manager) || MANAGER.own(manager) & 2048 != 0 {
        return manager.call("music_id", &[]).to();
    }
    manager.get("_music_id").to()
}

pub(crate) fn play(manager: &mut Obj, id: &StringName, seconds: f64) -> i64 {
    if !MANAGER.extends(manager) || MANAGER.own(manager) & 1 != 0 {
        return manager.call("play_music", vslice![*id, seconds]).to();
    }
    let previous = manager.get("_music_id").to::<StringName>();
    let old = manager.get("_music_handle").to::<i64>();
    if previous == *id && (id.is_empty() || old != 0) {
        return old;
    }
    if old != 0 {
        fade(manager, old, seconds, false);
    }
    manager.set("_music_id", &id.to_variant());
    let handle = if id.is_empty() {
        0
    } else if MANAGER.own(manager) & 4 != 0 {
        manager
            .call("_start", vslice![*id, Vector3::ZERO, false, 1.])
            .to()
    } else {
        manager
            .get("desk")
            .try_to::<Gd<GSSimAudioDesk>>()
            .map_or(0, |desk| {
                desk.bind().start(id.clone(), Vector3::ZERO, false, 1., 1.)
            })
    };
    manager.set("_music_handle", &handle.to_variant());
    if handle != 0 && seconds > 0. {
        fade(manager, handle, seconds, true);
    }
    if previous != *id {
        manager.emit_signal("music_changed", vslice![previous, *id]);
    }
    handle
}

pub(crate) fn stop(manager: &mut Obj, seconds: f64) {
    if !MANAGER.extends(manager) || MANAGER.own(manager) & 2 != 0 {
        manager.call("stop_music", vslice![seconds]);
    } else {
        play(manager, &StringName::default(), seconds);
    }
}

fn tween(manager: &mut Obj, index: i32, target: f64, seconds: f64) {
    if MANAGER.own(manager) & 1024 != 0 {
        manager.call("_tween_duck", vslice![index, target, seconds]);
        return;
    }
    if let Ok(mut old) = manager.get("_duck_tween").try_to::<Gd<Tween>>() {
        old.kill();
    }
    let Some(mut tween) = manager
        .clone()
        .try_cast::<Node>()
        .ok()
        .map(|mut n| n.create_tween())
    else {
        return;
    };
    manager.set("_duck_tween", &tween.to_variant());
    let start = AudioServer::singleton().get_bus_volume_db(index);
    let change = Callable::from_fn("duck_music_bus", move |args| {
        if let Some(v) = args.first() {
            AudioServer::singleton().set_bus_volume_db(index, v.to());
        }
        Variant::nil()
    });
    tween.tween_method(&change, &start.to_variant(), &target.to_variant(), seconds);
}

fn apply(manager: &mut Obj) {
    if MANAGER.own(manager) & 512 != 0 {
        manager.call("_apply_duck", &[]);
        return;
    }
    let wanted = !manager
        .get("_duck_holders")
        .to::<VarDictionary>()
        .is_empty();
    if wanted == manager.get("_ducked").booleanize() {
        return;
    }
    manager.set("_ducked", &wanted.to_variant());
    // Movie Maker runs the Dummy driver too, but writes its mix into the movie (GSAudioSink.device_present).
    if AudioServer::singleton().get_driver_name() == "Dummy"
        && !Os::singleton().has_feature("movie")
    {
        return;
    }
    let Some(mut mixer) = obj(manager, "mixer") else {
        return;
    };
    let names = mixer.get("bus_names").to::<godot::builtin::AnyArray>();
    let bus = names
        .get(1)
        .and_then(|v| v.try_to_relaxed::<StringName>().ok())
        .unwrap_or_else(|| StringName::from("Music"));
    let index = AudioServer::singleton().get_bus_index(&bus);
    if index < 0 {
        return;
    }
    let base = if !MIXER.extends(&mixer) || MIXER.own(&mixer) != 0 {
        mixer.call("db_for", vslice![bus]).to::<f64>()
    } else {
        let mut linear = 1.;
        for (i, name) in names.iter_shared().take(6).enumerate() {
            if name.stringify() != GString::from(&bus) {
                continue;
            }
            linear = num(
                &mixer,
                ["master", "music", "sfx", "ui", "voice", "ambience"][i],
            );
            if i == 5 && mixer.get("ambience_follows_sfx").booleanize() {
                linear *= num(&mixer, "sfx");
            }
        }
        if linear > 0. {
            20. * linear.log10()
        } else {
            -80.
        }
    };
    let target = base + if wanted { num(&mixer, "duck_db") } else { 0. };
    let seconds = num(
        &mixer,
        if wanted {
            "duck_attack"
        } else {
            "duck_release"
        },
    );
    tween(manager, index, target, seconds);
}

pub(crate) fn duck(manager: &mut Obj, holder: &StringName, on: bool) {
    let bit = if on { 128 } else { 256 };
    if !MANAGER.extends(manager) || MANAGER.own(manager) & bit != 0 {
        manager.call(if on { "duck" } else { "unduck" }, vslice![*holder]);
        return;
    }
    let mut holders = manager.get("_duck_holders").to::<VarDictionary>();
    if on {
        holders.set(holder, true);
    } else {
        holders.remove(holder);
    }
    apply(manager);
}

pub(crate) fn mood(layer: &mut Obj, holder: &StringName, scale: Option<f64>) {
    static LAYER: Stock = Stock::new("gs_ambience.gd", &["duck", "unduck"]);
    if !LAYER.extends(layer) || LAYER.own(layer) != 0 {
        if let Some(scale) = scale {
            layer.call("duck", vslice![*holder, scale]);
        } else {
            layer.call("unduck", vslice![*holder]);
        }
        return;
    }
    let Some(mut holders) = layer
        .get("_holders")
        .to::<VarDictionary>()
        .get("duck")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    if let Some(scale) = scale {
        holders.set(holder, scale.clamp(0., 1.));
    } else {
        holders.remove(holder);
    }
}

#[godot_api(secondary)]
impl GSSimAudioDesk {
    #[func]
    fn music(mut manager: Obj, id: StringName, seconds: f64) -> i64 {
        let _entered = crate::stock::entered(&manager, "play_music");
        play(&mut manager, &id, seconds)
    }
    #[func]
    fn duck(mut manager: Obj, holder: StringName, on: bool) {
        let hook = if on { "duck" } else { "unduck" };
        let _entered = crate::stock::entered(&manager, hook);
        duck(&mut manager, &holder, on)
    }
    #[func]
    fn apply_duck(mut manager: Obj) {
        let _entered = crate::stock::entered(&manager, "_apply_duck");
        apply(&mut manager)
    }
    #[func]
    fn tween_duck(mut manager: Obj, index: i32, target: f64, seconds: f64) {
        let _entered = crate::stock::entered(&manager, "_tween_duck");
        tween(&mut manager, index, target, seconds)
    }
    #[func]
    fn fade(mut manager: Obj, handle: i64, seconds: f64, incoming: bool) {
        let hook = if incoming { "_fade_in" } else { "_fade_out" };
        let _entered = crate::stock::entered(&manager, hook);
        fade(&mut manager, handle, seconds, incoming)
    }
    #[func]
    fn finish_fade(mut manager: Obj, handle: i64) {
        let _entered = crate::stock::entered(&manager, "_finish_fade");
        finish(&mut manager, handle)
    }
}
