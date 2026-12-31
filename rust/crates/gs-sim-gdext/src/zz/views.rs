//! Every zombie a client draws, once a frame: how much each is worth, its pose, its flinch and its voice; and the dead
//! ones until they sink.

use crate::stock::Stock;
use godot::classes::{AnimationPlayer, AudioStreamPlayer2D, AudioStreamPlayer3D, Camera3D, Node3D};
use godot::prelude::*;
use gs_sim_present::{Config, Plane as P, classify};

use super::pack_view::GSSimPackView;
use super::view::{GSSimZombieView, present_one};
use super::view_clips::anim;
use crate::figure::v3;

/// Past this nobody hears a zombie.
const HEARD: f32 = 45.0;
/// The most a snapshot's rounding moves the health without a hit.
const HIT_LEAST: f64 = 0.5;
const SINK_LAST: f64 = 1.0;
const SINK_RATE: f64 = 0.6;
const FULL: i64 = -1;

struct Row {
    key: i64,
    body: Gd<Node3D>,
    view: Gd<Node3D>,
    /// None for a pack's own view.
    core: Option<Gd<GSSimZombieView>>,
    /// A pack view's native half; with neither, the view's script draws it.
    pose: Option<Gd<GSSimPackView>>,
    kind: StringName,
    common: bool,
    mutant: bool,
    voice: i64,
    last: i64,
    health: Option<f64>,
    moan: f64,
}

struct Corpse {
    view: Gd<Node3D>,
    core: Option<Gd<GSSimZombieView>>,
    pose: Option<Gd<GSSimPackView>>,
    left: f64,
}

/// The crowd's rows.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZombieViews {
    rows: Vec<Row>,
    corpses: Vec<Corpse>,
}

fn int(node: &Gd<Node3D>, name: &str) -> i64 {
    node.get(name).try_to::<i64>().unwrap_or(0)
}

fn real(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .unwrap_or(0.0)
}

fn alive(row: &Row) -> bool {
    row.body.is_instance_valid() && row.view.is_instance_valid()
}

/// Each row's code from the crowd's LOD object, empty at full cost; and its `offscreen_every`.
fn codes_of(rows: &[Row], lod: &mut Gd<Object>, camera: Option<&Gd<Camera3D>>) -> (Vec<i32>, i64) {
    static LOD: Stock = Stock::new("gs_game_crowd_lod.gd", &["refresh", "judges", "settings"]);
    let every = lod.get("offscreen_every").try_to::<i64>().unwrap_or(1);
    let mut codes = Vec::new();
    let stock = LOD.extends(lod) && LOD.own(lod) == 0;
    let settings = if stock {
        let mut planes = lod.get("_planes").to::<Array<Plane>>();
        let Some(camera) =
            camera.filter(|camera| lod.get("enabled").booleanize() && camera.is_inside_tree())
        else {
            lod.set("camera_at", &Vector3::INF.to_variant());
            planes.clear();
            return (codes, every);
        };
        let at = camera.get_global_position();
        let forward = -camera.get_global_transform().basis.col_c();
        lod.set("camera_at", &at.to_variant());
        lod.set("_forward", &forward.to_variant());
        planes.clear();
        planes.extend_array(&camera.get_frustum());
        if planes.is_empty() {
            return (codes, every);
        }
        let square = |name: &str| real(&lod.get(name)).powi(2);
        let settings = PackedFloat64Array::from([
            -1.,
            0.,
            1.5,
            square("far"),
            square("near"),
            1.e30,
            1.e30,
            square("shadow_until"),
            1.,
            0.,
        ]);
        lod.set("_settings", &settings.to_variant());
        settings
    } else {
        let camera = camera.map_or_else(Variant::nil, |c| c.to_variant());
        lod.call("refresh", &[camera]);
        if !lod.call("judges", &[]).booleanize() {
            return (codes, every);
        }
        let Ok(settings) = lod.call("settings", &[]).try_to::<PackedFloat64Array>() else {
            return (codes, every);
        };
        settings
    };
    let s = settings.as_slice();
    if s.len() < 10 {
        return (codes, every);
    }
    let cfg = Config {
        near2: s[0],
        cone: s[1],
        radius: s[2],
        farthest2: s[3],
        far2: s[4],
        anim_far2: s[5],
        anim_near2: s[6],
        figure2: s[7],
        frustum_on: s[8] != 0.0,
        occlusion: s[9] != 0.0,
    };
    let eye = lod
        .get("camera_at")
        .try_to::<Vector3>()
        .unwrap_or(Vector3::ZERO);
    let ahead = lod
        .get("_forward")
        .try_to::<Vector3>()
        .unwrap_or(Vector3::FORWARD);
    let planes: Vec<P> = lod
        .get("_planes")
        .try_to::<Array<Plane>>()
        .map(|planes| {
            planes
                .iter_shared()
                .map(|p| P {
                    normal: v3(p.normal),
                    d: p.d,
                })
                .collect()
        })
        .unwrap_or_default();
    let mut flat = Vec::with_capacity(rows.len() * 3);
    for row in rows {
        let at = if alive(row) && row.view.is_inside_tree() {
            row.view.get_global_position()
        } else {
            Vector3::splat(f32::INFINITY)
        };
        flat.extend([at.x, at.y, at.z]);
    }
    classify(&cfg, &flat, v3(eye), v3(ahead), &planes, &mut codes);
    (codes, every)
}

/// The native half a pack's view keeps in `native_pose`; None for the game's own view, or a pack that draws in script.
fn pose_of(view: &Gd<Node3D>, core: Option<&Gd<GSSimZombieView>>) -> Option<Gd<GSSimPackView>> {
    if core.is_some() {
        return None;
    }
    view.get("native_pose").try_to::<Gd<GSSimPackView>>().ok()
}

fn draw(
    view: &mut Gd<Node3D>,
    core: Option<&Gd<GSSimZombieView>>,
    pose: Option<&mut Gd<GSSimPackView>>,
    delta: f64,
    frame: (i64, i64),
    code: i64,
    every: i64,
) {
    if let Some(core) = core {
        present_one(core, delta, frame.0, frame.1, code, every);
    } else if let Some(pose) = pose {
        pose.bind_mut().draw(delta, frame.0);
    } else {
        view.set("lod_code", &code.to_variant());
        view.call(
            "present",
            &[
                delta.to_variant(),
                frame.0.to_variant(),
                frame.1.to_variant(),
            ],
        );
    }
}

pub(crate) fn play(
    audio: &mut Gd<Object>,
    kind: &StringName,
    what: &str,
    at: Vector3,
    volume: f64,
) -> i64 {
    static CUES: Stock = Stock::new(
        "zz_audio.gd",
        &["cue_at", "cue", "at", "special_voice", "_legacy"],
    );
    static MANAGER: Stock = Stock::new("gs_audio_manager.gd", &["play_at", "_start"]);
    static CATALOGUE: Stock = Stock::new("gs_audio_catalogue.gd", &["has", "_ensure_index"]);
    let key = StringName::from(what);
    let voice = what == "voice";
    let fallback = |audio: &mut Gd<Object>| {
        if voice {
            audio.call("special_voice", vslice![kind, at]).to::<i64>()
        } else {
            audio
                .call("cue_at", vslice![kind, key, at, volume])
                .to::<i64>()
        }
    };
    if !CUES.extends(audio) || CUES.own(audio) != 0 {
        return fallback(audio);
    }
    let Some(mut manager) = crate::game_frame::obj(audio, "manager") else {
        return 0;
    };
    let cues = audio.get("_cues").to::<VarDictionary>();
    let Some(row) = cues.get(kind) else {
        return fallback(audio);
    };
    let current = crate::any_dict::element(&row)
        .get(what)
        .map_or_else(StringName::new, |v| StringName::from(&v.stringify()));
    let valid = if current.is_empty() {
        false
    } else {
        let Some(mut catalogue) = crate::game_frame::obj(&manager, "catalogue") else {
            return 0;
        };
        let index = catalogue.get("_by_id").to::<VarDictionary>();
        if CATALOGUE.extends(&catalogue)
            && CATALOGUE.own(&catalogue) == 0
            && index.len() == crate::zz_asks::list(&catalogue, "defs").len()
        {
            index.contains_key(&current)
        } else {
            catalogue.call("has", vslice![current]).booleanize()
        }
    };
    let id = if valid {
        current
    } else {
        match what {
            "idle" => StringName::from("moan"),
            "rage" => StringName::from("scream"),
            "attack" => StringName::from("claw"),
            "die" => StringName::from("zombie_die"),
            "voice" => audio
                .get_script()
                .and_then(|script| script.get_script_constant_map().get("SPECIAL_VOICES"))
                .and_then(|voices| crate::any_dict::element(&voices).get(kind))
                .map_or_else(StringName::new, |v| v.to()),
            _ => return 0,
        }
    };
    if id.is_empty() {
        return 0;
    }
    if voice {
        audio.call(
            "_duck_music",
            vslice![StringName::from("special_voice"), 1.6f64],
        );
    }
    #[cfg(feature = "audio")]
    if MANAGER.extends(&manager)
        && MANAGER.own(&manager) == 0
        && let Ok(desk) = manager
            .get("desk")
            .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
    {
        return desk.bind().play_at(&id, at, volume, 1.);
    }
    manager.call("play_at", vslice![id, at, volume]).to()
}

pub(crate) fn cue(audio: &mut Gd<Object>, kind: &StringName, what: &str, at: Vector3) {
    play(audio, kind, what, at, 1.);
}

/// What a zombie says as it starts `a`.
fn speak(audio: &mut Gd<Object>, row: &Row, a: i64, at: Vector3) {
    let own = match a {
        anim::RAGE if row.common => return cue(audio, &row.kind, "rage", at),
        anim::ATTACK | anim::PIN => return cue(audio, &row.kind, "attack", at),
        anim::THROW if row.mutant => return cue(audio, &row.kind, "throw", at),
        anim::FLY if row.mutant && row.last != anim::CHARGE_UP => {
            return cue(audio, &row.kind, "jet", at);
        }
        anim::RAGE
        | anim::LEAP
        | anim::CHARGE
        | anim::VOMIT
        | anim::SPIT
        | anim::TONGUE
        | anim::THROW
        | anim::SCREAM
        | anim::GRAB => true,
        _ => false,
    };
    if own {
        play(audio, &row.kind, "voice", at, 1.);
    }
}

fn move_voice(audio: &mut Gd<Object>, handle: i64, at: Vector3) {
    static AUDIO: Stock = Stock::new("zz_audio.gd", &["move"]);
    static MANAGER: Stock = Stock::new("gs_audio_manager.gd", &["move"]);
    static SINK: Stock = Stock::new("gs_audio_sink_godot.gd", &["move"]);
    if !AUDIO.extends(audio) || AUDIO.own(audio) != 0 {
        audio.call("move", vslice![handle, at]);
        return;
    }
    let Some(mut manager) = crate::game_frame::obj(audio, "manager") else {
        return;
    };
    if !MANAGER.extends(&manager) || MANAGER.own(&manager) != 0 {
        manager.call("move", vslice![handle, at]);
        return;
    }
    if !manager
        .get("_playing")
        .to::<VarDictionary>()
        .contains_key(handle)
    {
        return;
    }
    let Some(mut sink) = crate::game_frame::obj(&manager, "sink") else {
        return;
    };
    if !SINK.extends(&sink) || SINK.own(&sink) != 0 {
        sink.call("move", vslice![handle, at]);
        return;
    }
    let Some(row) = sink
        .get("_busy")
        .to::<VarDictionary>()
        .get(handle)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let Some(player) = row.get("player") else {
        return;
    };
    if let Ok(mut node) = player.try_to::<Gd<AudioStreamPlayer3D>>() {
        node.set_global_position(at);
    } else if let Ok(mut node) = player.try_to::<Gd<AudioStreamPlayer2D>>() {
        node.set_global_position(Vector2::new(at.x, at.z));
    }
}

fn voice(audio: &mut Gd<Object>, row: &mut Row, a: i64, delta: f64, listener: Vector3) {
    let at = row.body.get_global_position();
    if row.voice != 0 {
        move_voice(audio, row.voice, at);
    }
    if at.distance_to(listener) <= HEARD {
        if a != row.last {
            speak(audio, row, a, at);
        }
        row.moan -= delta;
        if row.moan <= 0.0 {
            row.moan = godot::global::randf_range(4.0, 14.0);
            if row.common {
                play(audio, &row.kind, "idle", at, 0.8);
            }
        }
    }
    row.last = a;
}

/// Whether a pack's "death" clip has played out: presenting that view again can start it over.
fn played_out(view: &Gd<Node3D>) -> bool {
    view.get_children()
        .iter_shared()
        .filter_map(|child| child.try_cast::<AnimationPlayer>().ok())
        .find(|player| player.get_assigned_animation() == "death")
        .is_some_and(|player| !player.is_playing())
}

#[godot_api]
impl GSSimZombieViews {
    #[constant]
    const API: i64 = 1;

    /// Draws [param view] on [param body] from the next frame on. [param core] is the view's native half, null when the
    /// view's own script draws it. [param voice] is a sound that follows it, 0 for none.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add(
        &mut self,
        key: i64,
        body: Gd<Node3D>,
        view: Gd<Node3D>,
        core: Option<Gd<GSSimZombieView>>,
        kind: StringName,
        voice: i64,
        moan: f64,
    ) {
        crate::calls::hit("GSSimZombieViews.add");
        self.rows.retain(|row| row.key != key);
        self.rows.push(Row {
            key,
            pose: pose_of(&view, core.as_ref()),
            body,
            view,
            core,
            common: kind == "common",
            mutant: kind == "mutant",
            kind,
            voice,
            last: -1,
            health: None,
            moan,
        });
    }

    #[func]
    pub(crate) fn remove(&mut self, key: i64) {
        crate::calls::hit("GSSimZombieViews.remove");
        self.rows.retain(|row| row.key != key);
    }

    /// Keeps a dead [param view] on the floor for [param seconds].
    #[func]
    pub(crate) fn lay(
        &mut self,
        view: Gd<Node3D>,
        core: Option<Gd<GSSimZombieView>>,
        seconds: f64,
    ) {
        crate::calls::hit("GSSimZombieViews.lay");
        self.corpses.push(Corpse {
            pose: pose_of(&view, core.as_ref()),
            view,
            core,
            left: seconds,
        });
    }

    #[func]
    fn show_corpses(&mut self, on: bool) {
        crate::calls::hit("GSSimZombieViews.show_corpses");
        for corpse in &mut self.corpses {
            if corpse.view.is_instance_valid() {
                corpse.view.set_visible(on);
            }
        }
    }

    #[func]
    fn corpse_count(&self) -> i64 {
        crate::calls::hit("GSSimZombieViews.corpse_count");
        self.corpses.len() as i64
    }

    /// The view whose chest is nearest to [param point], within [param reach] metres; null for none.
    #[func]
    pub(crate) fn nearest(&self, point: Vector3, reach: f64) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimZombieViews.nearest");
        self.rows
            .iter()
            .filter(|row| row.view.is_instance_valid() && row.view.is_inside_tree())
            .map(|row| {
                let chest = row.view.get_global_position() + Vector3::UP;
                (chest.distance_to(point), row)
            })
            .filter(|(d, _)| f64::from(*d) < reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, row)| row.view.clone())
    }

    /// `[key, kind, variant, position, yaw, anim, flags]` of each zombie within [param radius] of [param centre].
    #[func]
    pub(crate) fn around(&self, centre: Vector3, radius: f64) -> VarArray {
        crate::calls::hit("GSSimZombieViews.around");
        let mut out = VarArray::new();
        for row in self.rows.iter().filter(|row| alive(row)) {
            let at = row.body.get_global_position();
            if f64::from(at.distance_to(centre)) > radius {
                continue;
            }
            let one = varray![
                row.key,
                &row.kind,
                &row.view.get("variant"),
                at,
                f64::from(row.body.get_global_rotation().y),
                int(&row.body, "anim"),
                int(&row.body, "flags"),
            ];
            out.push(&one.to_variant());
        }
        out
    }

    /// One frame of the living. [param lod] is the crowd's `GSGameCrowdLod`, [param audio] null for silence. Returns the
    /// keys whose body or view is gone, already dropped here.
    #[func(gd_self)]
    pub(super) fn present(
        mut this: Gd<Self>,
        delta: f64,
        listener: Vector3,
        camera: Option<Gd<Camera3D>>,
        mut lod: Gd<Object>,
        mut audio: Option<Gd<Object>>,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimZombieViews.present");
        // Taken out: a view's script may add or remove a zombie while the crowd is drawn.
        let mut rows = std::mem::take(&mut this.bind_mut().rows);
        let (codes, every) = codes_of(&rows, &mut lod, camera.as_ref());
        let mut gone = PackedInt64Array::new();
        for (i, row) in rows.iter_mut().enumerate() {
            if !alive(row) {
                gone.push(row.key);
                continue;
            }
            let a = int(&row.body, "anim");
            let flags = int(&row.body, "flags");
            let health = real(&row.body.get("health"));
            let was = row.health.replace(health).unwrap_or(health);
            if health < was - HIT_LEAST && health > 0.0 {
                let code = int(&row.body, "hit_code");
                row.view.call(
                    "flinch_from",
                    &[code.to_variant(), (health as i64).to_variant()],
                );
            }
            let code = codes.get(i).map_or(FULL, |&c| i64::from(c));
            draw(
                &mut row.view,
                row.core.as_ref(),
                row.pose.as_mut(),
                delta,
                (a, flags),
                code,
                every,
            );
            if let Some(audio) = audio.as_mut().filter(|_| row.body.is_instance_valid()) {
                voice(audio, row, a, delta, listener);
            }
        }
        rows.retain(alive);
        let mut me = this.bind_mut();
        let added = std::mem::take(&mut me.rows);
        rows.retain(|row| added.iter().all(|new| new.key != row.key));
        rows.extend(added);
        me.rows = rows;
        gone
    }

    /// One frame of the dead: the fall, then the last second sinking.
    #[func(gd_self)]
    pub(super) fn present_corpses(mut this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimZombieViews.present_corpses");
        let mut corpses = std::mem::take(&mut this.bind_mut().corpses);
        corpses.retain_mut(|corpse| {
            corpse.left -= delta;
            if !corpse.view.is_instance_valid() {
                return false;
            }
            if corpse.core.is_some() || !played_out(&corpse.view) {
                draw(
                    &mut corpse.view,
                    corpse.core.as_ref(),
                    corpse.pose.as_mut(),
                    delta,
                    (anim::DEAD, 0),
                    FULL,
                    1,
                );
            }
            if corpse.left < SINK_LAST {
                let mut at = corpse.view.get_position();
                at.y -= (delta * SINK_RATE) as f32;
                corpse.view.set_position(at);
            }
            if corpse.left <= 0.0 {
                corpse.view.queue_free();
            }
            corpse.left > 0.0
        });
        let mut me = this.bind_mut();
        corpses.append(&mut me.corpses);
        me.corpses = corpses;
    }
}
