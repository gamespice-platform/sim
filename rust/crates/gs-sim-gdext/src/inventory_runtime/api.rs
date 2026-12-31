//! What the inventory scripts call. Each one is the stock method's own body, so an
//! override that calls `super` lands here and never comes back round.
use super::grid::{
    Grid, Items, cells, entries, plain_first_fit, plain_footprint, shallow_mass,
};
use super::{Obj, history, int, ops, perform, snapshot, success};
use crate::any_dict;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimInventory {}

#[godot_api]
impl GSSimInventory {
    // --- GSInvManager
    #[func]
    fn apply(mut manager: Obj, mut op: Obj, actor: StringName) -> Variant {
        history::run(&mut manager, &mut op, &actor)
    }
    #[func]
    fn apply_authoritative(mut manager: Obj, mut op: Obj, actor: StringName) -> Variant {
        history::run_authoritative(&mut manager, &mut op, &actor)
    }
    #[func]
    fn validate(manager: Obj, op: Obj) -> Variant {
        ops::decide(&manager, &op)
    }
    #[func]
    fn rollback(mut manager: Obj, op: Variant) -> Array<VarDictionary> {
        history::undo(&mut manager, &any_dict::element(&op))
    }
    #[func]
    fn confirm(manager: Obj, op: Variant) {
        history::settle(&manager, &any_dict::element(&op));
    }
    #[func]
    fn adopt(mut manager: Obj, document: Variant) -> Variant {
        history::replace(&mut manager, &any_dict::element(&document))
    }

    // --- GSInvDoc
    #[func]
    fn save_doc(doc: Obj) -> VarDictionary {
        snapshot(&doc)
    }
    #[func]
    fn load_doc(mut doc: Obj, document: Variant, catalogue: Option<Obj>) -> Variant {
        perform::restore(&mut doc, &any_dict::element(&document), catalogue.as_ref())
    }
    #[func]
    fn depth_of(doc: Obj, id: StringName) -> i64 {
        Grid::of(&doc, None).chain(&id).len() as i64 - 1
    }
    #[func]
    fn can_nest(doc: Obj, child: StringName, into: StringName) -> Variant {
        Grid::of(&doc, None)
            .plain_unnestable(&child, &into)
            .unwrap_or_else(|| success(&Variant::nil()))
    }
    #[func]
    fn weight_of(doc: Obj, id: StringName) -> f64 {
        let catalogue = doc.get("_catalogue").try_to::<Obj>().ok();
        Grid::of(&doc, catalogue.as_ref()).plain_weight(&id)
    }
    #[func]
    fn count_in_doc(doc: Obj, item: StringName) -> i64 {
        super::doc_count(&doc, &item)
    }

    // --- GSInvContainer
    #[func]
    fn define(id: StringName, definition: Variant) -> Variant {
        perform::define(&id, &any_dict::element(&definition)).to_variant()
    }
    #[func]
    fn cells_of(bag: Obj, entry: Variant, catalogue: Option<Obj>) -> Array<Vector2i> {
        let items = Items::of(catalogue.as_ref());
        cells(&items, &bag, &any_dict::element(&entry))
            .into_iter()
            .collect()
    }
    #[func]
    fn occupied_cells(bag: Obj, catalogue: Option<Obj>, ignore: i64) -> VarDictionary {
        let items = Items::of(catalogue.as_ref());
        let mut taken = VarDictionary::new();
        for (uid, record) in entries(&bag).iter_shared() {
            if int(&uid) != ignore {
                for at in cells(&items, &bag, &any_dict::element(&record)) {
                    taken.set(at, &uid);
                }
            }
        }
        taken
    }
    #[func]
    fn entry_at(bag: Obj, at: Vector2i, catalogue: Option<Obj>) -> i64 {
        let items = Items::of(catalogue.as_ref());
        let mut found = 0;
        for (uid, record) in entries(&bag).iter_shared() {
            if cells(&items, &bag, &any_dict::element(&record)).contains(&at) {
                found = int(&uid);
            }
        }
        found
    }
    #[func]
    fn first_fit(bag: Obj, item: Obj, catalogue: Option<Obj>) -> VarDictionary {
        let items = Items::of(catalogue.as_ref());
        match plain_first_fit(&items, &bag, &item) {
            Some((at, rotated)) => vdict! {"ok" => true, "cell" => at, "rotated" => rotated},
            None => vdict! {"ok" => false},
        }
    }
    #[func]
    fn total_weight(bag: Obj, catalogue: Option<Obj>, doc: Option<Obj>) -> f64 {
        match doc {
            Some(doc) => Grid::of(&doc, catalogue.as_ref()).mass(&bag),
            None => shallow_mass(&Items::of(catalogue.as_ref()), &bag),
        }
    }
    #[func]
    fn count_in_bag(bag: Obj, item: StringName) -> i64 {
        super::bag_count(&bag, &item)
    }

    // --- GSInvCatalogue, GSInvItem and GSInvOp
    #[func]
    fn footprint(item: Obj, rotated: bool) -> Vector2i {
        plain_footprint(&item, rotated)
    }
    #[func]
    fn find_item(catalogue: Obj, id: StringName) -> Variant {
        Items::of(Some(&catalogue))
            .indexed(&id)
            .map_or_else(Variant::nil, |item| item.to_variant())
    }
    #[func]
    fn op_to_dictionary(op: Obj) -> VarDictionary {
        history::op_dictionary(&op)
    }
    #[func]
    fn op_from_dictionary(d: Variant) -> Variant {
        history::operation(&any_dict::element(&d)).to_variant()
    }
}
