//! What the ground says it is made of: `GSAudioFootsteps.surface_of_collider`, native, over a ray hit. The naming rules
//! use the stock aliases for standard material names and the supplied lookup for custom games.

use std::collections::HashMap;

use godot::classes::{CollisionObject3D, Node};
use godot::prelude::*;

/// As many names as `GSAudioStock` itself remembers.
const MEMO_CAP: usize = 4096;
/// The collider and up to three parents are asked.
const DEPTH: usize = 4;

pub struct GroundNames {
    /// The script object whose `surface_metas`, `default_surface`, `ground_probe` and `ground_mask` count.
    owner: Option<Gd<Object>>,
    /// Whether those were read this tick.
    fresh: bool,
    metas: Vec<StringName>,
    lookup: Option<Callable>,
    stock: bool,
    fallback: String,
    memo: HashMap<String, StringName>,
    collider: Variant,
    shape: Variant,
    /// The owner's own ray: metres down and its mask.
    pub probe: f64,
    pub mask: i64,
}

impl GroundNames {
    pub fn new() -> Self {
        Self {
            owner: None,
            fresh: false,
            metas: Vec::new(),
            lookup: None,
            stock: false,
            fallback: String::new(),
            memo: HashMap::new(),
            collider: GString::from("collider").to_variant(),
            shape: GString::from("shape").to_variant(),
            probe: 0.0,
            mask: 0,
        }
    }

    pub(crate) fn set_stock(&mut self, owner: Gd<Object>) {
        self.lookup = None;
        self.stock = true;
        self.owner = Some(owner);
        self.fresh = false;
    }
    pub fn set(&mut self, owner: Gd<Object>, lookup: Callable) {
        self.stock = false;
        self.lookup = lookup.is_valid().then_some(lookup);
        self.owner = Some(owner);
        self.fresh = false;
    }

    /// For a caller with no script to read settings from: only `metas` name a node, and nothing is the default.
    pub fn set_lookup(&mut self, lookup: Callable, metas: Vec<StringName>) {
        self.stock = false;
        self.lookup = lookup.is_valid().then_some(lookup);
        self.metas = metas;
    }

    /// The stock names with only `metas` asked, for a caller that is no node.
    pub(crate) fn set_stock_metas(&mut self, metas: Vec<StringName>) {
        self.stock = true;
        self.lookup = None;
        self.metas = metas;
    }

    /// Whether the script handed over how a name is read.
    pub fn ready(&self) -> bool {
        self.stock || self.lookup.is_some()
    }

    /// The script this tick belongs to, while it lives.
    pub fn owner(&self) -> Option<Gd<Object>> {
        self.owner.clone().filter(Gd::is_instance_valid)
    }

    /// A new tick: the owner's settings are read again when a name is next needed.
    pub fn begin(&mut self) {
        self.fresh = false;
    }

    /// Reads the owner's settings, once a tick.
    pub fn refresh(&mut self) {
        if std::mem::replace(&mut self.fresh, true) {
            return;
        }
        let Some(owner) = self.owner() else {
            return;
        };
        self.metas = owner
            .get("surface_metas")
            .try_to::<Array<StringName>>()
            .map(|m| m.iter_shared().collect())
            .unwrap_or_default();
        self.fallback = owner.get("default_surface").stringify().to_string();
        self.probe = owner.get("ground_probe").try_to().unwrap_or(self.probe);
        self.mask = owner.get("ground_mask").try_to().unwrap_or(self.mask);
    }

    fn name(&mut self, raw: String) -> StringName {
        if let Some(known) = self.memo.get(&raw) {
            return known.clone();
        }
        if self.stock {
            let named = crate::audio_passes::stock::surface(&raw);
            if self.memo.len() >= MEMO_CAP {
                self.memo.clear();
            }
            self.memo.insert(raw, named.clone());
            return named;
        }
        let Some(lookup) = &self.lookup else {
            return StringName::default();
        };
        let stock = lookup
            .method_name()
            .is_some_and(|name| name == "surface_of")
            && lookup
                .object()
                .and_then(|owner| owner.try_cast::<godot::classes::Script>().ok())
                .is_some_and(|script| {
                    script
                        .get_path()
                        .to_string()
                        .ends_with("/gs_audio_stock.gd")
                });
        let named = if stock {
            crate::audio_passes::stock::surface(&raw)
        } else {
            let said = lookup.callv(&varray![&GString::from(raw.as_str()).to_variant()]);
            said.try_to_relaxed::<StringName>().unwrap_or_default()
        };
        if self.memo.len() >= MEMO_CAP {
            self.memo.clear();
        }
        self.memo.insert(raw, named.clone());
        named
    }

    fn by_meta(&mut self, node: &Gd<Node>) -> Option<StringName> {
        for i in 0..self.metas.len() {
            if !node.has_meta(&self.metas[i]) {
                continue;
            }
            let said = node.get_meta(&self.metas[i]).stringify().to_string();
            let named = self.name(said);
            if !named.is_empty() {
                return Some(named);
            }
        }
        None
    }

    pub fn of_collider(&mut self, collider: Gd<Object>, shape: i64) -> Option<StringName> {
        if let (true, Ok(body)) = (shape >= 0, collider.clone().try_cast::<CollisionObject3D>()) {
            let owner = body.shape_find_owner(shape as i32);
            let named = body
                .shape_owner_get_owner(owner)
                .and_then(|o| o.try_cast::<Node>().ok())
                .and_then(|n| self.by_meta(&n));
            if named.is_some() {
                return named;
            }
        }
        let mut node = collider.try_cast::<Node>().ok();
        for _ in 0..DEPTH {
            let n = node?;
            if let Some(named) = self.by_meta(&n) {
                return Some(named);
            }
            for group in n.get_groups().iter_shared() {
                if let Some(word) = group.to_string().strip_prefix("surface_") {
                    let named = self.name(word.to_string());
                    if !named.is_empty() {
                        return Some(named);
                    }
                }
            }
            let named = self.name(n.get_name().to_string());
            if !named.is_empty() {
                return Some(named);
            }
            node = n.get_parent();
        }
        None
    }

    /// The surface of a ray's hit (None or empty: a miss), else what the default surface is called.
    pub fn of_hit(&mut self, hit: Option<&VarDictionary>) -> StringName {
        self.refresh();
        let named = hit
            .and_then(|h| {
                let collider = h.get(&self.collider)?.try_to::<Gd<Object>>().ok()?;
                let shape = h.get(&self.shape).and_then(|v| v.try_to::<i64>().ok());
                Some((collider, shape.unwrap_or(-1)))
            })
            .and_then(|(collider, shape)| self.of_collider(collider, shape));
        named.unwrap_or_else(|| self.name(self.fallback.clone()))
    }
}
