//! The body and its weapon on a break, ragdoll fall and subsequent respawn.
use super::{GSSimFcRecoil, Obj, Stock, global, obj, who};
use godot::builtin::AnyArray;
use godot::classes::{Node, Node3D, Time};
use godot::prelude::*;
static PLAYER: Stock = Stock::new(
    "fc_player_body.gd",
    &[
        "break_body",
        "fall_body",
        "_show_whole_body",
        "_mend_body",
        "_went_down",
    ],
);

#[godot_api(secondary)]
impl GSSimFcRecoil {
    #[func]
    fn break_body(
        mut player: Obj,
        rules: Variant,
        direction: Vector3,
        seed: i64,
        critical: bool,
        parts: i64,
    ) -> Variant {
        break_stock(&mut player, rules, direction, seed, critical, parts)
    }
    #[func]
    fn fall_body(mut player: Obj, yard: Variant, death: Obj, prop: bool) -> Variant {
        fall_stock(&mut player, yard, &death, prop)
    }
    #[func]
    fn whole_body(mut player: Obj) {
        whole(&mut player);
    }
    #[func]
    fn went_down(mut player: Obj) {
        down(&mut player);
    }
    #[func]
    fn mend_body(mut player: Obj) {
        mend_stock(&mut player);
    }
}

fn whole(player: &mut Obj) {
    if PLAYER.own(player) & 4 != 0 {
        player.call("_show_whole_body", &[]);
        return;
    }
    if let Some(mut figure) = obj(player, "figure") {
        figure.set("hide_head", &false.to_variant());
        figure.set("first_person", &0i64.to_variant());
    }
    if let Some(mut first) = obj(player, "_first_person") {
        first.call("restore", &[]);
    }
}

fn down(player: &mut Obj) {
    if PLAYER.own(player) & 16 != 0 {
        player.call("_went_down", &[]);
        return;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    player.set("_down_at_ms", &now.to_variant());
    let dead = !who::living(player);
    player.set("_down_seen_dead", &dead.to_variant());
}

fn glow(player: &Obj, on: bool) {
    if let Some(mut script) = global("res://game/fc_body_glow.gd") {
        script.call(if on { "sync" } else { "strip" }, &vslice![player]);
    }
}

pub(crate) fn break_body(
    player: &mut Obj,
    rules: Variant,
    direction: Vector3,
    seed: i64,
    critical: bool,
    parts: i64,
) -> Variant {
    if !PLAYER.extends(player) || PLAYER.own(player) & 1 != 0 {
        return player.call(
            "break_body",
            &vslice![rules, direction, seed, critical, parts],
        );
    }
    break_stock(player, rules, direction, seed, critical, parts)
}

fn break_stock(
    player: &mut Obj,
    rules: Variant,
    direction: Vector3,
    seed: i64,
    critical: bool,
    parts: i64,
) -> Variant {
    let Some(body) = obj(player, "body_mesh") else {
        return Variant::nil();
    };
    if rules.is_nil() {
        return Variant::nil();
    }
    whole(player);
    glow(player, false);
    let parent = player
        .clone()
        .try_cast::<Node>()
        .ok()
        .and_then(|n| n.get_parent());
    #[cfg(feature = "ragdoll")]
    let (before, made) = {
        use crate::ragdoll::bodies::GSSimRagdollBodies;
        let before = body
            .clone()
            .try_cast::<Node>()
            .ok()
            .map(GSSimRagdollBodies::visible_meshes)
            .unwrap_or_default()
            .upcast_any_array();
        let made = GSSimRagdollBodies::break_apart(
            body.clone().try_cast().ok(),
            parent,
            rules.try_to().ok(),
            direction,
            seed,
            true,
            critical,
            parts,
        )
        .to_variant();
        (before, made)
    };
    #[cfg(not(feature = "ragdoll"))]
    let (before, made) = {
        let Some(mut script) = global("res://addons/gs_player_char/nodes/gs_player_body_break.gd")
        else {
            return Variant::nil();
        };
        let before = script
            .call("visible_meshes", &vslice![body])
            .try_to::<AnyArray>()
            .unwrap_or_default();
        let made = script.call(
            "break_apart",
            &vslice![
                body,
                parent,
                rules,
                player.get("global_position"),
                direction,
                seed,
                true,
                critical,
                parts
            ],
        );
        (before, made)
    };
    if !made.is_nil() {
        down(player);
        player.set("_severed", &(!player.get("figure").is_nil()).to_variant());
        let mut broken = player.get("_broken").to::<AnyArray>();
        for mesh in before.iter_shared() {
            if let Ok(node) = mesh.try_to::<Gd<Node3D>>()
                && !node.is_visible()
            {
                broken.push(&mesh);
            }
        }
        player.call("_tail_changed", &[]);
        if !body.get("visible").booleanize()
            && let Some(mut held) = obj(player, "held")
        {
            held.set("visible", &false.to_variant());
        }
    }
    glow(player, true);
    made
}

pub(crate) fn fall_body(player: &mut Obj, yard: Variant, death: &Obj, prop: bool) -> Variant {
    if !PLAYER.extends(player) || PLAYER.own(player) & 2 != 0 {
        return player.call("fall_body", &vslice![yard, death, prop]);
    }
    fall_stock(player, yard, death, prop)
}

fn fall_stock(player: &mut Obj, yard: Variant, death: &Obj, prop: bool) -> Variant {
    let (Ok(mut yard), Some(body)) = (
        yard.try_to::<Obj>(),
        obj(player, "body_mesh").and_then(|b| b.try_cast::<Node3D>().ok()),
    ) else {
        return Variant::nil();
    };
    if !body.is_inside_tree() {
        return Variant::nil();
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    if player.get("_fell").booleanize()
        && !body.is_visible()
        && now - player.get("_down_at_ms").to::<i64>() < 250
    {
        return Variant::nil();
    }
    whole(player);
    let velocity = crate::fc_tick::path(player, &["controller", "state"])
        .map_or(Vector3::ZERO, |s| s.get("velocity").to());
    let mut held = obj(player, "held");
    let gun = held.as_ref().is_some_and(|h| h.get("visible").booleanize());
    if gun && let Some(held) = &mut held {
        if prop {
            #[cfg(feature = "ragdoll")]
            crate::ragdoll::bodies::drop_weapon(&mut yard, held, velocity);
            #[cfg(not(feature = "ragdoll"))]
            yard.call("drop_prop", &vslice![held, velocity]);
        }
        held.set("visible", &false.to_variant());
    }
    glow(player, false);
    #[cfg(feature = "ragdoll")]
    let made = crate::ragdoll::bodies::live::spawn(&mut yard, &body, death, velocity);
    #[cfg(not(feature = "ragdoll"))]
    let made = yard.call("spawn", &vslice![body, death, velocity]);
    player.set("_ragdoll", &made);
    let fell = !made.is_nil() || !body.is_visible();
    player.set("_fell", &fell.to_variant());
    if fell {
        down(player);
    } else if let Some(held) = &mut held {
        held.set("visible", &gun.to_variant());
    }
    glow(player, true);
    made
}

pub(crate) fn mend(player: &mut Obj) {
    if !PLAYER.extends(player) || PLAYER.own(player) & 8 != 0 {
        player.call("_mend_body", &[]);
    } else {
        mend_stock(player);
    }
}

fn mend_stock(player: &mut Obj) {
    let alive = who::living(player);
    if !alive {
        player.set("_down_seen_dead", &true.to_variant());
    }
    if !alive || player.get("_respawn_hidden").booleanize() {
        return;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    if !player.get("_down_seen_dead").booleanize()
        && now - player.get("_down_at_ms").to::<i64>() < 1500
    {
        return;
    }
    if player.get("_severed").booleanize()
        && let Some(mut figure) = obj(player, "figure")
    {
        player.set("_severed", &false.to_variant());
        figure.call("mend", &[]);
        glow(player, true);
    }
    let Some(mut body) = obj(player, "body_mesh") else {
        return;
    };
    if player.get("_fell").booleanize() {
        player.set("_fell", &false.to_variant());
        body.set("visible", &true.to_variant());
        show_gun(player);
        glow(player, true);
    }
    let mut broken = player.get("_broken").to::<AnyArray>();
    if broken.is_empty() {
        return;
    }
    for mut mesh in broken
        .iter_shared()
        .filter_map(|v| v.try_to::<Gd<Node3D>>().ok())
    {
        mesh.set_visible(true);
    }
    broken.clear();
    player.call("_tail_changed", &[]);
    body.set("visible", &true.to_variant());
    glow(player, true);
    show_gun(player);
}

fn show_gun(player: &mut Obj) {
    if let Some(mut held) = obj(player, "held") {
        let show = player.call("held_may_show", &[]).booleanize();
        held.set("visible", &show.to_variant());
    }
}
