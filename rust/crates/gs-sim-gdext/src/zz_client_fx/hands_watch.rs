//! `ZzHandsSounds.watch`: who drew another weapon or began or ended a reload since the last frame.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use std::collections::HashMap;

use godot::builtin::AnyDictionary;
use godot::classes::{INode, Node, Script};
use godot::prelude::*;

use super::object;
mod hit;
use crate::gs_weapon::sounds::{self, Handling};
use crate::zz_own::says_again;
type Obj = Gd<Object>;

/// What `changed` says of a player.
const DREW: i64 = 0;
const RELOAD_BEGAN: i64 = 1;
const RELOAD_ENDED: i64 = 2;

#[derive(Default)]
struct Seen {
    held: StringName,
    reloading: bool,
    /// The slot and the dealt weapons `by_slot` was asked for.
    asked: Option<(i64, u32)>,
    by_slot: StringName,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzHandsWatch {
    seen: HashMap<StringName, Seen>,
}

fn flag(of: &Gd<Object>, name: &str) -> bool {
    of.get(name).booleanize()
}

fn arsenal(rig: &Gd<Object>) -> Option<Gd<Object>> {
    object(rig.get("arsenal"))
}

/// `ZzPlayer.held_id`: the weapon in the hands of a player whose rig this machine has.
fn held_id(player: &Gd<Object>, weapons: Option<&Gd<Object>>) -> StringName {
    let ask = || {
        player
            .clone()
            .call("held_id", &[])
            .try_to_relaxed::<StringName>()
            .unwrap_or_default()
    };
    if says_again(player, &["held_id", "_rig"]) {
        return ask();
    }
    let rig = weapons.cloned().or_else(|| {
        let node = player.clone().try_cast::<Node>().ok()?;
        node.get_node_or_null("Weapons").map(Gd::upcast)
    });
    let Some(arsenal) = rig.as_ref().and_then(arsenal) else {
        return StringName::default();
    };
    if says_again(&arsenal, &["current", "current_def"]) {
        return ask();
    }
    arsenal
        .get("_slots")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|slots| slots.get(&arsenal.get("_current")))
        .and_then(object)
        .and_then(|slot| object(slot.get("def")))
        .and_then(|def| def.get("id").try_to_relaxed::<StringName>().ok())
        .unwrap_or_default()
}

fn is_reloading(player: &Gd<Object>, weapons: Option<&Gd<Object>>) -> bool {
    match weapons.and_then(arsenal) {
        Some(arsenal) if says_again(&arsenal, &["is_reloading"]) => {
            crate::held_slot::is_reloading(&arsenal)
        }
        Some(arsenal) => flag(&arsenal, "_reloading"),
        None => flag(player, "mirrored") && flag(player, "mirror_reloading"),
    }
}

impl Seen {
    /// `ZzHandsSounds.held_of`: a mirrored player has no rig, only the slot it holds of what it was dealt.
    fn held_of(&mut self, player: &Gd<Object>, weapons: Option<&Gd<Object>>) -> StringName {
        let id = held_id(player, weapons);
        if !id.is_empty() || !flag(player, "mirrored") {
            return id;
        }
        let dealt = player.get("dealt");
        let slot = player.get("mirror_slot");
        let asked = Some((slot.try_to_relaxed::<i64>().unwrap_or(0), dealt.hash_u32()));
        if self.asked != asked {
            self.asked = asked;
            self.by_slot = by_slot(player, &dealt, &slot);
        }
        self.by_slot.clone()
    }
}

/// The weapon `id` of the `ZzWeapons` that the survivor's script names.
fn weapon(who: &Obj, id: &StringName) -> Option<Obj> {
    let script = crate::stock::constant(who, "ZzWeapons")?
        .try_to::<Gd<Script>>()
        .ok()?;
    let rows = script.get("_by_id").to::<VarDictionary>();
    object(rows.get(id)?)
}

pub(crate) fn by_slot(player: &Obj, dealt: &Variant, slot: &Variant) -> StringName {
    if says_again(player, &["held_by_slot"]) {
        return player
            .clone()
            .call("held_by_slot", &[dealt.clone(), slot.clone()])
            .to();
    }
    let number = slot.to::<i64>();
    if number > 0
        && let Ok(ids) = dealt.try_to::<Array<StringName>>()
    {
        for id in ids.iter_shared() {
            if weapon(player, &id).is_some_and(|def| def.get("slot").to::<i64>() == number) {
                return id;
            }
        }
    }
    StringName::default()
}

pub(crate) fn held(who: &Obj) -> StringName {
    let id = held_id(who, object(who.get("weapons")).as_ref());
    if id.is_empty() && flag(who, "mirrored") {
        return by_slot(who, &who.get("dealt"), &who.get("mirror_slot"));
    }
    id
}

pub(crate) fn at(audio: &mut Obj, id: &StringName, where_: Vector3) -> bool {
    if says_again(audio, &["at"]) {
        return audio.call("at", vslice![*id, where_]).to::<i64>() != 0;
    }
    let Some(mut manager) = object(audio.get("manager")) else {
        return false;
    };
    #[cfg(feature = "audio")]
    if let Ok(node) = manager.clone().try_cast::<Node>()
        && let Some(desk) = crate::shot_player::desk_of(&node)
    {
        return desk.bind().play_at(id, where_, 1.0, 1.0) != 0;
    }
    manager
        .call("play_at", vslice![*id, where_, 1.0])
        .to::<i64>()
        != 0
}

fn shot(audio: &mut Obj, where_: Vector3, kind: i64, id: &StringName) {
    if says_again(audio, &["on_weapon"]) {
        audio.call("on_weapon", vslice![where_, kind, *id]);
        return;
    }
    if kind != 2
        && (*id == "bow" || *id == "crossbow")
        && at(
            audio,
            &StringName::from(format!("zz_report_{id}").as_str()),
            where_,
        )
    {
        return;
    }
    if let Some(mut shots) = object(audio.get("shots"))
        && layered(&mut shots, id, kind, where_)
    {
        return;
    }
    let name = match kind {
        1 => "weapon_shot",
        2 => "weapon_swing",
        3 => "weapon_launch",
        4 => "weapon_beam",
        5 => "weapon_throw",
        _ => return,
    };
    at(audio, &name.into(), where_);
}

fn layered(shots: &mut Obj, id: &StringName, kind: i64, at: Vector3) -> bool {
    if says_again(shots, &["fire", "class_of"]) {
        return shots.call("fire", vslice![*id, kind, at]).booleanize();
    }
    let Some(mut player) = object(shots.get("player")) else {
        return false;
    };
    let Some(mut class) = shots.get_script() else {
        return false;
    };
    let mut rows = class.get("_classes").to::<VarDictionary>();
    if !class.get("_classes_read").booleanize() {
        rows = crate::zz_tick::global("ZzWeaponSound")
            .and_then(|owner| owner.try_cast::<Script>().ok())
            .and_then(|script| script.get_script_constant_map().get("CLASSES"))
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
        class.set("_classes", &rows.to_variant());
        class.set("_classes_read", &true.to_variant());
    }
    let Ok(stock) =
        godot::tools::try_load::<Script>("res://addons/gs_audio/core/gs_audio_shot_stock.gd")
    else {
        return false;
    };
    let counts = stock
        .get_script_constant_map()
        .get("COUNTS")
        .map_or_else(VarDictionary::new, |v| v.to());
    let mut named = rows.get(id).map_or_else(StringName::default, |v| v.to());
    if named == "bash" {
        named = "swing".into()
    }
    if !counts.contains_key(&named) {
        named = match kind {
            1 => "rifle",
            2 => "swing",
            3 => "launcher",
            4 => "beam",
            5 => "throw",
            _ => return false,
        }
        .into()
    }
    let name = StringName::from(&format!("shot_{named}"));
    let suppressed = *id == "zz_vss";
    if !player.get("_native").is_nil() {
        return crate::shot_report::fire_layers(&player, &name, at, suppressed, 0.0);
    }
    player
        .call("fire", vslice![name, at, suppressed])
        .try_to::<Obj>()
        .is_ok_and(|result| result.get("ok").booleanize() && result.get("value").to::<i64>() > 0)
}

fn report(node: &mut Obj, who: &Obj, kind: i64) {
    if says_again(node, &["used_by"]) {
        node.call("used_by", vslice![*who, kind]);
        return;
    }
    let Some(mut audio) = object(node.get("audio")) else {
        return;
    };
    let id = held(who);
    shot(&mut audio, who.get("global_position").to(), kind, &id);
    node.emit_signal(
        "heard",
        vslice![who.get("player_id"), StringName::from("use")],
    );
}

fn dry(node: &mut Obj, who: &Obj) {
    if says_again(node, &["dry"]) {
        node.call("dry", vslice![*who]);
        return;
    }
    let Ok(mut fx) = node.get("_fx").try_to::<Gd<Node3D>>() else {
        return;
    };
    sounds::play(
        &mut fx,
        &held(who),
        who.get("global_position").to(),
        Handling::Dry,
    );
    node.emit_signal(
        "heard",
        vslice![who.get("player_id"), StringName::from("dry")],
    );
}

fn watched(node: &Obj, id: &Variant) -> Option<bool> {
    if let Some(viewer) = object(node.get("viewer")) {
        let name = id.to::<StringName>();
        return Some(
            name == "local"
                || name
                    .to_string()
                    .strip_prefix('u')
                    .and_then(|key| key.parse::<i64>().ok())
                    .is_some_and(|session| session == viewer.get("_watch_id").to::<i64>()),
        );
    }
    let mine = node.get("mine").to::<Callable>();
    mine.is_valid()
        .then(|| mine.call(std::slice::from_ref(id)).booleanize())
}

fn player(node: &Obj, id: &StringName) -> Option<Obj> {
    let game = object(node.get("game"))?;
    game.get("players")
        .try_to::<AnyDictionary>()
        .ok()?
        .get(id)
        .and_then(object)
}

fn hit(node: &mut Obj, who: &Obj, point: Vector3) {
    if says_again(node, &["hit"]) {
        node.call("hit", vslice![*who, point]);
        return;
    }
    hit_stock(node, who, point);
}

fn hit_stock(node: &mut Obj, who: &Obj, point: Vector3) {
    let Some(mut audio) = object(node.get("audio")) else {
        return;
    };
    let id = held(who);
    let class = crate::gs_weapon::zee::audio::class(&id, &StringName::default());
    let blade = matches!(
        id.to_string().as_str(),
        "zz_axe"
            | "zz_machete"
            | "zz_knife"
            | "longsword"
            | "dagger"
            | "battle_axe"
            | "war_axe"
            | "double_axe"
    );
    if id != "bow" && (blade || class == "swing" || class == "bash") {
        at(&mut audio, &StringName::from("zz_melee_hit"), point);
        node.emit_signal(
            "heard",
            vslice![who.get("player_id"), StringName::from("hit")],
        );
    }
}

fn heard(node: &mut Obj, who: &Obj, was_hit: bool, point: Vector3) {
    if was_hit {
        hit(node, who, point);
    } else {
        dry(node, who);
    }
}

fn change(node: &mut Obj, players: &AnyDictionary, id: Variant, held: StringName, what: i64) {
    if node.has_method("_on_change") {
        node.call("_on_change", vslice![id, held, what]);
        return;
    }
    if watched(node, &id) == Some(true) {
        return;
    }
    let Some(who) = players.get(&id).and_then(object) else {
        return;
    };
    let Ok(mut fx) = node.get("_fx").try_to::<Gd<Node3D>>() else {
        return;
    };
    let def = weapon(&who, &held);
    let stage = if what == DREW {
        "draw"
    } else if what == RELOAD_BEGAN {
        "reload_out"
    } else {
        "reload_in"
    };
    let action = if what == DREW {
        if held.is_empty() {
            return;
        }
        if says_again(node, &["_draw"]) {
            node.call("_draw", vslice![id, who, held]);
            return;
        }
        Handling::Equip(def.is_some_and(|def| {
            def.get("tags")
                .to::<Array<StringName>>()
                .contains(&StringName::from("thrown"))
        }))
    } else {
        if says_again(node, &["_reload"]) {
            node.call("_reload", vslice![id, who, held, what == RELOAD_BEGAN]);
            return;
        }
        if def.is_some_and(|def| flag(&def, "reload_per_round")) {
            if what == RELOAD_BEGAN {
                return;
            }
            Handling::Shell
        } else {
            Handling::Reload(stage.into())
        }
    };
    sounds::play(&mut fx, &held, who.get("global_position").to(), action);
    node.emit_signal("heard", vslice![id, StringName::from(stage)]);
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimZzHandsSoundsNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimZzHandsSoundsNode {
    fn process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if says_again(&node, &["watch"]) {
            node.call("watch", &[]);
            return;
        }
        if let Ok(watch) = node.get("_changes").try_to::<Gd<GSSimZzHandsWatch>>() {
            GSSimZzHandsWatch::watch(watch, node)
        }
    }
}

#[godot_api]
impl GSSimZzHandsSoundsNode {
    #[func(gd_self)]
    fn hand_hit_landed(
        this: Gd<Self>,
        id: StringName,
        _victim: i64,
        _amount: f64,
        point: Vector3,
        _killed: bool,
        _headshot: bool,
    ) {
        let mut node = this.upcast::<Object>();
        if watched(&node, &id.to_variant()) == Some(false)
            && let Some(who) = player(&node, &id)
        {
            hit(&mut node, &who, point);
        }
    }
}

#[godot_api]
impl GSSimZzHandsWatch {
    #[func]
    fn mirror_used(&self, session: i64, _times: i64, kind: i64, client: Obj) {
        if session == client.get("_watch_id").to::<i64>() {
            return;
        }
        let id = StringName::from(&format!("u{session}"));
        if let Some(mut hands) = object(client.get("hands"))
            && let Some(who) = player(&client, &id)
        {
            report(&mut hands, &who, kind);
        }
    }

    #[func]
    fn mirror_heard(&self, session: i64, was_hit: bool, point: Vector3, client: Obj) {
        let id = StringName::from(&format!("u{session}"));
        if let Some(mut hands) = object(client.get("hands"))
            && let Some(who) = player(&client, &id)
        {
            if says_again(&hands, &["reported"]) {
                hands.call("reported", vslice![who, was_hit, point]);
            } else {
                heard(&mut hands, &who, was_hit, point);
            }
        }
    }

    #[func]
    fn reported(mut node: Obj, who: Option<Obj>, was_hit: bool, point: Vector3) {
        if let Some(who) = who {
            heard(&mut node, &who, was_hit, point);
        }
    }

    #[func]
    fn hit(mut node: Obj, who: Option<Obj>, point: Vector3) {
        if let Some(who) = who {
            hit_stock(&mut node, &who, point);
        }
    }

    #[func(gd_self)]
    fn watch(mut this: Gd<Self>, mut node: Obj) {
        if node.get("_fx").is_nil() {
            return;
        }
        let Some(game) = object(node.get("game")) else {
            return;
        };
        let players = game.get("players").to::<AnyDictionary>();
        let changed = this.bind_mut().changed(players.clone());
        for index in (0..changed.len()).step_by(3) {
            change(
                &mut node,
                &players,
                changed.at(index),
                changed.at(index + 1).to(),
                changed.at(index + 2).to(),
            );
        }
    }

    #[func(gd_self)]
    pub(crate) fn arm(this: Gd<Self>, node: Obj, mut rig: Obj, camera: Gd<Node3D>, own: Obj) {
        if let Some(mut fx) = object(rig.get("_fx")) {
            fx.set(
                "shot_sound",
                &this.callable("muted").bind(vslice![node]).to_variant(),
            )
        }
        let callback = if node.has_method("_on_own_used") {
            node.callable("_on_own_used").bind(vslice![camera, own])
        } else {
            this.callable("own_used").bind(vslice![camera, own, node])
        };
        rig.connect("used", &callback);
    }

    #[func]
    fn muted(
        &self,
        _id: StringName,
        _kind: StringName,
        _at: Vector3,
        _indoors: bool,
        node: Obj,
    ) -> bool {
        !node.get("audio").is_nil()
    }

    #[func]
    fn own_used(&self, outcome: Obj, camera: Gd<Node3D>, own: Obj, node: Obj) {
        if camera.is_instance_valid()
            && own.is_instance_valid()
            && let Some(mut audio) = object(node.get("audio"))
        {
            shot(
                &mut audio,
                camera.get_global_position(),
                crate::gs_weapon::record::number(&outcome.get("kind").to()),
                &held_id(&own, object(own.get("weapons")).as_ref()),
            );
        }
    }

    #[func(gd_self)]
    pub(crate) fn listen(this: Gd<Self>, node: Obj, armed: Obj) {
        let Some(mut rig) = object(armed.get("weapons")) else {
            return;
        };
        let callback = if node.has_method("_on_rig_used") {
            node.callable("_on_rig_used").bind(vslice![armed])
        } else {
            this.callable("rig_used").bind(vslice![armed, node])
        };
        if rig.is_connected("used", &callback) {
            return;
        }
        rig.connect("used", &callback);
        if let Some(mut arsenal) = object(rig.get("arsenal")) {
            let callback = if node.has_method("_on_rig_dry") {
                node.callable("_on_rig_dry").bind(vslice![armed])
            } else {
                this.callable("rig_dry").bind(vslice![armed, node])
            };
            arsenal.connect("dry_used", &callback);
        }
    }

    #[func]
    fn rig_used(&self, outcome: Obj, armed: Obj, mut node: Obj) {
        if armed.is_instance_valid() {
            report(
                &mut node,
                &armed,
                crate::gs_weapon::record::number(&outcome.get("kind").to()),
            )
        }
    }
    #[func]
    fn rig_dry(&self, _slot: i64, armed: Obj, mut node: Obj) {
        if armed.is_instance_valid() {
            dry(&mut node, &armed)
        }
    }
    #[func]
    fn fired(mut node: Obj, who: Obj, kind: i64) {
        let _entered = crate::stock::entered(&node, "used_by");
        report(&mut node, &who, kind)
    }
    #[func]
    fn click(mut node: Obj, who: Obj) {
        let _entered = crate::stock::entered(&node, "dry");
        dry(&mut node, &who)
    }
    #[func]
    fn held_of(who: Obj) -> StringName {
        held(&who)
    }

    /// What changed since the last call, three entries a player: the id, the weapon now held, and what happened (0 drew,
    /// 1 a reload began, 2 it ended). The first sight of somebody says nothing.
    #[func]
    fn changed(&mut self, players: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimZzHandsWatch.changed");
        let mut out = VarArray::new();
        let mut present = 0;
        for (id, player) in players.iter_shared() {
            let (Ok(key), Some(player)) = (id.try_to_relaxed::<StringName>(), object(player))
            else {
                continue;
            };
            present += 1;
            let known = self.seen.contains_key(&key);
            let seen = self.seen.entry(key).or_default();
            let weapons = object(player.get("weapons"));
            let held = seen.held_of(&player, weapons.as_ref());
            let reloading = is_reloading(&player, weapons.as_ref());
            let what = if !known {
                None
            } else if held != seen.held {
                Some(DREW)
            } else if reloading != seen.reloading {
                Some(if reloading {
                    RELOAD_BEGAN
                } else {
                    RELOAD_ENDED
                })
            } else {
                None
            };
            if let Some(what) = what {
                out.push(&id);
                out.push(&held.to_variant());
                out.push(&what.to_variant());
            }
            seen.held = held;
            seen.reloading = reloading;
        }
        if self.seen.len() > present {
            self.seen
                .retain(|id, _| players.contains_key(&id.to_variant()));
        }
        out
    }
}
