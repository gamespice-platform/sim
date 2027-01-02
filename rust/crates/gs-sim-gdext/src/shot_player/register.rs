//! Shot layers register once, including a pack gun first heard after setup.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{GSSimShotPlayer, NAMES};
use crate::stock::Stock;
use godot::classes::{FileAccess, Object, RandomNumberGenerator, ResourceLoader, Script, Time};
use godot::prelude::*;
use godot::tools::try_load;
type Obj = Gd<Object>;
const SHOT: &str = "res://addons/gs_audio/core/gs_shot_def.gd";
const DEF: &str = "res://addons/gs_audio/core/gs_audio_def.gd";
const STOCK: &str = "res://addons/gs_audio/core/gs_audio_stock.gd";
const SHOT_STOCK: &str = "res://addons/gs_audio/core/gs_audio_shot_stock.gd";
static PLAYER: Stock = Stock::new("gs_shot_player.gd", &["register", "advance", "_warm_slice"]);
static CATALOGUE: Stock = Stock::new("gs_audio_catalogue.gd", &["add"]);
static DEFINITION: Stock = Stock::new(
    "gs_shot_def.gd",
    &["defs", "layer_names", "layer", "def_id"],
);

fn path(root: &str, rel: &str) -> String {
    format!("{}/{rel}", root.trim_end_matches('/'))
}

fn resolve(root: &str, extra: &PackedStringArray, rel: &str) -> String {
    let first = path(root, rel);
    if extra.is_empty() {
        return first;
    }
    let exists =
        |file: &str| ResourceLoader::singleton().exists(file) || FileAccess::file_exists(file);
    if exists(&first) {
        return first;
    }
    extra
        .as_slice()
        .iter()
        .map(|root| path(&root.to_string(), rel))
        .find(|candidate| exists(candidate))
        .unwrap_or(first)
}

pub(crate) fn stock(class: &StringName) -> Option<Obj> {
    let table = try_load::<Script>(SHOT_STOCK)
        .ok()?
        .get_script_constant_map()
        .get("COUNTS")?
        .to::<VarDictionary>();
    let count = table.get(class)?.to::<i64>();
    let paths = try_load::<Script>(STOCK).ok()?;
    let mut root = paths.get("directory_override").to::<GString>().to_string();
    if root.is_empty() {
        root = "res://addons/gs_audio/stock".into();
    }
    let extra = paths.get("fallback_roots").to::<PackedStringArray>();
    let mut def = try_load::<Script>(SHOT)
        .ok()?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    def.set(
        "id",
        &StringName::from(&format!("shot_{class}")).to_variant(),
    );
    for layer in NAMES {
        let quiet = layer.starts_with("suppressed_");
        let mut files = PackedStringArray::new();
        let folder = if quiet {
            "suppressed".to_owned()
        } else {
            class.to_string()
        };
        let name = layer.strip_prefix("suppressed_").unwrap_or(layer);
        for i in 0..if quiet { 4 } else { count } {
            let file = resolve(&root, &extra, &format!("shots/{folder}/{name}_{i}.ogg"));
            files.push(&GString::from(&file));
        }
        def.set(layer, &files.to_variant());
    }
    match class.to_string().as_str() {
        "sniper" | "shotgun" | "heavy" => def.set("gain_db", &1.0f64.to_variant()),
        "swing" | "throw" => {
            def.set("near_unit_size", &3.0f64.to_variant());
            def.set("far_unit_size", &12.0f64.to_variant());
            def.set("max_distance", &60.0f64.to_variant());
        }
        _ => {}
    }
    Some(def)
}

fn add(catalogue: &mut Obj, def: &Obj) {
    if !CATALOGUE.extends(catalogue) || CATALOGUE.own(catalogue) != 0 {
        catalogue.call("add", &[def.to_variant()]);
        return;
    }
    let all = catalogue.get("defs");
    let values = crate::any_dict::array(all.to());
    let id = def.get("id");
    let prior = values.iter_shared().position(|entry| {
        entry.try_to::<Obj>().is_ok_and(|old| {
            old.get("id") == id
                && old
                    .get("tags")
                    .to::<Array<StringName>>()
                    .contains(&StringName::from("stock"))
        })
    });
    if let Some(index) = prior {
        all.call("set", vslice![index as i64, *def]);
    } else {
        all.call("push_back", vslice![*def]);
    }
    catalogue.get("_by_id").to::<VarDictionary>().clear();
}

fn definitions(shot: &Obj, tail: &StringName) -> Option<VarArray> {
    let mut out = VarArray::new();
    let mut script = try_load::<Script>(DEF).ok()?;
    let id = shot.get("id").to::<StringName>();
    let gain = shot.get("gain_db").to::<f64>();
    let mut tags = Array::<StringName>::new();
    tags.push(&StringName::from("shot"));
    for layer in NAMES {
        let files = shot.get(layer).to::<PackedStringArray>();
        let far = matches!(layer, "far" | "suppressed_far");
        let lift = if layer.starts_with("suppressed_") {
            0.0
        } else {
            shot.get("lift_db").to::<f64>()
        };
        for (i, file) in files.as_slice().iter().enumerate() {
            let mut def = script.call("new", &[]).try_to::<Obj>().ok()?;
            def.set(
                "id",
                &StringName::from(&format!("{id}/{layer}/{i}")).to_variant(),
            );
            def.set("path", &file.to_variant());
            def.set("kind", &2i64.to_variant());
            def.set(
                "bus",
                &if layer.starts_with("tail_") {
                    tail.clone()
                } else {
                    StringName::from("SFX")
                }
                .to_variant(),
            );
            def.set("gain_db", &(gain + lift).to_variant());
            def.set("ceiling_lift_db", &lift.to_variant());
            def.set(
                "unit_size",
                &shot.get(if far {
                    "far_unit_size"
                } else {
                    "near_unit_size"
                }),
            );
            def.set("max_distance", &shot.get("max_distance"));
            def.set("max_concurrent", &0i64.to_variant());
            def.set("cooldown_ms", &0i64.to_variant());
            def.set("priority", &60i64.to_variant());
            def.set("tags", &tags.to_variant());
            out.push(&def.to_variant());
        }
    }
    Some(out)
}

pub(crate) fn register(player: &mut Gd<Node>, mut shot: Obj) -> bool {
    if !PLAYER.extends(player) || PLAYER.own(player) & 1 != 0 {
        return player
            .call("register", &[shot.to_variant()])
            .try_to::<Obj>()
            .is_ok_and(|result| result.get("ok").booleanize());
    }
    let Ok(manager) = player.get("manager").try_to::<Obj>() else {
        return false;
    };
    let Ok(mut catalogue) = manager.get("catalogue").try_to::<Obj>() else {
        return false;
    };
    let id = shot.get("id").to::<StringName>();
    if id.is_empty() {
        return false;
    }
    let empty = |layer: &str| shot.get(layer).to::<PackedStringArray>().is_empty();
    if empty("body") && empty("suppressed_body")
        || !empty("suppressed_body") && empty("suppressed_far") && empty("far")
    {
        return false;
    }
    let mut tail = StringName::from("SFX");
    if let Ok(mut room) = player.get("enclosure").try_to::<Obj>() {
        if room.get("_bus_index").to::<i64>() < 0
            && !room
                .call("ensure_bus", &[])
                .try_to::<Obj>()
                .is_ok_and(|result| result.get("ok").booleanize())
        {
            return false;
        }
        tail = "ShotReverb".into();
    }
    if shot.get("max_distance").to::<f64>() > 100.0 {
        let lift = shot
            .get("lift_db")
            .to::<f64>()
            .max(player.get("min_lift_db").to());
        shot.set("lift_db", &lift.to_variant());
    }
    let stock = DEFINITION.extends(&shot) && DEFINITION.own(&shot) == 0;
    let defs = if stock {
        definitions(&shot, &tail)
    } else {
        shot.call("defs", vslice![tail]).try_to().ok()
    };
    let Some(defs) = defs else { return false };
    for def in defs.iter_shared() {
        if let Ok(def) = def.try_to::<Obj>() {
            add(&mut catalogue, &def);
        }
    }
    player.get("_shots").to::<VarDictionary>().set(&id, &shot);
    let native = player
        .get("_native")
        .try_to::<Gd<GSSimShotPlayer>>()
        .unwrap_or_else(|_| {
            let made = GSSimShotPlayer::new_gd();
            let rng = player.get("_rng").to::<Gd<RandomNumberGenerator>>();
            made.bind().bind(player.clone(), rng);
            player.set("_native", &made.to_variant());
            made
        });
    let mut counts = VarDictionary::new();
    for layer in NAMES {
        let paths = if stock {
            shot.get(layer)
        } else {
            shot.call("layer", vslice![StringName::from(layer)])
        };
        counts.set(
            &StringName::from(layer),
            paths.to::<PackedStringArray>().len() as i64,
        );
    }
    native.bind().add_shot(id, counts);
    true
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimShotPlayerNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimShotPlayerNode {
    fn process(&mut self, delta: f64) {
        let mut player = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        let hooks = PLAYER.own(&player);
        if hooks & 2 != 0 {
            player.call("advance", vslice![delta]);
        } else {
            play_due(&mut player, delta);
        }
        let mut pending = player.get("_warm_paths").to::<Array<GString>>();
        if !pending.is_empty() {
            if hooks & 4 != 0 {
                player.call("_warm_slice", &[]);
            } else if let Some(mut sink) = player
                .get("manager")
                .try_to::<Obj>()
                .ok()
                .and_then(|manager| manager.get("sink").try_to::<Obj>().ok())
            {
                let mut one = player.get("_warm_one").to::<Array<GString>>();
                let clock = Time::singleton();
                let until = clock.get_ticks_usec()
                    + (player.get("warm_msec").to::<f64>() * 1000.0).max(0.0) as u64;
                while !pending.is_empty() && clock.get_ticks_usec() < until {
                    if let Some(file) = pending.pop_front() {
                        one.set(0, &file);
                        sink.call("warm", &[one.to_variant()]);
                    }
                }
            } else {
                pending.clear();
            }
        }
        if !player.get("_native_busy").booleanize()
            && pending.is_empty()
            && player
                .get_script()
                .is_some_and(|script| script.get_global_name() == "GSShotPlayer")
        {
            player.set("_asleep", &true.to_variant());
            player.set_process(false);
        }
    }
}

fn native_of(player: &Gd<Node>) -> Option<Gd<GSSimShotPlayer>> {
    player.get("_native").try_to().ok()
}

/// Plays the layers whose delay is up.
fn play_due(player: &mut Gd<Node>, delta: f64) {
    if let Some(native) = native_of(player) {
        let busy = native.bind().advance(delta);
        player.set("_native_busy", &busy.to_variant());
    }
}

/// Resumes the frame this player stopped for want of work; a game's own `set_process(false)` is left as it is.
fn wake(player: &mut Gd<Node>) {
    if player.get("_asleep").booleanize() {
        player.set("_asleep", &false.to_variant());
        player.set_process(true);
    }
}

#[godot_api]
impl GSSimShotPlayerNode {
    /// `GSShotPlayer.fire`: the layers started or queued; -1 with the layers off, -2 for a shot it does not have.
    #[func(gd_self)]
    fn fire_layers(
        this: Gd<Self>,
        id: StringName,
        at: Vector3,
        suppressed: bool,
        volume: f64,
    ) -> i64 {
        crate::calls::hit("GSSimShotPlayerNode.fire_layers");
        let mut player = this.upcast::<Node>();
        let on = player
            .get("rules")
            .try_to::<Obj>()
            .is_ok_and(|rules| rules.get("layers").booleanize());
        if !on {
            return -1;
        }
        let Some(native) = native_of(&player).filter(|native| native.bind().has(&id)) else {
            return -2;
        };
        wake(&mut player);
        let played = native.bind().shoot(&id, at, suppressed, volume);
        played.unwrap_or(-2)
    }

    /// `GSShotPlayer.advance`.
    #[func(gd_self)]
    fn advance_layers(this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimShotPlayerNode.advance_layers");
        play_due(&mut this.upcast(), delta);
    }

    #[func(gd_self)]
    fn wake(this: Gd<Self>) {
        wake(&mut this.upcast());
    }

    #[func(gd_self)]
    fn register_layers(this: Gd<Self>, shot: Obj) -> bool {
        // The script's own `register` is running: a game's override that calls super must not be asked again.
        let _entered = crate::stock::entered(&this, "register");
        register(&mut this.upcast(), shot)
    }
}
