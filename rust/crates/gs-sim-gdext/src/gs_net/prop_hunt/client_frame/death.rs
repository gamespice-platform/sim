//! The local and networked death notifications share a single presentation path.
use super::{GSSimPhClient, Obj, obj, whole};
use crate::stock::Stock;
use godot::{
    builtin::AnyDictionary,
    classes::{MeshInstance3D, Node, Node3D, Script},
    prelude::*,
};

static AUDIO: Stock = Stock::new(
    "ph_audio.gd",
    &["on_death", "on_blast", "_at", "_flat_play"],
);
static PLAYER: Stock = Stock::new("ph_player.gd", &["break_body"]);
static FIGURE: Stock = Stock::new("gs_humanoid_figure.gd", &["body_node"]);
fn player(host: &Obj, session: i64) -> Option<Obj> {
    if session == whole(host, "_watch_id")
        && let Some(player) = obj(host, "player")
    {
        return Some(player);
    }
    let game = obj(host, "game")?;
    game.get("players")
        .to::<AnyDictionary>()
        .get(&StringName::from(format!("u{session}").as_str()))?
        .try_to()
        .ok()
}
fn sound(host: &Obj, at: Vector3, death: Option<(bool, bool)>) {
    let Some(mut audio) = obj(host, "audio") else {
        return;
    };
    #[cfg(feature = "audio")]
    if AUDIO.extends(&audio)
        && AUDIO.own(&audio) == 0
        && let Some(mut manager) = obj(&audio, "manager")
    {
        let id = StringName::from(match death {
            Some((true, _)) => "you_are_out",
            Some((false, true)) => "hunter_down",
            Some((false, false)) => "prop_found",
            None => "blast",
        });
        if death.is_some_and(|(mine, _)| mine) {
            crate::audio_nodes::play(&mut manager, id, 1.);
            return;
        }
        if let Ok(node) = manager.try_cast::<Node>()
            && let Some(desk) = crate::shot_player::desk_of(&node)
        {
            desk.bind().play_at(&id, at, 1., 1.);
            return;
        }
    }
    if let Some((mine, hunter)) = death {
        audio.call("on_death", vslice![at, mine, hunter]);
    } else {
        audio.call("on_blast", vslice![at]);
    }
}
fn mask(game: &Obj, layer: &str) -> i64 {
    obj(game, "physics").map_or(1, |mut physics| {
        physics
            .call("layer_mask", vslice![StringName::from(layer)])
            .to()
    })
}
fn gather(node: &Gd<Node>, parts: &mut VarArray, bounds: &mut Option<Aabb>) {
    for child in node.get_children().iter_shared() {
        if let Ok(mesh) = child.clone().try_cast::<MeshInstance3D>()
            && mesh.is_visible_in_tree()
            && let Some(resource) = mesh.get_mesh()
        {
            let transform = mesh.get_global_transform();
            let box_ = transform * mesh.get_aabb();
            *bounds = Some(bounds.map_or(box_, |old| old.merge(box_)));
            parts.push(&varray![resource, transform].to_variant());
        }
        gather(&child, parts, bounds);
    }
}
fn burst(game: &Obj, who: &Obj, death: &Obj, mut model: Gd<Node3D>) -> Option<Gd<Node3D>> {
    let mut parts = VarArray::new();
    let mut bounds = None;
    gather(&model.clone().upcast(), &mut parts, &mut bounds);
    model.set_visible(false);
    let bounds = bounds?;
    let mut script = crate::stock::constant(game, "PhDebris")?
        .try_to::<Gd<Script>>()
        .ok()?;
    let mut node = script.call("new", &[]).try_to::<Gd<Node3D>>().ok()?;
    node.set_name(&format!("PropDebris_{}", who.get("player_id").stringify()));
    node.set("pop_seconds", &0.35.to_variant());
    node.set("chips", &21.to_variant());
    game.clone().cast::<Node3D>().add_child(&node);
    let mut dir = death.get("direction").to::<Vector3>();
    if dir.length_squared() <= 0.0001 {
        dir = Vector3::UP;
    }
    crate::prophunt::view::debris::burst(
        &mut node,
        parts.upcast_any_array(),
        bounds.get_center(),
        bounds.size,
        dir,
        mask(game, "world"),
        whole(death, "roll_seed"),
    );
    Some(node)
}
fn model(who: &Obj, key: &str) -> Option<Gd<Node3D>> {
    obj(who, key)?
        .try_cast::<Node3D>()
        .ok()
        .filter(|n| n.is_visible() && n.is_inside_tree())
}
fn fall(host: &Obj, who: &Obj) {
    let (Some(game), Some(mut yard)) = (obj(host, "game"), obj(host, "ragdolls")) else {
        return;
    };
    let Some(death) = obj(who, "death").or_else(|| {
        crate::zz_tick::global("GSPlayerDeath")?
            .call("new", &[])
            .try_to()
            .ok()
    }) else {
        return;
    };
    if obj(&game, "physics").is_some()
        && let Some(mut rules) = obj(&game, "ragdoll_rules")
    {
        rules.set(
            "collision_mask",
            &(mask(&game, "world") | mask(&game, "prop")).to_variant(),
        );
    }
    if let Some(mut prop) = model(who, "prop_model") {
        match obj(&game, "config").map_or(0, |config| whole(&config, "prop_death")) {
            0 => {
                burst(&game, who, &death, prop);
            }
            1 => {
                spawn(&mut yard, &prop, &death, Vector3::ZERO);
            }
            _ => prop.set_visible(false),
        }
    } else if let Some(figure) = model(who, "figure") {
        let velocity = obj(who, "controller")
            .and_then(|controller| obj(&controller, "state"))
            .map_or(Vector3::ZERO, |state| state.get("velocity").to());
        spawn(&mut yard, &figure, &death, velocity);
    }
}
fn spawn(yard: &mut Obj, figure: &Gd<Node3D>, death: &Obj, velocity: Vector3) {
    #[cfg(feature = "ragdoll")]
    crate::ragdoll::bodies::live::spawn(yard, figure, death, velocity);
    #[cfg(not(feature = "ragdoll"))]
    yard.call("spawn", vslice![figure, death, velocity]);
}
fn break_body(mut who: Obj, rules: Obj, seed: i64) {
    if !PLAYER.extends(&who) || PLAYER.own(&who) != 0 {
        who.call("break_body", vslice![rules, Vector3::UP, seed]);
        return;
    }
    let Some(mut figure) = model(&who, "figure") else {
        return;
    };
    let body = if FIGURE.extends(&figure) && FIGURE.own(&figure) == 0 {
        figure.get("_model")
    } else {
        figure.call("body_node", &[])
    };
    let Ok(body) = body.try_to::<Gd<Node3D>>() else {
        return;
    };
    let world = who.clone().cast::<Node>().get_parent();
    #[cfg(feature = "ragdoll")]
    crate::ragdoll::bodies::GSSimRagdollBodies::break_apart(
        Some(body),
        world,
        Some(rules),
        Vector3::UP,
        seed,
        true,
        true,
        -1,
    );
    #[cfg(not(feature = "ragdoll"))]
    who.call("break_body", vslice![rules, Vector3::UP, seed]);
}
fn notice(host: &Obj, who: Option<&Obj>, hunter: Option<&Obj>, why: &StringName) {
    let Some(mut chat) = obj(host, "chat") else {
        return;
    };
    let name = who.map_or_else(|| GString::from("somebody"), |p| p.get("display_name").to());
    let line = match why.to_string().as_str() {
        "shot" => {
            if let Some(hunter) = hunter {
                format!(
                    "{name} was found by {}",
                    hunter.get("display_name").stringify()
                )
            } else {
                format!("{name} was found")
            }
        }
        "decoy" => format!("{name} was beaten by the furniture"),
        "fell" => format!("{name} fell"),
        _ => format!("{name} is out"),
    };
    chat.call(
        "say_locally",
        vslice![
            GString::from(line.as_str()),
            Color::from_rgb(0.8, 0.82, 0.86)
        ],
    );
}
fn died(host: &Obj, session: i64, by: i64, why: StringName, weapon: StringName) {
    let who = player(host, session);
    let hunter = player(host, by);
    if let Some(who) = who.as_ref() {
        #[cfg(feature = "killview")]
        super::replay::death(host, who, hunter.as_ref().filter(|_| by != 0), &weapon);
        if let Some(game) = obj(host, "game") {
            let was_hunter = game
                .get("sides")
                .to::<AnyDictionary>()
                .get(&who.get("player_id"))
                .is_some_and(|side| side.to::<i64>() == 2);
            if let Ok(node) = who.clone().try_cast::<Node3D>() {
                sound(
                    host,
                    node.get_global_position(),
                    Some((session == whole(host, "_watch_id"), was_hunter)),
                );
            }
            if why == "decoy"
                && let Some(rules) = obj(host, "_break_rules")
            {
                break_body(
                    who.clone(),
                    rules,
                    session * 7919 + whole(&game, "round_number"),
                );
            } else {
                fall(host, who);
            }
        }
    }
    notice(host, who.as_ref(), hunter.as_ref(), &why);
}
#[godot_api(secondary)]
impl GSSimPhClient {
    #[func(gd_self)]
    fn _on_death(this: Gd<Self>, session: i64, by: i64, why: StringName, weapon: StringName) {
        died(&this.upcast(), session, by, why, weapon);
    }
    #[func(gd_self)]
    fn _offline_death(
        this: Gd<Self>,
        id: StringName,
        by: StringName,
        why: StringName,
        weapon: StringName,
    ) {
        use super::super::events::session;
        died(&this.upcast(), session(&id), session(&by), why, weapon);
    }
    #[func(gd_self)]
    fn _fall(this: Gd<Self>, who: Option<Obj>) {
        if let Some(who) = who {
            fall(&this.upcast(), &who);
        }
    }
    #[func(gd_self)]
    fn _burst_prop(this: Gd<Self>, who: Obj, death: Obj) -> Option<Gd<Node3D>> {
        let game = obj(&this.upcast(), "game")?;
        let prop = obj(&who, "prop_model")?.try_cast::<Node3D>().ok()?;
        burst(&game, &who, &death, prop)
    }
    #[func(gd_self)]
    fn _on_blast(this: Gd<Self>, at: Vector3, _weapon_id: StringName) {
        let host = this.upcast::<Object>();
        if let Some(fx) = obj(&host, "game").and_then(|game| obj(&game, "effects")) {
            crate::gs_fx::spawn_at(&fx, "blast", at);
        }
        sound(&host, at, None);
    }
}
