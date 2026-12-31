//! Airdrift's combat and entity lookups, read straight from the combat layer's `_kit` and the entity table's `_by_key`. A
//! class that overrides one of the lookups (`airdrift_combat_state.gd`, `gs_entity_table.gd`) is asked instead.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::game_frame::obj;
use crate::stock::Stock;

type Obj = Gd<Object>;

static COMBAT: Stock = Stock::new(
    "airdrift_combat_state.gd",
    &["health_of", "entity_for", "player_id_for"],
);
const HEALTH_OF: u32 = 1;
const ENTITY_FOR: u32 = 2;
const PLAYER_ID_FOR: u32 = 4;
static TABLE: Stock = Stock::new("gs_entity_table.gd", &["id_for_key"]);

/// One pass's view of the combat layer: the tables are read once, then asked per player.
pub(crate) struct Kits {
    combat: Obj,
    own: u32,
    kits: Option<AnyDictionary>,
    entities: Option<Obj>,
    /// `_by_key`, or `None` when the table's class answers for itself.
    ids: Option<AnyDictionary>,
}

impl Kits {
    pub(crate) fn of(combat: Obj) -> Self {
        let entities = obj(&combat, "game").and_then(|game| obj(&game, "entities"));
        let ids = entities
            .as_ref()
            .filter(|table| TABLE.extends(*table) && TABLE.own(*table) == 0)
            .and_then(|table| table.get("_by_key").try_to().ok());
        Self {
            own: COMBAT.own(&combat),
            kits: combat.get("_kit").try_to().ok(),
            combat,
            entities,
            ids,
        }
    }

    /// The `GSHealth` of player `id`, `None` for one who is not armed.
    pub(crate) fn health(&mut self, id: &Variant) -> Option<Obj> {
        let held = if self.own & HEALTH_OF != 0 {
            self.combat.call("health_of", std::slice::from_ref(id))
        } else {
            self.kits
                .as_ref()?
                .get(id)?
                .try_to::<AnyDictionary>()
                .ok()?
                .get("health")?
        };
        held.try_to::<Option<Obj>>().ok().flatten()
    }

    /// The entity id of player `id`, 0 for one without.
    pub(crate) fn entity(&mut self, id: &Variant) -> i64 {
        if self.own & ENTITY_FOR != 0 {
            let asked = self.combat.call("entity_for", std::slice::from_ref(id));
            return asked.try_to().unwrap_or_default();
        }
        if let Some(ids) = &self.ids {
            return ids
                .get(id)
                .and_then(|entity| entity.try_to().ok())
                .unwrap_or_default();
        }
        self.entities.as_mut().map_or(0, |table| {
            table
                .call("id_for_key", std::slice::from_ref(id))
                .try_to()
                .unwrap_or_default()
        })
    }

    /// The player who is entity `entity`, empty for nobody.
    pub(crate) fn player(&mut self, entity: i64) -> StringName {
        if self.own & PLAYER_ID_FOR != 0 {
            let asked = self.combat.call("player_id_for", &[entity.to_variant()]);
            return StringName::from(&asked.stringify());
        }
        self.entities
            .as_mut()
            .map_or_else(StringName::default, |table| {
                crate::gs_entity::key_for_id(table, entity)
            })
    }
}
