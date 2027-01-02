//! The active map and content key are also read by the scoreboard and the sign-on sweep.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, nodes::GSSimServerFrameNode, whole};
use crate::{game_frame::obj, stock::Stock};
use godot::classes::{RefCounted, Resource};
use godot::prelude::*;
static GAME: Stock = Stock::new("gs_game_manager_state.gd", &["pending_content_key"]);
static DESC: Stock = Stock::new(
    "gs_game_descriptor.gd",
    &[
        "display_name_or_id",
        "needs_delivered_content",
        "effective_content_id",
        "content_key",
    ],
);
fn named(desc: &Obj, name: &str) -> GString {
    let value = desc.get(name).stringify();
    if value.is_empty() {
        desc.get("game_id").stringify()
    } else {
        value
    }
}
pub(super) fn display(desc: &Obj) -> GString {
    if DESC.own(desc) & 1 != 0 {
        return desc.clone().call("display_name_or_id", &[]).stringify();
    }
    named(desc, "display_name")
}
fn needs(desc: &Obj) -> bool {
    if DESC.own(desc) & 2 != 0 {
        return desc
            .clone()
            .call("needs_delivered_content", &[])
            .booleanize();
    }
    if !desc.get("manifest_url").stringify().is_empty() {
        return true;
    }
    ["scene", "client_scene"].iter().any(|name| {
        let path = desc.get(*name).stringify().to_string();
        !path.is_empty() && !path.contains("://")
    })
}
pub(super) fn key(desc: &Obj) -> GString {
    let hooks = DESC.own(desc);
    if hooks & 8 != 0 {
        return desc.clone().call("content_key", &[]).stringify();
    }
    if !needs(desc) {
        return GString::new();
    }
    let name = if hooks & 4 != 0 {
        desc.clone().call("effective_content_id", &[]).stringify()
    } else {
        named(desc, "content_id")
    };
    let mut version = desc.get("version").stringify();
    if version.is_empty() {
        version = GString::from("0.0.0");
    }
    GString::from(&format!("{name}@{version}"))
}
pub(super) fn pending(game: &mut Obj) -> GString {
    if GAME.own(game) != 0 {
        return game.call("pending_content_key", &[]).stringify();
    }
    obj(game, "_pending").map_or_else(GString::new, |desc| key(&desc))
}
#[derive(GodotClass)]
#[class(base=Resource,init,tool)]
pub struct GSSimGameDescriptor {
    base: Base<Resource>,
}
#[godot_api]
impl GSSimGameDescriptor {
    #[func(gd_self)]
    fn needs_delivered_content(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "needs_delivered_content");
        needs(&this.upcast())
    }
    #[func(gd_self)]
    fn effective_content_id(this: Gd<Self>) -> GString {
        named(&this.upcast(), "content_id")
    }
    #[func(gd_self)]
    fn content_key(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "content_key");
        key(&this.upcast())
    }
    #[func(gd_self)]
    fn display_name_or_id(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "display_name_or_id");
        display(&this.upcast())
    }
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func(gd_self)]
    fn current(this: Gd<Self>) -> Option<Obj> {
        obj(&this.upcast(), "_current")
    }
    #[func(gd_self)]
    fn current_content_key(this: Gd<Self>) -> GString {
        obj(&this.upcast(), "_current").map_or_else(GString::new, |desc| key(&desc))
    }
    #[func(gd_self)]
    fn pending_content_key(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "pending_content_key");
        pending(&mut this.upcast())
    }
    #[func(gd_self)]
    fn current_needs_content(this: Gd<Self>) -> bool {
        obj(&this.upcast(), "_current").is_some_and(|desc| needs(&desc))
    }
    #[func(gd_self)]
    fn reported_map(this: Gd<Self>) -> GString {
        let game = this.upcast::<Object>();
        let map = game.get("_current_map").stringify();
        if !map.is_empty() {
            return map;
        }
        obj(&game, "_current").map_or_else(GString::new, |desc| display(&desc))
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimTickTiers {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimTickTiers {
    #[func(gd_self)]
    fn is_off(this: Gd<Self>) -> bool {
        let table = this.upcast::<Object>();
        table.get("tiers").to::<VarArray>().is_empty() && whole(&table, "fallback") == 0
    }
    #[func(gd_self)]
    fn rate_for(this: Gd<Self>, players: i64, default_rate: i64) -> i64 {
        let table = this.upcast::<Object>();
        for row in table.get("tiers").to::<VarArray>().iter_shared() {
            let pair = row.to::<VarArray>();
            if players <= pair.at(0).to::<i64>() {
                return pair.at(1).to();
            }
        }
        let rate = whole(&table, "fallback");
        if rate == 0 { default_rate } else { rate }
    }
}
