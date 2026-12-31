//! Weapon preparation on the kill view's scratch and parked models.
use super::{GSSimFcKillViewNode, Script, obj, rig};
use godot::classes::{Node, Node3D};
use godot::prelude::*;
type Rig = Gd<Node3D>;
const CVARS: &str = "res://game/fc_hitch_cvars.gd";

fn active() -> bool {
    try_load::<godot::classes::Script>(CVARS).is_ok_and(|s| s.get("killview_cache").booleanize())
}

fn row(screen: &Script, id: &StringName) -> Option<Script> {
    let mut table = obj(screen, "_replay_art")?;
    let mut rows = table.get("_table").to::<VarDictionary>();
    if rows.is_empty() || table.get("_built_pending").booleanize() {
        rows = table.call("table", &[]).to();
    }
    rows.get(id)?.try_to().ok()
}

fn gun(person: &Script) -> Option<StringName> {
    let arsenal = obj(person, "arsenal")?;
    let def = crate::held_slot::current_def(&arsenal)
        .try_to::<Script>()
        .ok()?;
    Some(def.get("id").to())
}

fn live(value: Variant) -> Option<Rig> {
    value
        .try_to::<Rig>()
        .ok()
        .filter(|r| r.is_instance_valid() && !r.is_queued_for_deletion())
}

fn holds(screen: &Script, art: &Script) -> bool {
    let id = art.get("id");
    screen
        .get("_rigs")
        .to::<godot::builtin::AnyArray>()
        .iter_shared()
        .filter_map(live)
        .any(|rig| rig.get("_id") == id && rig.get("_source_art") == art.to_variant())
}

fn slot(screen: &Script) -> Option<usize> {
    let held = screen.get("_held").to::<Array<StringName>>();
    let rigs = screen.get("_rigs").to::<godot::builtin::AnyArray>();
    let mut spare = None;
    for (i, value) in rigs.iter_shared().enumerate() {
        let Some(rig) = live(value) else { continue };
        let id = rig.get("_id").to::<StringName>();
        if id.is_empty() {
            return Some(i);
        }
        if spare.is_none() && !held.contains(&id) {
            spare = Some(i);
        }
    }
    if rigs.len() < if active() { 10 } else { 4 } {
        Some(rigs.len())
    } else {
        spare
    }
}

fn prepare(screen: &Script, rig: &mut Rig) {
    let feel = screen.get("feel_rules");
    if !feel.is_nil() {
        rig.set("feel_rules", &feel);
    }
    let ads = screen.get("ads_rules");
    if rig.get("ads_rules") != ads {
        rig.set("ads_rules", &ads);
    }
}

fn hold(screen: &mut Script, art: Script) -> bool {
    let Some(i) = slot(screen) else { return false };
    let mut rigs = screen.get("_rigs");
    let mut rig = if i == rigs.call("size", &[]).to::<i64>() as usize {
        let Ok(rig) = screen.call("_new_hands", &[]).try_to::<Rig>() else {
            return false;
        };
        let mut node = screen.clone().cast::<Node>();
        node.add_child(&rig);
        rig::park(&mut node, rig.clone());
        rig
    } else {
        let Some(rig) = live(rigs.call("pop_at", &vslice![i as i64])) else {
            return false;
        };
        rigs.call("append", &vslice![rig]);
        rig
    };
    prepare(screen, &mut rig);
    crate::gs_weapon::hand_model::equip(rig.upcast_mut(), Some(art), false);
    true
}

fn start(screen: &mut Script, art: Script) -> bool {
    if obj(screen, "_stage_art").is_some() || holds(screen, &art) || slot(screen).is_none() {
        return false;
    }
    let mut rig = if let Some(rig) = live(screen.get("_stage_rig")) {
        rig
    } else {
        let Ok(mut rig) = screen.call("_new_hands", &[]).try_to::<Rig>() else {
            return false;
        };
        rig.set_visible(false);
        screen.clone().cast::<Node>().add_child(&rig);
        screen.set("_stage_rig", &rig.to_variant());
        rig
    };
    prepare(screen, &mut rig);
    screen.set("_stage_art", &art.to_variant());
    crate::gs_weapon::hand_model::warm::begin(rig.upcast_mut(), Some(art));
    true
}
pub(super) fn killer(screen: &mut Script, rules: &mut Script, id: i64) {
    if !active() {
        return;
    }
    let Some(person) = crate::fc_tick::who::player_of(rules, id) else {
        return;
    };
    let Some(art) = gun(&person).and_then(|id| row(screen, &id)) else {
        return;
    };
    if let Some(current) = obj(screen, "_stage_art")
        && current != art
    {
        screen.set("_next_art", &art.to_variant());
    } else {
        start(screen, art);
    }
}

fn step(screen: &mut Script, art: Script) {
    if let Some(mut rig) = live(screen.get("_stage_rig"))
        && crate::gs_weapon::hand_model::warm::step(rig.upcast_mut())
    {
        return;
    }
    screen.set("_stage_art", &Variant::nil());
    if !holds(screen, &art) {
        hold(screen, art);
    }
    if let Some(next) = obj(screen, "_next_art") {
        screen.set("_next_art", &Variant::nil());
        start(screen, next);
    }
}

fn warm(screen: &mut Script) -> bool {
    let node = screen.clone().cast::<Node>();
    if !node.is_inside_tree() || obj(screen, "hands").is_some() {
        return true;
    }
    if let Some(art) = obj(screen, "_stage_art") {
        step(screen, art);
        return false;
    }
    let Some(mut rules) = obj(screen, "rules") else {
        return true;
    };
    if !active() {
        return true;
    }
    let mut held = screen.get("_held").to::<Array<StringName>>();
    held.clear();
    let people = crate::fc_tick::who::players(&mut rules).to::<godot::builtin::AnyArray>();
    for person in people.iter_shared() {
        if let Ok(person) = person.try_to::<Script>()
            && let Some(id) = gun(&person)
            && !held.contains(&id)
        {
            held.push(&id);
        }
    }
    for id in held.iter_shared() {
        if let Some(art) = row(screen, &id)
            && !holds(screen, &art)
        {
            return !start(screen, art);
        }
    }
    true
}

#[godot_api(secondary)]
impl GSSimFcKillViewNode {
    #[func]
    fn warm_held(&mut self) -> bool {
        let mut screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        warm(&mut screen)
    }
    #[func]
    fn park_held(&mut self, held: Array<StringName>) -> bool {
        let mut screen = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        screen.set("_held", &held.to_variant());
        for id in held.iter_shared() {
            if let Some(art) = row(&screen, &id)
                && !holds(&screen, &art)
            {
                return !hold(&mut screen, art);
            }
        }
        true
    }
}
