//! Utility grenade clouds and local blinds. The FX desk owns pooled lifetimes.
use super::{GSSimRigHooks, Obj, Stock};
use crate::gs_fx::desk::GSSimFxDesk;
use godot::classes::{AudioStream, AudioStreamPlayer3D, Node, SceneTree};
use godot::prelude::*;

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_grenade_fx(
        fx: Option<Obj>,
        tree: Option<Gd<SceneTree>>,
        info: VarDictionary,
        own: i64,
        sound: Obj,
    ) -> Option<Gd<Node>> {
        show(fx?, tree, &info, own, Some(sound))
    }

    /// The looped burn of `weapon`'s fire at `at`; null when it has no fire sound.
    #[func]
    fn aw_fire_loop(
        parent: Gd<Node>,
        mut tree: Gd<SceneTree>,
        sound: Obj,
        weapon: StringName,
        at: Vector3,
        seconds: f64,
    ) -> Option<Gd<AudioStreamPlayer3D>> {
        burn(parent, &mut tree, sound, weapon, at, seconds)
    }
}

pub(crate) fn show(
    mut fx: Obj,
    mut tree: Option<Gd<SceneTree>>,
    info: &VarDictionary,
    own: i64,
    sound: Option<Obj>,
) -> Option<Gd<Node>> {
    static MANAGER: Stock = Stock::new("gs_fx_manager.gd", &["flash", "spawn"]);
    let mut catalogue = fx.get("catalogue").try_to::<Obj>().ok()?;
    let seconds = crate::game_frame::float(&info.get("seconds")?);
    let kind = info.get("fx")?.to::<i64>();
    let id = StringName::from(match kind {
        0 => "smoke_cloud",
        1 => "fire_cloud",
        2 if info.get("victim")?.to::<i64>() == own => "blind_flash",
        _ => return None,
    });
    let mut desk = fx.get("_desk").try_to::<Gd<GSSimFxDesk>>().ok();
    let def = if let Some(desk) = &mut desk {
        GSSimFxDesk::def(desk, &id).map(|d| d.upcast::<Object>())
    } else {
        catalogue.call("find", vslice![id]).try_to::<Obj>().ok()
    };
    let hooks = if MANAGER.extends(&fx) {
        MANAGER.own(&fx)
    } else {
        u32::MAX
    };
    let ms = (seconds * 1000.0) as i64;
    if kind == 2 {
        let mut def = def?;
        let strength = info
            .get("strength")
            .map_or(1.0, |v| crate::game_frame::float(&v))
            .clamp(0.05, 1.0);
        def.set("flash_decay_ms", &ms.clamp(250, 10000).to_variant());
        def.set("flash_peak", &strength.to_variant());
        if hooks & 1 == 0
            && let Some(desk) = desk
        {
            GSSimFxDesk::flash(desk, id);
        } else {
            fx.call("flash", vslice![id]);
        }
        return None;
    }
    let pooled = def.as_ref().is_some_and(|d| d.get("pooled").booleanize());
    if let Some(mut def) = def {
        def.set(
            "lifetime_ms",
            &(if pooled { ms.max(0) } else { 30000 }).to_variant(),
        );
    }
    let radius = crate::game_frame::float(&info.get("radius")?) as f32;
    let at = info.get("position")?.to::<Vector3>();
    let transform = Transform3D::new(Basis::from_scale(Vector3::ONE * (radius * 0.5)), at);
    let cloud = if hooks & 2 == 0
        && let Some(desk) = desk
    {
        GSSimFxDesk::spawn(desk, id, transform, 1.0)?
    } else {
        fx.call("spawn", vslice![id, transform])
            .try_to::<Gd<Node>>()
            .ok()?
    };
    if let Some(tree) = &mut tree {
        if kind == 1
            && let Some(parent) = cloud.get_parent()
            && let Some(sound) = sound
        {
            let weapon = info
                .get("weapon")
                .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
            let _ = burn(parent, tree, sound, weapon, at, seconds);
        }
        if !pooled {
            let mut timer = tree.create_timer(seconds);
            timer.connect("timeout", &cloud.callable("queue_free"));
        }
    }
    Some(cloud)
}

fn burn(
    mut parent: Gd<Node>,
    tree: &mut Gd<SceneTree>,
    sound: Obj,
    weapon: StringName,
    at: Vector3,
    seconds: f64,
) -> Option<Gd<AudioStreamPlayer3D>> {
    let Some(stream) = sound
        .get("_fire")
        .to::<VarDictionary>()
        .get(&weapon)
        .and_then(|v| v.try_to::<Gd<AudioStream>>().ok())
    else {
        return None;
    };
    let mut voice = AudioStreamPlayer3D::new_alloc();
    voice.set_stream(&stream);
    voice.set_bus("SFX");
    voice.set_unit_size(8.0);
    voice.set_max_distance(60.0);
    let finished = voice.callable("play");
    voice.connect("finished", &finished);
    parent.add_child(&voice);
    voice.set_global_position(at);
    voice.play();
    let mut timer = tree.create_timer(seconds);
    timer.connect("timeout", &voice.callable("queue_free"));
    Some(voice)
}
