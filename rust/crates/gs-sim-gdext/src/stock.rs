//! Which of a node's methods an addon's or a game's own class overrides, so a batch can do every stock row itself and call
//! the script only for the rows that override the hook.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use godot::builtin::AnyDictionary;
use godot::classes::Script;
use godot::prelude::*;

/// The constant `name` of `script` or of a script it extends: a script's own map leaves out what it inherits.
pub(crate) fn script_constant(script: &Gd<Script>, name: &str) -> Option<Variant> {
    let mut script = script.clone();
    loop {
        if let Some(value) = script.get_script_constant_map().get(name) {
            return Some(value);
        }
        script = script.get_base_script()?;
    }
}

/// [`script_constant`], asked of `of`'s script.
#[allow(dead_code)]
pub(crate) fn constant(of: &Gd<impl Inherits<Object>>, name: &str) -> Option<Variant> {
    script_constant(&of.upcast_ref().get_script()?, name)
}

/// The game script at `file`, a path from the folder of `stock`, which is a script in `of`'s base chain. A delivered pack
/// mounts under `res://gs_cloud/`, so a game's own file is never loaded by its `res://game/` path.
#[allow(dead_code)]
pub(crate) fn beside(
    of: &Gd<impl Inherits<Object>>,
    stock: &str,
    file: &str,
) -> Option<Gd<Script>> {
    let mut script = of.upcast_ref().get_script()?;
    loop {
        let path = script.get_path().to_string();
        if let Some(folder) = path.strip_suffix(stock).filter(|f| f.ends_with('/')) {
            return godot::tools::try_load::<Script>(&format!("{folder}{file}")).ok();
        }
        script = script.get_base_script()?;
    }
}

thread_local! {
    /// The object and the hook whose own native method runs now.
    static ENTERED: Cell<Option<(i64, &'static str)>> = const { Cell::new(None) };
}

/// Puts back what [`entered`] replaced.
pub(crate) struct Entered(Option<(i64, &'static str)>);

impl Drop for Entered {
    fn drop(&mut self) {
        ENTERED.set(self.0);
    }
}

/// For a `#[func]` whose body is shared with Rust callers that ask a script's override first. Godot calls the native
/// method of an overridden hook only for the override's own `super`, so while this lives [`Stock::own`] leaves `hook` of
/// `of` out; otherwise the two would call each other until the stack is full.
pub(crate) fn entered(of: &Gd<impl GodotClass>, hook: &'static str) -> Entered {
    Entered(ENTERED.replace(Some((of.instance_id().to_i64(), hook))))
}

/// Whether `hook` of the object with this instance id is [`entered`], for a gate that does not ask [`Stock::own`].
#[allow(dead_code)]
pub(crate) fn is_entered(id: i64, hook: &str) -> bool {
    ENTERED
        .get()
        .is_some_and(|(of, name)| of == id && name == hook)
}

/// The hooks of one stock script. `file` is its file name: a class that extends it further is compared with it.
pub(crate) struct Stock {
    file: &'static str,
    /// A class inside [`Stock::source`], empty for the file's own class. Godot gives an inner class no path.
    class: &'static str,
    #[cfg_attr(not(feature = "motor"), allow(dead_code))]
    source: &'static str,
    hooks: &'static [&'static str],
    /// Script instance id to the hooks it overrides. Shared: a hosted server's tick may run on another thread.
    known: LazyLock<Mutex<HashMap<i64, u32>>>,
    /// Script instance id to whether the stock script is in its base chain.
    chain: LazyLock<Mutex<HashMap<i64, bool>>>,
}

impl Stock {
    pub(crate) const fn new(file: &'static str, hooks: &'static [&'static str]) -> Self {
        Self {
            file,
            class: "",
            source: "",
            hooks,
            known: LazyLock::new(Mutex::default),
            chain: LazyLock::new(Mutex::default),
        }
    }

    /// The stock class `class` declared inside the game script `source`, a `res://game/` path as it was authored.
    #[allow(dead_code)]
    pub(crate) const fn inner(
        source: &'static str,
        class: &'static str,
        hooks: &'static [&'static str],
    ) -> Self {
        Self {
            file: class,
            class,
            source,
            hooks,
            known: LazyLock::new(Mutex::default),
            chain: LazyLock::new(Mutex::default),
        }
    }

    /// The instance id of the inner stock class: `Ok(None)` for a file's own class, an error while its file does not
    /// load, when nothing may be remembered.
    fn inner_id(&self) -> Result<Option<i64>, ()> {
        if self.class.is_empty() {
            return Ok(None);
        }
        #[cfg(feature = "motor")]
        if !godot::classes::ResourceLoader::singleton()
            .exists(&crate::fc_tick::paths::rebase(self.source))
        {
            // Another game: no script has this id.
            return Ok(Some(0));
        }
        #[cfg(feature = "motor")]
        if let Some(outer) =
            crate::fc_tick::global(self.source).and_then(|outer| outer.try_cast::<Script>().ok())
            && let Some(inner) = script_constant(&outer, self.class)
                .and_then(|inner| inner.try_to::<Gd<Script>>().ok())
        {
            return Ok(Some(inner.instance_id().to_i64()));
        }
        Err(())
    }

    /// The stock script in `script`'s base chain, itself included.
    fn stock_of(&self, script: &Gd<Script>) -> Result<Option<Gd<Script>>, ()> {
        let inner = self.inner_id()?;
        let mut at = Some(script.clone());
        while let Some(s) = &at {
            let found = match inner {
                Some(id) => s.instance_id().to_i64() == id,
                None => s.get_path().to_string().rsplit('/').next() == Some(self.file),
            };
            if found {
                break;
            }
            at = s.get_base_script();
        }
        Ok(at)
    }

    /// Whether `of` is of the stock class and runs its `hook`, which is one of this stock's hooks.
    #[allow(dead_code)]
    pub(crate) fn keeps(&self, of: &Gd<impl Inherits<Object>>, hook: &str) -> bool {
        self.extends(of)
            && self
                .hooks
                .iter()
                .position(|name| *name == hook)
                .is_some_and(|i| self.own(of) & (1 << i) == 0)
    }

    /// The stock script's file name.
    pub(crate) const fn file(&self) -> &'static str {
        self.file
    }

    /// Bit `i` for the `i`th hook when `of`'s class overrides it. A class that does not extend the stock script has a bit
    /// for every hook it declares. The hook of `of` that is [`entered`] has none.
    pub(crate) fn own(&self, of: &Gd<impl Inherits<Object>>) -> u32 {
        let bits = of
            .upcast_ref()
            .get_script()
            .map_or(0, |script| self.own_script(script));
        if bits == 0 {
            return 0;
        }
        match ENTERED.get() {
            Some((id, hook)) if id == of.instance_id().to_i64() => self
                .hooks
                .iter()
                .position(|name| *name == hook)
                .map_or(bits, |i| bits & !(1 << i)),
            _ => bits,
        }
    }

    /// [`Stock::own`], asked of a script.
    pub(crate) fn own_script(&self, script: Gd<Script>) -> u32 {
        let id = script.instance_id().to_i64();
        if let Some(bits) = self
            .known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
        {
            return *bits;
        }
        let stock = self.stock_of(&script);
        let mine = self.declared(&script);
        let theirs = stock
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .map_or_else(|| vec![0; self.hooks.len()], |s| self.declared(s));
        let bits = (0..self.hooks.len())
            .filter(|&i| mine[i] > theirs[i])
            .fold(0, |bits, i| bits | 1 << i);
        if stock.is_err() {
            return bits;
        }
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, bits);
        bits
    }

    /// Whether `of`'s class is the stock script or extends it.
    pub(crate) fn extends(&self, of: &Gd<impl Inherits<Object>>) -> bool {
        let Some(script) = of.upcast_ref().get_script() else {
            return false;
        };
        let id = script.instance_id().to_i64();
        if let Some(known) = self
            .chain
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
        {
            return *known;
        }
        let Ok(stock) = self.stock_of(&script) else {
            return false;
        };
        let found = stock.is_some();
        self.chain
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, found);
        found
    }

    /// How often `script` and its bases declare each hook.
    fn declared(&self, script: &Gd<Script>) -> Vec<usize> {
        let mut counts = vec![0; self.hooks.len()];
        for method in script.clone().get_script_method_list().iter_shared() {
            let name = method.get("name").map(|n| n.stringify().to_string());
            if let Some(i) = self
                .hooks
                .iter()
                .position(|hook| name.as_deref() == Some(*hook))
            {
                counts[i] += 1;
            }
        }
        counts
    }
}

static LAYOUT: Stock = Stock::new("gs_physics_layout.gd", &["mask_of"]);

/// The collision bits of the physics layers called `names` in a `GSPhysicsLayout`. A layout that is not built yet, misses
/// one of them or answers `mask_of` itself is asked.
#[allow(dead_code)]
pub(crate) fn layer_mask(layout: &Gd<Object>, names: &[&str]) -> i64 {
    let built =
        LAYOUT.extends(layout) && LAYOUT.own(layout) == 0 && layout.get("_built").booleanize();
    if built
        && let Ok(by_id) = layout.get("_by_id").try_to::<AnyDictionary>()
        && let Some(mask) = names.iter().try_fold(0, |mask, name| {
            let layer = by_id.get(&StringName::from(*name))?;
            let bit: i64 = layer
                .try_to::<Gd<Object>>()
                .ok()?
                .get("bit")
                .try_to()
                .ok()?;
            Some(if (0..63).contains(&bit) {
                mask | 1i64 << bit
            } else {
                mask
            })
        })
    {
        return mask;
    }
    let ids: Array<StringName> = names.iter().map(|name| StringName::from(*name)).collect();
    layout
        .clone()
        .call("mask_of", vslice![ids])
        .try_to()
        .unwrap_or_default()
}
