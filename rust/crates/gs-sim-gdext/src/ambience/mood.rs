//! Mood transitions and timed one-shots use the same clock and random stream as the layer.
use super::*;
use crate::audio_nodes::GSSimAmbienceNode;
use crate::audio_nodes::{play, playing};
use crate::game_frame::{float, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::{RandomNumberGenerator, Script};
type Obj = Gd<Object>;
static MOOD: Stock = Stock::new(
    "gs_ambience.gd",
    &[
        "_apply_mood",
        "effective_mood",
        "_start_mood",
        "_has_live_voice",
        "_register",
        "_tick_oneshots",
        "_play_shot",
    ],
);
static BED: Stock = Stock::new(
    "gs_audio_ambience.gd",
    &[
        "_choose",
        "_switch",
        "_start",
        "_handle_of",
        "_gain",
        "bed_at",
    ],
);
fn selected(layer: &mut Obj, config: &Obj) -> StringName {
    if MOOD.own(layer) & 2 != 0 {
        return layer.call("effective_mood", &[]).to();
    }
    pick(layer, config)
}
/// The stock `effective_mood`: the forced mood, else the indoor, asked and default ones the config allows.
fn pick(layer: &Obj, config: &Obj) -> StringName {
    let moods = layer.get("_moods").to::<VarDictionary>();
    let forced = StringName::from(&config.get("mood").stringify());
    if !forced.is_empty() && moods.contains_key(&forced) {
        return forced;
    }
    static ALLOWED: Stock = Stock::new("gs_ambience_config.gd", &["allowed"]);
    let list = if ALLOWED.own(config) != 0 {
        config
            .clone()
            .call("allowed", &[])
            .to::<PackedStringArray>()
            .as_slice()
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    } else {
        config
            .get("allowed_moods")
            .to_string()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let indoor = flag(layer, "_indoors") && flag(config, "follow_indoors");
    for key in ["indoor_mood", "_requested", "default_mood"] {
        if key == "indoor_mood" && !indoor {
            continue;
        }
        let id = layer.get(key).to::<StringName>();
        if !id.is_empty()
            && (key == "_requested" || moods.contains_key(&id))
            && (list.is_empty() || list.contains(&id.to_string()))
        {
            return id;
        }
    }
    list.into_iter()
        .map(|s| StringName::from(&s))
        .find(|id| moods.contains_key(id))
        .unwrap_or_default()
}
fn fade(layer: &Obj) {
    for (_, voice) in layer.get("_voices").to::<VarDictionary>().iter_shared() {
        voice.call("set", vslice!["target", 0f64]);
    }
}
fn register(layer: &mut Obj, mood: &mut Obj, id: &StringName, manager: &Obj) {
    if MOOD.own(layer) & 16 != 0 {
        layer.call("_register", vslice![*id]);
        return;
    }
    let mut known = layer.get("_registered").to::<VarDictionary>();
    if known.contains_key(id) {
        return;
    }
    let Some(mut catalogue) = obj(manager, "catalogue") else {
        return;
    };
    let key = GString::from(&format!("ambience/{id}"));
    let beds = mood.get("beds").to::<Array<VarDictionary>>();
    let shots = mood.get("oneshots").to::<Array<VarDictionary>>();
    let Some(mut script) = try_load::<Script>("res://addons/gs_audio/core/gs_audio_def.gd").ok()
    else {
        return;
    };
    known.set(id, true);
    for (field, rows, bed) in [("bed_ids", beds, true), ("shot_ids", shots, false)] {
        let mut ids = Array::<StringName>::new();
        for (i, row) in rows.iter_shared().enumerate() {
            let name = StringName::from(&format!("{key}/{}{i}", if bed { "bed" } else { "shot" }));
            ids.push(&name);
            let Ok(mut def) = script.call("new", &[]).try_to::<Obj>() else {
                continue;
            };
            def.set("id", &name.to_variant());
            def.set("bus", &layer.get("bus"));
            def.set("kind", &(if bed { 0i64 } else { 2i64 }).to_variant());
            def.set("looping", &bed.to_variant());
            def.set("priority", &(if bed { 90i64 } else { 25i64 }).to_variant());
            def.set("max_concurrent", &2i64.to_variant());
            def.set(
                "tags",
                &Array::from(&[StringName::from("ambience_mood")]).to_variant(),
            );
            if bed {
                def.set("path", &row.at("file"));
                def.set("max_distance", &0f64.to_variant());
            } else {
                let files = row.at("files").to::<PackedStringArray>();
                if files.is_empty() {
                    continue;
                }
                def.set("path", &files.as_slice()[0].to_variant());
                def.set("variants", &files.to_variant());
                def.set("unit_size", &8f64.to_variant());
                def.set(
                    "max_distance",
                    &(float(&row.at("max_distance")) * 2. + 10.).to_variant(),
                );
            }
            if let Some(mut old) =
                crate::audio_passes::stock::lookup(&catalogue, &name.to_variant())
            {
                old.set("path", &def.get("path"));
                old.set("variants", &def.get("variants"));
            } else {
                catalogue.call("add", vslice![def]);
            }
        }
        mood.set(field, &ids.to_variant());
    }
}

fn start(layer: &mut Obj, id: StringName, retry: bool) {
    let hooks = MOOD.own(layer);
    if hooks & 4 != 0 {
        layer.call("_start_mood", vslice![id, retry]);
        return;
    }
    let Some(mut manager) = obj(layer, "manager") else {
        return;
    };
    let Some(mut mood) = layer
        .get("_moods")
        .to::<VarDictionary>()
        .get(&id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    register(layer, &mut mood, &id, &manager);
    let fade = obj(layer, "config").map_or(0., |config| num(&config, "crossfade_seconds"));
    let mut voices = layer.get("_voices").to::<VarDictionary>();
    let ids = mood.get("bed_ids").to::<Array<StringName>>();
    for (bed, name) in mood
        .get("beds")
        .to::<Array<VarDictionary>>()
        .iter_shared()
        .zip(ids.iter_shared())
    {
        let live = if hooks & 8 != 0 {
            layer.call("_has_live_voice", vslice![name]).booleanize()
        } else {
            voices.values_array().iter_shared().any(|value| {
                let row = value.to::<VarDictionary>();
                row.at("id") == name.to_variant() && float(&row.at("target")) > 0.
            })
        };
        if live {
            continue;
        }
        let handle = play(&mut manager, name.clone(), 0.001);
        if handle != 0 {
            let volume = float(&bed.at("volume")) * num(&mood, "volume");
            voices.set(
                handle,
                &vdict! {"id" => &name,"target" => 1f64,"gain" => if fade>0.{0.}else{1.},"volume" => volume},
            );
        }
    }
    let mut timers = layer.get("_timers").to::<Array<VarDictionary>>();
    if retry && !timers.is_empty() {
        return;
    }
    timers.clear();
    let mut rng = layer.get("_rng").to::<Gd<RandomNumberGenerator>>();
    let clock = num(layer, "_clock");
    for (index, shot) in mood
        .get("oneshots")
        .to::<Array<VarDictionary>>()
        .iter_shared()
        .enumerate()
    {
        let due = clock + range(&mut rng, &shot, "min_interval", "max_interval", 0.5);
        timers.push(&vdict! {"index" => index as i64,"next" => due});
    }
}
fn range(
    rng: &mut Gd<RandomNumberGenerator>,
    shot: &VarDictionary,
    min: &str,
    max: &str,
    scale: f64,
) -> f64 {
    let lo = float(&shot.at(min)) * scale;
    f64::from(rng.randf_range(lo as f32, float(&shot.at(max)) as f32))
}
pub(super) fn apply(layer: &mut Obj, config: &Obj) {
    if MOOD.own(layer) & 1 != 0 {
        layer.call("_apply_mood", &[]);
        return;
    }
    let want = selected(layer, config);
    let from = layer.get("_current").to::<StringName>();
    if want == from {
        if !from.is_empty()
            && layer.get("_voices").to::<VarDictionary>().is_empty()
            && num(layer, "_clock") >= num(layer, "_retry_at")
            && layer
                .get("_moods")
                .to::<VarDictionary>()
                .get(&from)
                .and_then(|v| v.try_to::<Obj>().ok())
                .is_some_and(|m| !m.get("beds").to::<Array<VarDictionary>>().is_empty())
        {
            let retry_at = (num(layer, "_clock") + 2.).to_variant();
            layer.set("_retry_at", &retry_at);
            start(layer, from, true);
        }
        return;
    }
    layer.set("_current", &want.to_variant());
    fade(layer);
    if !want.is_empty() {
        start(layer, want.clone(), false);
    } else {
        layer.get("_timers").call("clear", &[]);
    }
    layer.emit_signal("mood_changed", vslice![from, want]);
}

fn shot(
    layer: &mut Obj,
    mood: &Obj,
    index: usize,
    row: &VarDictionary,
    rng: &mut Gd<RandomNumberGenerator>,
) {
    if MOOD.own(layer) & 64 != 0 {
        layer.call("_play_shot", vslice![*mood, index as i64, *row]);
        return;
    }
    let Some(mut manager) = obj(layer, "manager") else {
        return;
    };
    let at = listener(layer, &manager);
    let angle = rng.randf() * std::f32::consts::TAU;
    let distance = range(rng, row, "min_distance", "max_distance", 1.);
    let pos = at + Vector3::new(angle.cos(), 0., angle.sin()) * distance as f32;
    let volume = float(&row.at("volume")) * num(mood, "volume") * num(layer, "_level").max(0.) * 2.;
    let pitch = range(rng, row, "min_pitch", "max_pitch", 1.);
    let Some(id) = mood.get("shot_ids").to::<Array<StringName>>().get(index) else {
        return;
    };
    static AUDIO: Stock = Stock::new("gs_audio_manager.gd", &["play_at", "_start"]);
    let handle = if AUDIO.own(&manager) != 0 {
        manager
            .call("play_at", vslice![id, pos, volume, pitch])
            .to::<i64>()
    } else {
        manager
            .get("desk")
            .try_to::<Gd<GSSimAudioDesk>>()
            .map_or(0, |d| d.bind().start(id, pos, true, volume, pitch))
    };
    if handle == 0 {
        return;
    }
    let played = (whole(layer, "_played") + 1).to_variant();
    layer.set("_played", &played);
    let name = mood.get("name");
    let clock = num(layer, "_clock");
    let message = vdict! {"mood" => &name.stringify(),"index" => index as i64,"distance" => (distance*10.).round()/10.,"at" => (clock*10.).round()/10.};
    layer.set("_last_shot", &message.to_variant());
    let files = row.at("files").to::<PackedStringArray>();
    if let Some(file) = files.as_slice().first() {
        layer.emit_signal("oneshot_played", vslice![name, *file, pos]);
    }
}
pub(super) fn shots(layer: &mut Obj, config: &Obj) {
    if MOOD.own(layer) & 32 != 0 {
        layer.call("_tick_oneshots", &[]);
        return;
    }
    let id = layer.get("_current");
    let Some(mood) = layer
        .get("_moods")
        .to::<VarDictionary>()
        .get(&id)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    let clock = num(layer, "_clock");
    let freq = num(config, "frequency");
    let mut rng = layer.get("_rng").to::<Gd<RandomNumberGenerator>>();
    let rows = mood.get("oneshots").to::<Array<VarDictionary>>();
    for mut timer in layer
        .get("_timers")
        .to::<Array<VarDictionary>>()
        .iter_shared()
    {
        if clock < float(&timer.at("next")) {
            continue;
        }
        let i = timer.at("index").to::<i64>() as usize;
        let Some(row) = rows.get(i) else {
            continue;
        };
        if freq <= 0. {
            timer.set("next", clock + 10.);
            continue;
        }
        timer.set(
            "next",
            clock + range(&mut rng, &row, "min_interval", "max_interval", 1.) / freq,
        );
        shot(layer, &mood, i, &row, &mut rng);
    }
}

fn listener(layer: &Obj, manager: &Obj) -> Vector3 {
    layer
        .get("listener")
        .try_to::<Gd<Node3D>>()
        .ok()
        .filter(|n| n.is_inside_tree())
        .map_or_else(
            || {
                manager
                    .get("listener_position")
                    .try_to()
                    .unwrap_or_default()
            },
            |n| n.get_global_position(),
        )
}

/// The stock `_gain`: what a full bed plays at.
fn stock_gain(layer: &Obj) -> f64 {
    let own = num(layer, "_map_level");
    let map = if own >= 0. {
        own
    } else {
        num(layer, "_profile_level")
    };
    num(layer, "level") * num(layer, "drive") * map
}
/// What a full bed plays at, from a game's own `_gain` when it has one.
pub(super) fn gain(layer: &mut Obj) -> f64 {
    if BED.own(layer) & 16 != 0 {
        layer.call("_gain", &[]).to()
    } else {
        stock_gain(layer)
    }
}
/// The bed for where the listener is, from a game's own `bed_at` when it has one.
pub(super) fn wanted(native: &GSSimAmbience, layer: &mut Obj, manager: &Gd<Node>) -> StringName {
    let at = listener(layer, &manager.clone().upcast());
    if BED.own(layer) & 32 != 0 {
        layer.call("bed_at", vslice![at]).to()
    } else {
        native.bed_for(layer, at)
    }
}

fn bed_start(layer: &mut Obj, id: &StringName, fade: f64) {
    let custom = BED.own(layer);
    if custom & 4 != 0 {
        layer.call("_start", vslice![*id, fade]);
        return;
    }
    let Some(mut manager) = obj(layer, "manager") else {
        return;
    };
    let mut voices = layer.get("_voices").to::<VarDictionary>();
    let existing = if custom & 8 != 0 {
        layer.call("_handle_of", vslice![*id]).to::<i64>()
    } else {
        voices
            .iter_shared()
            .find_map(|(key, value)| {
                let row = value.to::<VarDictionary>();
                let handle = key.to::<i64>();
                (row.at("id") == id.to_variant()
                    && float(&row.at("target")) > 0.
                    && playing(&mut manager, handle))
                .then_some(handle)
            })
            .unwrap_or_default()
    };
    if existing != 0 {
        if let Some(voice) = voices.get(existing) {
            voice.call("set", vslice!["target", 1f64]);
        }
        return;
    }
    let gain = gain(layer);
    let begin = if fade > 0. { 0f64 } else { 1. };
    let handle = play(&mut manager, id.clone(), begin.max(0.001) * gain);
    if handle != 0 {
        voices.set(
            handle,
            &vdict! {"id" => id,"gain" => begin,"target" => 1f64},
        );
    }
}
fn switch(layer: &mut Obj, to: StringName, time: f64) {
    if BED.own(layer) & 2 != 0 {
        layer.call("_switch", vslice![to, time]);
        return;
    }
    let from = layer.get("_current").to::<StringName>();
    layer.set("_current", &to.to_variant());
    fade(layer);
    if !to.is_empty() {
        bed_start(
            layer,
            &to,
            if time >= 0. {
                time
            } else {
                num(layer, "fade_seconds")
            },
        );
    }
    if from != to {
        layer.emit_signal("bed_changed", vslice![from, to]);
    }
}
pub(super) fn choose(native: &GSSimAmbience, layer: &mut Obj, manager: &Gd<Node>) {
    if BED.own(layer) & 1 != 0 {
        layer.call("_choose", &[]);
        return;
    }
    if flag(layer, "_stopped") {
        return;
    }
    let want = wanted(native, layer, manager);
    let time = num(layer, "fade_seconds");
    if layer.get("_current") != want.to_variant() {
        switch(layer, want, time);
    } else if !want.is_empty() {
        bed_start(layer, &want, time);
    }
}
#[godot_api(secondary)]
impl GSSimAmbienceNode {
    #[func(gd_self)]
    fn _choose(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_choose");
        let mut layer = this.upcast::<Object>();
        if let Ok(native) = layer.get("_native").try_to::<Gd<GSSimAmbience>>()
            && let Ok(manager) = layer.get("manager").try_to::<Gd<Node>>()
        {
            choose(&native.bind(), &mut layer, &manager);
        }
    }
    #[func(gd_self)]
    fn _switch(this: Gd<Self>, to: StringName, fade: f64) {
        let _entered = crate::stock::entered(&this, "_switch");
        switch(&mut this.upcast(), to, fade);
    }
    #[func(gd_self)]
    fn _apply_mood(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_apply_mood");
        let mut layer = this.upcast::<Object>();
        if let Some(config) = obj(&layer, "config") {
            apply(&mut layer, &config);
        }
    }
    #[func(gd_self)]
    fn _start_mood(this: Gd<Self>, id: StringName, #[opt(default = false)] retry: bool) {
        let _entered = crate::stock::entered(&this, "_start_mood");
        start(&mut this.upcast(), id, retry);
    }
    /// The stock `effective_mood`.
    #[func(gd_self)]
    fn _pick_mood(this: Gd<Self>) -> StringName {
        let layer = this.upcast::<Object>();
        obj(&layer, "config").map_or_else(StringName::default, |config| pick(&layer, &config))
    }
    /// The stock `bed_at`.
    #[func(gd_self)]
    fn _bed_for(this: Gd<Self>, point: Vector3) -> StringName {
        let layer = this.upcast::<Object>();
        layer
            .get("_native")
            .try_to::<Gd<GSSimAmbience>>()
            .map_or_else(
                |_| StringName::default(),
                |native| native.bind().bed_for(&layer, point),
            )
    }
    /// The stock `_gain`.
    #[func(gd_self)]
    fn _bed_gain(this: Gd<Self>) -> f64 {
        stock_gain(&this.upcast())
    }
}
