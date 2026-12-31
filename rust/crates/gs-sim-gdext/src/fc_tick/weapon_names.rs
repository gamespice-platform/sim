//! The weapon an aux hash names (`game/fc_kill_pov.gd`): `String(id).hash() & 0xFFFFFF` over the art table's ids.

use godot::prelude::*;
use std::cell::{Cell, RefCell};

use super::int;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcWeaponNames {
    ids: RefCell<VarDictionary>,
    #[init(val = Cell::new(-1))]
    generation: Cell<i64>,
}

#[godot_api]
impl GSSimFcWeaponNames {
    /// `{aux hash: weapon id}`, made again when `roles` (`fc_weapon_roles.gd`) says the content changed.
    #[func]
    pub(crate) fn ids(&self, mut roles: Gd<Object>, mut art: Gd<Object>) -> VarDictionary {
        crate::calls::hit("GSSimFcWeaponNames.ids");
        let packs = super::object(&roles, "Packs");
        let fresh = packs.is_some_and(|packs| !packs.get("stale").booleanize());
        if !fresh || !roles.get("_scanned").booleanize() {
            roles.call("ensure", &[]);
        }
        let generation = int(&roles.get("generation"));
        if generation != self.generation.get() || self.ids.borrow().is_empty() {
            let mut ids = VarDictionary::new();
            let table = art
                .get("_table")
                .try_to::<AnyDictionary>()
                .ok()
                .filter(|rows| !rows.is_empty() && !art.get("_built_pending").booleanize())
                .or_else(|| art.call("table", &[]).try_to().ok());
            if let Some(table) = table {
                for id in table.keys_array().iter_shared() {
                    let name = id.stringify();
                    ids.set(
                        i64::from(name.hash_u32() & 0x00FF_FFFF),
                        &StringName::from(&name),
                    );
                }
            }
            self.generation.set(generation);
            *self.ids.borrow_mut() = ids;
        }
        self.ids.borrow().clone()
    }

    /// The weapon id `hash` names, or empty.
    #[func]
    pub(crate) fn of(&self, hash: f64, roles: Gd<Object>, art: Gd<Object>) -> StringName {
        crate::calls::hit("GSSimFcWeaponNames.of");
        self.ids(roles, art)
            .get(hash as i64)
            .and_then(|id| id.try_to().ok())
            .unwrap_or_default()
    }
}
