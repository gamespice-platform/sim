//! `AwModelSpares`' shelf: weapon models built ahead, outside the tree, and the one a frame that refills it. The script
//! keeps the shelf's settings and what is on it.

use crate::game_frame::num;
use crate::gs_weapon::aw_build;
use godot::builtin::VarArray;
use godot::classes::object::ConnectFlags;
use godot::classes::{Engine, SceneTree, Script};
use godot::prelude::*;

type Shelf = Gd<Script>;

fn of(shelf: &Shelf, name: &str) -> VarDictionary {
    shelf.get(name).try_to().unwrap_or_default()
}

fn waiting(models: &Variant) -> i64 {
    models
        .try_to::<VarArray>()
        .map_or(0, |list| list.len() as i64)
}

/// Builds one spare of [param path] when fewer than [param want] wait; true when it built one.
pub(crate) fn stock(shelf: &mut Shelf, path: &Variant, want: i64) -> bool {
    if !shelf.get("enabled").booleanize() || path.stringify().is_empty() {
        return false;
    }
    let mut spares = of(shelf, "_spares");
    let kept = spares.get(path);
    if kept.as_ref().map_or(0, waiting) >= want {
        return false;
    }
    let max = num(&shelf.clone().upcast(), "max_total") as i64;
    if max > 0
        && spares
            .values_array()
            .iter_shared()
            .map(|v| waiting(&v))
            .sum::<i64>()
            >= max
    {
        return false;
    }
    let Some(made) = aw_build::cache(path) else {
        return false;
    };
    free_at_quit(shelf);
    let mut list = kept
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    list.push(&made.to_variant());
    spares.set(path, &list);
    let built = num(&shelf.clone().upcast(), "_built") as i64 + 1;
    shelf.set("_built", &built.to_variant());
    true
}

/// Refills one path taken from, at most one build a call and one a frame.
pub(crate) fn pump(shelf: &mut Shelf) -> bool {
    let mut paths = of(shelf, "_wanted");
    let wanted = shelf.get("enabled").booleanize() && !paths.is_empty();
    shelf.set("wanted", &wanted.to_variant());
    let frame = Engine::singleton().get_process_frames() as i64;
    if !wanted || num(&shelf.clone().upcast(), "_pumped_frame") as i64 == frame {
        return false;
    }
    shelf.set("_pumped_frame", &frame.to_variant());
    let depth = num(&shelf.clone().upcast(), "depth") as i64;
    for path in paths.keys_array().iter_shared() {
        paths.remove(&path);
        if stock(shelf, &path, depth) {
            return true;
        }
    }
    false
}

/// The spares are outside the tree: freed when the root leaves at quit, or they leak.
fn free_at_quit(shelf: &mut Shelf) {
    if shelf.get("_hooked").booleanize() {
        return;
    }
    let tree = Engine::singleton()
        .get_main_loop()
        .and_then(|tree| tree.try_cast::<SceneTree>().ok());
    let Some(mut root) = tree.and_then(|tree| crate::tree_root::of(&tree)) else {
        return;
    };
    shelf.set("_hooked", &true.to_variant());
    root.connect_flags(
        "tree_exiting",
        &shelf.callable("clear"),
        ConnectFlags::ONE_SHOT,
    );
}

/// The shelf's calls from the load cover.
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimModelSpares {}

#[godot_api]
impl GSSimModelSpares {
    #[func]
    fn stock(mut shelf: Gd<Script>, path: Variant, want: i64) -> bool {
        crate::calls::hit("GSSimModelSpares.stock");
        stock(&mut shelf, &path, want)
    }

    #[func]
    fn pump(mut shelf: Gd<Script>) -> bool {
        crate::calls::hit("GSSimModelSpares.pump");
        pump(&mut shelf)
    }
}
