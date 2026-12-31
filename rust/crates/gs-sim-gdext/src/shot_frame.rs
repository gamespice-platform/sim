//! `GSSimShotFrame`: what fc-weapons' shot effects, layered shot sounds and other people's reloads do each frame, whole in
//! one call each. The state stays the scripts' fields; a script method runs only for something due.

use godot::builtin::{AnyArray, EulerOrder};
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::names::{names, read, read_array, read_dict};

type Obj = Gd<Object>;

/// `AwWeaponSound.RELOAD_IN`: the magazine going home.
const RELOAD_IN: &str = "reload_in";
pub(crate) const MARK_LIFE: f64 = 8.0;
/// The least time between two shells of a by-the-round reload.
const SHELL_LEAST: f64 = 0.05;

names!(Keys {
    clock = "_clock",
    in_at = "_in_at",
    next = "_next",
    nodes = "_nodes",
    plan = "_plan",
    shell_at = "_shell_at",
    shells = "_shells",
    waiting = "_waiting",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimShotFrame {
    /// What gs-audio said of each recording, for `voice` ([`crate::shot_play`]).
    pub(crate) decoded: crate::shot_play::Decoded,
    /// What the scripts said of each gun, for `use_shot` ([`crate::shot_report`]).
    pub(crate) reported: crate::shot_report::Known,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimShotFrame {
    /// `AwShotFx.advance` by [param delta] seconds. With [param own_frame] it is the node's own frame: the shot crowd steps
    /// itself, and a shooter with nothing left to move goes to sleep.
    #[func(gd_self)]
    pub(crate) fn effects(this: Gd<Self>, mut fx: Gd<Node3D>, delta: f64, own_frame: bool) {
        crate::calls::hit("GSSimShotFrame.effects");
        let mut script = fx.clone().upcast::<Object>();
        let shared = script.get("_layers_shared").booleanize();
        let layers = if shared {
            None
        } else {
            obj(&script, "_layers")
        };
        if let Some(layers) = &layers {
            probe(layers, &fx, delta);
        }
        if !own_frame && let Some(crowd) = obj(&script, "_shot_crowd") {
            #[cfg(feature = "present")]
            if let Ok(mut batch) = crowd
                .get("_crowd")
                .try_to::<Gd<crate::shot_crowd::GSSimShotCrowd>>()
            {
                batch
                    .bind_mut()
                    .step(fx.instance_id().to_i64(), delta, MARK_LIFE);
            }
        }
        if has_shells(&script) {
            crate::shell_flight::fly(&mut script, delta);
        }
        if has_waiting(&script) {
            let waited = num(&script, "_waited") + delta;
            fx.set("_waited", &waited.to_variant());
            if waited >= num(&script, "_next_due") {
                crate::shell_flight::queue(&this, &mut script);
            }
        }
        if own_frame && layers.is_none() && !has_shells(&script) && !has_waiting(&script) {
            fx.set_process(false);
        }
    }

    /// A frame of [param layers], an `AwShotLayers` that follows the camera: the room around it is measured for the tail.
    #[func(gd_self)]
    fn layers(_this: Gd<Self>, layers: Gd<Node>, delta: f64) {
        layers_frame(layers, delta);
    }

    /// A frame of [param heard], the reload of somebody else's gun: its shells, cues and magazine as they fall due.
    #[func(gd_self)]
    fn reload(_this: Gd<Self>, heard: Gd<Node>, delta: f64) {
        reload_frame(heard, delta);
    }

    /// `AwReloadProps` for a sequence that places its parts itself: every row of [param rows], its `props_at`, stood in the
    /// holder's space. True when the gun's own magazine is one of them.
    #[func(gd_self)]
    fn props(
        _this: Gd<Self>,
        mut props: Obj,
        rows: Variant,
        to_holder: Transform3D,
        size: f64,
    ) -> bool {
        crate::calls::hit("GSSimShotFrame.props");
        let rows = rows
            .try_to::<AnyArray>()
            .unwrap_or_else(|_| crate::any_dict::no_array());
        static PROP: crate::stock::Stock =
            crate::stock::Stock::new("aw_reload_props.gd", &["_move_own", "_part"]);
        let has_own = obj(&props, "_own").is_some();
        let own_seat = props
            .get("_own_seat")
            .try_to::<Transform3D>()
            .unwrap_or_default();
        let nodes = KEYS.with(|k| read_dict(&props, &k.nodes));
        let mut own_moving = false;
        for row in rows.iter_shared() {
            let Ok(row) = row.try_to::<VarDictionary>() else {
                continue;
            };
            let part = |key: &str| row.get(key).unwrap_or_default();
            let is_own = has_own && part("own").booleanize();
            if !part("shown").booleanize() {
                let gone = nodes.get(&part("index")).unwrap_or_default();
                if !is_own && let Ok(Some(mut gone)) = gone.try_to::<Option<Gd<Node3D>>>() {
                    gone.set_visible(false);
                }
                continue;
            }
            let turn = part("turn").try_to::<Vector3>().unwrap_or_default();
            let at = to_holder * part("at").try_to::<Vector3>().unwrap_or_default();
            let radians = turn * (std::f64::consts::PI / 180.0) as f32;
            let turned = Basis::from_euler(EulerOrder::YXZ, radians);
            if is_own {
                let to = Transform3D::new(turned, at) * own_seat;
                if PROP.extends(&props) && PROP.own(&props) & 1 == 0 {
                    if to.origin.is_finite()
                        && let Ok(mut own) = props.get("_own").try_to::<Gd<Node3D>>()
                        && let Ok(holder) = props.clone().try_cast::<Node3D>()
                    {
                        own.set_global_transform(holder.get_global_transform() * to);
                        own.set_visible(true);
                        own_moving = true;
                    }
                } else {
                    own_moving |= props.call("_move_own", &[to.to_variant()]).booleanize();
                }
                continue;
            }
            #[cfg(feature = "world_hold")]
            let made = if PROP.extends(&props) && PROP.own(&props) & 2 == 0 {
                props
                    .clone()
                    .try_cast::<Node3D>()
                    .ok()
                    .and_then(|mut root| {
                        crate::gs_weapon::prop::track(&mut root, part("index").to())
                    })
                    .to_variant()
            } else {
                props.call("_part", &[part("index"), part("part")])
            };
            #[cfg(not(feature = "world_hold"))]
            let made = props.call("_part", &[part("index"), part("part")]);
            if let Ok(Some(mut node)) = made.try_to::<Option<Gd<Node3D>>>() {
                let own_size = row.get("size").map_or(1.0, |v| float(&v));
                let scale = Vector3::ONE * size as f32 * own_size as f32;
                node.set_transform(Transform3D::new(turned.scaled(scale), at));
                node.set_visible(at.is_finite());
            }
        }
        own_moving
    }
}

fn has_shells(fx: &Obj) -> bool {
    KEYS.with(|k| !read_array(fx, &k.shells).is_empty())
}

fn has_waiting(fx: &Obj) -> bool {
    KEYS.with(|k| !read_array(fx, &k.waiting).is_empty())
}

fn still_reloading(gun: &Gd<Node3D>, id: &Variant) -> bool {
    gun.get("_reloading").booleanize() && gun.get("_id") == *id && gun.is_inside_tree()
}

/// Measures the room around the camera of [param near]'s viewport, for [param layers]' tail.
pub(crate) fn probe(layers: &Obj, near: &Node, delta: f64) {
    if !layers.get("_ready_ok").booleanize() {
        return;
    }
    let Some(camera) = near.get_viewport().and_then(|v| v.get_camera_3d()) else {
        return;
    };
    let space = camera
        .get_world_3d()
        .and_then(|w| w.get_direct_space_state());
    if let Some(mut enclosure) = obj(layers, "enclosure") {
        probe_room(&mut enclosure, delta, camera.get_global_position(), space);
    }
}

pub(crate) fn probe_room(
    enclosure: &mut Obj,
    delta: f64,
    at: Vector3,
    space: Option<Gd<godot::classes::PhysicsDirectSpaceState3D>>,
) {
    static ROOM: crate::stock::Stock = crate::stock::Stock::new(
        "gs_audio_enclosure.gd",
        &["step", "_room_rays", "_bind_native"],
    );
    if ROOM.extends(enclosure) && ROOM.own(enclosure) == 0 {
        if enclosure.get("_native").is_nil() && !enclosure.get("_native_asked").booleanize() {
            enclosure.set(
                "_native",
                &crate::room_rays::GSSimRoomRays::new_gd().to_variant(),
            );
            enclosure.set("_native_asked", &true.to_variant());
        }
        crate::audio_ear::enclosure(enclosure, delta, at, &space);
    } else {
        enclosure.call(
            "step",
            &[delta.to_variant(), at.to_variant(), space.to_variant()],
        );
    }
}

fn say(gun: &mut Gd<Node3D>, id: &Variant, action: crate::gs_weapon::sounds::Handling) {
    if let Some(mut fx) = crate::gs_weapon::world_shot::world_fx(gun) {
        crate::gs_weapon::sounds::play(&mut fx, &id.to(), gun.get_global_position(), action);
    }
}

pub(crate) fn layers_frame(layers: Gd<Node>, delta: f64) {
    crate::calls::hit("GSSimShotFrame.layers");
    let script = layers.clone().upcast::<Object>();
    if script.get("follow_camera").booleanize() {
        probe(&script, &layers, delta);
    }
}

pub(crate) fn reload_frame(mut heard: Gd<Node>, delta: f64) {
    crate::calls::hit("GSSimShotFrame.reload");
    let script = heard.clone().upcast::<Object>();
    let id = script.get("_id");
    let gun = obj(&script, "_gun").and_then(|g| g.try_cast::<Node3D>().ok());
    let Some(mut gun) = gun.filter(|g| still_reloading(g, &id)) else {
        heard.set_process(false);
        return;
    };
    KEYS.with(|k| {
        let clock = read::<f64>(&script, &k.clock) + delta;
        heard.set(&k.clock, &clock.to_variant());
        let mut shell_at = read::<f64>(&script, &k.shell_at);
        if clock >= shell_at {
            let every = num(&script, "_shell_every").max(SHELL_LEAST);
            while clock >= shell_at {
                say(&mut gun, &id, crate::gs_weapon::sounds::Handling::Shell);
                shell_at += every;
            }
            heard.set(&k.shell_at, &shell_at.to_variant());
        }
        if clock >= read::<f64>(&script, &k.in_at) {
            heard.set(&k.in_at, &f64::INFINITY.to_variant());
            say(
                &mut gun,
                &id,
                crate::gs_weapon::sounds::Handling::Reload(RELOAD_IN.into()),
            );
        }
        let first = read::<i64>(&script, &k.next).max(0) as usize;
        let plan = read_array(&script, &k.plan);
        if first >= plan.len() {
            return;
        }
        let share = clock / num(&script, "_seconds");
        let mut next = first;
        while next < plan.len() {
            let cue = plan.at(next).try_to::<VarDictionary>().unwrap_or_default();
            if cue.get("t").is_none_or(|t| float(&t) > share) {
                break;
            }
            next += 1;
            heard.set(&k.next, &(next as i64).to_variant());
            let part = |key: &str| cue.get(key).unwrap_or_default();
            say(
                &mut gun,
                &id,
                crate::gs_weapon::sounds::Handling::Cue(part("cue").to(), float(&part("db"))),
            );
        }
    });
}
