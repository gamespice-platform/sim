//! Weapon ids on the wire, and who stands in for whom (fc_weapon_roles.gd).

use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcRoles {
    /// Every id with a wire number, built once per pack set.
    ids: Array<StringName>,
    places: VarDictionary,
    /// The pack ids' count the table was built for.
    built: Option<usize>,
}

#[godot_api]
impl GSSimFcRoles {
    /// Drops the table: the packs were cleared.
    #[func]
    fn forget(&mut self) {
        crate::calls::hit("GSSimFcRoles.forget");
        self.built = None;
    }

    /// `all` (the append-only ids), then the packs' new ones. Read only.
    #[func]
    pub(super) fn wire_ids(
        &mut self,
        pack_ids: Array<StringName>,
        all: Array<StringName>,
    ) -> Array<StringName> {
        crate::calls::hit("GSSimFcRoles.wire_ids");
        self.build(&pack_ids, &all);
        self.ids.clone()
    }

    /// Every id's place in [method wire_ids]. Read only.
    #[func]
    pub(crate) fn wire_places(
        &mut self,
        pack_ids: Array<StringName>,
        all: Array<StringName>,
    ) -> VarDictionary {
        crate::calls::hit("GSSimFcRoles.wire_places");
        self.build(&pack_ids, &all);
        self.places.clone()
    }

    /// `id`, or the weapon `hidden` puts in its place.
    #[func]
    fn stand_in(&self, hidden: VarDictionary, id: StringName) -> StringName {
        crate::calls::hit("GSSimFcRoles.stand_in");
        replaced(&hidden, id)
    }

    /// A list of weapon ids with stand-ins, each once.
    #[func]
    fn ladder(&self, hidden: VarDictionary, ids: VarArray) -> Array<GString> {
        crate::calls::hit("GSSimFcRoles.ladder");
        let mut out: Array<GString> = Array::new();
        for id in ids.iter_shared() {
            let now = replaced(&hidden, StringName::from(&id.stringify()));
            let now = GString::from(&now);
            if !out.contains(&now) {
                out.push(&now);
            }
        }
        out
    }
}

impl GSSimFcRoles {
    fn build(&mut self, pack_ids: &Array<StringName>, all: &Array<StringName>) {
        if self.built == Some(pack_ids.len()) && !self.ids.is_empty() {
            return;
        }
        let mut ids: Array<StringName> = Array::new();
        ids.extend_array(all);
        for id in pack_ids.iter_shared() {
            if !ids.contains(&id) {
                ids.push(&id);
            }
        }
        let mut places = VarDictionary::new();
        for (at, id) in ids.iter_shared().enumerate() {
            places.set(&id, at as i64);
        }
        self.ids = ids;
        self.places = places;
        self.built = Some(pack_ids.len());
    }
}

pub(super) fn replaced(hidden: &VarDictionary, id: StringName) -> StringName {
    hidden
        .get(&id)
        .and_then(|v| v.try_to_relaxed::<StringName>().ok())
        .unwrap_or(id)
}

#[cfg(all(feature = "world", feature = "present"))]
pub(super) fn wire_ids(roles: &Gd<Object>) -> Option<AnyArray> {
    let stale = roles
        .get("Packs")
        .try_to::<Gd<Object>>()
        .is_ok_and(|p| p.get("stale").booleanize());
    if stale || !roles.get("_scanned").booleanize() {
        roles.clone().call("ensure", &[]);
    }
    let mut native = roles.get("_native").try_to::<Gd<GSSimFcRoles>>().ok()?;
    let ids = native.bind_mut().wire_ids(
        roles.get("pack_ids").try_to().ok()?,
        roles.get("_all_ids").try_to().ok()?,
    );
    Some(ids.upcast_any_array())
}
