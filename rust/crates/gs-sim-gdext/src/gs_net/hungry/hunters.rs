//! Hunter identities remain stable through a death and the following broadcast.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, client::GSSimHungryClientNode, flag, monster, num, obj, whole};
use crate::stock::Stock;
use godot::{builtin::AnyArray, classes::Node2D, prelude::*};
static HUNTERS: Stock = Stock::new(
    "hungry_hunters.gd",
    &["_on_players_changed", "_apply_meetings", "adopt", "_tag"],
);
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimHungryHunters {
    base: Base<Node>,
}
fn table(hunters: &Obj, key: &str) -> VarDictionary {
    hunters.get(key).to()
}
fn tag(hunters: &mut Obj, id: i64) -> StringName {
    if HUNTERS.own(hunters) & 8 != 0 {
        return hunters.call("_tag", vslice![id]).to();
    }
    let mut tags = table(hunters, "_tags");
    if let Some(tag) = tags.get(id) {
        return tag.to();
    }
    let name = StringName::from(format!("p{id}").as_str());
    tags.set(id, &name);
    name
}
/// The living monster gs-npc's candidate `id` (`p<player id>`) names; `None` when it has gone.
pub(super) fn candidate(hunters: &Obj, id: &StringName) -> Option<Obj> {
    let player = id.to_string().strip_prefix('p')?.parse::<i64>().ok()?;
    monster(&obj(hunters, "world")?, player).filter(|monster| flag(monster, "alive"))
}
pub(super) fn players(hunters: &mut Obj, ids: PackedInt64Array) {
    if HUNTERS.own(hunters) & 1 != 0 {
        hunters.call("_on_players_changed", vslice![ids]);
        return;
    }
    if let Some(mut director) = obj(hunters, "director") {
        for &id in hunters.get("_told_ids").to::<PackedInt64Array>().as_slice() {
            if !ids.as_slice().contains(&id) {
                director.call("forget_player", vslice![tag(hunters, id)]);
            }
        }
    }
    let mut names = Array::<StringName>::new();
    for &id in ids.as_slice() {
        names.push(&tag(hunters, id));
    }
    hunters.set("_told_ids", &ids.to_variant());
    hunters.set("_told_names", &names.to_variant());
}
pub(super) fn meetings(hunters: &mut Obj, monsters: AnyArray, met: PackedInt64Array) {
    if HUNTERS.own(hunters) & 2 != 0 {
        hunters.call("_apply_meetings", vslice![monsters, met]);
        return;
    }
    let (Some(mut world), Some(mut spawner)) = (obj(hunters, "world"), obj(hunters, "spawner"))
    else {
        return;
    };
    let rows = table(hunters, "_hunters");
    let pieces = table(&world, "_pieces");
    for &[wire, index, id, kind] in met.as_slice().as_chunks::<4>().0 {
        let Some(state) = rows
            .get(wire)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        if !state.at("alive").booleanize() {
            continue;
        }
        let Some(monster) = monsters
            .get(index as usize)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            continue;
        };
        let Some(piece) = pieces.get(id).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        let player = whole(&monster, "id");
        if !flag(&monster, "alive") || !super::module::allowed(&world, player) {
            continue;
        }
        if kind == 0 {
            let Some(body) = obj(&piece, "state") else {
                continue;
            };
            hunters.emit_signal("piece_hunted", vslice![player, num(&body, "mass")]);
            super::meals::devour(&mut world, id, state.at("at").to());
        } else {
            let instance = super::lookup(hunters, "_instance_of_wire", wire);
            let actor = StringName::from(player.to_string().as_str());
            #[cfg(feature = "npc_ai_think")]
            crate::gs_npc::events::report(&mut spawner, instance, actor);
            #[cfg(not(feature = "npc_ai_think"))]
            spawner.call("report_death", vslice![instance, actor]);
            let mass = table(hunters, "_kind_masses")
                .get(&state.at("kind"))
                .map_or(0., |v| v.to());
            super::meals::feed(&mut world, player, mass);
        }
    }
}
fn adopt(hunters: &mut Obj, wire: i64, kind: StringName, at: Vector2, radius: f64, alive: bool) {
    if HUNTERS.own(hunters) & 4 != 0 {
        hunters.call("adopt", vslice![wire, kind, at, radius, alive]);
        return;
    }
    let mut rows = table(hunters, "_hunters");
    if alive {
        rows.set(
            wire,
            &vdict! {"kind"=>&kind,"at"=>at,"radius"=>radius,"alive"=>true},
        );
    } else {
        rows.remove(wire);
    }
    hunters.emit_signal("hunter_changed", vslice![wire]);
}
fn spawned(hunters: &mut Obj, npc: &Obj) {
    let Some(def) = obj(npc, "def") else { return };
    let wire = whole(hunters, "_next_wire_id");
    hunters.set("_next_wire_id", &(wire + 1).to_variant());
    table(npc, "meta").set("hunters", &*hunters);
    let body = obj(npc, "node");
    if let Some(body) = body.as_ref()
        && let Some(mut stack) = obj(hunters, "world").and_then(|w| obj(&w, "player_stack"))
    {
        stack.call("classify", vslice![*body, StringName::from("enemy")]);
    }
    let at = body.and_then(|v| v.try_cast::<Node2D>().ok()).map_or_else(
        || npc.clone().call("position_2d", &[]).to(),
        |node| node.get_global_position(),
    );
    let kind = def.get("id").to::<StringName>();
    let mass = table(&def, "meta")
        .get("mass")
        .map_or(0., |v| crate::game_frame::float(&v));
    let radius = (mass.max(1.) / std::f64::consts::PI).sqrt() * 4.;
    let instance = whole(npc, "instance_id");
    table(hunters, "_wire_of_instance").set(instance, wire);
    table(hunters, "_instance_of_wire").set(wire, instance);
    table(hunters, "_kind_masses").set(&kind, mass);
    adopt(hunters, wire, kind, at, radius, true);
}
fn removed(hunters: &mut Obj, npc: &Obj) {
    let Some(wire) = table(hunters, "_wire_of_instance").remove(whole(npc, "instance_id")) else {
        return;
    };
    table(hunters, "_instance_of_wire").remove(&wire);
    if let Some(mut row) = table(hunters, "_hunters")
        .get(&wire)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        row.set("alive", false);
    }
    hunters.emit_signal("hunter_changed", &[wire]);
}
pub(super) fn index(owner: &Obj, kind: &GString) -> i64 {
    owner
        .get("_wire_ids")
        .to::<PackedStringArray>()
        .as_slice()
        .iter()
        .position(|item| item == kind)
        .map_or(-1, |i| i as i64)
}
pub(super) fn name(owner: &Obj, index: i64) -> StringName {
    let ids = owner.get("_wire_ids").to::<PackedStringArray>();
    ids.get(index as usize)
        .map_or_else(StringName::default, |name| StringName::from(&name))
}
#[godot_api]
impl GSSimHungryHunters {
    /// What gs-npc and the director call player `id`, spelled once.
    #[func(gd_self)]
    fn _tag(this: Gd<Self>, id: i64) -> StringName {
        let _entered = crate::stock::entered(&this, "_tag");
        tag(&mut this.upcast(), id)
    }
    /// Where a candidate is, in gs-npc's plane; `Vector3.INF` when it has gone.
    #[func(gd_self)]
    fn position_of(this: Gd<Self>, candidate_id: StringName) -> Vector3 {
        candidate(&this.upcast(), &candidate_id).map_or(Vector3::INF, |monster| {
            let at = super::client::centre(&monster);
            Vector3::new(at.x, 0.0, at.y)
        })
    }
    #[func(gd_self)]
    fn _on_players_changed(this: Gd<Self>, ids: PackedInt64Array) {
        let _entered = crate::stock::entered(&this, "_on_players_changed");
        players(&mut this.upcast(), ids)
    }
    #[func(gd_self)]
    fn _apply_meetings(this: Gd<Self>, monsters: AnyArray, met: PackedInt64Array) {
        let _entered = crate::stock::entered(&this, "_apply_meetings");
        meetings(&mut this.upcast(), monsters, met)
    }
    #[func(gd_self)]
    fn _on_spawned(this: Gd<Self>, npc: Obj) {
        spawned(&mut this.upcast(), &npc)
    }
    #[func(gd_self)]
    fn _on_removed(this: Gd<Self>, npc: Obj, _reason: StringName) {
        removed(&mut this.upcast(), &npc)
    }
    #[func(gd_self)]
    fn adopt(
        this: Gd<Self>,
        wire_id: i64,
        kind: StringName,
        at: Vector2,
        radius: f64,
        alive: bool,
    ) {
        let _entered = crate::stock::entered(&this, "adopt");
        adopt(&mut this.upcast(), wire_id, kind, at, radius, alive)
    }
    #[func(gd_self)]
    fn forget_all(this: Gd<Self>) {
        table(&this.upcast(), "_hunters").clear()
    }
}
#[godot_api(secondary)]
impl GSSimHungryClientNode {
    /// Whether something on screen owns the keyboard, polled each frame by the platform.
    #[func(gd_self)]
    fn typing(this: Gd<Self>) -> bool {
        obj(&this.upcast(), "presentation").is_some_and(|shown| crate::input_gates::busy(&shown))
    }
    #[func(gd_self)]
    fn _on_hunter(this: Gd<Self>, state: VarDictionary) {
        let Some(mut hunters) = obj(&this.upcast(), "hunters") else {
            return;
        };
        let kind = name(&hunters, state.at("kind_index").to());
        adopt(
            &mut hunters,
            state.at("hunter_id").to(),
            kind,
            state.at("position").to(),
            state.at("radius").to(),
            state.at("alive").booleanize(),
        );
    }
}
