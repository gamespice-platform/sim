//! `GSSimShotFrame`: one use of a gun as fc-weapons' `AwShotFx` shows it: its report, whether it is drawn at all, the
//! barrel's smoke and the call that draws it. The scripts are asked for what they alone know, and that is kept.

use std::collections::{HashMap, HashSet};

use godot::classes::{AudioStream, Engine, Script};
use godot::global::{linear_to_db, randi};
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::names::{read, read_array, read_dict};
use crate::shot_frame::GSSimShotFrame;
use crate::shot_play::{away, beyond, rule};

type Obj = Gd<Object>;

const SOUND: &str = "res://addons/fc_weapons/view/aw_weapon_sound.gd";
const PACK_GUNS: &str = "res://addons/fc_weapons/content/aw_pack_guns.gd";
const CATALOGUE: &str = "res://addons/fc_weapons/content/aw_weapon_catalogue.gd";
const EFFECTS: &str = "res://addons/fc_weapons/view/aw_shot_fx.gd";
const WEAPON_SOUND: &str = "res://addons/gs_weapon/core/gs_weapon_sound.gd";

/// `AwShotFx.FAR_METRES` and `MAX_TRACERS_PER_USE`.
const FAR_METRES: f64 = 60.0;
const MAX_TRACERS: usize = 6;
/// `GSWeaponSound.TAIL_DELAY` and `TAIL_GAIN_DB`.
const TAIL_DELAY: f64 = 0.06;
const TAIL_GAIN_DB: f64 = -9.0;
/// `aw_barrel_smoke.gd`'s `QUALITY`.
#[cfg(feature = "present")]
const QUALITY: [f64; 4] = [0.35, 0.6, 0.85, 1.0];
/// `AwShotLayers.STOCK_CLASSES`.
const STOCK: [&str; 13] = [
    "light", "magnum", "smg", "rifle", "heavy", "sniper", "shotgun", "launcher", "minigun", "beam",
    "charge", "swing", "throw",
];
/// `AwWeaponNet`'s kinds as `GSWeaponOutcome` names them.
const KINDS: [&str; 6] = ["none", "shot", "swing", "spawn", "beam", "throw"];
/// `AwShotFx.ShotKind`.
pub(crate) const LAUNCH: i64 = 0;
const ROUNDS: i64 = 1;
const BEAM: i64 = 2;
const RAIL: i64 = 3;

/// What the scripts said once. Scripts by instance id: a reference held here would keep the script whose static variable
/// holds this.
#[derive(Default)]
pub(crate) struct Known {
    scripts: HashMap<&'static str, InstanceId>,
    /// The class a gun's use sounds like, by gun and whether it launches.
    classes: HashMap<(StringName, bool), StringName>,
    /// The stock shot of each class.
    stock: HashMap<StringName, StringName>,
    guns: HashMap<StringName, Gun>,
    /// Pack guns registered when `guns` was filled.
    pack_guns: usize,
    /// A pool's or shooter's layers and the gun already asked to register there.
    asked: HashSet<(InstanceId, StringName)>,
    /// The frame of the last shot drawn for somebody else, and how many it drew.
    crowd: (u64, i64),
    /// The shared smoke node of each viewport.
    smoke: HashMap<InstanceId, InstanceId>,
    /// A gun's row in the smoke library, by catalogue (none for the pack's) and gun.
    rows: HashMap<(Option<InstanceId>, StringName), i64>,
    /// How each smoke node was last tuned.
    tuned: HashMap<InstanceId, (f64, i64, Vector3)>,
}

/// `AwShotLayers`' statics about one gun.
#[derive(Clone, Default)]
struct Gun {
    name: StringName,
    own_sound: bool,
    late: bool,
    shot: StringName,
}

/// One use of a gun as the shot crowd draws it.
#[cfg_attr(not(feature = "present"), allow(dead_code))]
pub(crate) struct Use<'a> {
    pub(crate) muzzle: Transform3D,
    /// Where each ray starts and its way, in pairs.
    pub(crate) rays: PackedVector3Array,
    /// [`LAUNCH`], [`ROUNDS`], [`BEAM`] or [`RAIL`].
    pub(crate) kind: i64,
    pub(crate) reach: f64,
    /// A rail's charge.
    pub(crate) draw: f64,
    /// Scales the flash; 0 for none.
    pub(crate) size: f64,
    pub(crate) rocket: bool,
    pub(crate) class: &'a StringName,
    pub(crate) id: &'a StringName,
    /// The player's own view.
    pub(crate) local: bool,
    /// Valid, it answers the muzzle as it is now.
    pub(crate) follow: Callable,
}

#[cfg(feature = "present")]
use crate::shot_crowd::GSSimShotCrowd as Crowd;

#[cfg(not(feature = "present"))]
struct Crowd;

#[cfg(not(feature = "present"))]
impl Crowd {
    fn fire_use(_: &mut Gd<Node>, _: &mut Gd<Node3D>, _: Use) {}

    fn round_seen(
        _: &mut Gd<Node>,
        _: &mut Gd<Node3D>,
        _: &Use,
        _: Option<Gd<Node3D>>,
        _: Transform3D,
    ) {
    }
}

fn plain(of: &Gd<Node3D>) -> Obj {
    of.clone().upcast()
}

fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}

fn callable(of: &Obj, name: &str) -> Option<Callable> {
    of.get(name)
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
}

fn stream(v: &Variant) -> Option<Gd<AudioStream>> {
    v.try_to().ok()
}

/// `AwShotLayers.shot_class`: the stock class, or none.
pub(crate) fn stock_class(class: &StringName) -> Option<StringName> {
    let name = class.to_string();
    if name == "suppressed" {
        return Some("light".into());
    }
    STOCK.contains(&name.as_str()).then(|| class.clone())
}

fn roofed(fx: &Obj) -> bool {
    obj(fx, "roof").is_some_and(|roof| flag(&roof, "roofed"))
}

/// Metres to the camera when somebody else's gun may be too far to notice; none for the player's own.
fn watched_from(fx: &Gd<Node3D>, at: Vector3) -> Option<f64> {
    if fx.get("first_person").booleanize() || !fx.is_inside_tree() {
        return None;
    }
    away(fx, at)
}

/// Fires `id` on the layered shot player, waking it. True when a layer sounded.
#[cfg(feature = "audio")]
pub(crate) fn fire_layers(
    player: &Obj,
    id: &StringName,
    at: Vector3,
    suppressed: bool,
    volume: f64,
) -> bool {
    play_layers(player, id, at, suppressed, volume).is_some_and(|n| n > 0)
}

/// Some callers distinguish a known report with zero voices from an unavailable report.
#[cfg(feature = "audio")]
pub(crate) fn play_layers(
    player: &Obj,
    id: &StringName,
    at: Vector3,
    suppressed: bool,
    volume: f64,
) -> Option<i64> {
    let layered = obj(player, "rules").is_some_and(|rules| flag(&rules, "layers"));
    if !layered {
        return None;
    }
    let native = player
        .get("_native")
        .try_to::<Gd<crate::shot_player::GSSimShotPlayer>>()
        .ok()?;
    if !native.bind().has(id) {
        return None;
    }
    if flag(player, "_asleep") {
        let mut player = player.clone();
        player.set("_asleep", &false.to_variant());
        if let Ok(mut node) = player.try_cast::<Node>() {
            node.set_process(true);
        }
    }
    let played = native.bind().shoot(id, at, suppressed, volume);
    Some(played.unwrap_or_default())
}

#[cfg(not(feature = "audio"))]
pub(crate) fn fire_layers(_: &Obj, _: &StringName, _: Vector3, _: bool, _: f64) -> bool {
    false
}

impl GSSimShotFrame {
    /// The script at `path`, loaded once.
    fn script(this: &mut Gd<Self>, path: &'static str) -> Option<Obj> {
        let known = this.bind().reported.scripts.get(path).copied();
        if let Some(found) = known.and_then(|id| Gd::<Object>::try_from_instance_id(id).ok()) {
            return Some(found);
        }
        let found = try_load::<Script>(path).ok()?.upcast::<Object>();
        let id = found.instance_id();
        this.bind_mut().reported.scripts.insert(path, id);
        Some(found)
    }

    /// `AwWeaponSound.class_for`.
    pub(crate) fn class_of(this: &mut Gd<Self>, id: &StringName, kind: &str) -> StringName {
        if matches!(kind, "swing" | "throw" | "beam") {
            return kind.into();
        }
        let Some(sound) = Self::script(this, SOUND) else {
            return "rifle".into();
        };
        // A game may register a class at any time.
        let own = read_dict(&sound, &"_classes".into()).get(id);
        if let Some(own) = own {
            return own.try_to().unwrap_or_default();
        }
        let key = (id.clone(), kind == "spawn");
        let known = this.bind().reported.classes.get(&key).cloned();
        known.unwrap_or_else(|| {
            let class = crate::gs_weapon::aw_sound::class(&sound.clone().cast(), id, kind);
            this.bind_mut().reported.classes.insert(key, class.clone());
            class
        })
    }

    pub(crate) fn gun_name(this: &mut Gd<Self>, id: &StringName) -> StringName {
        Self::gun(this, id).name
    }

    fn gun(this: &mut Gd<Self>, id: &StringName) -> Gun {
        let packs = Self::script(this, PACK_GUNS)
            .map_or(0, |script| read_dict(&script, &"dirs".into()).len());
        if this.bind().reported.pack_guns != packs {
            let mut own = this.bind_mut();
            own.reported.pack_guns = packs;
            own.reported.guns.clear();
        }
        let known = this.bind().reported.guns.get(id).cloned();
        if let Some(known) = known {
            return known;
        }
        let (name, late, own_sound) = crate::gs_weapon::aw_sound::gun(id);
        let shot = if name.is_empty() {
            StringName::default()
        } else {
            StringName::from(&format!("aw_gun_{name}"))
        };
        let gun = Gun {
            own_sound,
            late,
            shot,
            name,
        };
        let mut own = this.bind_mut();
        own.reported.guns.insert(id.clone(), gun.clone());
        gun
    }

    /// The layered shot of `id`'s gun, or its class's. False leaves the single sound to the caller.
    fn layered(
        this: &mut Gd<Self>,
        fx: &mut Gd<Node3D>,
        id: &StringName,
        kind: &str,
        class: &StringName,
        at: Vector3,
    ) -> bool {
        let script = plain(fx);
        if !flag(&script, "layered_shots") || !fx.is_inside_tree() {
            return false;
        }
        // A launcher's use is a spawn and the beamer's a beam: their own recordings play too.
        let gun = matches!(kind, "shot" | "spawn" | "beam")
            .then(|| Self::gun(this, id))
            .filter(|gun| gun.own_sound);
        let stock = stock_class(class);
        if stock.is_none() && gun.is_none() {
            return false;
        }
        let mut found = obj(&script, "_layers");
        if found.is_none() && crate::gs_weapon::aw_effects::prewarm(fx) {
            found = obj(&script, "_layers");
        }
        let Some(mut layers) = found.filter(|l| flag(l, "_ready_ok")) else {
            return false;
        };
        let has =
            |layers: &Obj, gun: &Gun| read_dict(layers, &"_guns".into()).contains_key(&gun.name);
        if let Some(gun) = gun.as_ref().filter(|gun| gun.late)
            && !has(&layers, gun)
        {
            let key = (layers.instance_id(), gun.name.clone());
            if this.bind_mut().reported.asked.insert(key) {
                #[cfg(feature = "audio")]
                crate::gs_weapon::layered::register_gun(&mut layers, &gun.name);
                #[cfg(not(feature = "audio"))]
                layers.call("_register_gun", &[gun.name.to_variant()]);
            }
        }
        let shot = match gun.filter(|gun| has(&layers, gun)) {
            Some(gun) => gun.shot,
            None => {
                let Some(stock) = stock else { return false };
                Self::stock_shot(this, &layers, stock)
            }
        };
        let (Some(mut manager), Some(player)) = (obj(&layers, "manager"), obj(&layers, "player"))
        else {
            return false;
        };
        let camera = fx.get_viewport().and_then(|v| v.get_camera_3d());
        let ear = camera.map_or(at, |c| c.get_global_position());
        manager.set("listener_position", &ear.to_variant());
        let quiet = *class == StringName::from("suppressed");
        fire_layers(&player, &shot, at, quiet, num(&script, "report_scale"))
    }

    fn stock_shot(this: &mut Gd<Self>, layers: &Obj, class: StringName) -> StringName {
        let known = this.bind().reported.stock.get(&class).cloned();
        known.unwrap_or_else(|| {
            let id = if obj(layers, "_stock").is_some() {
                StringName::from(&format!("shot_{class}"))
            } else {
                StringName::default()
            };
            this.bind_mut().reported.stock.insert(class, id.clone());
            id
        })
    }

    /// `AwWeaponSound.stream_for`: the gun's own recording, else its class's.
    fn single(this: &mut Gd<Self>, id: &StringName, class: &StringName) -> Option<Gd<AudioStream>> {
        let sound = Self::script(this, SOUND)?;
        if let Some(own) = read_dict(&sound, &"_overrides".into()).get(id) {
            return stream(&own);
        }
        crate::gs_weapon::sounds::stream(&mut sound.cast(), class)
    }

    fn sound_of_use(
        this: &mut Gd<Self>,
        fx: &mut Gd<Node3D>,
        id: &StringName,
        kind: &str,
        at: Vector3,
    ) {
        let script = plain(fx);
        if kind == "none" || !flag(&script, "sounds") {
            return;
        }
        if beyond(watched_from(fx, at), rule(&script, "voice_distance")) {
            return;
        }
        // A landed hit of this swing has its own sound (play_body_hit).
        let swing = if kind == "swing" {
            id.clone()
        } else {
            StringName::default()
        };
        fx.set("_swing_id", &swing.to_variant());
        let level = linear_to_db(num(&script, "report_scale"));
        let report = StringName::from("report");
        let Some(sound) = Self::script(this, SOUND) else {
            return;
        };
        // A suppressed gun's own report wins over the host's and the class's.
        let own = read_dict(&sound, &"_overrides".into());
        if kind == "shot" && !id.is_empty() && !own.is_empty() {
            let quiet = own.get(&StringName::from(&format!("{id}/suppressed")));
            if let Some(quiet) = quiet.as_ref().and_then(stream)
                && (flag(&script, "suppressed")
                    || Self::class_of(this, id, kind) == StringName::from("suppressed"))
            {
                Self::voice(this.clone(), fx.clone(), Some(quiet), at, level, report);
                return;
            }
        }
        if let Some(host) = callable(&script, "shot_sound") {
            let asked = [
                id.to_variant(),
                StringName::from(kind).to_variant(),
                at.to_variant(),
                roofed(&script).to_variant(),
            ];
            if host.call(&asked).booleanize() {
                return;
            }
        }
        let class = Self::class_of(this, id, kind);
        if Self::layered(this, fx, id, kind, &class, at) {
            if !fx.get_signal_connection_list("heard").is_empty() {
                let heard = Self::single(this, id, &class);
                fx.emit_signal("heard", &[heard.to_variant()]);
            }
            return;
        }
        let metres = away(fx, at).unwrap_or(0.0);
        let own = read_dict(&sound, &"_overrides".into());
        let far = if metres > FAR_METRES && !own.contains_key(id) {
            if own.contains_key(&class) {
                None
            } else {
                crate::gs_weapon::sounds::far(&class, randi() as i64)
            }
        } else {
            None
        };
        let heard = far.or_else(|| Self::single(this, id, &class));
        Self::voice(this.clone(), fx.clone(), heard, at, level, report);
        Self::tail(this, fx, &class, at, level);
    }

    /// Indoors the class's distant recording follows the report.
    fn tail(this: &mut Gd<Self>, fx: &Gd<Node3D>, class: &StringName, at: Vector3, level: f64) {
        let Some(sounds) = Self::script(this, WEAPON_SOUND) else {
            return;
        };
        let indoors = roofed(&plain(fx));
        if !fx.is_inside_tree() || (!indoors && callable(&sounds, "tail_picker").is_none()) {
            return;
        }
        let asked = [
            class.to_variant(),
            indoors.to_variant(),
            randi().to_variant(),
        ];
        let tail = if let Some(picker) = callable(&sounds, "tail_picker") {
            stream(&picker.call(&asked))
        } else {
            crate::gs_weapon::sounds::far(class, asked[2].to::<i64>())
        };
        let Some(tail) = tail else {
            return;
        };
        let play = Callable::from_object_method(fx, "_play").bind(&[
            tail.to_variant(),
            at.to_variant(),
            (TAIL_GAIN_DB + level).to_variant(),
        ]);
        fx.get_tree()
            .create_timer(TAIL_DELAY)
            .connect("timeout", &play);
    }

    /// Whether a use at `at` is drawn: somebody else's is dropped far off, and past the crowd's shots of one frame.
    fn is_drawn(this: &mut Gd<Self>, fx: &Gd<Node3D>, at: Vector3) -> bool {
        let script = plain(fx);
        if !flag(&script, "visuals") {
            return false;
        }
        if flag(&script, "first_person") {
            return true;
        }
        if beyond(watched_from(fx, at), rule(&script, "fx_distance")) {
            return false;
        }
        let most = rule(&script, "crowd_frame") as i64;
        if most <= 0 {
            return true;
        }
        let frame = Engine::singleton().get_process_frames();
        let mut own = this.bind_mut();
        let crowd = &mut own.reported.crowd;
        if crowd.0 != frame {
            *crowd = (frame, 0);
        }
        if crowd.1 >= most {
            return false;
        }
        crowd.1 += 1;
        true
    }

    /// The node drawing the smoke in `fx`'s viewport: a pool's is remembered, a shooter's own is asked for.
    fn smoke_node(this: &mut Gd<Self>, fx: &Gd<Node3D>) -> Option<Gd<Node>> {
        let view = fx.get_viewport()?.instance_id();
        let known = this.bind().reported.smoke.get(&view).copied();
        let kept = known
            .and_then(|id| Gd::<Node>::try_from_instance_id(id).ok())
            .filter(|node| {
                node.is_inside_tree()
                    && node.can_process()
                    && node.get_viewport().is_some_and(|v| v.instance_id() == view)
            });
        if kept.is_some() {
            return kept;
        }
        let node = crate::gs_weapon::aw_effects::smoke(&fx.clone().upcast())?;
        if node.get_parent().map(|p| p.instance_id()) != Some(fx.instance_id()) {
            let id = node.instance_id();
            this.bind_mut().reported.smoke.insert(view, id);
        }
        Some(node)
    }

    /// The row of `id`'s gun in the smoke library, -1 for none.
    fn smoke_row(this: &mut Gd<Self>, fx: &Obj, id: &StringName) -> i64 {
        let own = obj(fx, "catalogue");
        let key = (own.as_ref().map(Gd::instance_id), id.clone());
        let known = this.bind().reported.rows.get(&key).copied();
        if let Some(row) = known {
            return row;
        }
        let shared = || {
            let mut script = Self::script(this, CATALOGUE)?;
            script.call("shared", &[]).try_to::<Obj>().ok()
        };
        let Some(mut guns) = own.or_else(shared) else {
            return -1;
        };
        let def = crate::gs_weapon::inventory::catalogue_def(&mut guns, id).to_variant();
        if def.is_nil() {
            return -1;
        }
        let row = Self::heat_row(this, &def);
        this.bind_mut().reported.rows.insert(key, row);
        row
    }

    fn heat_row(_this: &mut Gd<Self>, def: &Variant) -> i64 {
        crate::gs_weapon::aw_sound::index(def)
    }

    /// The barrel's smoke for this shot. Read off the weapon, not the sound class: a suppressor hides the flash, not the
    /// smoke.
    fn smoke_of_use(
        this: &mut Gd<Self>,
        fx: &mut Gd<Node3D>,
        muzzle: Transform3D,
        id: &StringName,
        own: bool,
        seated: bool,
    ) {
        let script = plain(fx);
        let gun = obj(&script, "barrel_node").and_then(|g| g.try_cast::<Node3D>().ok());
        fx.set("barrel_node", &Variant::nil());
        let size = if own {
            num(&script, "first_person_flash_scale")
        } else {
            1.0
        };
        if rule(&script, "barrel_smoke") <= 0.0 || size <= 0.0 || id.is_empty() {
            return;
        }
        let metres = if own {
            None
        } else {
            watched_from(fx, muzzle.origin)
        };
        if beyond(metres, rule(&script, "smoke_distance")) {
            return;
        }
        let Some(node) = Self::smoke_node(this, fx) else {
            return;
        };
        let row = Self::smoke_row(this, &script, id);
        let layer = if own {
            num(&script, "first_person_layer") as i64
        } else {
            -1
        };
        Self::puff(this, &script, node, row, gun, muzzle, layer, size, seated);
    }

    /// One shot on a smoke node. `effects` is an `AwShotFx` or its script: the settings are the class's own.
    #[cfg(feature = "present")]
    #[allow(clippy::too_many_arguments)]
    fn puff(
        this: &mut Gd<Self>,
        effects: &Obj,
        mut node: Gd<Node>,
        row: i64,
        gun: Option<Gd<Node3D>>,
        muzzle: Transform3D,
        layer: i64,
        size: f64,
        seated: bool,
    ) {
        if row < 0 {
            return;
        }
        let quality = (num(effects, "smoke_quality") as i64).clamp(0, 3) as usize;
        let amount = rule_of(effects, "barrel_smoke") * QUALITY[quality];
        if amount <= 0.0 {
            return;
        }
        let smoke = node
            .get("_smoke")
            .try_to::<Gd<crate::barrel_smoke::GSSimBarrelSmoke>>();
        let Ok(mut smoke) = smoke else { return };
        let wind: Vector3 = read(effects, &"smoke_wind".into());
        let tuned = (amount, rule_of(effects, "smoke_limit") as i64, wind);
        let id = node.instance_id();
        if this.bind().reported.tuned.get(&id) != Some(&tuned) {
            this.bind_mut().reported.tuned.insert(id, tuned);
            smoke.bind_mut().tune(tuned.0, tuned.1, tuned.2);
        }
        if layer >= 0 {
            let mask = if layer > 0 { 1u32 << (layer - 1) } else { 1 };
            for draw in ["_view", "_view_glow"] {
                let draw = obj(&node.clone().upcast(), draw)
                    .and_then(|d| d.try_cast::<godot::classes::VisualInstance3D>().ok());
                if let Some(mut draw) = draw
                    && draw.get_layer_mask() != mask
                {
                    draw.set_layer_mask(mask);
                }
            }
        }
        smoke
            .bind_mut()
            .fired(gun, muzzle, row, layer >= 0, size, seated);
        node.set_process(true);
    }

    #[cfg(not(feature = "present"))]
    #[allow(clippy::too_many_arguments)]
    fn puff(
        _: &mut Gd<Self>,
        _: &Obj,
        _: Gd<Node>,
        _: i64,
        _: Option<Gd<Node3D>>,
        _: Transform3D,
        _: i64,
        _: f64,
        _: bool,
    ) {
    }

    /// The shot crowd drawing for `fx`, built on its first use.
    fn crowd(fx: &mut Gd<Node3D>) -> Option<Gd<Node>> {
        crate::gs_weapon::aw_effects::crowd(fx)
    }
}

/// `limit` of `of.rules`.
#[cfg(feature = "present")]
fn rule_of(of: &Obj, limit: &str) -> f64 {
    obj(of, "rules").map_or(0.0, |rules| num(&rules, limit))
}

/// How a class is drawn when it is not a launch.
fn drawn_as(class: &StringName, beam: bool) -> i64 {
    match class.to_string().as_str() {
        "charge" | "rail" => RAIL,
        _ if beam => BEAM,
        _ => ROUNDS,
    }
}

/// The rays of `shots`, each its start and its way, at most [`MAX_TRACERS`], and how far the longest goes.
fn rays_of(outcome: &Obj) -> (PackedVector3Array, f64) {
    let mut rays = PackedVector3Array::new();
    let mut reach = 0.0_f64;
    for shot in read_array(outcome, &"shots".into()).iter_shared() {
        let Ok(shot) = shot.try_to::<Obj>() else {
            continue;
        };
        let origin: Vector3 = read(&shot, &"origin".into());
        let left = MAX_TRACERS.saturating_sub(rays.len() / 2);
        let pellets = read_array(&shot, &"pellets".into());
        if pellets.is_empty() {
            if left > 0 {
                rays.push(origin);
                rays.push(read::<Vector3>(&shot, &"direction".into()));
            }
        } else {
            for way in pellets.iter_shared().take(left) {
                rays.push(origin);
                rays.push(way.try_to::<Vector3>().unwrap_or_default());
            }
        }
        reach = reach.max(float(&shot.get("max_range")));
    }
    (rays, reach)
}

#[godot_api(secondary)]
impl GSSimShotFrame {
    /// The report of a use of [param id], a [param kind] of `GSWeaponOutcome`, at [param at]: a pack's suppressed one, the
    /// game's, the layered shot, or a single recording with its room tail.
    #[func(gd_self)]
    fn report(
        mut this: Gd<Self>,
        mut fx: Gd<Node3D>,
        id: StringName,
        kind: StringName,
        at: Vector3,
    ) {
        crate::calls::hit("GSSimShotFrame.report");
        Self::sound_of_use(&mut this, &mut fx, &id, &kind.to_string(), at);
    }

    /// The smoke of a shot of [param id] from [param muzzle]; [param own] is the local player's gun, [param seated] a muzzle
    /// that is the drawn gun's own.
    #[func(gd_self)]
    fn smoke(
        mut this: Gd<Self>,
        mut fx: Gd<Node3D>,
        muzzle: Transform3D,
        id: StringName,
        own: bool,
        seated: bool,
    ) {
        crate::calls::hit("GSSimShotFrame.smoke");
        Self::smoke_of_use(&mut this, &mut fx, muzzle, &id, own, seated);
    }

    /// A shot of the weapon [param def] on the smoke node [param node]. [param gun]: the drawn gun the smoke stays on, null
    /// for a puff alone. [param layer]: the local gun's render layer (0: all), -1 anybody else's.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn smoke_on(
        mut this: Gd<Self>,
        node: Gd<Node>,
        def: Variant,
        gun: Option<Gd<Node3D>>,
        muzzle: Transform3D,
        layer: i64,
        size: f64,
        seated: bool,
    ) {
        crate::calls::hit("GSSimShotFrame.smoke_on");
        let Some(effects) = Self::script(&mut this, EFFECTS) else {
            return;
        };
        if def.is_nil() {
            return;
        }
        let row = Self::heat_row(&mut this, &def);
        Self::puff(
            &mut this, &effects, node, row, gun, muzzle, layer, size, seated,
        );
    }

    /// `AwShotFx.play_use`: a use this machine simulated, heard and drawn.
    #[func(gd_self)]
    pub(crate) fn use_shot(
        mut this: Gd<Self>,
        mut fx: Gd<Node3D>,
        outcome: Option<Gd<Object>>,
        muzzle: Transform3D,
        id: StringName,
        follow: Callable,
    ) {
        crate::calls::hit("GSSimShotFrame.use_shot");
        let Some(outcome) = outcome.filter(|o| flag(o, "used")) else {
            return;
        };
        if !fx.is_inside_tree() {
            return;
        }
        let kind = read::<StringName>(&outcome, &"kind".into()).to_string();
        Self::sound_of_use(&mut this, &mut fx, &id, &kind, muzzle.origin);
        if kind == "swing" || kind == "throw" || !Self::is_drawn(&mut this, &fx, muzzle.origin) {
            return;
        }
        let Some(mut crowd) = Self::crowd(&mut fx) else {
            return;
        };
        // By the weapon's own class: a grenade's low-pressure thump must not draw a rocket's 1.4x launcher flash.
        let class = Self::class_of(&mut this, &id, &kind);
        let beam = kind == "beam";
        if !beam {
            let seated = follow.is_valid();
            Self::smoke_of_use(&mut this, &mut fx, muzzle, &id, true, seated);
        }
        let mut rocket = false;
        let (drawn, size, (rays, reach)) = if kind == "spawn" {
            rocket = crate::gs_weapon::aw_effects::rocket(&fx, &id);
            let none = (PackedVector3Array::new(), 0.0);
            (LAUNCH, if rocket { 1.4 } else { 1.0 }, none)
        } else {
            let size = if beam { 0.0 } else { 1.0 };
            (drawn_as(&class, beam), size, rays_of(&outcome))
        };
        let shot = Use {
            muzzle,
            rays,
            kind: drawn,
            reach,
            draw: num(&plain(&fx), "rail_charge"),
            size,
            rocket,
            class: &class,
            id: &id,
            local: true,
            follow,
        };
        Crowd::fire_use(&mut crowd, &mut fx, shot);
    }

    /// A muzzle flash alone, [param size] times the stock one, as a shot of [param class] draws it.
    #[func]
    fn flash(mut fx: Gd<Node3D>, muzzle: Transform3D, size: f64, class: StringName) {
        crate::calls::hit("GSSimShotFrame.flash");
        let Some(mut crowd) = Self::crowd(&mut fx) else {
            return;
        };
        let shot = Use {
            muzzle,
            rays: PackedVector3Array::new(),
            kind: LAUNCH,
            reach: 0.0,
            draw: 0.0,
            size,
            rocket: false,
            class: &class,
            id: &StringName::default(),
            local: true,
            follow: Callable::invalid(),
        };
        Crowd::fire_use(&mut crowd, &mut fx, shot);
    }

    /// `AwShotFx.play_remote`: a use somebody else made, known by its kind on the wire.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn use_seen(
        mut this: Gd<Self>,
        mut fx: Gd<Node3D>,
        kind: i64,
        muzzle: Transform3D,
        direction: Vector3,
        id: StringName,
        charge: f64,
        follow: Callable,
    ) {
        crate::calls::hit("GSSimShotFrame.use_seen");
        if !fx.is_inside_tree() {
            return;
        }
        let kind = usize::try_from(kind)
            .ok()
            .and_then(|k| KINDS.get(k).copied())
            .unwrap_or("none");
        Self::sound_of_use(&mut this, &mut fx, &id, kind, muzzle.origin);
        if matches!(kind, "swing" | "throw" | "none")
            || !Self::is_drawn(&mut this, &fx, muzzle.origin)
        {
            return;
        }
        let Some(mut crowd) = Self::crowd(&mut fx) else {
            return;
        };
        let script = plain(&fx);
        let class = Self::class_of(&mut this, &id, kind);
        let drawn = drawn_as(&class, kind == "beam");
        let launch = kind == "spawn";
        let rides = follow.is_valid();
        if launch || drawn != BEAM {
            Self::smoke_of_use(&mut this, &mut fx, muzzle, &id, false, rides);
        }
        let carrier = obj(&script, "carrier").and_then(|c| c.try_cast::<Node3D>().ok());
        let hooked = num(&script, "shot_hooks") != 0.0;
        let use_of = |rays: PackedVector3Array, kind: i64, draw: f64, on: Callable| Use {
            muzzle,
            rays,
            kind,
            reach: if kind == LAUNCH {
                0.0
            } else {
                num(&script, "miss_distance")
            },
            draw,
            size: f64::from(kind == LAUNCH),
            rocket: false,
            class: &class,
            id: &id,
            local: false,
            follow: on,
        };
        // A watcher's streak stays where the shot left; only the flash rides the gun.
        let ray = PackedVector3Array::from([muzzle.origin, direction]);
        if !launch && drawn == ROUNDS && !hooked && (!rides || carrier.is_some()) {
            let (on, barrel) = if rides {
                (carrier, crate::gs_weapon::follow(&follow).unwrap_or(muzzle))
            } else {
                (None, muzzle)
            };
            let mut shot = use_of(ray, drawn, 0.0, Callable::invalid());
            shot.size = 1.0;
            Crowd::round_seen(&mut crowd, &mut fx, &shot, on, barrel);
            return;
        }
        if launch || drawn != BEAM {
            let mut shot = use_of(PackedVector3Array::new(), LAUNCH, 0.0, follow);
            shot.rocket = launch && crate::gs_weapon::aw_effects::rocket(&fx, &id);
            if shot.rocket {
                shot.size = 1.4;
            }
            Crowd::fire_use(&mut crowd, &mut fx, shot);
        }
        if !launch {
            let shot = use_of(ray, drawn, charge, Callable::invalid());
            Crowd::fire_use(&mut crowd, &mut fx, shot);
        }
    }
}
