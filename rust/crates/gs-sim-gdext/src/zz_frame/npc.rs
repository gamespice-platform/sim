//! Zombie appearance and removal. The native scene owns the visible row and
//! keeps a falling body after the server's collider is gone.
use super::{GSSimZzFrame, Obj, floor, node3d, notices, obj, pins};
use crate::any_dict::AnySet as _;
use crate::{
    stock::Stock,
    zz::{
        view::GSSimZombieView,
        views::{self, GSSimZombieViews},
    },
    zz_asks::dict,
    zz_tick::int,
};
use godot::{
    classes::{Node3D, RandomNumberGenerator},
    prelude::*,
};

mod ragdoll;
static WORLD: Stock = Stock::new(
    "zz_world_view.gd",
    &[
        "add_zombie",
        "remove_zombie",
        "_alpha_of",
        "_ragdoll",
        "_core_of",
    ],
);
static VIEW: Stock = Stock::new("zz_zombie_view.gd", &["die"]);
fn views(world: &Obj) -> Option<Gd<GSSimZombieViews>> {
    world.get("_views").try_to().ok()
}
fn core(view: &Gd<Node3D>) -> Option<Gd<GSSimZombieView>> {
    if !view
        .get_script()
        .is_some_and(|s| s.get_path().to_string().ends_with("/zz_zombie_view.gd"))
    {
        return None;
    }
    view.get("_core").try_to().ok()
}

fn fade(world: &mut Obj, view: &mut Gd<Node3D>, kind: &StringName) {
    let alpha = if WORLD.own(world) & 4 != 0 {
        world.call("_alpha_of", vslice![*kind]).to::<f64>()
    } else if let Some(config) = obj(world, "fade_config")
        && int(&config, "mutant_fade") == 1
        && (*kind != "common" || int(&config, "common_fade") == 1)
    {
        let step = crate::game_frame::num(&config, "mutant_fade_per_stack").max(0.);
        let floor = crate::game_frame::num(&config, "mutant_min_alpha").clamp(0.05, 1.);
        (1. - int(world, "hard_stacks").max(0) as f64 * step).clamp(floor, 1.)
    } else {
        1.
    };
    if crate::zz_own::says_again(&view.clone().upcast(), &["set_fade"]) {
        view.call("set_fade", vslice![alpha]);
    } else {
        crate::zz::world_view::set_fade(&mut view.clone().upcast(), alpha);
    }
}

fn construct(world: &mut Obj, kind: &StringName) -> Option<Gd<Node3D>> {
    if let Some(packs) = floor::script(world, "ZzPacks")
        && let Some(row) = dict(&packs, "views")
            .get(kind)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        && let Some(mut scripts) = floor::script(&packs, "ZzPackViews")
    {
        let path = row.at("path").stringify();
        let dir = row.at("dir").stringify();
        let key = GString::from(format!("{path}|{dir}").as_str());
        let script = dict(&scripts, "_cache")
            .get(&key)
            .unwrap_or_else(|| scripts.call("script_for", vslice![path, dir]));
        if let Ok(mut script) = script.try_to::<Obj>()
            && let Ok(view) = script.call("new", &[]).try_to::<Gd<Node3D>>()
        {
            return Some(view);
        }
    }
    floor::script(world, "ZzZombieView")?
        .call("new", &[])
        .try_to()
        .ok()
}

fn enter(world: &mut Obj, key: i64, kind: StringName, variant: i64, body: Option<Gd<Node3D>>) {
    if !WORLD.extends(world) || WORLD.own(world) & 1 != 0 {
        world.call("add_zombie", vslice![key, kind, variant, body]);
        return;
    }
    let mut rows = dict(world, "_zombies");
    let Some(mut body) = body else { return };
    if rows.contains_key(key) {
        return;
    }
    let Some(mut view) = construct(world, &kind) else {
        return;
    };
    view.set_name("View");
    view.set("lod", &world.get("lod"));
    view.set("blood", &world.get("blood"));
    body.add_child(&view);
    crate::zz::view::build::build(&mut view, &kind, variant);
    #[cfg(feature = "npc_limbs")]
    if let Some(limbs) = floor::script(world, "ZzZombieLimbs") {
        if body.get("limbs").is_nil() {
            let defs = crate::npc_limbs::configured(&limbs, &kind);
            if let Some(view_class) = floor::script(world, "ZzZombieView")
                && let Some(mut class) = limbs
                    .clone()
                    .try_cast::<godot::classes::Script>()
                    .ok()
                    .and_then(|s| crate::stock::script_constant(&s, "ZombieLimbs"))
                    .and_then(|v| v.try_to::<Obj>().ok())
            {
                crate::npc_limbs::attach(
                    &mut body.clone().upcast(),
                    &kind,
                    variant,
                    0.,
                    view_class,
                    &mut class,
                    defs,
                );
            }
        }
        crate::npc_limbs::bind_view(&body.clone().upcast(), &view);
    }
    #[cfg(not(feature = "npc_limbs"))]
    if let Some(mut limbs) = floor::script(world, "ZzZombieLimbs") {
        if body.get("limbs").is_nil() {
            limbs.call("attach", vslice![body, kind, variant]);
        }
        limbs.call("bind_view", vslice![body, view]);
    }
    fade(world, &mut view, &kind);
    let mut row = vdict! {"body"=>&body,"view"=>&view,"kind"=>&kind,"voice"=>0};
    rows.set(key, &row);
    let mut voice = 0;
    if let Some(mut audio) = obj(world, "audio") {
        crate::zz_music::cues::prepare(&mut audio, &kind);
        if kind != "common" {
            let handle = views::play(&mut audio, &kind, "voice", body.get_global_position(), 1.);
            if kind == "sleeper" {
                voice = handle;
                row.set("voice", handle);
            }
        }
    }
    if let Some(mut views) = views(world) {
        let mut rng = world.get("_rng").to::<Gd<RandomNumberGenerator>>();
        let moan = f64::from(rng.randf_range(1., 9.));
        let core = core(&view);
        views
            .bind_mut()
            .add(key, body, view, core, kind, voice, moan);
    }
}

fn free(body: Option<Gd<Node3D>>) {
    if let Some(mut body) = body
        && body.is_instance_valid()
    {
        body.queue_free();
    }
}

fn leave(world: &mut Obj, key: i64, killed: bool, body: Option<Gd<Node3D>>) {
    if !WORLD.extends(world) || WORLD.own(world) & 2 != 0 {
        world.call("remove_zombie", vslice![key, killed, body]);
        return;
    }
    let row = dict(world, "_zombies")
        .remove(key)
        .and_then(|v| v.try_to::<VarDictionary>().ok());
    let mut views = views(world);
    if let Some(views) = views.as_mut() {
        views.bind_mut().remove(key);
    }
    let Some(row) = row else {
        free(body);
        return;
    };
    let voice = row.at("voice").to::<i64>();
    let mut audio = obj(world, "audio");
    if voice != 0
        && let Some(audio) = audio.as_mut()
    {
        if crate::zz_own::says_again(audio, &["stop"]) {
            audio.call("stop", vslice![voice]);
        } else if let Some(mut manager) = obj(audio, "manager") {
            crate::audio_nodes::stop(&mut manager, voice);
        }
    }
    let Some(mut view) = row
        .get("view")
        .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
        .filter(|v| v.is_instance_valid())
    else {
        free(body);
        return;
    };
    if !killed {
        free(body);
        if view
            .get_parent()
            .is_some_and(|p| p.instance_id() == world.instance_id())
        {
            view.queue_free();
        }
        return;
    }
    let old = body
        .clone()
        .or_else(|| row.at("body").try_to::<Gd<Node3D>>().ok())
        .filter(|n| n.is_instance_valid());
    if let (Some(audio), Some(old)) = (audio.as_mut(), old.as_ref()) {
        views::cue(
            audio,
            &row.at("kind").to(),
            "die",
            old.get_global_position(),
        );
    }
    let death = old
        .as_ref()
        .and_then(|old| obj(&old.clone().upcast(), "death"));
    let rules = obj(world, "ragdolls").and_then(|r| obj(&r, "rules"));
    let hide = rules.as_ref().is_some_and(ragdoll::hidden);
    if hide
        || death.as_ref().is_some_and(|death| {
            if WORLD.own(world) & 8 != 0 {
                world.call("_ragdoll", vslice![view, *death]).booleanize()
            } else {
                ragdoll::drop(world, &mut view, death)
            }
        })
    {
        view.queue_free();
        free(body);
        return;
    }
    if let Ok(parent) = world.clone().try_cast::<godot::classes::Node>()
        && view.get_parent().as_ref() != Some(&parent)
    {
        view.reparent(&parent);
    }
    let lifetime = rules.map_or(6., |r| crate::game_frame::num(&r, "lifetime").max(1.));
    let core = core(&view);
    if let Some(views) = views.as_mut() {
        views.bind_mut().lay(view.clone(), core.clone(), lifetime);
    }
    let (reaction, push, seed) = death.map_or_else(
        || (StringName::from("limp"), Vector3::ZERO, 0),
        |d| {
            let scale = (crate::game_frame::num(&d, "damage") / 40.).clamp(0.6, 2.2) as f32;
            (
                d.get("reaction").to(),
                d.get("direction").to::<Vector3>() * scale,
                int(&d, "roll_seed"),
            )
        },
    );
    if let Some(core) = core
        && VIEW.extends(&view)
        && VIEW.own(&view) == 0
    {
        crate::zz::view::events::fall(true, &mut view, &core, reaction, push, seed);
    } else {
        view.call("die", vslice![reaction, push, seed]);
    }
    free(body);
}

fn brute(client: &mut Obj, kind: &StringName, appeared: bool) {
    if *kind != "brute" {
        return;
    }
    let count = (int(client, "_brutes") + if appeared { 1 } else { -1 }).max(0);
    client.set("_brutes", &count.to_variant());
    if let Some(mut audio) = obj(client, "audio") {
        crate::zz_music::brute(&mut audio, count > 0);
    }
    if appeared {
        pins::shout(client, "A BRUTE IS COMING", 3.);
    }
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn zombie_enter(
        mut world: Obj,
        key: i64,
        kind: StringName,
        variant: i64,
        body: Option<Gd<Node3D>>,
    ) {
        let _entered = crate::stock::entered(&world, "add_zombie");
        enter(&mut world, key, kind, variant, body);
    }
    #[func]
    fn zombie_leave(mut world: Obj, key: i64, killed: bool, body: Option<Gd<Node3D>>) {
        let _entered = crate::stock::entered(&world, "remove_zombie");
        leave(&mut world, key, killed, body);
    }
    #[func]
    fn npc_added(
        key: i64,
        kind: StringName,
        variant: i64,
        body: Option<Gd<Node3D>>,
        mut client: Obj,
    ) {
        brute(&mut client, &kind, true);
        if let Some(mut world) = obj(&client, "world_view") {
            enter(&mut world, key, kind, variant, body);
        }
    }
    #[func]
    fn npc_removed(key: i64, killed: bool, body: Option<Gd<Node3D>>, mut client: Obj) {
        let kind = body.as_ref().map_or_else(StringName::default, |b| {
            StringName::from(&b.get("kind").stringify())
        });
        brute(&mut client, &kind, false);
        if let Some(mut world) = obj(&client, "world_view") {
            leave(&mut world, key, killed, body);
        }
    }
    #[func]
    fn local_npc_added(npc: Obj, client: Obj) {
        let Some(def) = obj(&npc, "def") else { return };
        let body = node3d(&npc, "node");
        let variant = body
            .as_ref()
            .map_or(0, |b| int(&b.clone().upcast(), "variant"));
        Self::npc_added(
            int(&npc, "instance_id"),
            def.get("id").to(),
            variant,
            body,
            client,
        );
    }
    #[func]
    fn local_npc_removed(npc: Obj, mut client: Obj) {
        if let Some(def) = obj(&npc, "def") {
            brute(&mut client, &def.get("id").to(), false);
        }
        let killed = crate::game_frame::num(&npc, "health") <= 0.;
        if let Some(mut world) = obj(&client, "world_view") {
            leave(&mut world, int(&npc, "instance_id"), killed, None);
        }
    }
    #[func]
    fn local_mob(_size: i64, client: Obj) {
        notices::play(&client, "real_horde");
    }
}
